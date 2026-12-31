import { useState, useEffect, useLayoutEffect, useMemo, useCallback, useRef, useSyncExternalStore } from 'react';
import { toast } from 'sonner';
import { listen } from '@tauri-apps/api/event';
import { connectEventSubscriptions } from './eventSubscriptions';
import * as api from './api';
import { isOptimisticSteeringMessage, isTurnPrompt, promptRequiresPlan, replyRetryTail } from './chatMessageGuards';
import { hasPersistedResultAfterLatestUserMessage } from './streaming/chatVisibility';
import { durableRunReconciler } from './streaming/runReconciliationRuntime';
import { turnTimingFromTaskRun } from './streaming/durableReplay';
import { readAdvisorReview, type AdvisorReview } from './streaming/taskTimeline';
import type {
  AgentCollaborationMode,
  AgentExecutionMode,
  AgentPowerMode,
  CustomOrchestrationOptions,
  MoaPresetId,
  MoaRoleModels,
  WorkerRoutes,
  OrchestrationProfile,
} from './api';
import { invalidWorkerHistory, readTurnArchitecture } from './agentChatRequest';
import { architectureForSend, conversationDraftKey, latestArchitectureArtifacts, promoteChatArchitecture, readChatArchitecture, saveChatArchitecture } from './chatOrchestrationPolicy';
import { useSessionAgentStream, useRunningConversationIds } from './useAgentStream';
import { streamStore } from './streamStore';
import { replaceRunUsage, sameUsageCounters } from './liveUsageAggregate';
import { useGenerationMetrics } from './useGenerationMetrics';
import { findProviderPreset } from './providerPresets';
import { usesDiscoveredReasoning } from './reasoningControls';
import { getSubscriptionCatalogs, loadSubscriptionModels, runtimeCatalogKey } from './subscriptionModelCatalog';
import { mergeCurrentTurnVisualEvidence, retainMessageVisualEvidence } from './toolVisualEvidence';
import { useTranslation } from '../i18n';
import type {
  AgentConfig,
  AgentTaskRun,
  Conversation,
  ConversationMessage,
  ConversationTurn,
  ArtifactPayload,
  ContextUsageBreakdown,
  ImageAttachment,
  VisionTurnOverride,
  UsageTotal,
  UsageSnapshot,
} from '../types/conversation';
import { appTimeMs } from './dateTime';
import { formatUserError } from './userError';
import { ConversationTimeline, type TimelineEntry } from './conversationTimeline';
import { findConfigForConversation, modelSelectionForConfig, refreshSelectedConfig } from './conversationModelSelection';

/* ------------------------------------------------------------------ */
/*  Helpers                                                            */
/* ------------------------------------------------------------------ */

function generateTitle(message: string): string {
  const trimmed = message.trim();
  if (!trimmed) return '';
  if (trimmed.length <= 50) return trimmed;
  const truncated = trimmed.slice(0, 50);
  const lastSpace = truncated.lastIndexOf(' ');
  if (lastSpace > 20) {
    return truncated.slice(0, lastSpace) + '...';
  }
  return truncated + '...';
}

function persistedVisionOverride(
  artifacts: ArtifactPayload | null | undefined,
  attachments: ImageAttachment[] | undefined,
): VisionTurnOverride | undefined {
  if (!artifacts || typeof artifacts !== 'object' || Array.isArray(artifacts)) return undefined;
  const record = artifacts as Record<string, unknown>;
  const override = record.visionTurnOverride;
  if (override !== 'auto' && override !== 'ocr_only' && override !== 'vision_only') return undefined;
  const authorized = Array.isArray(record.visionOverrideAttachmentHashes)
    ? record.visionOverrideAttachmentHashes.filter((value): value is string => typeof value === 'string')
    : [];
  const current = (attachments ?? [])
    .filter((attachment) => attachment.mediaType.startsWith('image/'))
    .map((attachment) => attachment.attachmentHash)
    .filter((value): value is string => typeof value === 'string' && value.length > 0);
  if (authorized.length === 0 || authorized.length !== current.length) return undefined;
  return authorized.every((hash, index) => hash === current[index]) ? override : undefined;
}

/**
 * Merge imageAttachments from the prior in-memory message list onto a fresh
 * backend response. Backend rows that already include imageAttachments win
 * (Tier B persistence). For rows that lack them, we fall back to:
 *   1) the same message id in prior state, or
 *   2) a new durable row occupying the same slot as an optimistic user message.
 *      Repeated prompts must not attach a new upload to an earlier turn.
 * This is a safety net — once all historical rows have been persisted via
 * Tier B, this merge becomes a no-op in practice.
 */
function mergeImageAttachments(
  prev: ConversationMessage[],
  next: ConversationMessage[],
): ConversationMessage[] {
  const prevById = new Map(prev.map((m) => [m.id, m]));
  const prevOptimisticWithImages = prev.filter(
    (m) =>
      m.id.startsWith('temp-') &&
      m.role === 'user' &&
      m.imageAttachments &&
      m.imageAttachments.length > 0,
  );
  return next.map((m) => {
    if (m.imageAttachments && m.imageAttachments.length > 0) return m;
    const existing = prevById.get(m.id);
    if (existing?.imageAttachments && existing.imageAttachments.length > 0) {
      return { ...m, imageAttachments: existing.imageAttachments };
    }
    if (!existing && m.role === 'user') {
      const opt = prevOptimisticWithImages.find((o) => o.conversationId === m.conversationId
        && o.sortOrder === m.sortOrder && o.content === m.content);
      if (opt) return { ...m, imageAttachments: opt.imageAttachments };
    }
    return m;
  });
}


function isNoRunningAgentError(error: unknown): boolean {
  const message = String(error ?? '');
  return (
    /no running agent/i.test(message) ||
    /no conversation running/i.test(message) ||
    /no longer accepting steering/i.test(message)
  );
}

function streamHasVisiblePreview(conversationId: string): boolean {
  const stream = streamStore.getStream(conversationId);
  return Boolean(stream && (
    stream.isStreaming ||
    stream.streamRounds.length > 0 ||
    stream.traceEvents.length > 0 ||
    stream.streamText.length > 0
  ));
}

// Undo notifications and native writes outlive the chat route. Keep just the
// pending IDs in the window, and notify whichever session is mounted at commit.
let pendingRemovalIds: ReadonlySet<string> = new Set();
const removalListeners = new Set<(committed?: ReadonlySet<string>) => void>();
function beginRemoval(ids: ReadonlySet<string>) {
  pendingRemovalIds = new Set([...pendingRemovalIds, ...ids]);
  for (const notify of removalListeners) notify();
  return (committed: boolean) => {
    const next = new Set(pendingRemovalIds);
    for (const id of ids) {
      next.delete(id);
      if (committed && !streamStore.selectStream(id, state => state?.isStreaming)) streamStore.clearStream(id);
    }
    pendingRemovalIds = next;
    for (const notify of removalListeners) notify(committed ? ids : undefined);
  };
}

function insertMessagesByCreatedAt(
  messages: ConversationMessage[],
  inserts: ConversationMessage[],
): ConversationMessage[] {
  const ordered = [...messages];
  for (const insert of inserts) {
    const insertTime = appTimeMs(insert.createdAt);
    const insertAt = ordered.findIndex((message) => appTimeMs(message.createdAt) > insertTime);
    ordered.splice(insertAt === -1 ? ordered.length : insertAt, 0, insert);
  }
  return ordered;
}

function optimisticSteeringIsPending(message: ConversationMessage): boolean {
  const artifacts = message.artifacts;
  if (!artifacts || Array.isArray(artifacts) || typeof artifacts !== 'object') {
    return true;
  }
  return (artifacts as Record<string, unknown>).delivery !== 'accepted';
}

function mergeLocalMessageState(
  prev: ConversationMessage[],
  next: ConversationMessage[],
): ConversationMessage[] {
  const withImages = mergeImageAttachments(prev, next);
  const merged = retainMessageVisualEvidence(prev, withImages);
  const nextUserContent = new Set(
    merged.filter((m) => m.role === 'user').map((m) => m.content.trim()),
  );
  const preservedSteering = prev.filter(
    (m) =>
      isOptimisticSteeringMessage(m) &&
      optimisticSteeringIsPending(m) &&
      !nextUserContent.has(m.content.trim()),
  );

  if (preservedSteering.length === 0) {
    return merged;
  }

  return insertMessagesByCreatedAt(merged, preservedSteering);
}

interface ResolvedContextWindowState {
  manualReasoningEffort?: string;
  contextWindow: number;
  authority: api.ContextWindowAuthority;
}

async function resolveContextWindowForConfig(
  config: AgentConfig | null,
): Promise<ResolvedContextWindowState> {
  if (!config) return { contextWindow: 0, authority: 'provider_managed' };
  const runtime = findProviderPreset(config)?.runtime;
  if (runtime) {
    // Restoring a conversation must never prepare an adapter or create an ACP
    // session just to draw the meter. Native usage takes priority below.
    const models = runtime === 'acp'
      ? getSubscriptionCatalogs()[runtimeCatalogKey(config.provider, config.id)]?.models
      : await loadSubscriptionModels(config.provider).catch(() => []);
    const capacity = models?.find(model => model.id === config.model)?.contextWindow;
    return { contextWindow: typeof capacity === 'number' && Number.isSafeInteger(capacity) && capacity > 0 ? capacity : 0, authority: 'provider_managed' };
  }
  const policy = await api.getModelContextPolicy(config.id, config.model).catch(() => null);
  if (policy && !policy.managedByProvider) {
    return { contextWindow: policy.effectiveContextWindow ?? 0, authority: policy.contextAuthority, manualReasoningEffort: policy.policy.manualReasoningEffort };
  }
  if (config.contextWindow && config.contextWindow > 0) {
    return { contextWindow: config.contextWindow, authority: 'user_override' };
  }
  return api.getModelContextWindowResolution(config.provider, config.baseUrl, config.model)
    .then(resolution => ({
      contextWindow: resolution.capacityTokens ?? 0,
      authority: resolution.authority,
    }))
    .catch(() => ({ contextWindow: 0, authority: 'provider_managed' }));
}

function buildRuntimeProfile(
  config: AgentConfig | null,
  conversation: Conversation | null,
  contextWindow: number,
  contextAuthority: api.ContextWindowAuthority,
  t: ReturnType<typeof useTranslation>['t'],
  manualReasoningEffort?: string,
): RuntimeProfile | null {
  const provider = conversation?.provider ?? config?.provider ?? '';
  const model = conversation?.model ?? config?.model ?? '';
  if (!provider || !model) return null;

  const effort = config?.reasoningEffort ?? manualReasoningEffort;
  const selfHosted = usesDiscoveredReasoning(provider);
  const serverDefault = selfHosted && !effort && !config?.thinkingBudget;
  const reasoningEnabled = selfHosted
    ? serverDefault ? null : effort !== 'none' && !(provider === 'ollama' && effort === 'false')
    : config?.reasoningEnabled !== false || config.reasoningEffort !== 'none';
  const reasoningDetail = serverDefault
    ? t('workflows.providerDefault')
    : !reasoningEnabled
    ? t('chat.contextReasoningOff')
    : effort
      ? t('chat.contextReasoningEffort', { effort })
      : config?.thinkingBudget
        ? t('chat.contextThinkingBudget', { tokens: config.thinkingBudget })
        : t('chat.contextReasoningOn');

  return {
    provider,
    model,
    contextWindow,
    contextAuthority,
    reasoningEnabled,
    reasoningDetail,
    sourceAuthority: t('chat.contextDefaultSourceAuthority'),
    toolPolicy: t('chat.contextDefaultToolPolicy'),
    memoryPolicy: t('chat.contextDefaultMemoryPolicy'),
  };
}

/* ------------------------------------------------------------------ */
/*  Types                                                              */
/* ------------------------------------------------------------------ */

export interface UseChatSessionOptions {
  planModeEnabled?: boolean;
  historyFork?: boolean;
  /** Active conversation id (externally controlled, e.g. from URL params) */
  conversationId?: string;
  /** Called when a new conversation is auto-created */
  onConversationCreated?: (id: string) => void;
  /** Optional custom system prompt to use when creating a conversation */
  systemPrompt?: string;
  /** Optional source scope to apply when creating a new conversation */
  initialSourceIds?: string[];
  /**
   * Optional callback returning the *current* source scope at send-time.
   * When provided and non-empty, this takes precedence over `initialSourceIds`
   * during auto-create. Use this to capture live user selections from a
   * SourceSelector that is rendered before the conversation exists.
   */
  getCurrentSourceScope?: () => string[] | null | undefined;
  /** Optional collection context to persist on the conversation */
  initialCollectionContext?: Conversation['collectionContext'];
  /** Optional project to assign when the first send persists a new draft */
  initialProjectId?: string | null;
  /** Router entry identity while the chat has no persisted conversation ID. */
  draftRouteKey?: string | null;
  /** UI-selected persona to inject for the next agent turn */
  activePersonaId?: string | null;
  anchorMessageId?: string | null;
}

export interface RuntimeProfile {
  provider: string;
  model: string;
  contextWindow: number;
  contextAuthority: api.ContextWindowAuthority;
  reasoningEnabled: boolean | null;
  reasoningDetail: string;
  sourceAuthority: string;
  toolPolicy: string;
  memoryPolicy: string;
}

interface ChatSendOptionsBase {
  /** Pin a new chat launched from an explicitly selected model connection. */
  draftConnectionId?: string;
  collectionContext?: Conversation['collectionContext'];
  sourceIds?: string[];
  userArtifacts?: ArtifactPayload | null;
  skillIds?: string[];
  executionMode?: AgentExecutionMode;
  powerMode?: AgentPowerMode;
  collaborationMode?: AgentCollaborationMode;
  moaPreset?: MoaPresetId;
  moaRoles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  orchestrationProfile?: OrchestrationProfile;
  customOrchestration?: CustomOrchestrationOptions | null;
  visionTurnOverride?: import('../types/conversation').VisionTurnOverride | null;
  taskOrchestratorRunId?: string | null;
}

export type ChatSendOptions = ChatSendOptionsBase & {
  /** One local launch only. Never forward to IPC or retain for Retry. */
  signal?: AbortSignal;
  onConversationAllocated?: (id: string) => void;
  /** Local timeline identity. Only the checkpoint or interaction ID crosses IPC. */
  continuationUserMessageId?: string | null;
} & (
  | { interactionContinuation?: boolean; resumeCheckpointId?: never }
  | { interactionContinuation?: never; resumeCheckpointId?: string }
);

export interface UseChatSessionReturn {
  applyModelContextPolicy: (snapshot: api.ModelContextPolicySnapshot) => void;
  messages: ConversationMessage[];
  turns: ConversationTurn[];
  timelineEntries: TimelineEntry[];
  hasOlderMessages: boolean;
  hasNewerMessages: boolean;
  loadingOlderMessages: boolean;
  loadOlderMessages: () => Promise<void>;
  loadLatestMessages: () => Promise<void>;
  loadTurnDetails: (anchorId: string) => Promise<void>;
  taskRun: AgentTaskRun | null;
  recentAdvisorReviews: ReadonlyMap<string, AdvisorReview>;
  taskEvents: ReturnType<typeof useSessionAgentStream>['taskEvents'];
  turnTiming: ReturnType<typeof useSessionAgentStream>['turnTiming'];
  conversations: Conversation[];
  runningConversationIds: ReadonlySet<string>;
  setConversations: React.Dispatch<React.SetStateAction<Conversation[]>>;
  isStreaming: boolean;
  taskPhase: string | null;
  livePreviewId: string | null;
  hasLiveTimelineItems: boolean;
  toolCalls: ReturnType<typeof useSessionAgentStream>['toolCalls'];
  connectionState: ReturnType<typeof useSessionAgentStream>['connectionState'];
  loadingMsgs: boolean;
  loadingConfig: boolean;
  agentConfig: AgentConfig | null;
  savedAgentConfigs: AgentConfig[];
  contextWindow: number;
  runtimeProfile: RuntimeProfile | null;
  lastUsage: UsageTotal | null;
  generationMetrics?: ContextUsageBreakdown['generation'];
  tokenUsage: {
    promptTokens: number;
    totalTokens: number;
    contextWindow: number;
    completionTokens: number;
    thinkingTokens: number;
    cachePromptTokens?: number;
    cacheReadTokens?: number;
    cacheMissTokens?: number;
    cacheCreationTokens?: number;
    contextBreakdown?: ContextUsageBreakdown;
    isEstimated: boolean;
    source: 'live' | 'provider' | 'normalized' | 'estimated';
  } | null;
  lastCached: boolean;
  finishReason: string | null;
  contextOverflow: boolean;
  rateLimited: boolean;
  send: (
    content: string,
    images?: ImageAttachment[],
    personaOverrideId?: string | null,
    options?: ChatSendOptions,
  ) => Promise<boolean>;
  stop: () => void;
  pendingRemovals: ReadonlySet<string>;
  beginRemoval: (ids: ReadonlySet<string>) => (committed: boolean) => void;
  renameConversation: (id: string, title: string) => Promise<void>;
  setActiveConversation: (id: string) => void;
  createNewConversation: () => void;
  ensureVoiceConversation: (signal: AbortSignal, bindConversation: (id: string) => void) => Promise<string>;
  activeId: string | null;
  activeConversation: Conversation | null;
  customSystemPrompt: string;
  setCustomSystemPrompt: (prompt: string) => void;
  error: string | null;
  retry: (messageId?: string, visionTurnOverride?: VisionTurnOverride, refreshVision?: boolean) => Promise<void>;
  clearError: () => void;
  loadConversations: () => Promise<void>;
  reloadMessages: (options?: {
    resetUsage?: boolean;
    conversationId?: string;
  }) => Promise<void>;
  applyCompactionUsage: (conversationId: string, promptTokens: number) => void;
  deleteMessage: (messageId: string) => void;
  editAndResend: (messageId: string, newContent: string) => Promise<void>;
  switchAgentConfig: (config: AgentConfig) => Promise<void>;
}

/* ------------------------------------------------------------------ */
/*  Hook                                                               */
/* ------------------------------------------------------------------ */

export function useChatSession(options: UseChatSessionOptions = {}): UseChatSessionReturn {
  const {
    conversationId: externalConversationId,
    anchorMessageId: externalAnchorMessageId,
    onConversationCreated,
    systemPrompt: externalSystemPrompt,
    initialSourceIds = [],
    getCurrentSourceScope,
    initialCollectionContext = null,
    initialProjectId = null,
    draftRouteKey = null,
    activePersonaId = null,
  } = options;

  const { t } = useTranslation();

  // Ref-wrap the callback so it can be read at send-time without being part
  // of the `send` dependency array (which would force consumers to memoize).
  const getCurrentSourceScopeRef = useRef(getCurrentSourceScope);
  useEffect(() => {
    getCurrentSourceScopeRef.current = getCurrentSourceScope;
  }, [getCurrentSourceScope]);

  /* ── State ──────────────────────────────────────────────────────── */
  const [conversationRows, setConversations] = useState<Conversation[]>([]);
  const [pendingRemovals, setPendingRemovals] = useState(() => pendingRemovalIds);
  // Hide rows during Undo without throwing away newer list reads or drafts.
  const conversations = useMemo(() => pendingRemovals.size
    ? conversationRows.filter(row => !pendingRemovals.has(row.id))
    : conversationRows, [conversationRows, pendingRemovals]);
  const [openedConversation, setOpenedConversation] = useState<Conversation | null>(null);
  const [configs, setConfigs] = useState<AgentConfig[]>([]);
  const [draftConfig, setDraftConfig] = useState<AgentConfig | null>(null);
  const [customSystemPrompt, setCustomSystemPrompt] = useState<string>(externalSystemPrompt ?? '');
  const [loadingConfig, setLoadingConfig] = useState(true);
  const [loadingConvos, setLoadingConvos] = useState(true);
  const [loadingMsgs, setLoadingMsgs] = useState(false);
  const [chatError, setChatError] = useState<{ conversationId: string; message: string } | null>(null);
  const [draftLaunchError, setDraftLaunchError] = useState<{ generation: number; message: string } | null>(null);
  const [usageSnapshot, setUsageSnapshot] = useState<UsageSnapshot | null>(null);

  // Internal conversation id used when the caller does not control routing.
  const [internalConversationId, setInternalConversationId] = useState<string | null>(null);

  // The unparameterized /chat route is an explicit draft. Browser back,
  // archive and deletion must never reopen the previous internal selection.
  const requestedId = 'conversationId' in options ? externalConversationId ?? null : internalConversationId;
  const activeId = requestedId && pendingRemovals.has(requestedId) ? null : requestedId;
  const activeConversation = activeId
    ? conversations.find((conversation) => conversation.id === activeId)
      ?? (openedConversation?.id === activeId ? openedConversation : null)
    : null;
  const defaultConfig = configs.find(config => config.isDefault) ?? configs[0] ?? null;
  const agentConfig = useMemo(() => {
    if (activeId) return activeConversation ? findConfigForConversation(configs, activeConversation, defaultConfig) : null;
    return draftConfig ? refreshSelectedConfig(configs, draftConfig) : defaultConfig;
  }, [activeId, activeConversation, configs, defaultConfig, draftConfig]);

  const contextKey = JSON.stringify([agentConfig?.id, agentConfig?.provider, agentConfig?.model,
    agentConfig?.baseUrl, agentConfig?.contextWindow, agentConfig?.updatedAt]);
  const [capacity, setCapacity] = useState<ResolvedContextWindowState & { key: string } | null>(null);
  const contextWindow = capacity?.key === contextKey ? capacity.contextWindow : 0;
  const contextAuthority = capacity?.key === contextKey ? capacity.authority : 'provider_managed';
  const activeIdRef = useRef(activeId);
  activeIdRef.current = activeId;
  const activeAnchorRef = useRef(externalAnchorMessageId);
  activeAnchorRef.current = externalAnchorMessageId;
  const navigationGenerationRef = useRef(0);
  const lastObservedNavigationRef = useRef({ activeId, projectId: initialProjectId, draftRouteKey });
  const previousNavigation = lastObservedNavigationRef.current;
  if (previousNavigation.activeId !== activeId || (!activeId && (
    previousNavigation.projectId !== initialProjectId || previousNavigation.draftRouteKey !== draftRouteKey
  ))) {
    navigationGenerationRef.current += 1;
  }
  lastObservedNavigationRef.current = { activeId, projectId: initialProjectId, draftRouteKey };

  // A launch starts with a temporary message ID. The native turn handle
  // connects it to the durable user row even when the prompt is repeated.
  const lastUserMessageRef = useRef<{
    conversationId: string;
    messageId: string;
    turnId?: string;
    agentConfigId: string;
    personaId?: string | null;
    options?: ChatSendOptions;
  } | null>(null);
  // Only serialize creation within the same draft. A late release from an
  // abandoned route must never unlock another draft's pending first send.
  const creatingDraftRef = useRef<number | null>(null);
  const knownStreamConversationsRef = useRef<Set<string>>(new Set());
  const conversationHydrationGenerationRef = useRef(0);
  const completionHydrationGenerationRef = useRef(0);
  const completionOnOpen = useRef<{ id: string; result: Promise<void> } | null>(null);
  const listRevision = useRef(0);
  // Suppress only the pre-compaction sample. A later runtime usage event is
  // authoritative even when a suspended run resumes without a composer send.
  const suppressedLiveUsageRef = useRef<Map<string, UsageTotal | null>>(new Map());
  const autoTitleInFlightRef = useRef<Set<string>>(new Set());
  const systemPromptCacheRef = useRef(new Map<string, string>());
  const activeAgentConfigRef = useRef<AgentConfig | null>(null);
  const conversationsRef = useRef(conversations);
  conversationsRef.current = conversations;
  const openedConversationRef = useRef(openedConversation);
  openedConversationRef.current = openedConversation;
  activeAgentConfigRef.current = agentConfig;

  const [timeline] = useState(() => new ConversationTimeline({
    page: api.getConversationTimelinePage,
    details: api.getConversationTimelineDetails,
    mergeLocalMessages: mergeLocalMessageState,
    protectedIds: () => [
      ...(activeIdRef.current ? [activeIdRef.current] : []),
      ...streamStore.getRunningConversationIds(),
    ],
  }));
  const readTimeline = useCallback(() => timeline.get(activeId), [activeId, timeline]);
  const timelineSnapshot = useSyncExternalStore(timeline.subscribe, readTimeline, readTimeline);
  const { messages, turns, taskRuns } = timelineSnapshot;
  const hasPersistedStreamResult = hasPersistedResultAfterLatestUserMessage(messages);

  const setMessagesForConversation = useCallback((
    conversationId: string,
    updater: ConversationMessage[] | ((prev: ConversationMessage[]) => ConversationMessage[]),
  ) => timeline.mutate(conversationId, { messages: updater }), [timeline]);

  const setTurnsForConversation = useCallback((
    conversationId: string,
    updater: ConversationTurn[] | ((prev: ConversationTurn[]) => ConversationTurn[]),
  ) => timeline.mutate(conversationId, { turns: updater }), [timeline]);

  const {
    send: streamSend,
    stop: streamStop,
    isStreaming,
    hasAnswer,
    advisorPhase,
    waitingForSubagents,
    hasTraceOrRounds,
    toolCalls,
    error: streamError,
    lastUsage,
    lastCached,
    finishReason,
    contextOverflow,
    rateLimited,
    connectionState,
    autoCompacted,
    taskRun: streamTaskRun,
    taskEvents: streamTaskEvents,
    turnTiming: streamTurnTiming,
  } = useSessionAgentStream(activeId);
  const runningConversationIds = useRunningConversationIds();

  useEffect(() => {
    for (const conversationId of runningConversationIds) {
      knownStreamConversationsRef.current.add(conversationId);
    }
  }, [runningConversationIds]);

  // History, list and completion reads may all precede a confirmed model write.
  // Preserve only the route fields of that write when an older read arrives.
  const modelWriteRevision = useRef(0);
  type SavedRoute = Pick<Conversation, 'provider' | 'model' | 'agentConfigId' | 'modelSelection'>;
  const modelWrites = useRef(new Map<string, { revision: number; route: SavedRoute }>());
  const withLatestModel = useCallback((row: Conversation, readRevision: number): Conversation => {
    const write = modelWrites.current.get(row.id);
    return write && write.revision > readRevision ? { ...row, ...write.route } : row;
  }, []);

  /* ── Load conversations ─────────────────────────────────────────── */
  const loadConversations = useCallback(async () => {
    const request = ++listRevision.current;
    try {
      const revision = modelWriteRevision.current;
      const rows = await api.listConversations();
      if (request !== listRevision.current) return;
      const list = rows.map(row => withLatestModel(row, revision));
      list.sort((a, b) => appTimeMs(b.updatedAt) - appTimeMs(a.updatedAt));
      setConversations(list);
    } catch (e) {
      if (request === listRevision.current) toast.error(formatUserError(t('chat.loadError'), e));
    } finally {
      if (request === listRevision.current) setLoadingConvos(false);
    }
  }, [t, withLatestModel]);

  /* ── Switch agent config (called from UI model selector) ─────── */
  const switchAgentConfig = useCallback(async (config: AgentConfig) => {
    if (!activeId) {
      if (!activeIdRef.current) setDraftConfig(config);
      return;
    }
    const updated = await api.updateConversationModel(activeId, config.provider, config.model, config.id, modelSelectionForConfig(config));
    const { provider, model, agentConfigId, modelSelection } = updated;
    modelWrites.current.set(activeId, { revision: ++modelWriteRevision.current, route: { provider, model, agentConfigId, modelSelection } });
    if (activeIdRef.current === activeId) setOpenedConversation(updated);
    setConversations(current => current.map(conversation => conversation.id === activeId ? { ...conversation, ...updated } : conversation));
  }, [activeId]);

  useEffect(() => {
    let active = true;
    queueMicrotask(() => { if (active) void loadConversations(); });
    return () => { active = false; listRevision.current++; };
  }, [loadConversations]);

  useEffect(() => {
    let active = true;
    let reading = false;
    let dirty = false;
    const refresh = async () => {
      if (!active) return;
      if (reading) { dirty = true; return; }
      reading = true;
      try {
        do {
          dirty = false;
          try {
            const next = await api.listAgentConfigs();
            if (active && !dirty) setConfigs(next);
          } catch { /* Keep confirmed credentials during a transient read failure. */ }
        } while (active && dirty);
      } finally {
        reading = false;
        if (active) setLoadingConfig(false);
      }
    };
    queueMicrotask(() => { if (!reading) void refresh(); });
    const stop = api.onAgentConfigsChanged(() => void refresh());
    return () => { active = false; stop(); };
  }, []);

  const capacityGeneration = useRef(0);
  useEffect(() => {
    const request = ++capacityGeneration.current;
    void resolveContextWindowForConfig(activeAgentConfigRef.current).then(result => {
      if (capacityGeneration.current === request) setCapacity({ ...result, key: contextKey });
    });
    return () => { ++capacityGeneration.current; };
  }, [contextKey]);

  useEffect(() => { setDraftConfig(null); }, [activeId, initialProjectId, draftRouteKey]);

  const applyConversationRead = useCallback((conv: Conversation, usage: UsageSnapshot | null) => {
    if (activeIdRef.current === conv.id) {
      setOpenedConversation(conv);
      setUsageSnapshot(usage);
      setCustomSystemPrompt(conv.systemPrompt ?? '');
    }
    setConversations(current => {
      if (conv.archivedAt) return current.filter(item => item.id !== conv.id);
      const index = current.findIndex(item => item.id === conv.id);
      if (index < 0) return [conv, ...current];
      const next = current.slice();
      next[index] = { ...current[index], ...conv };
      return next;
    });
    if (conv.systemPrompt) systemPromptCacheRef.current.set(conv.id, conv.systemPrompt);
    else systemPromptCacheRef.current.delete(conv.id);
  }, []);

  useEffect(() => {
    const connection = connectEventSubscriptions([
      isActive => listen('privacy:revoked', () => {
        if (!isActive()) return;
        // Abandon both cached details and in-flight reads before loading the
        // redacted rows. Keep composer drafts and authored user messages intact.
        const generation = ++conversationHydrationGenerationRef.current;
        completionHydrationGenerationRef.current += 1;
        completionOnOpen.current = null;
        knownStreamConversationsRef.current.clear();
        timeline.clearAll();
        modelWrites.current.clear();
        suppressedLiveUsageRef.current.clear();
        systemPromptCacheRef.current.clear();
        lastUserMessageRef.current = null;
        setChatError(null);
        setUsageSnapshot(null);
        const conversationId = activeIdRef.current;
        if (!conversationId) return;
        // The abandoned opening read cannot clear its loading flag. Give
        // that responsibility to the replacement page, including failures.
        setLoadingMsgs(true);
        const revision = modelWriteRevision.current;
        const current = () => isActive() && generation === conversationHydrationGenerationRef.current
          && activeIdRef.current === conversationId;
        void timeline.openTail(conversationId, activeAnchorRef.current).then(page => {
          // Restore metadata too, including read-only status for an archived
          // deep link absent from the active conversation list.
          if (page && current()) applyConversationRead(withLatestModel(page.conversation, revision), null);
        }).catch(() => {}).finally(() => {
          if (current()) setLoadingMsgs(false);
        });
      }),
    ], () => {});
    return connection.stop;
  }, [timeline, applyConversationRead, withLatestModel]);

  /* ── Load messages when conversation changes ────────────────────── */
  useEffect(() => {
    const generation = ++conversationHydrationGenerationRef.current;
    if (!activeId) {
      setOpenedConversation(null);
      setUsageSnapshot(null);
      setCustomSystemPrompt(externalSystemPrompt ?? '');
      setLoadingMsgs(false);
      return;
    }

    setOpenedConversation(
      conversationsRef.current.find((conversation) => conversation.id === activeId) ?? null,
    );
    setCustomSystemPrompt(systemPromptCacheRef.current.get(activeId) ?? '');
    setUsageSnapshot(null);

    const currentTimeline = timeline.get(activeId);
    if (isStreaming && currentTimeline.messages.length > 0 && !currentTimeline.hasMoreAfter && !externalAnchorMessageId) {
      setLoadingMsgs(false);
      return;
    }
    let cancelled = false;
    setLoadingMsgs(true);
    const opening = Promise.resolve().then(async () => {
      if (cancelled || generation !== conversationHydrationGenerationRef.current) return;
      try {
        const revision = modelWriteRevision.current;
        const [page, durableUsage] = await Promise.all([
          timeline.openTail(activeId, externalAnchorMessageId),
          api.getConversationUsageSnapshot(activeId).catch(() => null),
        ]);
        if (!page || cancelled || generation !== conversationHydrationGenerationRef.current) return;
        const conv = withLatestModel(page.conversation, revision);
        const agentTaskRuns = page.taskRuns;
        applyConversationRead(conv, durableUsage);
        if (!streamHasVisiblePreview(activeId)) {
          void durableRunReconciler.reconcile({
            reason: 'hydration',
            conversationId: activeId,
            taskRuns: agentTaskRuns,
            isCurrent: () => (
              !cancelled && generation === conversationHydrationGenerationRef.current
            ),
            })
            .then(async outcome => {
              if (outcome.kind !== 'active' && outcome.kind !== 'suspended') return;
              await streamStore.restoreFromRunEvents(
                activeId,
                outcome.snapshot.taskRun,
                outcome.snapshot.runEvents,
                outcome.snapshot.taskEvents,
                () => !cancelled && generation === conversationHydrationGenerationRef.current,
              );
              if (cancelled || generation !== conversationHydrationGenerationRef.current) return;
              const restoredStream = streamStore.getStream(activeId);
              if (outcome.kind === 'active' && restoredStream?.isStreaming) {
                knownStreamConversationsRef.current.add(activeId);
              }
            })
            .catch(() => undefined);
        }
      } catch {
        // A failed history read leaves the current conversation selection intact.
      } finally {
        if (!cancelled && generation === conversationHydrationGenerationRef.current) {
          setLoadingMsgs(false);
        }
      }
    });
    // A run may have finished while another conversation was open. Its first
    // page and usage read already include the completion, including deep links.
    if (!isStreaming && knownStreamConversationsRef.current.has(activeId)) {
      completionOnOpen.current = { id: activeId, result: opening };
    }
    return () => {
      cancelled = true;
      if (completionOnOpen.current?.result === opening) completionOnOpen.current = null;
    };
  }, [activeId, externalSystemPrompt, externalAnchorMessageId, timeline, withLatestModel, applyConversationRead]);

  /* ── Reload messages when streaming completes ───────────────────── */
  useEffect(() => {
    const generation = ++completionHydrationGenerationRef.current;
    let cancelled = false;
    const completedConversationId = activeId
      && !isStreaming
      && knownStreamConversationsRef.current.has(activeId)
      ? activeId
      : null;
    if (completedConversationId) {
      knownStreamConversationsRef.current.delete(completedConversationId);
      const opening = completionOnOpen.current;
      completionOnOpen.current = null;
      const revision = modelWriteRevision.current;
      const refreshConversationPromise = opening?.id === completedConversationId ? opening.result : Promise.all([
        timeline.refreshTail(completedConversationId),
        api.getConversationUsageSnapshot(completedConversationId).catch(() => null),
      ]).then(([page, durableUsage]) => {
        if (page && !cancelled && generation === completionHydrationGenerationRef.current) {
          applyConversationRead(withLatestModel(page.conversation, revision), durableUsage);
        }
      }).catch((e) => {
        console.error('Failed to refresh messages after streaming:', e);
      });
      // Also refresh conversation list (updatedAt changes)
      const refreshListPromise = loadConversations();

      // Auto-title is a one-shot first-turn operation. The backend consumes the
      // same durable flag atomically, so later turns and concurrent manual
      // renames cannot change the initial title.
      const conv = conversationsRef.current.find((c) => c.id === completedConversationId);
      const launch = lastUserMessageRef.current;
      const artifacts = launch?.conversationId === completedConversationId ? launch.options?.userArtifacts : null;
      const control = artifacts && !Array.isArray(artifacts) && artifacts.computerUseFast === true;
      if (
        conv && !control
        && conv.initialAutoTitlePending !== false
        && !conv.title.trim()
        && !autoTitleInFlightRef.current.has(completedConversationId)
      ) {
        const firstUserMsg = timeline.get(completedConversationId).messages.find((m) => m.role === 'user');
        if (!conv.title && firstUserMsg) {
          const placeholder = generateTitle(firstUserMsg.content);
          if (placeholder && !cancelled) {
            setConversations((prev) =>
              prev.map((c) => (c.id === completedConversationId ? { ...c, title: placeholder } : c)),
            );
          }
        }
        autoTitleInFlightRef.current.add(completedConversationId);
        // Both refresh paths can carry the pre-generation title. Wait for them
        // before generating so a late stale response cannot overwrite the new
        // title in local state.
        Promise.allSettled([refreshConversationPromise, refreshListPromise])
          .then(() => api.generateTitle(completedConversationId))
          .then((llmTitle) => {
            if (llmTitle) {
              setConversations((prev) =>
                prev.map((c) => (
                  c.id === completedConversationId
                    ? { ...c, title: llmTitle, initialAutoTitlePending: false }
                    : c
                )),
              );
            }
          })
          .catch((e) => {
            console.error('Automatic title generation failed:', e);
            toast.warning(t('chat.smartTitleGenerationFailed', { message: String(e) }));
          })
          .finally(() => {
            autoTitleInFlightRef.current.delete(completedConversationId);
          });
      }
    }
    return () => { cancelled = true; };
  }, [activeId, isStreaming, loadConversations, timeline, t, withLatestModel, applyConversationRead]);

  // Retire the live projection only after React has committed the durable
  // messages. Clearing it from the fetch callback can race the state commit
  // and leave a transient blank turn on slower renderers.
  useEffect(() => {
    if (activeId && !isStreaming && hasPersistedStreamResult) {
      // Preserve the captured pixels in this mounted session while retiring the
      // streaming timeline. These messages are UI state only, never DB writes.
      const completedStream = streamStore.getStream(activeId);
      const capturedCalls = completedStream?.toolCalls ?? [];
      if (capturedCalls.length) {
        setMessagesForConversation(activeId, previous => mergeCurrentTurnVisualEvidence(previous, capturedCalls, activeId, completedStream?.taskRun?.userMessageId));
      }
      streamStore.clearPreview(activeId);
    }
  }, [activeId, hasPersistedStreamResult, isStreaming, setMessagesForConversation]);

  /* ── Sync stream errors to chatError ────────────────────────────── */
  useEffect(() => {
    if (activeId && streamError) {
      setChatError({ conversationId: activeId, message: streamError });
      toast.error(streamError);
    }
  }, [activeId, streamError]);

  /* ── Handle auto-compacted notification ──────────────────────────── */
  useEffect(() => {
    if (autoCompacted) {
      toast.info(t(options.historyFork ? 'chat.autoForked' : 'chat.autoCompacted'));
    }
  }, [autoCompacted, options.historyFork, t]);

  /* ── Handlers ───────────────────────────────────────────────────── */

  const setActiveConversation = useCallback((id: string) => {
    // When route-controlled, the caller handles navigation.
    // In uncontrolled mode, we keep the active id locally.
    navigationGenerationRef.current += 1;
    setInternalConversationId(id);
  }, []);

  const createNewConversation = useCallback(() => {
    navigationGenerationRef.current += 1;
    setInternalConversationId(null);
    setCustomSystemPrompt('');
    setUsageSnapshot(null);
    setDraftConfig(null);
    setChatError(null);
    setDraftLaunchError(null);
    lastUserMessageRef.current = null;
  }, []);

  useLayoutEffect(() => {
    const onRemoval = (ids?: ReadonlySet<string>) => {
      setPendingRemovals(pendingRemovalIds);
      if (!ids) return;
      // A list read started during Undo can still contain the removed rows.
      listRevision.current++;
      setLoadingConvos(false);
      setConversations(previous => previous.filter(conv => !ids.has(conv.id)));
      setOpenedConversation(previous => previous && ids.has(previous.id) ? null : previous);
      setInternalConversationId(previous => previous && ids.has(previous) ? null : previous);
      setChatError(previous => previous && ids.has(previous.conversationId) ? null : previous);
      if (lastUserMessageRef.current && ids.has(lastUserMessageRef.current.conversationId)) {
        lastUserMessageRef.current = null;
      }
      timeline.clearMany(ids);
      for (const id of ids) {
        modelWrites.current.delete(id);
        knownStreamConversationsRef.current.delete(id);
        suppressedLiveUsageRef.current.delete(id);
        systemPromptCacheRef.current.delete(id);
      }
    };
    removalListeners.add(onRemoval);
    onRemoval();
    return () => {
      removalListeners.delete(onRemoval);
      navigationGenerationRef.current++;
    };
  }, [timeline]);

  const renameConversation = useCallback(
    async (id: string, title: string) => {
      try {
        await api.renameConversation(id, title);
        setConversations((prev) =>
          prev.map((c) => (c.id === id ? { ...c, title, initialAutoTitlePending: false } : c)),
        );
      } catch (e) {
        toast.error(formatUserError(t('chat.renameError'), e));
      }
    },
    [t],
  );

  const setCustomSystemPromptForActiveConversation = useCallback((prompt: string) => {
    setCustomSystemPrompt(prompt);
    if (!activeId) return;
    if (prompt) systemPromptCacheRef.current.set(activeId, prompt);
    else systemPromptCacheRef.current.delete(activeId);
  }, [activeId]);

  const allocateConversation = useCallback(async (
    config: AgentConfig, personaId: string | null, context: Conversation['collectionContext'], requestedScope: string[],
    signal?: AbortSignal,
  ): Promise<Conversation> => {
    // Capture the draft's source scope before native creation yields. A
    // subsequent route may have an entirely different project and sources.
    const liveScope = getCurrentSourceScopeRef.current?.();
    const scope = requestedScope.length ? requestedScope : liveScope?.length ? liveScope : initialSourceIds;
    const conv = context
      ? await api.createConversationWithContext(config.provider, config.model, customSystemPrompt || undefined, context, initialProjectId ?? undefined, personaId)
      : await api.createConversation(config.provider, config.model, customSystemPrompt || undefined, initialProjectId ?? undefined, personaId);
    try {
      signal?.throwIfAborted();
      if (scope.length) await api.setConversationSources(conv.id, scope);
      signal?.throwIfAborted();
      return context ? { ...conv, collectionContext: context } : conv;
    } catch (error) {
      await api.deleteConversation(conv.id).catch(() => undefined);
      throw error;
    }
  }, [customSystemPrompt, initialProjectId, initialSourceIds]);

  const ensureVoiceConversation = useCallback(async (signal: AbortSignal, bindConversation: (id: string) => void) => {
    signal.throwIfAborted();
    if (activeIdRef.current) return activeIdRef.current;
    const config = activeAgentConfigRef.current;
    if (!config) throw new Error(t('chat.noConfigError'));
    const generation = navigationGenerationRef.current;
    if (creatingDraftRef.current === generation) throw new Error(t('common.retry'));
    creatingDraftRef.current = generation;
    let created: Conversation | undefined;
    try {
      created = await allocateConversation(config, activePersonaId, initialCollectionContext, [], signal);
      const conversation = await api.updateConversationModel(created.id, config.provider, config.model, config.id, modelSelectionForConfig(config));
      signal.throwIfAborted();
      if (generation !== navigationGenerationRef.current) throw new DOMException('Conversation changed', 'AbortError');
      bindConversation(conversation.id);
      setConversations(previous => [conversation, ...previous.filter(item => item.id !== conversation.id)]);
      setInternalConversationId(conversation.id);
      onConversationCreated?.(conversation.id);
      return conversation.id;
    } catch (error) {
      if (created) await api.deleteConversation(created.id).catch(() => undefined);
      throw error;
    } finally {
      if (creatingDraftRef.current === generation) creatingDraftRef.current = null;
    }
  }, [allocateConversation, activePersonaId, initialCollectionContext, onConversationCreated, t]);

  const send = useCallback(
    async (
      content: string,
      attachments?: ImageAttachment[],
      personaOverrideId?: string | null,
      options?: ChatSendOptions,
    ) => {
      const { signal, onConversationAllocated } = options ?? {};
      if (activeIdRef.current !== activeId || signal?.aborted) return false;
      const draftConnectionId = options?.draftConnectionId;
      const configForSend = draftConnectionId && !activeId
        ? configs.find((entry) => entry.id === draftConnectionId)
        : agentConfig;
      if (!configForSend || (options?.draftConnectionId && configForSend.id !== options.draftConnectionId)) {
        toast.error(t('chat.noConfigError'));
        return false;
      }
      const conversationForSend = activeId
        ? conversationsRef.current.find((conversation) => conversation.id === activeId)
          ?? (openedConversationRef.current?.id === activeId ? openedConversationRef.current : null)
        : null;
      if (conversationForSend?.archivedAt) {
        toast.error(t('chat.archivedReadOnlyError'));
        return false;
      }
      const personaForSend = personaOverrideId ?? activePersonaId;
      const sourceIdsForSend = options?.sourceIds?.filter((id) => id.trim().length > 0) ?? [];
      const collectionContextForSend =
        options && 'collectionContext' in options
          ? options.collectionContext ?? null
          : initialCollectionContext;

      // Clear previous error
      setChatError(null);
      setDraftLaunchError(null);

      let convId = activeId;
      let createdConversationForSend: Conversation | null = null;
      const activationGeneration = navigationGenerationRef.current;
      const scoped = Boolean(signal || onConversationAllocated);
      const abandoned = () => signal?.aborted || (scoped && navigationGenerationRef.current !== activationGeneration);

      const liveStream = convId ? streamStore.getStream(convId) : undefined;
      const acceptsLiveSteering = Boolean(
        liveStream?.isStreaming
        && (
          liveStream.turnHandle !== null
          || liveStream.turnTiming?.startedAtMonotonicMs != null
        )
      );
      if (
        convId
        && acceptsLiveSteering
        && !options?.interactionContinuation
        && !options?.resumeCheckpointId
      ) {
        const steeringConversationId = convId;
        if (attachments && attachments.length > 0) {
          toast.error(t('chat.attachmentWhileRunning'));
          return false;
        }

        const currentMessages = timeline.get(steeringConversationId).messages;
        const optimisticId = `temp-steer-${crypto.randomUUID()}`;
        const optimisticMsg: ConversationMessage = {
          id: optimisticId,
          conversationId: steeringConversationId,
          role: 'user',
          content,
          toolCallId: null,
          toolCalls: [],
          artifacts: { kind: 'steering', delivery: 'pending' },
          tokenCount: 0,
          createdAt: new Date().toISOString(),
          sortOrder: Math.max(-1, ...currentMessages.map(message => message.sortOrder)) + 1,
          thinking: null,
          imageAttachments: null,
        };
        setMessagesForConversation(steeringConversationId, (prev) => [...prev, optimisticMsg]);
        knownStreamConversationsRef.current.add(steeringConversationId);

        try {
          await api.agentSteer(steeringConversationId, content);
          setMessagesForConversation(steeringConversationId, (prev) =>
            prev.map((m) =>
              m.id === optimisticId
                ? { ...m, artifacts: { kind: 'steering', delivery: 'accepted' } }
                : m,
            ),
          );
          return !signal?.aborted;
        } catch (e) {
          setMessagesForConversation(steeringConversationId, (prev) =>
            prev.filter((m) => m.id !== optimisticId),
          );
          if (signal?.aborted || navigationGenerationRef.current !== activationGeneration || activeAgentConfigRef.current?.id !== configForSend.id) return false;
          if (isNoRunningAgentError(e)) {
            streamStore.clearStream(steeringConversationId);
            knownStreamConversationsRef.current.delete(steeringConversationId);
            setChatError(null);
            return send(content, attachments, personaOverrideId, options);
          }
          // A rejected correction stays in the composer. The chat-level
          // retry action would replay the original request instead.
          const message = e instanceof Error ? e.message : String(e);
          if (message === 'steering_unavailable') toast.info(t('chat.steeringNotSent'));
          else toast.error(message);
          return false;
        }
      }

      // The composer supplies an explicit policy. Other chat actions (such
      // as approving a plan) use the same saved selection. A continuation
      // belongs to the original request, even if next-turn controls changed.
      const fast = options?.userArtifacts && !Array.isArray(options.userArtifacts)
        && options.userArtifacts.computerUseFast === true;
      if (activeId && !fast && !options?.taskOrchestratorRunId && !options?.powerMode
        && !options?.collaborationMode && !options?.orchestrationProfile && !options?.workerRoutes) {
        const view = timeline.get(activeId);
        const continuing = !!(options?.interactionContinuation || options?.resumeCheckpointId);
        const owner = continuing && options?.continuationUserMessageId;
        let previous = latestArchitectureArtifacts(activeId, view.messages, view.hasMoreAfter);
        if (owner) {
          // Task Center may resume an older task outside the visible page.
          // Never use another task's roles or policy as its substitute.
          const matches = (row: ConversationMessage) => row.id === owner
            && row.conversationId === activeId && isTurnPrompt(row);
          let prompt = view.messages.find(matches);
          if (!prompt) {
            const page = await api.getConversationTimelinePage(activeId, { anchorMessageId: owner, limit: 1 });
            if (activeIdRef.current !== activeId || signal?.aborted) return false;
            prompt = page?.messages.find(matches);
          }
          previous = prompt?.artifacts ?? null;
        }
        if (continuing && invalidWorkerHistory(previous)) {
          toast.error(t('chat.roleUnavailable'));
          return false;
        }
        const runtime = findProviderPreset(configForSend)?.runtime;
        const policy = readChatArchitecture(activeId, previous, continuing);
        options = { ...options, ...architectureForSend(runtime === 'acp' ? 'acp' : runtime ? 'subscription' : 'api', policy) };
      }
      const { signal: _signal, onConversationAllocated: _allocated, continuationUserMessageId: _owner, ...savedOptions } = options ?? {};
      const submittedDraft = !activeId && options?.powerMode
        ? readChatArchitecture(conversationDraftKey(null, initialProjectId)) : null;

      // Auto-create conversation if none active
      const ownsConversationCreation = !convId;
      if (!convId) {
        if (creatingDraftRef.current === activationGeneration) return false;
        creatingDraftRef.current = activationGeneration;
        try {
          const nextConversation = await allocateConversation(configForSend, personaForSend, collectionContextForSend, sourceIdsForSend, signal);
          convId = nextConversation.id;
          if (abandoned()) throw new DOMException('Conversation changed', 'AbortError');
          onConversationAllocated?.(convId);
          signal?.throwIfAborted();
          // Keep the newly allocated row private until the agent command
          // accepts the first turn. This lets a rejected launch roll back to
          // the local draft without flashing or retaining an empty history row.
          createdConversationForSend = nextConversation;
        } catch (e) {
          if (convId) {
            await api.deleteConversation(convId).catch(() => undefined);
          }
          if (creatingDraftRef.current === activationGeneration) creatingDraftRef.current = null;
          if (abandoned()) return false;
          toast.error(formatUserError(t('chat.createError'), e));
          return false;
        }
      } else {
        if (sourceIdsForSend.length > 0) {
          await api.setConversationSources(convId, sourceIdsForSend).catch(() => undefined);
          if (abandoned()) return false;
        }
        if (options && 'collectionContext' in options) {
          await api.updateConversationCollectionContext(convId, collectionContextForSend)
            .then(() => {
              setConversations((prev) =>
                prev.map((conv) =>
                  conv.id === convId ? { ...conv, collectionContext: collectionContextForSend } : conv,
                ),
              );
            })
            .catch(() => undefined);
          if (abandoned()) return false;
        }
      }

      timeline.fence(convId);
      const currentMessages = timeline.get(convId).messages;

      // Add optimistic user message
      const optimisticMessageId = `temp-${Date.now()}`;
      const optimisticMsg: ConversationMessage = {
        id: optimisticMessageId,
        conversationId: convId,
        role: 'user',
        content,
        toolCallId: null,
        toolCalls: [],
        artifacts: options?.userArtifacts ?? null,
        tokenCount: 0,
        createdAt: new Date().toISOString(),
        sortOrder: Math.max(-1, ...currentMessages.map(message => message.sortOrder)) + 1,
        thinking: null,
        imageAttachments: attachments ?? null,
      };
      setMessagesForConversation(convId, (prev) => [...prev, optimisticMsg]);
      knownStreamConversationsRef.current.add(convId);
      suppressedLiveUsageRef.current.delete(convId);
      const launch = {
        conversationId: convId, messageId: optimisticMessageId, agentConfigId: configForSend.id,
        personaId: personaForSend, options: options ? savedOptions : undefined,
      };
      lastUserMessageRef.current = launch;

      try {
        const handle = await streamSend({
          conversationId: convId,
          message: content,
          attachments,
          agentConfigId: configForSend.id,
          modelSelection: modelSelectionForConfig(configForSend),
          personaId: personaForSend,
          skillIds: options?.skillIds,
          executionMode: options?.executionMode,
          powerMode: options?.powerMode,
          collaborationMode: options?.collaborationMode,
          moaPreset: options?.moaPreset,
          moaRoles: options?.moaRoles,
          workerRoutes: options?.workerRoutes,
          orchestrationProfile: options?.orchestrationProfile,
          customOrchestration: options?.customOrchestration,
          visionTurnOverride: options?.visionTurnOverride,
          userArtifacts: options?.userArtifacts,
          taskOrchestratorRunId: options?.taskOrchestratorRunId,
          resumeCheckpointId: options?.resumeCheckpointId,
        }, { propagateErrors: true, signal });
        if (lastUserMessageRef.current === launch && handle?.turnId) {
          lastUserMessageRef.current.turnId = handle.turnId;
        }
        if (createdConversationForSend) {
          if (submittedDraft) {
            if (navigationGenerationRef.current === activationGeneration) {
              promoteChatArchitecture(initialProjectId, convId);
            } else {
              // A newer route may already be editing another draft.
              saveChatArchitecture(convId, submittedDraft);
            }
          }
          const committedConversation = { ...createdConversationForSend as Conversation, agentConfigId: configForSend.id,
            modelSelection: modelSelectionForConfig(configForSend) };
          setConversations((prev) => [committedConversation, ...prev.filter(row => row.id !== convId)]);
          if (navigationGenerationRef.current === activationGeneration) {
            setInternalConversationId(convId);
            onConversationCreated?.(convId);
          }
        }
        return !signal?.aborted;
      } catch (e) {
        if (lastUserMessageRef.current === launch) lastUserMessageRef.current = null;
        setMessagesForConversation(convId, (prev) =>
          prev.filter((message) => message.id !== optimisticMessageId),
        );
        knownStreamConversationsRef.current.delete(convId);
        suppressedLiveUsageRef.current.delete(convId);
        if (!signal?.aborted && navigationGenerationRef.current === activationGeneration) {
          if (ownsConversationCreation) setDraftLaunchError({ generation: activationGeneration, message: String(e) });
          else setChatError({ conversationId: convId, message: String(e) });
        }
        if (ownsConversationCreation) {
          // A scoped Stop can pause a committed turn before the launch
          // receipt reaches this view. Do not delete it on an IPC error.
          if (signal) {
            const page = await api.getConversationTimelinePage(convId, { limit: 1 }).catch(() => null);
            if (!page || page.conversation.id !== convId || page.messages.length || page.turns.length || page.taskRuns.length
              || page.hasMoreBefore || page.hasMoreAfter) {
              void loadConversations();
              if (signal.aborted) return false;
              throw e;
            }
          }
          await api.deleteConversation(convId).catch((cleanupError) => {
            toast.error(formatUserError(t('chat.deleteError'), cleanupError));
          });
          streamStore.clearStream(convId);
        }
        if (signal?.aborted) return false;
        throw e;
      } finally {
        if (ownsConversationCreation && creatingDraftRef.current === activationGeneration) {
          creatingDraftRef.current = null;
        }
      }
    },
    [activeId, activePersonaId, agentConfig, allocateConversation, configs, initialCollectionContext, initialProjectId, loadConversations, timeline, streamSend, onConversationCreated, setMessagesForConversation, t],
  );

  const stop = useCallback(() => {
    if (activeId) {
      streamStop(activeId);
    }
  }, [activeId, streamStop]);

  const reconcileDurableRetryLaunchFailure = useCallback(async (
    conversationId: string,
    messagesBeforeRetry: ConversationMessage[],
    turnsBeforeRetry: ConversationTurn[],
  ) => {
    try {
      const page = await timeline.openTail(conversationId);
      if (!page) return;
      const durableTaskRuns = page.taskRuns;
      const outcome = await durableRunReconciler.reconcile({
        reason: 'watchdog',
        conversationId,
        taskRuns: durableTaskRuns,
        missingRunConfirmations: 0,
      });
      if (
        outcome.kind === 'active'
        || outcome.kind === 'suspended'
        || outcome.kind === 'completed'
        || outcome.kind === 'pending'
      ) {
        await streamStore.restoreFromRunEvents(
          conversationId,
          outcome.snapshot.taskRun,
          outcome.snapshot.runEvents,
          outcome.snapshot.taskEvents,
        );
      }
      if (outcome.kind === 'active') {
        knownStreamConversationsRef.current.add(conversationId);
      } else {
        knownStreamConversationsRef.current.delete(conversationId);
      }
    } catch {
      setMessagesForConversation(conversationId, messagesBeforeRetry);
      setTurnsForConversation(conversationId, turnsBeforeRetry);
      knownStreamConversationsRef.current.delete(conversationId);
    }
    suppressedLiveUsageRef.current.delete(conversationId);
  }, [setMessagesForConversation, setTurnsForConversation, timeline]);

  const replaceReply = useCallback(async (
    messageId: string | undefined,
    { edit, visionTurnOverride, refreshVision }: { edit?: string; visionTurnOverride?: VisionTurnOverride; refreshVision?: boolean },
  ) => {
    if (!activeId || !agentConfig || activeIdRef.current !== activeId) return;
    const stream = streamStore.selectStream(activeId, state => state);
    let view = timeline.get(activeId);
    if (stream?.isStreaming || view.hasMoreAfter || view.messages !== messages) return;
    let retryExpectedTail = replyRetryTail(view.messages, view.turns, view.entries);
    const last = lastUserMessageRef.current;
    const generation = navigationGenerationRef.current;
    const current = () => {
      const config = activeAgentConfigRef.current;
      return activeIdRef.current === activeId && generation === navigationGenerationRef.current
        && lastUserMessageRef.current === last && config?.id === agentConfig.id
        && config.provider === agentConfig.provider && config.baseUrl === agentConfig.baseUrl
        && config.model === agentConfig.model
        && streamStore.selectStream(activeId, next => next === stream && !next?.isStreaming);
    };

    // Stop can settle the stream before the timeline has replaced its temporary
    // user bubble. A second Retry can also be waiting for a new turn on the
    // same permanent bubble. Only follow this launch's exact turn across the read.
    let anchor = messageId;
    if (last?.conversationId === activeId && !retryExpectedTail?.turnId
        && view.messages.some(message => message.id === last.messageId && isTurnPrompt(message))
        && !view.turns.some(turn => turn.userMessageId === last.messageId)) {
      try {
        const page = await timeline.refreshTail(activeId);
        if (!current() || !page || page.hasMoreAfter) return;
        const fresh = replyRetryTail(page.messages, page.turns, page.entries);
        const turnId = last.turnId ?? stream?.turnHandle?.turnId;
        if (!turnId || fresh?.turnId !== turnId) {
          toast.info(t('nativeError.refresh'));
          return;
        }
        if (anchor === last.messageId) anchor = fresh.userMessageId;
        retryExpectedTail = fresh;
        view = timeline.get(activeId);
      } catch (cause) {
        if (current()) toast.error(formatUserError(t('nativeError.refresh'), cause));
        return;
      }
    }
    if (!retryExpectedTail) return;
    const messageIndexById = new Map(view.messages.map((message, index) => [message.id, index]));
    const targetUserIdx = messageIndexById.get(anchor ?? retryExpectedTail.userMessageId) ?? -1;
    if (targetUserIdx < 0) return;

    const targetMessage = view.messages[targetUserIdx];
    if (!targetMessage || targetMessage.conversationId !== activeId || !isTurnPrompt(targetMessage) || targetMessage.id.startsWith('duplex:')) return;
    // A damaged assignment must fail before invalidating the old reply,
    // deleting visual evidence or accidentally routing to a different worker.
    if (invalidWorkerHistory(targetMessage.artifacts)) {
      toast.error(t('chat.roleUnavailable'));
      return;
    }

    // Another device can edit or retry this same message ID. Its new turn
    // must never inherit a previous request's expanded prompt or permissions.
    const fallbackRetry = edit === undefined && last?.turnId && last.conversationId === activeId && last.agentConfigId === agentConfig.id
      && !last.options?.resumeCheckpointId && !last.options?.interactionContinuation
      && view.turns.some(turn => turn.id === last.turnId && turn.conversationId === activeId && turn.userMessageId === targetMessage.id)
      ? last : null;
    const content = edit ?? targetMessage.content;
    const sourceAttachments = targetMessage.imageAttachments ?? undefined;
    if (refreshVision) {
      try {
        await Promise.all((sourceAttachments ?? []).map((attachment) => {
          if (!attachment.attachmentHash || !attachment.visionAnalysis?.profileHash) {
            return Promise.resolve(0);
          }
          return api.deleteVisionObservationCache(
            attachment.attachmentHash,
            attachment.visionAnalysis.profileHash,
          );
        }));
      } catch (cause) {
        if (current()) setChatError({ conversationId: activeId, message: formatUserError(t('chat.deleteError'), cause) });
        return;
      }
      if (!current() || timeline.get(activeId).messages !== view.messages) return;
    }
    const attachments = sourceAttachments?.map((attachment) => (
      refreshVision ? { ...attachment, visionAnalysis: null } : attachment
    ));
    const personaId = fallbackRetry?.personaId ?? activePersonaId;
    const savedOptions: ChatSendOptions = fallbackRetry?.options ?? {
      ...readTurnArchitecture(targetMessage.artifacts),
      userArtifacts: targetMessage.artifacts ?? null,
      visionTurnOverride: persistedVisionOverride(targetMessage.artifacts, attachments),
    };
    const retryOptions: ChatSendOptions = {
      ...savedOptions,
      executionMode: options.planModeEnabled || promptRequiresPlan(targetMessage) ? 'plan' : savedOptions.executionMode,
      visionTurnOverride: visionTurnOverride ?? savedOptions.visionTurnOverride,
    };

    const retriedMessage: ConversationMessage = {
      ...targetMessage,
      content,
      artifacts: retryOptions.userArtifacts ?? null,
      imageAttachments: attachments ?? null,
    };
    timeline.invalidate(activeId);

    // Keep the original user identity and replace the completed or paused suffix.
    // The backend applies the same operation atomically before launching.
    setMessagesForConversation(activeId, (prev) => [
      ...prev.slice(0, targetUserIdx),
      retriedMessage,
    ]);
    setTurnsForConversation(activeId, (prev) =>
      prev.filter((turn) => {
        const userIdx = messageIndexById.get(turn.userMessageId);
        return userIdx != null && userIdx < targetUserIdx;
      }),
    );
    setChatError(null);
    const launch = {
      conversationId: activeId, messageId: targetMessage.id, agentConfigId: agentConfig.id, personaId, options: retryOptions,
    };
    lastUserMessageRef.current = launch;

    knownStreamConversationsRef.current.add(activeId);
    suppressedLiveUsageRef.current.delete(activeId);

    try {
      const handle = await streamSend({
        conversationId: activeId,
        message: content,
        attachments,
        agentConfigId: agentConfig.id,
        modelSelection: modelSelectionForConfig(agentConfig),
        personaId,
        skillIds: retryOptions.skillIds,
        executionMode: retryOptions.executionMode,
        powerMode: retryOptions.powerMode,
        collaborationMode: retryOptions.collaborationMode,
        moaPreset: retryOptions.moaPreset,
        moaRoles: retryOptions.moaRoles,
        workerRoutes: retryOptions.workerRoutes,
        orchestrationProfile: retryOptions.orchestrationProfile,
        customOrchestration: retryOptions.customOrchestration,
        visionTurnOverride: retryOptions.visionTurnOverride,
        userArtifacts: retryOptions.userArtifacts,
        retryFromMessageId: targetMessage.id,
        retryExpectedTail,
      }, { propagateErrors: true });
      if (lastUserMessageRef.current === launch && handle?.turnId) lastUserMessageRef.current.turnId = handle.turnId;
    } catch {
      if (lastUserMessageRef.current !== launch) return;
      lastUserMessageRef.current = last;
      // A launch error can happen either before or after the backend commits
      // the retry transaction. Re-read durable authority before restoring the
      // optimistic snapshot.
      await reconcileDurableRetryLaunchFailure(activeId, view.messages, view.turns);
    }
  }, [activeId, activePersonaId, agentConfig, messages, options.planModeEnabled, reconcileDurableRetryLaunchFailure, setMessagesForConversation, setTurnsForConversation, streamSend, timeline, t]);

  const retry = useCallback((messageId?: string, visionTurnOverride?: VisionTurnOverride, refreshVision = false) =>
    replaceReply(messageId, { visionTurnOverride, refreshVision }), [replaceReply]);

  /* ── Delete single message (optimistic, local only) ─────────────── */
  const deleteMessage = useCallback((messageId: string) => {
    if (!activeId) return;
    setMessagesForConversation(activeId, (prev) => prev.filter((m) => m.id !== messageId));
  }, [activeId, setMessagesForConversation]);

  const editAndResend = useCallback((messageId: string, newContent: string) =>
    replaceReply(messageId, { edit: newContent }), [replaceReply]);

  /* ── Reload messages (e.g. after compaction) ────────────────────── */
  const reloadMessages = useCallback(async (options?: {
    resetUsage?: boolean;
    conversationId?: string;
  }) => {
    const targetConversationId = options?.conversationId ?? activeId;
    if (!targetConversationId) return;
    if (options?.resetUsage) {
      if (activeIdRef.current === targetConversationId) {
        setUsageSnapshot(null);
      }
      suppressedLiveUsageRef.current.set(targetConversationId, streamStore.getStream(targetConversationId)?.lastUsage ?? null);
    }
    try {
      const [, durableUsage] = await Promise.all([
        options?.resetUsage ? timeline.openTail(targetConversationId) : timeline.refreshTail(targetConversationId),
        options?.resetUsage
          ? Promise.resolve(null)
          : api.getConversationUsageSnapshot(targetConversationId),
      ]);
      if (activeIdRef.current === targetConversationId) {
        setUsageSnapshot(durableUsage);
      }
    } catch { /* ignore */ }
  }, [activeId, timeline]);

  const applyCompactionUsage = useCallback((
    conversationId: string,
    promptTokens: number,
  ) => {
    if (activeIdRef.current !== conversationId) return;
    suppressedLiveUsageRef.current.set(conversationId, streamStore.getStream(conversationId)?.lastUsage ?? null);
    const snapshot: UsageSnapshot = {
      source: 'estimated',
      promptTokens,
      completionTokens: 0,
      totalTokens: promptTokens,
      thinkingTokens: 0,
      cacheReadTokens: 0,
      cacheMissTokens: promptTokens,
      cacheCreationTokens: 0,
      lastPromptTokens: promptTokens,
      contextCapacity: contextWindow || null,
      contextAuthority,
      providerRaw: {
        kind: 'contextCompactionProjection',
      },
    };
    // This freshly observed estimate is transient. Durable hydration must
    // replace it; a completed activity does not prove its checkpoint is active.
    setUsageSnapshot(snapshot);
  }, [contextAuthority, contextWindow]);

  /* ── Computed ────────────────────────────────────────────────────── */

  const isViewingStreamingConversation =
    activeId != null && (isStreaming || hasTraceOrRounds || hasAnswer);
  const shouldShowLivePreview =
    isViewingStreamingConversation && (isStreaming || !hasPersistedStreamResult);
  const activeTurns = turns;
  const activeIsStreaming = shouldShowLivePreview && isStreaming;
  const activeToolCalls = shouldShowLivePreview ? toolCalls : [];
  const latestPersistedTaskRun = taskRuns.length > 0 ? taskRuns[taskRuns.length - 1] : null;
  // Only the bounded task summaries accompany a conversation page. Read
  // the full trace on demand, never fetch a journal per visible message.
  const recentAdvisorReviews = useMemo(() => {
    const reviews = new Map<string, AdvisorReview>();
    for (const run of taskRuns) {
      if (run.conversationId !== activeId) continue;
      const review = !Array.isArray(run.artifacts) && readAdvisorReview(run.artifacts?.advisorReview);
      if (review) reviews.set(run.turnId, review);
      else reviews.delete(run.turnId);
    }
    return reviews;
  }, [taskRuns, activeId]);
  const activeTaskRun = isViewingStreamingConversation
    ? (streamTaskRun ?? latestPersistedTaskRun)
    : latestPersistedTaskRun;
  // A controller wait and the first answer token arrive independently of
  // task snapshots. Prefer them over a stale reasoning phase.
  const visiblePhase = advisorPhase ?? (hasAnswer ? 'generating' : null);
  const taskPhase = activeIsStreaming && waitingForSubagents
    ? 'waiting_for_subagents'
    : activeIsStreaming && visiblePhase && !['approval', 'finalizing', 'cancelling'].includes(activeTaskRun?.phase ?? '')
      ? visiblePhase
      : activeTaskRun?.phase ?? null;
  const activeTaskEvents = shouldShowLivePreview ? streamTaskEvents : [];
  const activeTurnTiming = shouldShowLivePreview
    ? streamTurnTiming
    : activeTaskRun
      ? turnTimingFromTaskRun(activeTaskRun)
      : null;
  const liveUsageSuppressed = activeId != null
    && suppressedLiveUsageRef.current.has(activeId)
    && suppressedLiveUsageRef.current.get(activeId) === lastUsage;
  const scopedLastUsage = activeId && !liveUsageSuppressed ? lastUsage : null;
  const scopedLastCached = activeId && !liveUsageSuppressed ? lastCached : false;
  const scopedFinishReason = activeId && !liveUsageSuppressed ? finishReason : null;
  const scopedContextOverflow = activeId && !liveUsageSuppressed ? contextOverflow : false;
  const scopedRateLimited = activeId && !liveUsageSuppressed ? rateLimited : false;
  const scopedError = activeId ? (chatError?.conversationId === activeId ? chatError.message : null)
    : draftLaunchError?.generation === navigationGenerationRef.current ? draftLaunchError.message : null;

  // Retain the completed-run aggregate. Refresh only the current run and
  // replace its contribution so long conversations do not re-query history.
  useEffect(() => {
    if (!activeId || !activeIsStreaming || liveUsageSuppressed) return;
    let cancelled = false;
    let pending = false;
    let baseline: UsageSnapshot | null = null;
    let baselineLoaded = false;
    let boundRunId: string | undefined;
    let refreshedUsage: typeof scopedLastUsage | undefined;
    const refresh = async () => {
      if (cancelled || pending || document.hidden) return;
      // The launch handshake may arrive between React renders. Read its
      // authoritative identity here so an early effect never misses the run.
      const runtime = streamStore.getStream(activeId);
      const runId = runtime?.turnHandle?.runId ?? runtime?.taskRun?.id;
      if (!runtime?.isStreaming || !runId) return;
      const observed = runtime.lastUsage;
      if (boundRunId !== runId) {
        boundRunId = runId;
        baseline = null;
        baselineLoaded = false;
        refreshedUsage = undefined;
      }
      if (sameUsageCounters(observed, refreshedUsage)) return;
      pending = true;
      try {
        if (!baselineLoaded) {
          baseline = await api.getConversationUsageSnapshot(activeId);
          baselineLoaded = true;
          if (cancelled) return;
        }
        const run = await api.getRunUsageSnapshot(runId);
        const latest = streamStore.getStream(activeId);
        if (!cancelled && activeIdRef.current === activeId && latest?.isStreaming
          && (latest.turnHandle?.runId ?? latest.taskRun?.id) === runId) {
          if (run) {
            setUsageSnapshot(replaceRunUsage(baseline, runId, run));
            refreshedUsage = observed;
          } else if (observed === null) refreshedUsage = observed;
        }
      } catch {
        // Keep the last confirmed totals and retry on the next observation tick.
      } finally {
        pending = false;
      }
    };
    void refresh();
    const timer = window.setInterval(() => { void refresh(); }, 750);
    const onVisible = () => { if (!document.hidden) void refresh(); };
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [activeId, activeIsStreaming, liveUsageSuppressed]);

  // Streaming usage describes the in-flight run. Once the run is durable,
  // prefer the backend conversation snapshot so cache and token totals remain
  // aggregated across completed turns instead of falling back to only the
  // latest run kept by the stream store.
  const isUsingLiveUsage = (shouldShowLivePreview || usageSnapshot == null) && scopedLastUsage != null;
  // A new turn clears live usage before its first native usage event. The
  // previous turn's context is not evidence about this run (billing stays below).
  const awaitingActiveUsage = activeIsStreaming && scopedLastUsage == null;
  const usageForView = awaitingActiveUsage ? null : isUsingLiveUsage ? scopedLastUsage : usageSnapshot ?? scopedLastUsage;
  // Context follows the current request's input and output. Cache totals use
  // the durable aggregate, including confirmed steps of the active run.
  const cacheUsageForView = isUsingLiveUsage || awaitingActiveUsage ? usageSnapshot : usageForView;
  const contextRun = activeIsStreaming ? streamTaskRun : activeTaskRun;
  const runtimeProvider = usageForView?.contextBreakdown?.runtimeProvider ?? contextRun?.provider ?? activeConversation?.provider ?? agentConfig?.provider;
  const runtimeModel = usageForView?.contextBreakdown?.runtimeModel ?? contextRun?.model ?? activeConversation?.model ?? agentConfig?.model;
  const selectedRouteMatches = runtimeProvider === agentConfig?.provider && runtimeModel === agentConfig?.model;
  const generationMetrics = useGenerationMetrics(
    JSON.stringify([activeId, agentConfig?.id, agentConfig?.provider, agentConfig?.baseUrl, agentConfig?.model]),
    selectedRouteMatches ? usageForView?.contextBreakdown?.generation : undefined,
  );
  const durableContextAuthority = !isUsingLiveUsage && !awaitingActiveUsage ? usageSnapshot?.contextAuthority : null;
  const nativeCapacity = usageForView?.contextBreakdown?.contextWindow;
  const localCapacity = usageForView?.contextBreakdown?.budget?.capacityTokens;
  const hasNativeCapacity = typeof nativeCapacity === 'number' && Number.isSafeInteger(nativeCapacity) && nativeCapacity > 0;
  const usageContextWindow = hasNativeCapacity ? nativeCapacity : localCapacity && localCapacity > 0 ? localCapacity : durableContextAuthority
    ? usageSnapshot?.contextCapacity ?? 0
    : selectedRouteMatches ? contextWindow : 0;
  const runtimeContextAuthority = hasNativeCapacity ? 'provider_managed' : usageForView?.contextBreakdown?.budget?.authority ?? durableContextAuthority ?? contextAuthority;

  const tokenUsage = usageContextWindow > 0
    ? (usageForView
      ? (() => {
          const promptTokens = usageForView.lastPromptTokens ?? usageForView.promptTokens;
          const source = isUsingLiveUsage ? 'live' as const : usageSnapshot?.source ?? 'normalized';
          return {
            promptTokens,
            aggregatePromptTokens: usageForView.promptTokens,
            totalTokens: usageForView.totalTokens,
            contextWindow: usageContextWindow,
            completionTokens: usageForView.completionTokens,
            thinkingTokens: usageForView.thinkingTokens ?? 0,
            cachePromptTokens: cacheUsageForView?.promptTokens ?? 0,
            cacheReadTokens: cacheUsageForView?.cacheReadTokens ?? 0,
            cacheMissTokens: cacheUsageForView?.cacheMissTokens ?? 0,
            cacheCreationTokens: cacheUsageForView?.cacheCreationTokens ?? 0,
            contextBreakdown: usageForView.contextBreakdown,
            isEstimated: source === 'estimated',
            source,
          };
        })()
      : null)
    : null;

  const runtimeProfile = buildRuntimeProfile(
    agentConfig,
    activeConversation && runtimeProvider && runtimeModel
      ? { ...activeConversation, provider: runtimeProvider, model: runtimeModel }
      : activeConversation,
    usageContextWindow,
    runtimeContextAuthority,
    t,
    capacity?.key === contextKey && selectedRouteMatches ? capacity.manualReasoningEffort : undefined,
  );

  const loadOlderMessages = useCallback(async () => {
    if (!activeId) return;
    try { await timeline.loadBefore(activeId); }
    catch (error) { toast.error(formatUserError(t('chat.loadError'), error)); }
  }, [activeId, timeline, t]);
  const loadLatestMessages = useCallback(async () => {
    if (!activeId) return;
    try { await timeline.openTail(activeId); }
    catch (error) { toast.error(formatUserError(t('chat.loadError'), error)); }
  }, [activeId, timeline, t]);
  const loadTurnDetails = useCallback(async (anchorId: string) => {
    if (activeId) await timeline.loadDetails(activeId, anchorId);
  }, [activeId, timeline]);

  return {
    messages,
    turns: activeTurns,
    timelineEntries: timelineSnapshot.entries,
    hasOlderMessages: timelineSnapshot.hasMoreBefore,
    hasNewerMessages: timelineSnapshot.hasMoreAfter,
    loadingOlderMessages: timelineSnapshot.loadingOlder,
    loadOlderMessages,
    loadLatestMessages,
    loadTurnDetails,
    taskRun: activeTaskRun,
    recentAdvisorReviews,
    taskEvents: activeTaskEvents,
    turnTiming: activeTurnTiming,
    conversations,
    runningConversationIds,
    setConversations,
    isStreaming: activeIsStreaming,
    taskPhase,
    livePreviewId: shouldShowLivePreview ? activeId : null,
    hasLiveTimelineItems: shouldShowLivePreview && hasTraceOrRounds,
    toolCalls: activeToolCalls,
    loadingMsgs,
    loadingConfig: loadingConfig || loadingConvos,
    agentConfig,
    savedAgentConfigs: configs,
    contextWindow,
    generationMetrics,
    runtimeProfile,
    lastUsage: scopedLastUsage,
    tokenUsage,
    lastCached: scopedLastCached,
    finishReason: scopedFinishReason,
    contextOverflow: scopedContextOverflow,
    rateLimited: scopedRateLimited,
    connectionState,
    send,
    stop,
    pendingRemovals,
    beginRemoval,
    renameConversation,
    setActiveConversation,
    createNewConversation,
    ensureVoiceConversation,
    activeId,
    activeConversation,
    customSystemPrompt,
    setCustomSystemPrompt: setCustomSystemPromptForActiveConversation,
    error: scopedError,
    retry,
    clearError: () => { setChatError(null); setDraftLaunchError(null); },
    loadConversations,
    reloadMessages,
    applyCompactionUsage,
    applyModelContextPolicy: (snapshot: api.ModelContextPolicySnapshot) => {
      ++capacityGeneration.current;
      setCapacity({ key: contextKey, contextWindow: snapshot.effectiveContextWindow ?? 0, authority: snapshot.contextAuthority, manualReasoningEffort: snapshot.policy.manualReasoningEffort });
    },
    deleteMessage,
    editAndResend,
    switchAgentConfig,
  };
}
