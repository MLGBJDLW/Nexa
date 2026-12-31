import { DesktopReview } from '../computerUse/DesktopReview';
import { MobileTasks } from './MobileTasks';
import { MobileFleet } from './MobileFleet';
import { MobileMeeting } from './MobileMeeting';
import { remoteAttachmentsFit } from '../../lib/chatAttachments';
import { RemoteDraftFiles, useRemoteAttachmentPicker } from './RemoteDraftFiles';
import { blobFromBase64, DraftAttachment, encodeDraftAttachments } from '../../lib/draftAttachments';
import { ProviderIcon } from '../../lib/providerIcons';
import { findProviderPreset } from '../../lib/providerPresets';
import { portableCommands } from '../../lib/portableChatCommands';
import { goalSummary, type GoalSnapshot } from '../../lib/goalContext';
import { resolveSlashCommandSelection } from '../../lib/slashCommands';
import { PromptUpgrade } from '../../components/chat/PromptUpgrade';
import { ClipboardList, Mic, Radio, RotateCcw, Slash } from 'lucide-react';
import { MarkdownDraftEditor, type DraftEditorHandle } from '../../components/chat/MarkdownDraftEditor';
import { ConversationHistorySearch, type HistoryHit, type HistoryPage } from '../../components/chat/ConversationHistorySearch';
import { modelTokensPerSecond } from '../../lib/contextUsage';
import { useGenerationMetrics } from '../../lib/useGenerationMetrics';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ListChecks, Trash2, ArrowLeft, ArrowUp, ChevronDown, CircleStop, CornerDownRight, FolderOpen, Loader2, Play, Plus, Send, Shield, ShieldCheck, SquarePen } from "lucide-react";
import { MobileConversationRow } from './MobileConversationRow';
import { MobileSchedules } from './MobileSchedules';
import { CalendarClock } from 'lucide-react';
import { AnimatePresence } from 'framer-motion';
import { MobileProjectHistory } from './MobileProjectHistory';

import { PairedChatScope } from './PairedChatScope';
import { MobileChatHeader, MobileDialog, type MobileChatPresentation } from './MobileChatShell';
import { useTranslation } from "../../i18n";
import type { RemoteChatClient } from "./remoteClient";
import { remoteButton, remoteField } from "./remoteUi";
import { ConnectionModelPicker } from '../models/ConnectionModelPicker';
import type { TurnModelSelection } from '../models/modelChoices';
import { modelDefaults, readChatModelDraft, resolveChatModel, sameModelChoice, type ChatConnection as Connection, type ChatConversation as Conversation, type ChatModelRoute } from './remoteChatModel';
import { RemoteVoiceInput } from './RemoteVoiceInput';
import { ComposerDuplexProvider, DuplexCallButton, DuplexMicrophone } from '../live/ChatDuplexControl';
import type { LiveTransport } from '../live/liveTransport';
import { useHoldToDictate, type DictationControls } from '../voice/useHoldToDictate';
import { NativeDictationInput } from './NativeDictationInput';
import { NativeError, nativeErrorDetail } from './nativeError';
import { NexaCombobox } from '../../components/ui/overlay/Combobox';
import { finalAnswerToSpeechText } from '../../lib/autoSpeech';
import { defaultFollowupSuggestions, latestFollowupSuggestions } from '../../lib/followupSuggestions';
import { applyVoiceDictationEvent, type VoiceDraftSession } from '../voice/voiceDraftProjection';
import { RemoteComposerOptions, RemoteCollaborationOptions, defaultComposerSettings, type RemoteComposerSettings } from './RemoteComposerOptions';
import type { AgentRunEvent, ContextUsageBreakdown, ImageAttachment, InteractionAnswers, InteractionRequest } from '../../types/conversation';
import { enqueueStreamRunEvent, takeNextStreamRunEvent, takeAuthoritativeRunEventSuffix, type StreamEventOrderingState } from '../../lib/streaming/ordering';
import type { RemoteTimelineItem } from './RemoteRunTimeline';
import { advisorPending, advisorReviewFromEvent } from '../../lib/streaming/taskTimeline';
import { RemoteTurnNavigator } from './RemoteTurnNavigator';
import { RemoteTranscript, type ChatMessage } from './RemoteTranscript';
import { completeReplayText, mergeRemoteHistory, remoteCharacterCount } from './remoteHistory';
import { useMobileChatProjects } from './useMobileChatProjects';
import { recoveredDeltaSuffix, utf8ByteLength } from '../../lib/streaming/blockTrace';
import { ConversationFrameBatcher } from '../../lib/streaming/frameBatcher';
import { isRoutineScratchpad } from '../../lib/streaming/toolStatus';
import { interactionOperation, isInteractionTool } from '../../lib/streaming/interactionPresentation';
import { ComputerUseGlyph } from '../../components/ComputerUseGlyph';
import { MobileFastPanel } from './MobileFastPanel';

// Older hosts expose only the transport name, which cannot identify an OpenAI-compatible gateway.
function iconRoute(connection: Connection) {
  return {
    provider: connection.provider ?? 'custom',
    providerId: connection.presetId ?? (connection.provider === 'open_ai' ? 'custom' : undefined),
  };
}

// Durable fragments are at most 64 KiB. Retain enough UTF-16 units to validate
// that entire overlap even after the independently bounded visible prefix.
const LIVE_TEXT_PREFIX_CHARS = 128_000;
function replayTail(text: string): string {
  // Keep slack so each new token does not flatten and slice the entire
  // replay window. Only a full window requires code-point alignment.
  if (text.length <= 81_920) return text;
  const tail = text.slice(-65_538);
  const first = tail.charCodeAt(0);
  return first >= 0xdc00 && first <= 0xdfff ? tail.slice(1) : tail;
}

interface MessagePage {
  conversation?: Conversation;
  messages: ChatMessage[];
  beforeOrder: number | null;
}
type RunEvent = AgentRunEvent;
interface RunPage {
  run: { id: string; status: string; phase?: string; userMessageId?: string; finalMessageId?: string | null; errorMessage?: string | null; retryable?: boolean; retryRevision?: string } | null;
  events: RunEvent[];
  hasMore: boolean;
  nextSequence: number | null;
  durableHighWater?: number;
}
interface Approval {
  runId: string;
  request: {
    id: string;
    toolName: string;
    reason: string;
    targetValue: string;
    argumentsPreview: string;
    targetKind?: string;
    expiresAt?: string | null;
    choices?: string[];
  };
}
type Interaction = Pick<InteractionRequest, 'interactionId' | 'title' | 'description' | 'resumeToken' | 'questions'>
  & Partial<Pick<InteractionRequest, 'kind' | 'required' | 'status'>>;
interface SavedAnswerTarget {
  conversationId: string;
  runId: string;
}

interface RemoteChatProps {
  client: RemoteChatClient;
  inactive?: boolean;
  liveTransport?: LiveTransport;
  onObserve?: (mode?: 'observation' | 'meeting') => void;
  onConfigureDuplex?: () => void;
  initialDraft: string;
  onDraftConsumed: () => void;
  emptyState?: ReactNode;
  mobile?: MobileChatPresentation;
}

export function RemoteChat(props: RemoteChatProps) {
  return <RemoteChatSession key={props.client.paired.manifest.serverId} {...props} />;
}

function RemoteChatSession({ client, inactive, liveTransport, onObserve, onConfigureDuplex, initialDraft, onDraftConsumed, emptyState, mobile }: RemoteChatProps) {
  const { t, locale } = useTranslation();
  const [speakingId, setSpeakingId] = useState<string | null>(null);
  const speechGeneration = useRef(0);
  useEffect(() => () => { speechGeneration.current++; void client.nativeSpeech?.stop().catch(() => {}); }, [client]);
  const [fleetOpen, setFleetOpen] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [modelOpen, setModelOpen] = useState(false);
  const [savingDefault, setSavingDefault] = useState(false);
  const [defaultError, setDefaultError] = useState('');
  const [optionsOpen, setOptionsOpen] = useState(false);
  const optionsTrigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!optionsOpen) return;
    const dismiss = (event: Event) => {
      if (!(event.target as HTMLElement).closest('#remote-composer-options,.native-plus')) setOptionsOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { setOptionsOpen(false); optionsTrigger.current?.focus(); }
    };
    document.addEventListener('pointerdown', dismiss);
    document.addEventListener('focusin', dismiss);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', dismiss);
      document.removeEventListener('focusin', dismiss);
      document.removeEventListener('keydown', escape);
    };
  }, [optionsOpen]);
  const contentScroll = useRef<HTMLDivElement>(null);
  const transcriptContent = useRef<HTMLDivElement>(null);
  const [awayFromTail, setAwayFromTail] = useState(false);
  const composerInput = useRef<DraftEditorHandle>(null);
  // Keep memoized history rows stable while the current draft is edited.
  const reuseMessage = useCallback((text: string) => {
    setDraft(current => [current, text].filter(Boolean).join('\n\n'));
    composerInput.current?.focus();
  }, []);
  const followOutput = useRef(true);
  const [connections, setConnections] = useState<Connection[]>([]);
  const [catalogRevision, setCatalogRevision] = useState(0);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const listGeneration = useRef(0);
  const archiveGeneration = useRef(0);
  const [cursor, setCursor] = useState<string | null>(null);
  const { projectView, drawerConversations, selectChatFolder } = useMobileChatProjects(mobile?.projectStore, client, drawerOpen, conversations, cursor);
  const pendingProjectMove = useRef<{ conversationId: string; projectId: string } | null>(null);
  const [archivedHit, setArchivedHit] = useState<HistoryHit | null>(null);
  const [activeConversationId, setConversationId] = useState(
    () =>
      localStorage.getItem(
        `nexa.remote.chat.${client.paired.manifest.serverId}`,
      ) || "",
  );
  const conversationId = archivedHit?.id ?? activeConversationId;
  const archivePreview = !!archivedHit;
  const selectedConversation = useRef(conversationId);
  const serverId = client.paired.manifest.serverId;
  const [openedChat, setOpenedChat] = useState<{ id: string; chat?: Conversation } | null>(null);
  const opened = openedChat?.id === conversationId ? openedChat : null;
  const chat = opened?.chat ?? conversations.find(item => item.id === conversationId);
  const modelDraftKey = (id: string) => `nexa.remote.model.${JSON.stringify([serverId, id])}`;
  const routeKey = modelDraftKey(conversationId);
  const [modelRevision, setModelRevision] = useState(0);
  const modelDraft = useMemo(() => readChatModelDraft(routeKey), [routeKey, modelRevision]);
  const { connectionId, modelSelection } = resolveChatModel(connections, conversationId, opened || chat?.agentConfigId ? chat : undefined, modelDraft);
  const selectedConnection = connections.find(item => item.id === connectionId);
  const defaultConnection = connections.find(item => item.isDefault) ?? connections[0];
  const usingDefault = !!defaultConnection && defaultConnection.id === connectionId &&
    (!modelSelection || sameModelChoice(modelSelection, modelDefaults(defaultConnection)));
  useEffect(() => {
    if (!modelDraft || !chat?.modelSelection || chat.agentConfigId !== modelDraft.connectionId || !connectionId) return;
    if (modelSelection && sameModelChoice(modelSelection, chat.modelSelection) &&
        JSON.stringify(readChatModelDraft(routeKey)) === JSON.stringify(modelDraft)) {
      localStorage.removeItem(routeKey);
      setModelRevision(current => current + 1);
    }
  }, [chat, connectionId, modelSelection, modelDraft, routeKey]);
  function storeRoute(id: string, route: ChatModelRoute | null) {
    if (route) localStorage.setItem(modelDraftKey(id), JSON.stringify(route));
    else localStorage.removeItem(modelDraftKey(id));
    setModelRevision(current => current + 1);
  }
  function chooseRoute(id: string, selection: TurnModelSelection | null) {
    const account = connections.find(item => item.id === id);
    if (!account) return;
    setDefaultError('');
    // A blank chat follows the current device default until explicitly overridden.
    storeRoute(conversationId, !conversationId && !selection && id === defaultConnection?.id ? null : {
      connectionId: id, provider: account.provider, modelSelection: selection ?? modelDefaults(account),
    });
  }
  async function makeDefault() {
    if (!mobile?.setPhoneDefault || !selectedConnection || !modelSelection?.model.trim() || savingDefault) return;
    setDefaultError(''); setSavingDefault(true);
    try {
      await mobile.setPhoneDefault(selectedConnection, modelSelection);
    } catch (cause) { setDefaultError(nativeErrorDetail(cause)); }
    finally { setSavingDefault(false); }
  }
  function rememberCreated(item: Conversation) {
    // Hosts predating conversation model metadata need the phone's route after reload.
    if (!item.agentConfigId) storeRoute(item.id, { connectionId, provider: connections.find(entry => entry.id === connectionId)?.provider, modelSelection });
    storeRoute('', null);
    setConversations(current => [item, ...current.filter(chat => chat.id !== item.id)]);
  }
  const loadAttachment = useCallback((messageId: string, index: number) => client.rpc<ImageAttachment>('chat.attachment', {
    conversationId, messageId, index,
  }), [client, conversationId]);
  useEffect(() => {
    speechGeneration.current++; setSpeakingId(null);
    void client.nativeSpeech?.stop().catch(() => {});
  }, [client, conversationId]);
  const [selectedHit, setSelectedHit] = useState<HistoryHit | null>(null);
  const viewedHit = archivedHit ?? selectedHit;
  const searchAnchor = viewedHit?.messageOrder != null ? viewedHit : null;
  const hitToReveal = useRef<HistoryHit | null>(null);
  const findHistory = useCallback((query: string, before: HistoryPage['next']) =>
    client.rpc<HistoryPage>('chat.search', { query, before }), [client]);
  const findArchivedHistory = useCallback((query: string, before: HistoryPage['next']) =>
    client.rpc<HistoryPage>('chat.search', { query, before, archived: true }), [client]);
  // Archive previews own the transcript only. The underlying composer keeps receiving its files.
  const draftOwner = useRef(activeConversationId);
  const storedDrafts = useRef(new Map<string, {text: string; attachments: DraftAttachment[]}>());
  const selectConversation = (id: string, hit?: HistoryHit, transferDraft = false) => {
    const previous = draftOwner.current;
    if (id !== previous) {
      setError('');
      draftOwner.current = id;
      // The first send promotes its draft to a durable ID. Ordinary navigation
      // restores the destination's draft without carrying a file into another chat.
      if (transferDraft) storedDrafts.current.delete(previous);
      else {
        if (draftRef.current || attachmentsRef.current.length) storedDrafts.current.set(previous, {text:draftRef.current, attachments:attachmentsRef.current});
        else storedDrafts.current.delete(previous);
        const saved = storedDrafts.current.get(id);
        storedDrafts.current.delete(id);
        draftRef.current = saved?.text ?? '';
        attachmentsRef.current = saved?.attachments ?? [];
        setDraft(draftRef.current); setAttachments(attachmentsRef.current);
      }
      setOptionsOpen(false); setMeetingOpen(false);
    }
    setArchivedHit(null);
    setSelectedHit(hit ?? null);
    selectedConversation.current = id;
    setConversationId(id);
  };
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [beforeOrder, setBeforeOrder] = useState<number | null>(null);
  const [draft, setDraft] = useState("");
  const draftRef = useRef(draft); draftRef.current = draft;
  const voiceDraft = useRef<VoiceDraftSession | null>(null);
  const [dictating, setDictating] = useState(false);
  const [duplexActive, setDuplexActive] = useState(false);
  useEffect(() => {
    if (!duplexActive || !client.nativeSpeech) return;
    speechGeneration.current++;
    setSpeakingId(null);
    void client.nativeSpeech.stop().catch(() => {});
  }, [client, duplexActive]);
  const [attachments, setAttachments] = useState<DraftAttachment[]>([]);
  const picker = useRemoteAttachmentPicker(activeConversationId, client.imagesOnly);
  const preparing = !!picker.selection?.pending;
  const [composerSettings, setComposerSettings] = useState<RemoteComposerSettings>(() => {
    const saved = client.approvalModeAvailable ? localStorage.getItem(`nexa.approval.${client.paired.manifest.serverId}`) : null;
    return saved === 'ask' || saved === 'allow_all' || saved === 'deny_all' ? { ...defaultComposerSettings, toolApprovalMode: saved } : defaultComposerSettings;
  });
  useEffect(() => { if (client.approvalModeAvailable) localStorage.setItem(`nexa.approval.${client.paired.manifest.serverId}`, composerSettings.toolApprovalMode ?? 'ask'); }, [client, composerSettings.toolApprovalMode]);
  const attachmentsRef = useRef(attachments);
  attachmentsRef.current = attachments;
  useEffect(() => () => {
    for (const item of attachmentsRef.current) item.dispose();
    for (const draft of storedDrafts.current.values()) for (const item of draft.attachments) item.dispose();
  }, []);
  function discardDeletedDraft(id: string) {
    if (!id) return;
    picker.cancel(id);
    if (draftOwner.current === id) {
      selectConversation('');
      pendingSend.current = null;
      localStorage.removeItem(`nexa.remote.chat.${client.paired.manifest.serverId}`);
    }
    for (const item of storedDrafts.current.get(id)?.attachments ?? []) item.dispose();
    storedDrafts.current.delete(id);
  }
  function updateDraftFiles(items: DraftAttachment[]) {
    const previous = draftOwner.current === conversationId ? attachmentsRef.current : storedDrafts.current.get(conversationId)?.attachments;
    for (const item of previous ?? []) if (!items.includes(item)) item.dispose();
    if (draftOwner.current === conversationId) {
      attachmentsRef.current = items;
      setAttachments(items);
    } else {
      const text = storedDrafts.current.get(conversationId)?.text ?? '';
      storedDrafts.current.set(conversationId, {text, attachments:items});
    }
  }
  const [sending, setSending] = useState(false);
  const [allocatingVoiceChat, setAllocatingVoiceChat] = useState(false);
  const sendLock = useRef(false);
  const voiceLaunch = useRef<{ conversationId: string; handle: Promise<{runId: string; conversationId: string} | undefined> } | null>(null);
  const [archived, setArchived] = useState<Conversation[]>([]);
  const [archivedCursor, setArchivedCursor] = useState<string | null>(null);
  const [tasksOpen, setTasksOpen] = useState(false);
  const [meetingOpen, setMeetingOpen] = useState(false);
  const [todayOpen, setTodayOpen] = useState(false);
  const [voiceShortcut, setVoiceShortcut] = useState(false);
  useEffect(() => {
    if (!mobile?.quickAction) return;
    if (mobile.quickAction === 'notes') setMeetingOpen(true);
    if (mobile.quickAction === 'schedule') setTodayOpen(true);
    if (mobile.quickAction === 'voice') {
      if (conversationId) void create();
      setVoiceShortcut(true);
    }
    mobile.onQuickActionHandled?.();
  }, [mobile?.quickAction, mobile?.onQuickActionHandled]);
  const slashQuery = mobile && /^\/[\w-]*$/.test(draft) ? draft.slice(1).toLowerCase() : null;
  const supportsGoals = !!client.paired.manifest.capabilities?.includes('chat-goal-v1');
  const [goalNotice, setGoalNotice] = useState('');
  const matchingCommands = slashQuery === null ? [] : portableCommands.filter(command =>
    (command.name !== 'goal' || supportsGoals) && command.name.startsWith(slashQuery));
  const [schedulesOpen, setSchedulesOpen] = useState(false);
  const [restoringId, setRestoringId] = useState<string | null>(null);
  const [archivesOpen, setArchivesOpen] = useState(false);
  const [deleteArchivedIds, setDeleteArchivedIds] = useState<string[] | null>(null);
  const [manageTarget, setManageTarget] = useState<{ item: Conversation; action: "archive" | "delete"; error?: string } | null>(null);
  const destination = mobile?.notificationTarget;
  const onNotificationHandled = mobile?.onNotificationHandled;
  useEffect(() => {
    if (!destination) return;
    selectConversation(destination.conversationId);
    pendingSend.current = null;
    followOutput.current = true;
    setDrawerOpen(false); setModelOpen(false); setOptionsOpen(false);
    setManageTarget(null); setDeleteArchivedIds(null); setSchedulesOpen(!!destination.schedules);
    onNotificationHandled?.();
  }, [destination, onNotificationHandled]);
  const [managing, setManaging] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [timeline, setTimeline] = useState<RemoteTimelineItem[]>([]);
  const [timelineRunId, setTimelineRunId] = useState<string | null>(null);
  const [runUserId, setRunUserId] = useState<string | null>(null);
  const [runFinalId, setRunFinalId] = useState<string | null>(null);
  const finalMessageId = useMemo(() => runFinalId && messages.some(message => message.id === runFinalId)
    ? runFinalId : null, [runFinalId, messages]);
  const markReplyRead = archivePreview ? undefined : mobile?.onReplyRead;
  // Replay may reparent the canonical answer under a timeline after the
  // final ID is known. Observe the currently mounted article in either layout.
  const [renderedReply, setRenderedReply] = useState<HTMLElement | null>(null);
  useEffect(() => {
    if (!markReplyRead || !conversationId || !timelineRunId || !finalMessageId || drawerOpen) return;
    const root = contentScroll.current;
    if (!root || renderedReply?.dataset.messageId !== finalMessageId || !root.contains(renderedReply)) return;
    let visible = false;
    const markVisible = () => {
      if (visible && document.visibilityState === 'visible' && !document.querySelector('dialog[open]')) {
        void markReplyRead(conversationId, timelineRunId).catch(() => {});
      }
    };
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      if (visible) markVisible();
    }, { root });
    observer.observe(renderedReply);
    window.addEventListener('focus', markVisible);
    document.addEventListener('visibilitychange', markVisible);
    document.addEventListener('close', markVisible, true);
    return () => {
      observer.disconnect();
      window.removeEventListener('focus', markVisible);
      document.removeEventListener('visibilitychange', markVisible);
      document.removeEventListener('close', markVisible, true);
    };
  }, [markReplyRead, conversationId, timelineRunId, finalMessageId, renderedReply, drawerOpen]);
  const [runStatus, setRunStatus] = useState('');
  const [retrySource, setRetrySource] = useState<{id:string; revision:string} | null>(null);
  const hostRetry = client.paired.manifest.capabilities?.includes('chat-retry-v1');
  const generationModel = modelSelection?.model ?? selectedConnection?.model;
  const generationScope = JSON.stringify([serverId, conversationId, connectionId, generationModel]);
  const generationRoute = connectionId && generationModel ? generationScope : null;
  const selectedRoute = useRef(generationRoute);
  const runRoute = useRef<string | null>(null);
  // Replay can deliver the only sample before the model catalog. Bind it to
  // the first resolved route, never to a later selection for the next turn.
  useLayoutEffect(() => {
    selectedRoute.current = generationRoute;
    runRoute.current ??= generationRoute;
  }, [generationRoute]);
  const [observedGeneration, setGeneration] = useState<ContextUsageBreakdown['generation']>();
  const generation = useGenerationMetrics(
    generationScope,
    generationRoute ? observedGeneration : undefined,
  );
  const generationTps = modelTokensPerSecond(generation);
  const [syncingHistory, setSyncingHistory] = useState(false);
  const [progress, setProgress] = useState("");
  // A launch can be acknowledged before its first replay replaces the previous timeline.
  const [activeRun, setActiveRun] = useState<{conversationId: string; runId: string} | null>(null);
  const runOwner = useRef(activeRun);
  const bindRun = (id: string, runId: string | null) => {
    const previous = runOwner.current;
    if (previous?.conversationId === id && previous.runId === runId) return;
    runOwner.current = runId ? {conversationId:id, runId} : null;
    setActiveRun(runOwner.current);
  };
  const activeRunId = activeRun?.conversationId === conversationId ? activeRun.runId : null;
  const running = !!activeRunId;
  const pendingStop = useRef<typeof activeRun>(null);
  const [stopping, setStopping] = useState<typeof activeRun>(null);
  const stoppingRun = running && (runStatus === 'cancelling' || stopping === activeRun);
  const control = useMemo(() => {
    if (!activeRunId || activeRunId !== timelineRunId) return null;
    for (let i = timeline.length - 1; i >= 0; i--) {
      const item = timeline[i];
      if (item.kind !== 'tool' || item.tool.status !== 'running' || !isInteractionTool(item.tool.toolName)) continue;
      // Keep user input, window names and raw tool parameters out of the status.
      const operation = interactionOperation(item.tool.toolName, item.tool.arguments);
      if (operation?.action === 'highlight') return t('chat.computerUseGuiding');
      if (operation?.targetKind === 'phone' || item.tool.toolName === 'phone_control') {
        // A paired desktop can select a different connected Android device.
        return t(client.approvalModeAvailable ? 'remote.mobilePhone' : 'remote.screenTitle');
      }
      if (operation?.targetKind === 'browser' || item.tool.toolName === 'browser_session') return t('browser.title');
      if (operation?.targetKind === 'window') return t('remote.mobileComputer');
      return t('settings.computerUse');
    }
    return null;
  }, [activeRunId, timelineRunId, timeline, client.approvalModeAvailable, t]);
  const [pendingSteers, setPendingSteers] = useState<{ id: string; runId: string; message: string }[]>([]);
  const [dismissedFollowup, setDismissedFollowup] = useState('');
  const canSteer = running && !stoppingRun &&
    client.paired.manifest.capabilities?.includes('chat-steering-v1');
  const submittingSteer = canSteer && !!draft.trim() && !attachments.length;
  const {executionMode, powerMode, collaborationMode} = composerSettings;
  const agentMode = {executionMode, powerMode, collaborationMode};
  // Only the standalone phone owns tool approvals. A paired device never
  // receives this setting or forwards a local permission grant to its host.
  const localTurnLimits = client.approvalModeAvailable
    ? {options: {executionMode, toolApprovalMode: composerSettings.toolApprovalMode ?? 'ask'}}
    : {};
  const hasDraft = Boolean(draft.trim() || attachments.length || preparing);
  const canAttach = client.composerOptionsAvailable !== false && !running && !sending && !preparing && !allocatingVoiceChat;
  function chooseFiles(files: File[]) {
    if (!canAttach || sendLock.current || !files.length) return;
    if (optionsOpen) {
      setOptionsOpen(false);
      optionsTrigger.current?.focus({ preventScroll: true });
    }
    void picker.add(files, attachmentsRef.current, items => {
      // Selection can finish after another conversation has been opened.
      const current = draftOwner.current === conversationId ? attachmentsRef.current
        : storedDrafts.current.get(conversationId)?.attachments ?? [];
      updateDraftFiles([...current, ...items]);
    });
  }
  const [verifiedPause, setVerifiedPause] = useState('');
  useEffect(() => {
    let current = true;
    setVerifiedPause('');
    if (!client.resumeAvailable || runStatus !== 'paused' || !timelineRunId || !conversationId) return;
    let revision = 0;
    const check = () => {
      const request = ++revision;
      void client.rpc<boolean>('chat.canContinue', {conversationId, runId: timelineRunId})
        .then(ready => { if (current && revision === request) setVerifiedPause(ready ? timelineRunId : ''); })
        .catch(() => { if (current && revision === request) setVerifiedPause(''); });
    };
    check();
    const off = client.subscribe(event => { if (event.event === 'connection:resync') check(); });
    return () => { current = false; off(); };
  }, [client, conversationId, runStatus, timelineRunId]);
  const resumeAction = !hasDraft && !running && runStatus === 'paused' && !!verifiedPause && verifiedPause === timelineRunId;
  const submitLabel = t(resumeAction ? 'chat.resumeTask' : submittingSteer ? 'chat.steeringMessage' : 'remote.send');
  const hasFleet = !!conversationId && client.paired.manifest.capabilities?.includes('chat-fleet-v1');
  useEffect(() => { setFleetOpen(false); }, [conversationId]);
  const duplexEnabled = !!liveTransport && !archivePreview && client.paired.manifest.capabilities?.includes('chat-duplex-v1');
  const callAction = duplexEnabled && !hasDraft && !running && !resumeAction;
  const dictationControls = useRef<DictationControls>(null);
  useEffect(() => {
    if (!voiceShortcut || conversationId || !dictationControls.current) return;
    setVoiceShortcut(false);
    dictationControls.current.start();
  }, [voiceShortcut, conversationId]);

  const heldControls = useRef<DictationControls | null>(null);
  const hasDictation = client.nativeSpeech ? !!client.nativeSpeech.finish : client.voiceAvailable !== false;
  const holdHandlers = useHoldToDictate({
    enabled: !inactive && hasDictation && !sending && !dictating && !duplexActive,
    onStart: () => { heldControls.current = dictationControls.current; heldControls.current?.start(); },
    onFinish: () => { heldControls.current?.finish(); heldControls.current = null; },
    onCancel: () => { heldControls.current?.cancel(); heldControls.current = null; },
  });
  const nativeChat = !!mobile;
  const [touchLayout, setTouchLayout] = useState(() => window.matchMedia?.('(pointer: coarse)').matches ?? false);
  useEffect(() => {
    const query = window.matchMedia?.('(pointer: coarse)');
    const update = () => setTouchLayout(query.matches);
    query?.addEventListener?.('change', update);
    return () => query?.removeEventListener?.('change', update);
  }, []);
  const [turnJump, setTurnJump] = useState<string | null>(null);
  const jumpToTurn = useCallback((id: string) => {
    followOutput.current = false;
    setTurnJump(id);
  }, []);
  useLayoutEffect(() => {
    if (!turnJump) return;
    const align = () => {
      const anchor = transcriptContent.current?.querySelector<HTMLElement>(
        '[data-message-id="' + CSS.escape(turnJump) + '"]',
      );
      if (!anchor) return;
      const scroller = nativeChat ? contentScroll.current : null;
      const top = anchor.getBoundingClientRect().top;
      if (scroller) scroller.scrollTop += top - scroller.getBoundingClientRect().top - 12;
      else window.scrollBy(0, top - 84);
    };
    // First position the pinned virtual row, then settle its measured height.
    align();
    const frame = requestAnimationFrame(() => { align(); setTurnJump(null); });
    return () => cancelAnimationFrame(frame);
  }, [turnJump, nativeChat]);

  const latestActivity = timeline[timeline.length - 1];
  const currentReview = running && activeRunId === timelineRunId && latestActivity?.kind === 'advisorReview' ? latestActivity.review : null;
  useLayoutEffect(() => {
    // In the browser companion the composer sticks to the viewport. Reveal a
    // newly arrived row when it is covered. A reply can grow the same row
    // and a late history page can move it down. Recheck those updates, but
    // leave earlier history and the focused editor alone.
    if (!currentReview || nativeChat || inactive || searchAnchor || archivePreview) return;
    const area = contentScroll.current;
    const reviews = area?.querySelectorAll<HTMLElement>('[data-advisor-review]');
    const review = reviews?.[reviews.length - 1];
    const composer = area?.parentElement?.querySelector<HTMLElement>('.remote-composer');
    if (!review || !composer || composer.contains(document.activeElement)) return;
    const bounds = review.getBoundingClientRect();
    const top = composer.getBoundingClientRect().top;
    if (bounds.bottom > top && bounds.top < window.innerHeight && bounds.top > 0) {
      review.scrollIntoView({ block: 'start' });
    }
  }, [currentReview, messages, nativeChat, inactive, searchAnchor, archivePreview]);
  useLayoutEffect(() => {
    if (nativeChat && !searchAnchor && contentScroll.current && followOutput.current) contentScroll.current.scrollTop = contentScroll.current.scrollHeight;
  }, [nativeChat, messages, timeline.length, searchAnchor]);
  useLayoutEffect(() => {
    const view = contentScroll.current;
    if (!nativeChat || !view || searchAnchor) return;
    // Follow the rendered answer, including Markdown paints after a network
    // frame. Reading scrollHeight on every token forces a layout too early.
    const observer = new ResizeObserver(() => {
      if (followOutput.current) view.scrollTop = view.scrollHeight;
    });
    observer.observe(view);
    if (transcriptContent.current) observer.observe(transcriptContent.current);
    return () => observer.disconnect();
  }, [nativeChat, archivePreview, searchAnchor, conversationId]);
  useLayoutEffect(() => {
    if (!searchAnchor?.messageId || hitToReveal.current !== searchAnchor || drawerOpen) return;
    const target = contentScroll.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(searchAnchor.messageId)}"]`);
    if (target) {
      target.scrollIntoView({ block: 'start' });
      hitToReveal.current = null;
    }
  }, [drawerOpen, messages, searchAnchor]);
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [interactions, setInteractions] = useState<Interaction[]>([]);
  const scope = useRef(0);
  const historyRevision = useRef(0);
  const refreshRef = useRef<(mode?: 'poll' | { replaced: string; runId: string; anchor?: number }) => void>(() => {});
  const pendingSend = useRef<{
    message: string;
    goal?: Record<string, unknown>;
    id: string;
    conversationId: string;
    connectionId: string;
    modelSelection: TurnModelSelection | null;
    attachments: DraftAttachment[];
    settings: RemoteComposerSettings;
  } | null>(null);
  const readWhole = useCallback(async (message: ChatMessage | string, current: () => boolean = () => true) => {
    if (!current() || selectedConversation.current !== conversationId) throw new Error('cancelled');
    const messageId = typeof message === 'string' ? message : message.id;
    const first = typeof message === 'string'
      ? await client.rpc<{content: string; totalChars: number}>('chat.message', {conversationId, messageId, offset: 0})
      : message;
    const parts = [first.content];
    let offset = remoteCharacterCount(first.content);
    while (offset < first.totalChars) {
      if (!current() || selectedConversation.current !== conversationId) throw new Error('cancelled');
      const page = await client.rpc<{content: string}>('chat.message', {conversationId, messageId, offset});
      const count = remoteCharacterCount(page.content);
      if (!count) throw new Error('incomplete_message');
      parts.push(page.content);
      offset += count;
    }
    if (!current() || selectedConversation.current !== conversationId) throw new Error('cancelled');
    return parts.join('');
  }, [client, conversationId]);
  const speak = useCallback(async (message: ChatMessage) => {
    const speech = client.nativeSpeech; if (!speech) return;
    const generation = ++speechGeneration.current;
    const stopping = speakingId === message.id;
    setSpeakingId(stopping ? null : message.id);
    try {
      await speech.stop();
      if (stopping || generation !== speechGeneration.current) return;
      const text = await readWhole(message, () => generation === speechGeneration.current);
      if (generation !== speechGeneration.current) return;
      const spoken = finalAnswerToSpeechText(text);
      if (!spoken) throw new Error('speech_no_match');
      await speech.speak(spoken, locale);
    }
    catch (error) { if (generation === speechGeneration.current) setError(nativeErrorDetail(error)); }
    finally { if (generation === speechGeneration.current) setSpeakingId(null); }
  }, [client, readWhole, locale, speakingId]);
  const errorText = (error: unknown) =>
    setError(nativeErrorDetail(error));
  const list = useCallback(
    async (before: string | null = null) => {
      const generation = ++listGeneration.current;
      const result = await client.rpc<{
        items: Conversation[];
        nextCursor: string | null;
      }>("chat.list", { before });
      if (generation !== listGeneration.current) return;
      setConversations((current) =>
        before
          ? [
              ...current,
              ...result.items.filter(
                (item) => !current.some((old) => old.id === item.id),
              ),
            ]
          : result.items,
      );
      setCursor(result.nextCursor);
    },
    [client],
  );
  useEffect(() => {
    let active = true;
    let revision = 0;
    const refreshConnections = async () => {
      const request = ++revision;
      try {
        const items = await client.rpc<Connection[]>('connections.list');
        if (!active || request !== revision) return;
        setConnections(items);
        if (request > 1) setCatalogRevision(value => value + 1);
      } catch (error) { if (active && request === revision) errorText(error); }
    };
    void Promise.all([refreshConnections(), list()]).catch(errorText).finally(() => {
      if (active) setLoading(false);
    });
    const unsubscribe = client.subscribe(event => {
      if (
        (event.event === 'live:duplex-preference-changed' || event.event === 'connections:changed' ||
          event.event === 'connection:resync') &&
        client.paired.manifest.capabilities?.includes('chat-duplex-v1')
      ) {
        window.dispatchEvent(new Event('nexa:duplex-preference-changed'));
      }
      if (event.event === 'connections:changed') {
        if (event.payload?.defaultChanged && !selectedConversation.current &&
            !draftRef.current.trim() && !attachmentsRef.current.length) storeRoute('', null);
        void refreshConnections();
      }
      if (event.event === 'conversations:changed') {
        listGeneration.current++; archiveGeneration.current++; setArchived([]); setArchivedCursor(null);
        if (event.payload?.ids?.includes(selectedConversation.current) && event.payload?.action !== 'restore') {
          selectConversation(''); pendingSend.current = null;
          localStorage.removeItem(`nexa.remote.chat.${client.paired.manifest.serverId}`);
        }
        if (event.payload?.action === 'remove') {
          for (const id of event.payload.ids ?? []) discardDeletedDraft(id);
        }
        void list().catch(errorText);
      }
    });
    return () => {
      active = false;
      unsubscribe();
    };
  }, [client, list]);
  const consumedInitialDraft = useRef('');
  useEffect(() => {
    if (!initialDraft) consumedInitialDraft.current = '';
    if (initialDraft && consumedInitialDraft.current !== initialDraft) {
      consumedInitialDraft.current = initialDraft;
      setDraft(current => [current, initialDraft].filter(Boolean).join('\n\n'));
      onDraftConsumed();
    }
  }, [initialDraft, onDraftConsumed]);
  useEffect(() => {
    const generation = ++scope.current;
    let stopped = false;
    let syncing = false;
    let syncAgain = false;
    let transition = 0;
    let readNeeded = true;
    let historyLoaded = false;
    let runId: string | null = null;
    let finalId: string | null = null;
    let displayedRetryRevision: string | null = null;
    let status = '';
    let textReplayAttempts = 0;
    const ordering: StreamEventOrderingState = {
      _orderedRunId: null, _lastEventSeq: 0, _pendingRunEvents: new Map(),
    };
    const blocks = new Map<string, { text: string; bytes: number; tail: string; truncated?: boolean; visible?: boolean }>();
    const items = new Map<string, RemoteTimelineItem>();
    const retired = new Set<string>();
    let terminal = false;
    refreshRef.current = () => {};
    setGeneration(undefined); setTimeline([]); setTimelineRunId(null); setRunUserId(null); setRunFinalId(null); setRunStatus('');
    setProgress(''); setGoalNotice(''); bindRun(conversationId, null); setRetrySource(null); setMessages([]); setPendingSteers([]); setDismissedFollowup('');
    setApprovals([]); setInteractions([]); setBeforeOrder(null);
    if (!conversationId) { setSyncingHistory(false); return; }
    if (!archivePreview) localStorage.setItem(`nexa.remote.chat.${client.paired.manifest.serverId}`, conversationId);
    const valid = () => !stopped && scope.current === generation && selectedConversation.current === conversationId;
    // Both live and replay events enter in sequence order. Replacing an
    // existing key retains its original position in the map.
    const frames = new ConversationFrameBatcher(() => {
      if (valid()) setTimeline([...items.values()]);
    });
    const publish = (urgent = false) => {
      if (urgent) frames.flushNow(conversationId);
      else frames.schedule(conversationId);
    };
    const changeRun = (id: string) => {
      if (runId === id) return;
      frames.cancel(conversationId);
      if (runId) retired.add(runId);
      historyRevision.current++;
      setPendingSteers(current => current.filter(item => item.runId === id));
      runId = id; finalId = null; status = ''; textReplayAttempts = 0; terminal = false;
      displayedRetryRevision = null;
      setRetrySource(null);
      setApprovals([]); setInteractions([]);
      runRoute.current = selectedRoute.current;
      ordering._orderedRunId = id; ordering._lastEventSeq = 0; ordering._pendingRunEvents.clear();
      blocks.clear(); items.clear(); readNeeded = true;
      setTimeline([]); setTimelineRunId(id); setRunUserId(null); setRunFinalId(null); setProgress('');
    };
    const updateStatus = (next: string, phase?: string) => {
      const ended = ['completed', 'cancelled', 'failed', 'timed_out'].includes(next);
      if (terminal && !ended) return;
      // A stale phase on a failed legacy run cannot make it wait for a
      // question that is no longer answerable.
      const effective = !ended && (phase === 'paused' || phase === 'awaiting_user_input') ? phase : next;
      if (status !== effective) readNeeded = true;
      status = effective; setRunStatus(effective);
      bindRun(conversationId, ['queued', 'running', 'waiting_approval', 'cancelling'].includes(effective) ? runId : null);
      if (ended && !terminal) {
        terminal = true;
        setApprovals([]); setInteractions([]);
      }
    };
    const anchorOrder = searchAnchor?.id === conversationId ? searchAnchor.messageOrder : null;
    const read = async () => {
      const expectedRun = runId;
      const before = transition;
      const result = await client.rpc<MessagePage>('chat.read', { conversationId,
        ...(anchorOrder != null ? { beforeOrder: anchorOrder + 1 } : {}),
      });
      if (!valid() || runId !== expectedRun || before !== transition) return;
      const firstLoad = !historyLoaded;
      setOpenedChat({ id: conversationId, chat: result.conversation?.id === conversationId ? result.conversation : undefined });
      historyLoaded = true;
      setMessages(current => mergeRemoteHistory(current, result.messages));
      if (firstLoad) {
        setBeforeOrder(result.beforeOrder);
        hitToReveal.current = searchAnchor;
      }
      // Only the canonical message retires this run's live answer. Retry a missing
      // final on the live tail. A search page can end before that message.
      if (status === 'completed' && finalId && anchorOrder == null &&
          !result.messages.some(message => message.id === finalId)) readNeeded = true;
    };
    if (archivePreview) {
      const readArchived = () => {
        setSyncingHistory(true);
        void read().catch(reason => { if (valid()) errorText(reason); })
          .finally(() => { if (valid()) setSyncingHistory(false); });
      };
      refreshRef.current = readArchived;
      readArchived();
      return () => { stopped = true; refreshRef.current = () => {}; };
    }
    let questionRevision = 0;
    const questions = async () => {
      if (!runId || terminal) return;
      const expectedRun = runId;
      const revision = ++questionRevision;
      const [nextApprovals, nextInteractions] = await Promise.allSettled([
        client.approvalsFor?.<Approval[]>(conversationId) ?? client.rpc<Approval[]>('approvals.list'),
        client.rpc<Interaction[]>('interactions.list', { conversationId }),
      ]);
      if (valid() && !terminal && revision === questionRevision && runId === expectedRun) {
        if (nextApprovals.status === 'fulfilled') setApprovals(nextApprovals.value.filter(item => item.runId === runId));
        if (nextInteractions.status === 'fulfilled') setInteractions(nextInteractions.value);
        if (nextApprovals.status === 'rejected' && nextInteractions.status === 'rejected') throw nextInteractions.reason;
      }
    };
    const apply = (event: RunEvent, replaying = false) => {
      let urgent = false;
      if (event.displayKind === 'steering') {
        // The accepted event can race the RPC reply. History owns the full
        // text and its position; the event label can be truncated to 280 chars.
        setPendingSteers(current => {
          const index = current.findIndex(item => {
            if (item.runId !== event.runId) return false;
            const compact = item.message.trim().replace(/\s+/g, ' ');
            return event.label === item.message || event.label === compact ||
              (event.label.endsWith('…') && compact.startsWith(event.label.slice(0, -1)));
          });
          return index < 0 ? current : current.filter((_, position) => position !== index);
        });
        readNeeded = true;
      }
      const payload = (event.payload ?? {}) as Record<string, any>;
      const review = advisorReviewFromEvent(event);
      if (review) {
        const id = `review:${event.runId}:${review.reviewId}`;
        items.set(id, { id, sequence: items.get(id)?.sequence ?? event.eventSeq, kind: 'advisorReview', review });
        setProgress(t(review.receipts.some(advisorPending) ? 'chat.taskPhaseReviewing' : 'chat.taskPhaseWaitingModel'));
        publish();
      } else if (event.visibility === 'user' && event.label) {
        const tool = event.kind.startsWith('tool') ? payload.run : undefined;
        setProgress(isInteractionTool(tool?.toolName) || isRoutineScratchpad(tool?.toolName, tool?.status, tool?.isError)
          || tool?.toolName === 'update_plan' ? '' : event.label);
      }
      if (event.kind === 'usageUpdated' || event.kind === 'done') {
        const metrics = (payload.contextBreakdown ?? payload.usageTotal?.contextBreakdown)?.generation;
        if (runRoute.current === selectedRoute.current && modelTokensPerSecond(metrics) != null) setGeneration(metrics);
      }
      if (event.visibility === 'user' && event.kind.startsWith('tool') && payload.run?.callId) {
        const id = `tool:${payload.run.callId}`;
        const previous = items.get(id);
        items.set(id, { id, kind: 'tool', sequence: previous?.sequence ?? event.eventSeq,
          tool: { ...(previous?.kind === 'tool' ? previous.tool : {}), ...payload.run } });
        publish();
      }
      if ((event.kind === 'outputDelta' || event.kind === 'outputSnapshot') &&
          ['answer', 'thinking'].includes(payload.channel) && typeof payload.blockId === 'string') {
        const id = `${payload.channel}:${payload.blockId}`;
        const previous = blocks.get(id) ?? { text: '', bytes: 0, tail: '', visible: false, truncated: false };
        const delta = typeof payload.delta === 'string' ? payload.delta : '';
        const suffix = event.kind === 'outputSnapshot' ? String(payload.text ?? payload.content ?? '')
          : previous.bytes === payload.offset ? delta
          : recoveredDeltaSuffix(previous.tail, payload.offset, previous.bytes, delta,
            previous.bytes - utf8ByteLength(previous.tail));
        if (suffix !== null) {
          const text = suffix;
          const snapshot = event.kind === 'outputSnapshot';
          const full = !snapshot && previous.truncated && previous.text.length >= LIVE_TEXT_PREFIX_CHARS - 1;
          const combined = snapshot ? text : full ? previous.text : previous.text + text;
          let end = Math.min(combined.length, LIVE_TEXT_PREFIX_CHARS);
          if (end < combined.length && /[\ud800-\udbff]/.test(combined[end - 1])) end--;
          const next = {
            text: combined.slice(0, end),
            bytes: (snapshot ? 0 : previous.bytes) + utf8ByteLength(text),
            tail: replayTail(snapshot ? text : previous.tail + text),
            truncated: combined.length > end || (!snapshot && Boolean(previous.truncated)),
            visible: (!snapshot && !!previous.visible) || /\S/.test(text),
          };
          blocks.set(id, next);
          const priorItem = items.get(id);
          // Continue validating byte offsets beyond the preview without
          // repainting an identical prefix. A snapshot can still replace it.
          if (!full || !priorItem) {
            items.set(id, { id, kind: payload.channel, sequence: priorItem?.sequence ?? event.eventSeq, text: next.text, truncated: next.truncated });
            urgent = !replaying && payload.channel === 'answer' && !previous.visible && next.visible;
            if (!urgent) publish();
          }
        } else if (textReplayAttempts++ === 0) {
          // A byte-offset mismatch needs a full replay; skipping it permanently
          // would make the phone look current while silently dropping text.
          ordering._lastEventSeq = 0;
          ordering._pendingRunEvents.clear();
          blocks.clear(); items.clear();
          syncAgain = true;
        }
      }
      if (event.kind === 'streamReset' && payload.discardSample) {
        blocks.clear();
        for (const [id, item] of items) if (item.kind === 'answer' || item.kind === 'thinking') items.delete(id);
        urgent = !replaying;
        if (!urgent) publish();
      }
      if (event.kind === 'done' || event.kind === 'error') {
        urgent = true;
        if (typeof payload.assistantMessageId === 'string') {
          finalId = payload.assistantMessageId;
          setRunFinalId(finalId);
        }
        const terminalStatus = String(payload.status || event.status || (event.kind === 'done' ? 'completed' : 'failed'));
        updateStatus(terminalStatus);
        readNeeded = true;
        if (terminalStatus === 'cancelled') setError('');
        else if (event.kind === 'error' && typeof payload.message === 'string') setError(payload.message);
        // Stop can settle while a pre-stop resume/read is in flight. Its
        // stale page may lack the prompt ID that joins the persisted partial
        // answer to the live preview. Queue a single fresh replay in that case.
        if (!replaying) { transition++; void sync(); }
        void list().catch(() => {});
      } else if (event.phase === 'paused' || event.phase === 'awaiting_user_input' || event.phase === 'approval') {
        updateStatus(event.phase === 'approval' ? 'waiting_approval' : event.phase);
        if (!replaying && event.phase === 'paused') { transition++; void sync(); }
      } else if (event.kind === 'status' && ['queued', 'running', 'recovering'].includes(event.status ?? '')) updateStatus('running');
      // A replay already reads the current queue once after its final page.
      if (!replaying && ['approvalRequested', 'approvalResolved', 'interactionRequested'].includes(event.kind)) void questions().catch(() => {});
      // Bound presentation independently of the durable history cursor.
      while (items.size > 128) {
        const oldest = items.keys().next().value!;
        items.delete(oldest);
        // A long tool loop can generate thousands of distinct text blocks.
        // Keep the offset for a later continuation without retaining every body.
        const block = blocks.get(oldest);
        if (block) blocks.set(oldest, {bytes: block.bytes, text: '…', tail: '', truncated: true});
      }
      if (urgent) publish(true);
    };
    const receive = (event: RunEvent) => {
      if (!valid() || retired.has(event.runId)) return;
      // A delayed event can belong to an older run we never observed. Let the
      // desktop select the current run instead of reviving whichever arrives.
      if (runId !== event.runId) { void sync(); return; }
      const admission = enqueueStreamRunEvent(ordering, event);
      if (!admission.accepted) return;
      let next: AgentRunEvent | null;
      while ((next = takeNextStreamRunEvent(ordering)) !== null) apply(next);
      if (ordering._pendingRunEvents.size > 256) ordering._pendingRunEvents.clear();
      if (admission.missingRange || syncAgain) void sync();
    };
    const sync = async () => {
      if (!valid()) return;
      if (syncing) { syncAgain = true; return; }
      syncing = true;
      const before = transition;
      const displaySync = !historyLoaded || readNeeded;
      if (displaySync) setSyncingHistory(true);
      try {
        let cursor = ordering._lastEventSeq;
        let highWater: number | undefined;
        let retry: {id:string; revision:string} | null = null;
        for (;;) {
          const requestedRun = runId;
          const page = await client.rpc<RunPage>('chat.resume', {
            conversationId, runId: requestedRun, afterSequence: cursor, durableHighWater: highWater,
          });
          if (!valid() || before !== transition) return;
          if (!page.run) { updateStatus(''); break; }
          if (retired.has(page.run.id)) return;
          if (runId !== page.run.id) changeRun(page.run.id);
          if (requestedRun !== page.run.id) { cursor = 0; highWater = undefined; }
          highWater ??= page.durableHighWater;
          setRunUserId(page.run.userMessageId ?? null);
          retry = page.run.retryable && page.run.retryRevision
            ? {id:page.run.id, revision:page.run.retryRevision} : null;
          if (retry?.revision !== (displayedRetryRevision ?? undefined)) {
            readNeeded = true;
            setRetrySource(null);
          }
          if (page.run.finalMessageId && finalId !== page.run.finalMessageId) {
            finalId = page.run.finalMessageId;
            readNeeded = true;
            setRunFinalId(finalId);
          }
          updateStatus(page.run.status, page.run.phase);
          if (page.run.status === 'cancelled') setError('');
          else if (page.run.errorMessage) setError(page.run.errorMessage);
          // The durable ledger omits ephemeral previews. Only a canonical
          // replay page may advance over those holes; live events stay ordered.
          const through = page.hasMore ? page.nextSequence ?? cursor
            : highWater ?? page.nextSequence ?? Math.max(cursor, ...page.events.map(event => event.eventSeq));
          for (const event of takeAuthoritativeRunEventSuffix(ordering, page.run.id, page.events, {
            includeLivePending: true, authoritativeThroughEventSeq: through,
          })) apply(event, true);
          if (!page.hasMore) break;
          const nextCursor = page.nextSequence;
          if (nextCursor == null || nextCursor <= cursor) throw new Error('Remote history did not advance its cursor');
          cursor = nextCursor;
        }
        const shouldRead = readNeeded;
        readNeeded = false;
        await Promise.all([shouldRead ? read() : Promise.resolve(), questions()]);
        if (valid() && before === transition && (!retry || retry.id === runId) && !readNeeded) {
          displayedRetryRevision = retry?.revision ?? null;
          setRetrySource(current => current?.id === retry?.id && current?.revision === retry?.revision ? current : retry);
        }
      } catch (error) {
        readNeeded = true;
        if (valid() && before === transition && client.state.phase === 'connected') errorText(error);
      } finally {
        syncing = false;
        if (displaySync && valid()) setSyncingHistory(false);
        if (syncAgain && valid()) { syncAgain = false; void sync(); }
      }
    };
    let nextIdleCheck = 0;
    refreshRef.current = mode => {
      if (mode && mode !== 'poll' && runId === mode.replaced) {
        // Retire only after the replacement commits. A delayed read from the
        // old run must not append its partial answer to the fresh transcript.
        if (mode.anchor == null) {
          historyLoaded = false;
          setMessages([]);
          setBeforeOrder(null);
        } else {
          const anchor = mode.anchor;
          setMessages(current => current.filter(message => message.sortOrder <= anchor));
        }
        changeRun(mode.runId);
        updateStatus('queued');
      }
      if (mode === 'poll') {
        if (syncing || client.state.phase !== 'connected' || document.visibilityState === 'hidden') return;
        // The initial read and live events can change the run between heartbeats.
        const settled = !readNeeded && (!runId || terminal || status === 'paused' || status === 'awaiting_user_input');
        if (settled && performance.now() < nextIdleCheck) return;
      } else readNeeded = true;
      nextIdleCheck = performance.now() + 30_000;
      void sync();
    };
    const off = client.subscribe(event => {
      if (event.event === 'agent://run-event' && event.payload.conversationId === conversationId) receive(event.payload.runEvent);
      else if (event.event === 'connection:resync') {
        readNeeded = true;
        void list().catch(() => {}); void sync();
      }
    });
    return () => {
      stopped = true; refreshRef.current = () => {}; off();
      frames.cancel(conversationId);
    };
  }, [archivePreview, client, conversationId, list, searchAnchor]);
  // Keep the event subscription and replay cursor while inspecting the screen.
  // Restart only the missed-event checks and catch up immediately on return.
  useEffect(() => {
    if (inactive || archivePreview || !conversationId) return;
    const foreground = () => {
      if (document.visibilityState !== 'hidden') refreshRef.current();
    };
    document.addEventListener('visibilitychange', foreground);
    window.addEventListener('pageshow', foreground);
    refreshRef.current();
    const timer = setInterval(() => refreshRef.current('poll'), 3000);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', foreground);
      window.removeEventListener('pageshow', foreground);
    };
  }, [archivePreview, client, conversationId, inactive, searchAnchor]);
  async function create(drawer?: HTMLDialogElement | null) {
    if (sendLock.current) return;
    // Release the modal's focus before focusing the composer, within the keyboard-opening tap.
    drawer?.close();
    pendingProjectMove.current = null;
    // A draft is persisted only on its first send. Repeated New taps reuse it.
    if (!conversationId && !draftRef.current.trim() && !attachments.length) { setDrawerOpen(false); composerInput.current?.focus(); return; }
    selectConversation(""); pendingSend.current = null;
    localStorage.removeItem(`nexa.remote.chat.${client.paired.manifest.serverId}`);
    setDrawerOpen(false); composerInput.current?.focus();
  }
  async function listArchived(before: string | null = null) {
    const generation = ++archiveGeneration.current;
    const page = await client.rpc<{ items: Conversation[]; nextCursor: string | null }>('chat.archived', { before });
    if (generation !== archiveGeneration.current) return;
    setArchived(current => before ? [...current, ...page.items.filter(item => !current.some(old => old.id === item.id))] : page.items);
    setArchivedCursor(page.nextCursor);
  }
  async function restoreConversation(id: string) {
    if (managing) return;
    listGeneration.current++; archiveGeneration.current++;
    setRestoringId(id); setManaging(true); setError('');
    try {
      await client.rpc('chat.restore', { conversationId: id });
      if (archivedHit?.id === id && selectedConversation.current === id) {
        selectChatFolder(id);
        selectConversation(id, archivedHit);
      }
      await Promise.all([list(), listArchived()]);
    }
    catch (error) { setRestoringId(null); errorText(error); }
    finally { setManaging(false); }
  }
  async function prepareDeleteArchived() {
    if (managing) return;
    setManaging(true); setError('');
    try {
      const ids = new Set<string>(), cursors = new Set<string>();
      let before: string | null = null;
      do {
        const page: {items: Conversation[]; nextCursor: string | null} = await client.rpc('chat.archived', { before });
        page.items.forEach(item => ids.add(item.id));
        before = page.nextCursor;
        if (before && cursors.has(before)) throw new Error('Archived history did not advance its cursor');
        if (before) cursors.add(before);
      } while (before);
      setDeleteArchivedIds([...ids]);
    } catch (error) { errorText(error); }
    finally { setManaging(false); }
  }
  async function deleteArchived() {
    if (!deleteArchivedIds || managing) return;
    setManaging(true); setError('');
    listGeneration.current++; archiveGeneration.current++;
    let deleted = 0;
    try {
      for (const id of deleteArchivedIds) {
        const count = await client.rpc<number>('chat.deleteArchived', { conversationId: id });
        deleted++;
        if (count > 0 && selectedConversation.current === id) { selectConversation(''); pendingSend.current = null; }
        if (count > 0) discardDeletedDraft(id);
      }
      setDeleteArchivedIds(null);
    } catch (error) { setDeleteArchivedIds(deleteArchivedIds.slice(deleted)); errorText(error); }
    finally { await Promise.all([list(), listArchived()]).catch(errorText); setManaging(false); }
  }
  async function manageConversation() {
    if (!manageTarget || managing) return;
    const { item, action } = manageTarget;
    listGeneration.current++; archiveGeneration.current++;
    setManaging(true);
    setManageTarget({ item, action });
    try {
      const method = action === 'delete' && client.archivedDeletionAvailable
        ? 'chat.deleteArchived' : `chat.${action}`;
      const count = await client.rpc<number>(method, { conversationId: item.id });
      // Archiving is idempotent. A lost first reply can make the retry return
      // zero even though this chat already left the active list.
      if ((action === 'archive' || count > 0) && selectedConversation.current === item.id) {
        selectConversation(""); pendingSend.current = null;
        localStorage.removeItem(`nexa.remote.chat.${client.paired.manifest.serverId}`);
      }
      if (count > 0 && action === 'delete') discardDeletedDraft(item.id);
      setManageTarget(null);
      await Promise.all([list(), archivesOpen && listArchived()]).catch(errorText);
    } catch (error) {
      setManageTarget(current => current?.item.id === item.id && current.action === action
        ? { item, action, error: nativeErrorDetail(error) } : current);
    }
    finally { setManaging(false); }
  }
  async function ensureDuplexConversation(signal: AbortSignal, bind: (id: string) => void) {
    signal.throwIfAborted();
    if (archivePreview) throw new Error(t('live.selectConnection'));
    if (conversationId) return conversationId;
    if (!connectionId) throw new Error(t('live.selectConnection'));
    if (sendLock.current) throw new Error(t('remote.runRunning'));
    if (picker.busy()) throw new Error(t('remote.attachmentPreparing'));
    // A blank draft is about to acquire a durable owner. Do not start an
    // asynchronous attachment write with the old owner during allocation.
    sendLock.current = true;
    setAllocatingVoiceChat(true);
    let allocated: Conversation | undefined;
    try {
      allocated = await client.rpc<Conversation>('chat.create', {connectionId, modelSelection, forDuplex: true});
      signal.throwIfAborted();
      if (projectView?.selectedId) await projectView.move(allocated.id, projectView.selectedId);
      signal.throwIfAborted();
      if (selectedConversation.current !== conversationId) throw new Error(t('remote.runCancelled'));
      bind(allocated.id);
      rememberCreated(allocated);
      selectConversation(allocated.id, undefined, true);
      return allocated.id;
    } catch (error) {
      if (allocated) await client.rpc('chat.discardEmpty', {conversationId: allocated.id}).catch(() => {});
      throw error;
    } finally {
      sendLock.current = false;
      setAllocatingVoiceChat(false);
    }
  }
  async function steer(message: string, runId: string, fromDraft: boolean) {
    const owner = runOwner.current;
    if (selectedConversation.current !== conversationId || owner && (
      owner.conversationId !== conversationId || owner.runId !== runId || pendingStop.current === owner
    )) throw new Error(t('remote.runCancelled'));
    const item = { id: crypto.randomUUID(), runId, message: message.trim() };
    setPendingSteers(current => [...current, item]);
    try {
      await client.rpc('chat.steer', { conversationId, runId, message: item.message });
      if (selectedConversation.current === conversationId && (!owner || owner === runOwner.current)) {
        if (fromDraft) setDraft(current => current === message ? '' : current);
        refreshRef.current();
      }
    } catch (error) {
      setPendingSteers(current => current.filter(entry => entry.id !== item.id));
      throw error;
    }
  }
  async function send(message = draft, duplex?: AbortSignal) {
    duplex?.throwIfAborted();
    if (duplex && (!conversationId || archivePreview || running || !connectionId)) throw new Error(t(running ? 'remote.runRunning' : 'live.selectConnection'));
    if (sendLock.current || dictating || (!duplex && picker.busy()) || (!message.trim() && !attachments.length)) return;
    if (running && (!canSteer || !message.trim() || attachments.length)) return;
    if (!running && !connectionId) return;
    const sourceDraft = message;
    const goalCommand = mobile && !duplex && /^\/goal(?:\s|$)/i.test(message.trim())
      ? portableCommands.find(item => item.name === 'goal') : null;
    if (mobile && !running && !duplex && !goalCommand) {
      const match = /^\/([\w-]+)(?:\s+([\s\S]*))?$/.exec(message.trim());
      const command = match && portableCommands.find(item => item.name === match[1]);
      if (command && match) {
        if (!match[2]?.trim()) { setDraft('/' + command.name + ' '); composerInput.current?.focus(); return; }
        message = resolveSlashCommandSelection(command, match[2]).message;
      }
    }
    const generation = scope.current;
    sendLock.current = true;
    setSending(true);
    setError("");
    try {
      let goal: Record<string, unknown> | undefined;
      if (goalCommand) {
        if (!supportsGoals) throw new Error(t('chat.commandUnavailable'));
        const resolved = resolveSlashCommandSelection(goalCommand, message.trim().slice(5));
        const action = resolved.goalAction;
        if (action === 'usage') { setGoalNotice(goalSummary(null, t)); return; }
        if (action && attachments.length) throw new Error(t('chat.attachmentWhileRunning'));
        if (!action && running) throw new Error(t('chat.goalPauseFirst'));
        if (action || resolved.artifact.status === 'resume') {
          const query = (action: string, goalId?: string) => client.rpc<{goal: GoalSnapshot | null}>(
            'chat.goal', { conversationId, action, goalId },
          );
          const current = conversationId ? (await query('status')).goal : null;
          if (scope.current !== generation) return;
          if (action || !current) {
            const update = action && action !== 'status' && current;
            const next = update ? (await query(action, current.id)).goal : current;
            if (scope.current !== generation) return;
            if (update && activeRunId && current.status === 'active') await stopRun();
            if (scope.current !== generation) return;
            setGoalNotice(update && action === 'clear' ? t('chat.goalCleared') : goalSummary(next, t));
            if (action) setDraft(value => value === sourceDraft ? '' : value);
            return;
          }
          goal = { status: 'resume', goalId: current.id, continuationLimit: resolved.artifact.continuationLimit };
        } else {
          message = resolved.displayMessage!;
          goal = { status: 'active', continuationLimit: resolved.artifact.continuationLimit };
        }
      }
      if (activeRunId) {
        if (runOwner.current !== activeRun) return;
        await steer(message, activeRunId, true);
        return;
      }
      let id = conversationId;
      let owner = conversationId;
      if (!id) {
        const projectId = projectView?.selectedId;
        const conversation = await client.rpc<Conversation>("chat.create", {
          connectionId,
          modelSelection,
        });
        id = conversation.id;
        if (projectId) pendingProjectMove.current = { conversationId: id, projectId };
        if (
          scope.current === generation &&
          selectedConversation.current === conversationId
        ) {
          selectConversation(id, undefined, true);
          owner = id;
        }
        rememberCreated(conversation);
      }
      // The chat now has a durable ID. On a failed move, a second send
      // retries the same association rather than creating a second chat.
      const destination = pendingProjectMove.current;
      if (destination?.conversationId === id) {
        if (projectView && !projectView.memberships[id] && projectView.projects.some(project => project.id === destination.projectId)) {
          await projectView.move(id, destination.projectId);
        }
        pendingProjectMove.current = null;
      }
      const previous = duplex ? null : pendingSend.current;
      const request =
        previous &&
        previous.message === message &&
        JSON.stringify(previous.goal) === JSON.stringify(goal) &&
        previous.conversationId === id &&
        previous.connectionId === connectionId &&
        previous.attachments === attachments && previous.settings === composerSettings &&
        JSON.stringify(previous.modelSelection) === JSON.stringify(modelSelection)
          ? previous
          : {
              message,
              goal,
              id: crypto.randomUUID(),
              conversationId: id,
              connectionId,
              modelSelection,
              attachments: duplex ? [] : attachments,
              settings: composerSettings,
            };
      if (!duplex) pendingSend.current = request;
      const encodedAttachments = await encodeDraftAttachments(request.attachments);
      duplex?.throwIfAborted();
      if (duplex && selectedConversation.current !== id) throw new Error(t('remote.runCancelled'));
      const launch = await client.rpc<{ runId: string }>("chat.start", {
        conversationId: id,
        connectionId,
        message: request.message,
        goal: request.goal,
        idempotencyKey: request.id,
        modelSelection: request.modelSelection,
        attachments: encodedAttachments,
        ...request.settings,
      });
      if (pendingSend.current === request) pendingSend.current = null;
      if (selectedConversation.current === id) {
        setSelectedHit(null); followOutput.current = true;
        if (runOwner.current?.conversationId !== id) bindRun(id, launch.runId);
        refreshRef.current();
      }
      if (duplex) return { runId: launch.runId, conversationId: id };
      if (picker.selection) picker.dismiss();
      const active = draftOwner.current === owner;
      const parked = storedDrafts.current.get(owner);
      const currentFiles = active ? attachmentsRef.current : parked?.attachments ?? [];
      const kept = currentFiles.filter(file => !request.attachments.includes(file));
      for (const file of currentFiles) if (!kept.includes(file)) file.dispose();
      if (active) {
        setDraft(current => current === sourceDraft ? "" : current);
        attachmentsRef.current = kept;
        setAttachments(kept);
      } else if (parked) {
        const text = parked.text === sourceDraft ? '' : parked.text;
        if (text || kept.length) storedDrafts.current.set(owner, {text, attachments: kept});
        else storedDrafts.current.delete(owner);
      }
    } catch (error) {
      if (duplex) throw error;
      if (!activeRunId || runOwner.current === activeRun) errorText(error);
    } finally {
      sendLock.current = false;
      setSending(false);
    }
  }
  const [voiceTurn, setVoiceTurn] = useState<{
    runId: string; previousRunId: string | null; conversationId: string; signal: AbortSignal;
    settle: (result: string | Promise<string>) => void;
  } | null>(null);
  useEffect(() => {
    if (!voiceTurn || voiceTurn.signal.aborted || voiceTurn.conversationId !== conversationId) return;
    if (voiceTurn.runId !== timelineRunId) {
      if (timelineRunId && timelineRunId !== voiceTurn.previousRunId) voiceTurn.settle(t('remote.runCancelled'));
      return;
    }
    if (runStatus === 'completed') {
      if (runFinalId) {
        const answer = messages.find(message => message.id === runFinalId) ?? runFinalId;
        voiceTurn.settle(readWhole(answer, () => !voiceTurn.signal.aborted));
      }
    } else if (['cancelled', 'failed', 'timed_out', 'paused', 'awaiting_user_input'].includes(runStatus)) {
      const label = runStatus === 'cancelled' ? 'remote.runCancelled' : runStatus === 'paused' ? 'remote.runPaused'
        : runStatus === 'awaiting_user_input' ? 'remote.runWaitingInput' : 'remote.runFailed';
      voiceTurn.settle(t(label));
    }
  }, [conversationId, timelineRunId, runStatus, runFinalId, messages, voiceTurn, readWhole, t]);
  async function delegateVoice(prompt: string, signal: AbortSignal) {
    signal.throwIfAborted();
    const pending = voiceLaunch.current;
    if (running || pending?.conversationId === conversationId) {
      const runId = pending?.conversationId === conversationId ? (await pending.handle)?.runId : activeRunId;
      signal.throwIfAborted();
      if (selectedConversation.current !== conversationId || !runId || runStatus === 'cancelling' ||
          !client.paired.manifest.capabilities?.includes('chat-steering-v1')) throw new Error(t('remote.runRunning'));
      await steer(prompt, runId, false);
      return t('chat.subagentInputQueued');
    }
    const current = {conversationId, handle: send(prompt, signal)};
    voiceLaunch.current = current;
    try {
      const launch = await current.handle;
      signal.throwIfAborted();
      if (!launch?.runId || selectedConversation.current !== launch.conversationId) throw new Error(t('remote.runFailed'));
      return await waitForVoiceTurn(launch, signal);
    } finally {
      if (voiceLaunch.current === current) voiceLaunch.current = null;
    }
  }
  function waitForVoiceTurn(launch: {runId: string; conversationId: string}, signal: AbortSignal) {
    return new Promise<string>((resolve, reject) => {
      const finish = () => {
        signal.removeEventListener('abort', abort);
        setVoiceTurn(current => current?.runId === launch.runId ? null : current);
      };
      const abort = () => { finish(); reject(signal.reason); };
      signal.addEventListener('abort', abort, {once: true});
      setVoiceTurn({...launch, previousRunId: timelineRunId, signal, settle: result => { finish(); resolve(result); }});
    });
  }
  async function act(method: string, params: unknown) {
    const generation = scope.current;
    const current = () => generation === scope.current && selectedConversation.current === conversationId;
    setError("");
    try {
      await client.rpc(method, params);
      if (current()) refreshRef.current();
    } catch (error) {
      if (current()) errorText(error);
    }
  }
  async function stopRun() {
    // The working turn owns this button, even when Send is busy delivering
    // a correction. A delayed response cannot clear the next run's draft.
    if (!activeRun || !activeRunId || runOwner.current !== activeRun || selectedConversation.current !== conversationId
      || stoppingRun || pendingStop.current === activeRun) return;
    pendingStop.current = activeRun;
    setStopping(activeRun);
    setError('');
    const current = () => runOwner.current === activeRun && selectedConversation.current === conversationId;
    try {
      await client.rpc('chat.stop', {
        conversationId,
        ...(client.paired.manifest.capabilities?.includes('chat-stop-run-v1') ? {runId:activeRunId} : {}),
      });
    } catch (error) {
      if (current()) errorText(error);
    } finally {
      if (pendingStop.current === activeRun) {
        pendingStop.current = null;
        setStopping(null);
      }
      if (current()) refreshRef.current();
    }
  }
  async function launchSavedTurn(method: 'chat.retry' | 'chat.continue', runId: string) {
    if (sendLock.current || running || selectedConversation.current !== conversationId) return;
    if (method === 'chat.retry' && retrySource?.id !== runId) return;
    const generation = scope.current;
    const valid = () => scope.current === generation && selectedConversation.current === conversationId;
    sendLock.current = true;
    setSending(true);
    setError('');
    try {
      const launch = await client.rpc<{runId: string}>(method, {
        conversationId, runId, ...localTurnLimits,
        ...(method === 'chat.retry' && {retryRevision:retrySource?.revision, planOnly:executionMode === 'plan'}),
      });
      if (valid()) {
        followOutput.current = true;
        pendingSend.current = null;
        refreshRef.current(method === 'chat.retry' ? {
          replaced: runId, runId: launch.runId, anchor: messages.find(message => message.id === runUserId)?.sortOrder,
        } : undefined);
      }
    } catch (error) {
      // An acknowledgement can be lost after the host committed a new tail.
      if (valid()) { errorText(error); refreshRef.current(); }
    } finally {
      sendLock.current = false;
      setSending(false);
    }
  }
  async function older() {
    const generation = scope.current;
    const revision = historyRevision.current;
    const valid = () =>
      scope.current === generation &&
      historyRevision.current === revision &&
      selectedConversation.current === conversationId;
    try {
      const page = await client.rpc<MessagePage>("chat.read", {
        conversationId,
        beforeOrder,
      });
      if (!valid()) return;
      setMessages((current) => {
        const ids = new Set(current.map((message) => message.id));
        return [
          ...page.messages.filter((message) => !ids.has(message.id)),
          ...current,
        ];
      });
      setBeforeOrder((current) =>
        current === beforeOrder ? page.beforeOrder : current,
      );
    } catch (error) {
      if (valid()) errorText(error);
    }
  }
  const more = useCallback(async (message: ChatMessage, channel: 'content' | 'thinking' = 'content') => {
    const generation = scope.current;
    const valid = () =>
      scope.current === generation &&
      selectedConversation.current === conversationId;
    try {
      const page = await client.rpc<{ content: string; totalChars: number }>(
        "chat.message",
        {
          conversationId,
          messageId: message.id,
          offset: remoteCharacterCount(message[channel] ?? ''),
          ...(channel === 'thinking' ? { channel } : {}),
        },
      );
      if (!valid()) return;
      setMessages((current) =>
        current.map((item) =>
          item.id === message.id && item[channel] === message[channel]
            ? { ...item, [channel]: (item[channel] ?? '') + page.content }
            : item,
        ),
      );
    } catch (error) {
      if (valid()) setError(nativeErrorDetail(error));
    }
  }, [client, conversationId]);
  const lastMessage = messages[messages.length - 1];
  const transcriptTimeline = useMemo(() => {
    if (searchAnchor || archivePreview) return [];
    // A stop or restart can persist the reply before the turn records its final
    // ID. Retire only a lone replay prefix, leaving the run and its cursor intact.
    if (!timelineRunId || !runUserId || runFinalId || !['paused', 'cancelled', 'failed', 'error', 'timed_out'].includes(runStatus)) return timeline;
    const [preview] = timeline;
    if (timeline.length !== 1 || preview.kind !== 'answer' || preview.truncated || !preview.text) return timeline;
    if (lastMessage?.role !== 'assistant' || lastMessage.intermediate || lastMessage.toolCalls?.length
      || !lastMessage.content.startsWith(preview.text) || remoteCharacterCount(lastMessage.content) !== lastMessage.totalChars) return timeline;
    // Only steering or question responses may separate the saved answer from
    // its original prompt. A missing prompt or another model step is ambiguous.
    for (let index = messages.length - 2; index >= 0; index--) {
      const message = messages[index];
      if (message.role !== 'user') break;
      if (!message.continuesTurn) return message.id === runUserId ? [] : timeline;
    }
    return timeline;
  }, [archivePreview, lastMessage, messages, runFinalId, runStatus, runUserId, searchAnchor, timeline, timelineRunId]);
  const suggestions = useMemo(() => {
    if (running || (runStatus && runStatus !== 'completed') || lastMessage?.role !== 'assistant' ||
      lastMessage.intermediate || !lastMessage.content.trim() || (finalMessageId && lastMessage.id !== finalMessageId)) return null;
    const defaults = defaultFollowupSuggestions(t);
    // A page can end inside an example fence. Only its complete Markdown
    // document can authorize model-supplied options; offer local choices now.
    if (remoteCharacterCount(lastMessage.content) < lastMessage.totalChars) {
      // The first history page is bounded, but live/durable replay often
      // already owns the entire final block. Parse it only when both agree.
      const last = timeline[timeline.length - 1];
      const replay = completeReplayText(lastMessage.content, lastMessage.totalChars, last?.kind === 'answer' ? last.text : undefined);
      if (replay) {
        return latestFollowupSuggestions([{...lastMessage, content:replay}], defaults);
      }
      return { key: lastMessage.id, items: defaults };
    }
    return latestFollowupSuggestions([lastMessage], defaults);
  }, [running, runStatus, lastMessage, finalMessageId, timeline, t]);
  const followups = !sending && !dictating && !draft && !attachments.length && !preparing && suggestions?.key !== dismissedFollowup ? suggestions : null;
  const ghostPrompt = followups?.items[0]?.prompt;
  const selectedProvider = selectedConnection?.provider;
  const modelRefinement = client.paired.manifest.capabilities?.includes('chat-refine-v1') && (!selectedProvider || !findProviderPreset({provider:selectedProvider})?.runtime);
  const draftProject = !conversationId && projectView?.projects.find(project => project.id === projectView.selectedId);
  const approvalPicker = <label className="mobile-approval-chip" data-mode={composerSettings.toolApprovalMode ?? 'ask'} title={t('settings.toolApproval')}>
    {composerSettings.toolApprovalMode === 'allow_all' ? <ShieldCheck size={17}/> : <Shield size={17}/>}
    <span>{t('settings.toolApproval')}</span>
    <select aria-label={t('settings.toolApproval')} value={composerSettings.toolApprovalMode ?? 'ask'} disabled={sending || running}
      onChange={event => setComposerSettings(current => ({ ...current, toolApprovalMode: event.target.value as RemoteComposerSettings['toolApprovalMode'] }))}>
      <option value="ask">{t('settings.toolApprovalAsk')}</option>
      <option value="allow_all">{t('settings.toolApprovalAllowAll')}</option>
      <option value="deny_all">{t('settings.toolApprovalDenyAll')}</option>
    </select>
  </label>;
  const providerControls = <>
      {defaultConnection && <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 text-xs">
        <button type="button" className="flex min-h-11 min-w-0 flex-1 flex-col justify-center text-left text-accent disabled:text-text-secondary"
          disabled={sending || savingDefault || usingDefault} onClick={() => chooseRoute(defaultConnection.id, null)}>
          <span>{t('settings.defaultModel')}</span>
          <span className="w-full truncate">{defaultConnection.name} · {defaultConnection.model}</span>
        </button>
        {mobile?.setPhoneDefault && !usingDefault && selectedConnection && <button type="button"
          className="min-h-11 rounded-xl bg-surface-1 px-3 text-accent"
          disabled={sending || savingDefault || !modelSelection?.model.trim()} onClick={() => void makeDefault()}>
          {savingDefault ? <Loader2 size={16} className="animate-spin"/> : t('settings.setDefault')}
        </button>}
      </div>}
      {defaultError && <div className="mobile-error" role="alert"><NativeError detail={defaultError}/></div>}
      {connections.length > 0 && (mobile ? (
        <NexaCombobox ariaLabel={t('remote.providerConnection')} className={remoteField} value={connectionId} disabled={sending || savingDefault}
          placeholder={t('remote.providerConnection')}
          onValueChange={id => chooseRoute(id, null)}
          options={connections.map(item => ({
            value: item.id, label: item.name, description: item.isDefault ? t('settings.providerDefaultSummary', { name: item.model }) : item.model, badge: <ProviderIcon {...iconRoute(item)} size="sm"/>,
          }))}
          searchPlaceholder={t('settings.modelSearchPlaceholder')} emptyLabel={t('settings.modelSearchNoResults')}/>
      ) : (
        <div className="flex min-w-0 items-center gap-1.5">
          {selectedConnection && <ProviderIcon {...iconRoute(selectedConnection)} size="sm"/>}
          <select aria-label={t('remote.providerConnection')} className={`${remoteField} min-w-0`} value={connectionId} disabled={sending}
            onChange={event => chooseRoute(event.target.value, null)}>
            {!connectionId && <option value="">{t('remote.providerConnection')}</option>}
            {connections.map(item => <option key={item.id} value={item.id}>{item.name} · {item.model}</option>)}
          </select>
        </div>
      ))}
      {client.modelPickerAvailable !== false && <ConnectionModelPicker key={JSON.stringify([connectionId,catalogRevision])} connectionId={connectionId} externalAgent={selectedConnection?.externalAgent} {...(selectedConnection ? iconRoute(selectedConnection) : {})} defaultModel={selectedConnection?.model || ''}
        value={modelSelection} onChange={selection => chooseRoute(connectionId, selection)} load={client.models} label={t(mobile ? 'settings.model' : 'remote.model')} disabled={sending || savingDefault || !connectionId} allowServiceTiers />}
    </>;
  const conversationControls = <>
      <div className="flex gap-2">
        <select
          aria-label={t("remote.conversation")}
          className={`${remoteField} min-w-0 flex-1`}
          value={conversationId}
          onChange={(event) => {
            selectConversation(event.target.value);
            pendingSend.current = null;
          }}
        >
          <option value="">{t("remote.newChat")}</option>
          {conversationId && !conversations.some(item => item.id === conversationId) &&
            <option value={conversationId}>{chat?.title || selectedHit?.title || t('remote.conversation')}</option>}
          {conversations.map((item) => (
            <option key={item.id} value={item.id}>
              {item.title || t('remote.newChat')}
            </option>
          ))}
        </select>
        <button
          className={remoteButton}
          aria-label={t("remote.newChat")}
          onClick={() => void create()}
          disabled={sending || !connections.length}
        >
          <Plus size={18} />
        </button>
      </div>
      {cursor && (
        <button
          className={remoteButton}
          onClick={() => void list(cursor).catch(errorText)}
        >
          {t("remote.moreChats")}
        </button>
      )}
    </>;
  const projectHistory = <MobileProjectHistory projects={projectView} conversations={drawerConversations} activeId={conversationId}
          archiveId={manageTarget?.action === 'archive' ? manageTarget.item.id : undefined}
          onArchive={client.conversationManagementAvailable ? item => setManageTarget({ item, action:'archive' }) : undefined}
          onOpen={item => { selectConversation(item.id); pendingSend.current = null; followOutput.current = true; setDrawerOpen(false); }}
          hasMore={!!cursor} onMore={() => void list(cursor).catch(errorText)}/>;
  const history = mobile ? projectHistory : conversationControls;
  const newDrawerChat = <button className="mobile-drawer-new" disabled={sending || !connections.length}
          onClick={event => void create(event.currentTarget.closest('dialog'))}><SquarePen size={18}/>{t('remote.newChat')}</button>;
  const historySearchAvailable = client.paired.manifest.capabilities?.includes('chat-search-v1');
  const searchableHistory = historySearchAvailable
    ? <ConversationHistorySearch leadingAction={mobile ? newDrawerChat : undefined} find={findHistory} onPick={hit => {
        selectChatFolder(hit.id);
        selectConversation(hit.id, hit);
        pendingSend.current = null;
        followOutput.current = hit.messageOrder == null;
        setDrawerOpen(false);
      }}>{history}</ConversationHistorySearch> : history;
  function openArchivedHit(hit: HistoryHit) {
    selectedConversation.current = hit.id;
    followOutput.current = hit.messageOrder == null;
    setError(''); setArchivedHit(hit); setDrawerOpen(false);
  }
  const archiveList = drawerOpen && archivesOpen && <>
    <nav className="mobile-history mobile-archive-history"><AnimatePresence initial={false} custom={restoringId}>{archived.map(item => {
      const title = item.title || t('remote.newChat');
      return <MobileConversationRow key={item.id} id={item.id} title={title} disabled={managing}
        restoring={restoringId === item.id && managing} preview={manageTarget?.item.id === item.id && manageTarget.action === 'delete'}
        onRestore={() => void restoreConversation(item.id)}
        onDelete={client.archivedDeletionAvailable ? () => { setRestoringId(null); setManageTarget({ item, action: 'delete' }); } : undefined}>
        <button className="min-w-0 flex-1 truncate text-start" disabled={managing}
          onClick={() => openArchivedHit({ id: item.id, title, messageId: null, messageOrder: null, snippet: null })}>{title}</button>
      </MobileConversationRow>;
    })}</AnimatePresence></nav>
    {archivedCursor && <button onClick={() => void listArchived(archivedCursor).catch(errorText)}>{t('remote.moreChats')}</button>}
  </>;
  const transcript = <>
    {mobile && awayFromTail && !searchAnchor && <button className="mobile-jump-latest" aria-label={t('chat.scrollToBottom')} onClick={() => {
      const view = contentScroll.current;
      if (view) view.scrollTop = view.scrollHeight;
    }}>↓</button>}
    {searchAnchor && <button type="button" className={remoteButton} onClick={() => {
      followOutput.current = true;
      const latest = { ...searchAnchor, messageOrder: null, messageId: null };
      if (archivePreview) setArchivedHit(latest); else setSelectedHit(latest);
    }}>{t('chat.scrollToBottom')}</button>}
    {beforeOrder !== null && <button className={remoteButton} onClick={() => void older()}>{t('remote.older')}</button>}
    <div ref={transcriptContent} className="remote-transcript" aria-live="polite" aria-busy={syncingHistory}>
      {!inactive && !drawerOpen && !searchAnchor && !archivePreview && (nativeChat || touchLayout) &&
        <RemoteTurnNavigator messages={messages} content={transcriptContent} scroll={contentScroll}
          native={nativeChat} onSelect={jumpToTurn}/>}
      <RemoteTranscript readWhole={readWhole}
        onRetry={hostRetry || running || sending || preparing || archivePreview || searchAnchor || !connectionId || !!draft || attachments.length ? undefined : text => void send(text)}
        onReuse={archivePreview || running ? undefined : reuseMessage}
        messages={messages} pinnedPromptId={turnJump} focusMessageId={searchAnchor?.messageId} timeline={transcriptTimeline}
        running={!archivePreview && !searchAnchor && running} finalMessageId={searchAnchor || archivePreview ? null : finalMessageId}
        runUserId={searchAnchor || archivePreview ? null : runUserId} runId={timelineRunId} answerRef={markReplyRead ? setRenderedReply : undefined}
        more={more} speak={client.nativeSpeech && !duplexActive ? speak : undefined} speakingId={speakingId} loadAttachment={loadAttachment}/>
    </div>
  </>;
  const errorNotice = client.nativeSpeech ? <NativeError detail={error}/> : error;
  if (archivedHit && mobile) return <main className="native-chat" data-testid="remote-chat">
    <header className="native-chat-header">
      <button className="mobile-icon-button" aria-label={t('chat.backToConversations')} onClick={() => {
        selectedConversation.current = activeConversationId;
        setArchivedHit(null); setError(''); setDrawerOpen(true);
      }}><ArrowLeft size={20} /></button>
      <div className="native-chat-heading truncate">{archivedHit.title || t('chat.archivedConversations')}</div>
      <button className={`${remoteButton} shrink-0`} disabled={managing} onClick={() => void restoreConversation(archivedHit.id)}>{t('chat.restoreConversation')}</button>
    </header>
    <div ref={contentScroll} className="native-chat-content">
      {error && <div role="alert" className="mobile-error">{errorNotice} <button onClick={() => { setError(''); refreshRef.current(); }}>{t('common.retry')}</button></div>}
      {opened ? transcript : syncingHistory && <Loader2 className="mx-auto animate-spin text-accent" />}
    </div>
    <p className="native-chat-caption">{t('chat.restoreToContinue')}</p>
  </main>;
  return (
    <main
      className={mobile ? "native-chat" : "mx-auto flex w-full max-w-3xl flex-1 flex-col gap-5 p-4 pb-8"}
      data-testid="remote-chat"
    >
      {mobile?.fastControl?.open && <MobileFastPanel key={JSON.stringify([serverId,client.paired.device.id,mobile.fastControl.destinations?.selected,connectionId,generationModel])}
        client={client} target={mobile.fastControl} connectionId={connectionId} modelSelection={modelSelection}
        model={generationModel} micBusy={dictating || duplexActive || !!inactive}
        approvalMode={composerSettings.toolApprovalMode} settings={mobile.onComputerUse} configure={mobile.onConfigure}/>}
      {mobile ? <><MobileChatHeader center={mobile.heading} onMenu={() => setDrawerOpen(true)} onNew={() => void create()} disabled={sending || !connections.length}/>
        {conversationId && client.paired.device.capabilities?.includes('portable-workspace-v1') && client.paired.manifest.capabilities?.includes('portable-workspace-v1') && <PairedChatScope key={conversationId} client={client} id={conversationId} onPin={pinned=>setConversations(items=>items.map(item=>item.id===conversationId?{...item,pinned}:item))}/>}
        <MobileDialog open={drawerOpen} side title={t('remote.conversation')} onClose={() => setDrawerOpen(false)}>{!historySearchAvailable && newDrawerChat}
        {hasFleet && <button type="button" className="mobile-drawer-new" onClick={() => { setDrawerOpen(false); setFleetOpen(true); }}>{t('workflows.orchestrator')}</button>}
        {searchableHistory}
        {client.conversationManagementAvailable && <>
          <div className="mobile-archive-heading">
            <button className="mobile-add-connection" aria-expanded={archivesOpen} onClick={() => {
              setArchivesOpen(!archivesOpen);
              if (!archivesOpen) void listArchived().catch(errorText);
            }}>{t('chat.archivedConversations')}</button>
            {archivesOpen && client.archivedDeletionAvailable && archived.length > 0 &&
              <button className="mobile-icon-button" disabled={managing} aria-label={t('chat.deleteAll')} title={t('chat.deleteAll')} onClick={() => void prepareDeleteArchived()}><Trash2 size={17}/></button>}
          </div>
          {archivesOpen && <>{error && <div role="alert" className="mobile-error">{errorNotice}</div>}
            {client.paired.manifest.capabilities?.includes('chat-archive-search-v1') ?
              <ConversationHistorySearch archived find={findArchivedHistory} onPick={openArchivedHit}>{archiveList}</ConversationHistorySearch> : archiveList}
          </>}
        </>}
        <div className="mobile-drawer-tools">{client.paired.manifest.capabilities?.includes('chat-tasks-v1') && <button className="mobile-drawer-new" onClick={() => { setDrawerOpen(false); setTasksOpen(true); }}><ClipboardList size={17}/>{t('taskCenter.title')}</button>}
        {onObserve && liveTransport?.phoneMeetings && <button className="mobile-drawer-new" onClick={() => { setDrawerOpen(false); onObserve('meeting'); }}><Radio size={17}/>{t('live.meeting')}</button>}
        <button className="mobile-drawer-new" onClick={() => { setDrawerOpen(false); setMeetingOpen(true); }}><Mic size={17}/>{t('remote.meetingNotes')}</button>
        {client.paired.manifest.capabilities?.includes('chat-schedules-v1') && <button className="mobile-drawer-new" onClick={() => { setDrawerOpen(false); setSchedulesOpen(true); }}><CalendarClock size={17}/>{t('chat.scheduledTasks')}</button>}
        </div><div className="mobile-drawer-footer" onClick={() => setDrawerOpen(false)}>{mobile.drawerFooter}</div></MobileDialog>
        {(tasksOpen || todayOpen) && <MobileTasks client={client} scheduledToday={todayOpen} onClose={() => {setTasksOpen(false); setTodayOpen(false);}} onOpen={id => {
          setTasksOpen(false); setTodayOpen(false); selectConversation(id); pendingSend.current = null; followOutput.current = true;
        }}/>}
        <MobileMeeting key={JSON.stringify([client.paired.manifest.serverId,conversationId])} draftKey={JSON.stringify([client.paired.manifest.serverId,conversationId])} saveCapture={mobile.saveCapture} readCapturePhoto={mobile.readCapturePhoto} open={meetingOpen} speech={client.nativeSpeech} onClose={() => setMeetingOpen(false)} canInsert={!archivePreview && !sending}
          onInsert={(text, photos) => {
            if (draftOwner.current !== conversationId || selectedConversation.current !== conversationId) return t('nativeError.refresh');
            if (photos.length) {
              if (picker.busy()) return t('remote.attachmentPreparing');
              if (client.composerOptionsAvailable === false) return t('remote.attachmentUnsupported', {name: photos[0].originalName});
              if (!remoteAttachmentsFit([...attachmentsRef.current, ...photos])) return t('remote.attachmentLimit');
              const blobs = photos.map(photo => blobFromBase64(photo.base64Data, photo.mediaType));
              updateDraftFiles([...attachmentsRef.current, ...photos.map((photo, i) =>
                new DraftAttachment(blobs[i], photo.originalName, photo.mediaType))]);
              setOptionsOpen(false);
            }
            setDraft(current => [current, text].filter(Boolean).join('\n\n'));
          }}/>
        {schedulesOpen && <MobileSchedules client={client} conversationId={conversationId} onClose={()=>setSchedulesOpen(false)} ensureChat={async () => {
          const item = await client.rpc<Conversation>('chat.create', {connectionId,modelSelection});
          rememberCreated(item); selectConversation(item.id);
          if (projectView?.selectedId) await projectView.move(item.id, projectView.selectedId);
          return item.id;
        }}/>}
        <MobileDialog open={!!manageTarget} title={t(manageTarget?.action === 'archive' ? 'chat.archive' : 'common.delete')}
          onClose={() => { if (!managing) setManageTarget(null); }}>
          {manageTarget?.error && <div role="alert" className="mobile-error">
            {client.nativeSpeech ? <NativeError detail={manageTarget.error}/> : manageTarget.error}
          </div>}
          <p>{manageTarget?.item.title || t('remote.newChat')}</p>
          <p className="mobile-section-hint">{t(manageTarget?.action === 'archive' ? 'remote.archiveChatHint' : 'remote.deleteChatHint')}</p>
          <div className="mobile-confirm-actions">
            <button disabled={managing} onClick={() => setManageTarget(null)}>{t('common.cancel')}</button>
            <button className="mobile-primary" disabled={managing} onClick={() => void manageConversation()}>
              {t(manageTarget?.action === 'archive' ? 'chat.archive' : 'common.delete')}
            </button>
          </div>
        </MobileDialog>
        <MobileDialog open={deleteArchivedIds !== null} title={t('chat.deleteAll')} onClose={() => { if (!managing) setDeleteArchivedIds(null); }}><p>{t('chat.archivedConversations')}</p><p className="mobile-section-hint">{t('chat.deleteAllConfirmDesc', { count: deleteArchivedIds?.length ?? 0 })}</p>{error && <div role="alert" className="mobile-error">{errorNotice}</div>}<div className="mobile-confirm-actions"><button disabled={managing} onClick={() => setDeleteArchivedIds(null)}>{t('common.cancel')}</button><button className="mobile-primary" disabled={managing || !deleteArchivedIds?.length} onClick={() => void deleteArchived()}>{t('chat.deleteAll')}</button></div></MobileDialog>
        <MobileDialog open={modelOpen} title={t('remote.model')} onClose={() => setModelOpen(false)}><div className="mobile-model-controls">{providerControls}</div></MobileDialog>
        <MobileDialog open={!!goalNotice} title={t('chat.goalStatusTitle')} onClose={() => setGoalNotice('')}>
          <p style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{goalNotice}</p>
        </MobileDialog>
      </> : <>{searchableHistory}{providerControls}</>}
      {conversationId && hasFleet && <MobileFleet key={conversationId} open={fleetOpen} setOpen={setFleetOpen}
        controls={mobile && client.extendedModesAvailable !== false && <RemoteCollaborationOptions settings={composerSettings} disabled={sending || running} onSettings={setComposerSettings}/>}
        client={client} conversationId={conversationId} revision={[timelineRunId, runStatus, messages.length].join(':')} onChat={id => selectConversation(id)}
        requests={[...approvals.map(item => ({ id: item.request.id, title: item.request.toolName })), ...interactions.map(item => ({ id: item.interactionId, title: item.title }))]}/>}
      <div ref={contentScroll} className={mobile ? 'native-chat-content' : 'contents'} onScroll={mobile ? event => { const view = event.currentTarget; const gap = view.scrollHeight - view.scrollTop - view.clientHeight; followOutput.current = gap < 80; setAwayFromTail(gap > view.clientHeight); } : undefined}>
      {error && (
        <div
          role="alert"
          className="rounded-xl border border-danger/30 bg-danger/5 p-3 text-sm text-danger"
        >
          {errorNotice}
        </div>
      )}
      {loading && <Loader2 className="mx-auto animate-spin text-accent" />}
      {transcript}
      {runStatus && (
        <div role="status" data-testid="remote-run-status" className="remote-run-status">
          {running && (control ? <span className="inline-flex shrink-0 text-accent" title={t('settings.computerUse')}>
            <ComputerUseGlyph size={16}/>
          </span> : <Loader2 size={14} className="shrink-0 animate-spin text-accent" />)}
          <span className="font-medium">{
            stoppingRun ? t('chat.taskRunCancelling')
              : runStatus === 'completed' ? t('remote.runCompleted')
              : runStatus === 'cancelled' ? t('remote.runCancelled')
                : ['failed', 'timed_out'].includes(runStatus) ? t('remote.runFailed')
                  : runStatus === 'paused' ? t('remote.runPaused')
                    : ['awaiting_user_input', 'waiting_input'].includes(runStatus) ? t('remote.runWaitingInput')
                      : runStatus === 'waiting_approval' ? t('remote.runWaitingApproval')
                        : t('remote.runRunning')
          }</span>
          {generationTps != null && <span data-testid="chat-generation-tps-summary" className="shrink-0 text-xs tabular-nums" title={`${t(generation?.externalTurn ? 'chat.externalTurnSpeed' : 'chat.generationSpeed')}: ${t(generation?.externalTurn ? 'chat.externalTurnSpeedHint' : 'chat.generationSpeedHint')}`}>
            {generationTps.toFixed(1)} tok/s
          </span>}
          {control ? <span className="min-w-0 flex-1 truncate text-text-secondary" data-testid="remote-control-status">{control}</span>
            : running && progress && progress !== t('remote.runRunning') && <span className="min-w-0 flex-1 truncate text-text-tertiary">{progress}</span>}
          {hostRetry && retrySource && retrySource.id === timelineRunId && !archivePreview && !searchAnchor && !running && !hasDraft
            && ['completed', 'paused', 'failed', 'timed_out', 'cancelled'].includes(runStatus) &&
            <button type="button" className="ms-auto inline-flex min-h-11 shrink-0 items-center gap-1.5 rounded-lg px-2 text-text-secondary hover:bg-surface-1 disabled:opacity-50"
              disabled={sending || dictating || syncingHistory} onClick={() => void launchSavedTurn('chat.retry', retrySource.id)}>
              <RotateCcw size={15} aria-hidden="true"/>{t('chat.retry')}
            </button>}
        </div>
      )}
      {approvals.map((item) => (
        <section
          key={item.request.id}
          id={'attention-' + item.request.id}
          className="space-y-3 rounded-2xl border border-amber-400/30 bg-amber-400/5 p-4"
        >
          {item.request.toolName === 'desktop_review' ?
            <DesktopReview request={item.request} onDecide={decision =>
              void act('approvals.respond', { requestId:item.request.id, decision })}/> : <>
          <h2 className="font-medium">{item.request.toolName}</h2>
          <p className="text-sm">{item.request.reason}</p>
          <p className="break-all text-xs text-text-secondary">
            {item.request.targetValue}
          </p>
          <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-all text-xs">
            {item.request.argumentsPreview}
          </pre>
          <div className="flex flex-wrap gap-2">
            {item.request.choices?.length ? item.request.choices.map((choice, index) => (
              <button key={index} className={remoteButton} onClick={() => void act('approvals.respond', { requestId: item.request.id, decision: `select_option:${index}` })}>{choice}</button>
            )) : <button
              className={remoteButton}
              onClick={() =>
                void act("approvals.respond", {
                  requestId: item.request.id,
                  decision: "allow_once",
                })
              }
            >
              {t("remote.allowOnce")}
            </button>}
            <button
              className={remoteButton}
              onClick={() =>
                void act("approvals.respond", {
                  requestId: item.request.id,
                  decision: "deny",
                })
              }
            >
              {t("remote.deny")}
            </button>
          </div>
          </>}
        </section>
      ))}
      {interactions.map(item => (
        <PhoneQuestion key={item.interactionId} item={item}
          retryTarget={timelineRunId && client.paired.manifest.capabilities?.includes('interaction-retry-v1')
            ? {conversationId, runId:timelineRunId} : undefined}
          onSubmit={async response => {
            const current = scope.current;
            const selected = () => scope.current === current && selectedConversation.current === conversationId;
            try {
              await client.rpc('interactions.respond', { ...localTurnLimits, input: {
                interactionId: item.interactionId, resumeToken: item.resumeToken, ...response,
              } });
              if (selected()) setInteractions(items => items.filter(pending => pending.interactionId !== item.interactionId));
            } finally {
              // The host can commit an answer even if the acknowledgement is lost.
              if (selected()) refreshRef.current();
            }
          }}/>
      ))}
      {!messages.length && !timeline.length && !loading && (
        <div className={mobile ? "native-chat-empty" : "py-8 text-center text-sm leading-7 text-text-secondary"}>
          {emptyState ?? t("remote.chatEmpty")}
        </div>
      )}
      </div>
      <ComposerDuplexProvider options={duplexEnabled && liveTransport ? {
        transport: liveTransport, conversationId: conversationId || null, chatConnectionId: connectionId || null, onObserve, onConfigure: onConfigureDuplex,
        setupHint: onConfigureDuplex ? undefined : client.paired.manifest.capabilities?.includes('chat-duplex-default-v1')
          ? t('remote.duplexSetupOnComputer', { settingsPath: [t('settings.title'), t('settings.aiProviders'), t('live.duplexModels')].join(' → ') })
          : t('remote.duplexUpdateComputer'),
        ensureConversation: ensureDuplexConversation, onDelegate: delegateVoice, disabled: dictating || sending || preparing,
        onActiveChange: setDuplexActive, onFinish: id => { if (id === selectedConversation.current) refreshRef.current(); },
      } : undefined}>
      <form
        data-testid="remote-composer"
        className={mobile ? "remote-composer native-composer" : "remote-composer sticky bottom-3 z-20 mt-auto rounded-2xl border border-border p-3"}
        onDragOver={event => { if (event.dataTransfer.types.includes('Files')) event.preventDefault(); }}
        onDropCapture={event => {
          if (!event.dataTransfer.files.length) return;
          event.preventDefault();
          event.stopPropagation();
          chooseFiles(Array.from(event.dataTransfer.files));
        }}
        onPasteCapture={event => {
          if (!canAttach || !event.clipboardData.files.length) return;
          event.preventDefault();
          event.stopPropagation();
          chooseFiles(Array.from(event.clipboardData.files));
        }}
        onSubmit={(event) => {
          event.preventDefault();
          followOutput.current = true; void send();
        }}
      >
        {pendingSteers.length > 0 && <div className="max-h-24 overflow-y-auto" aria-live="polite">{pendingSteers.map(item =>
          <div className="flex min-w-0 items-center gap-2 px-2 py-1 text-xs text-text-secondary" key={item.id}>
            <CornerDownRight size={14} aria-hidden="true"/><span className="min-w-0 flex-1 truncate" title={item.message}>{item.message}</span>
            {activeRunId === item.runId ? <span>{t('chat.subagentInputQueued')}</span> :
              <button type="button" className={remoteButton} onClick={() => {
                setDraft(current => [current, item.message].filter(Boolean).join('\n'));
                setPendingSteers(current => current.filter(entry => entry.id !== item.id));
                composerInput.current?.focus();
              }}>{t('chat.editDraft')}</button>}
          </div>
        )}</div>}
        <RemoteDraftFiles key={conversationId} items={attachments} selection={picker.selection}
          disabled={sending} onDismiss={picker.dismiss}
          onRemove={item => { updateDraftFiles(attachments.filter(file => file !== item)); if (!preparing) picker.dismiss(); }} />
        <div className="remote-draft-editor">
          {mobile && !running && !sending && !dictating && <PromptUpgrade key={JSON.stringify([conversationId, connectionId, modelSelection])} draft={draft}
            model={modelSelection?.model ?? connections.find(item => item.id === connectionId)?.model}
            refine={connectionId && modelRefinement ? text => client.rpc<string>('chat.refineDraft', {connectionId, modelSelection, draft:text}) : undefined} onApply={text => { setDraft(text); composerInput.current?.focus(); }}/>}
          {!running && !optionsOpen && matchingCommands.length > 0 && <div className="mobile-composer-menu mobile-command-list" aria-label={t('nav.commandPalette')}>
            {matchingCommands.map(command => <button key={command.name} type="button" onClick={() => {
              setDraft('/' + command.name + ' '); composerInput.current?.focus();
            }}><Slash size={14}/>{command.name}</button>)}
          </div>}
          {followups && <div className="remote-followups" data-testid="followup-suggestions" aria-label={t('chat.followupSuggestions')}>{followups.items.map(item => <button key={item.prompt} type="button" title={item.prompt} onClick={() => { setDraft(item.prompt); draftRef.current = item.prompt; followOutput.current = true; void send(item.prompt); }}>{item.label}<ArrowUp size={13}/></button>)}</div>}
          <div className="flex min-w-0 items-start">
            <MarkdownDraftEditor {...(mobile ? {} : holdHandlers)} editorRef={composerInput} draftKey={conversationId}
              label={t("remote.message")}
              className={mobile ? "remote-composer-input native-composer-input" : "remote-composer-input remote-draft w-full rounded-lg text-sm leading-6"}
              placeholder={ghostPrompt || t(canSteer ? 'chat.steeringMessage' : 'remote.messageHint')}
              value={draft}
              onChange={text => { draftRef.current = text; setDraft(text); }}
              description={[!mobile && hasDictation && t('voice.holdComposerToDictate'), followups?.items[0] && t('chat.followupTabHint', { prompt: followups.items[0].prompt })].filter(Boolean).join(' ') || undefined}
              onKeyDownCapture={event => {
                if (event.key === 'Escape' && followups && !event.nativeEvent.isComposing) {
                  event.preventDefault(); setDismissedFollowup(followups.key);
                }
                if (event.key === 'Tab' && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey && !event.nativeEvent.isComposing && followups?.items[0]) {
                  event.preventDefault(); draftRef.current = followups.items[0].prompt; setDraft(followups.items[0].prompt);
                }
              }}
            />
            {ghostPrompt && <button type="button" aria-label={t('chat.editDraft')} title={ghostPrompt}
              className="inline-flex size-11 shrink-0 items-center justify-center rounded-full text-text-tertiary"
              onClick={() => { draftRef.current = ghostPrompt; setDraft(ghostPrompt); composerInput.current?.focus(); }}>
              <SquarePen size={16}/>
            </button>}
          </div>
        </div>
        {client.composerOptionsAvailable !== false && (!mobile || optionsOpen) &&
          <div id="remote-composer-options" className={mobile ? 'mobile-composer-menu' : 'mb-3'} role="group" aria-label={mobile ? t('remote.addAttachments') : undefined}>
            <RemoteComposerOptions agentMode={agentMode} onCaptureAction={() => setOptionsOpen(false)}
              showExecutionMode={!mobile} onChoose={chooseFiles} settings={composerSettings} onSettings={setComposerSettings}
              disabled={!canAttach} extendedModes={client.extendedModesAvailable !== false && !(mobile && hasFleet)}
              imagesOnly={client.imagesOnly} commands={mobile && <>
                {mobile.onComputerUse && <button className="mobile-command-action" type="button" aria-haspopup="dialog" onClick={() => {
                  setOptionsOpen(false); if(mobile.fastControl?.enabled) mobile.fastControl.launch(); else mobile.onComputerUse?.();
                }}><ComputerUseGlyph size={17}/>{t(mobile.fastControl?.enabled?'settings.computerUseFast':'settings.computerUse')}</button>}
                {!running && <button className="mobile-command-action" type="button" onClick={() => {
                  setOptionsOpen(false); setDraft(current => current || '/'); composerInput.current?.focus();
                }} disabled={!!draft}><Slash size={17}/>{t('nav.commandPalette')}</button>}
                {client.approvalModeAvailable && approvalPicker}
                {running && <p className="mobile-section-hint" role="status">{t('chat.attachmentWhileRunning')}</p>}
              </>} />
          </div>}
        <div className={'remote-composer-actions ' + (mobile ? 'native-composer-actions' : 'flex flex-wrap items-center justify-between gap-2')}>
          {mobile && <>
            <button type="button" ref={optionsTrigger} className="mobile-icon-button native-plus"
              aria-controls={optionsOpen ? 'remote-composer-options' : undefined}
              aria-expanded={client.composerOptionsAvailable === false ? undefined : optionsOpen}
              aria-label={client.composerOptionsAvailable === false ? t('remote.mobileFiles') : t('remote.addAttachments')}
              onClick={event => {
                if (client.composerOptionsAvailable === false) return mobile.onFiles();
                if (!optionsOpen && event.detail === 0) requestAnimationFrame(() => {
                  document.querySelector<HTMLButtonElement>('#remote-composer-options button:enabled')?.focus({ preventScroll: true });
                });
                setOptionsOpen(value => !value);
              }}>
              {client.composerOptionsAvailable === false ? <FolderOpen size={20}/> : <Plus size={22}/>}
              {!!attachments.length && <span aria-hidden="true">{attachments.length}</span>}
            </button>
            <button type="button" className="mobile-model-chip" aria-haspopup="dialog" aria-expanded={modelOpen}
              title={modelSelection?.model || selectedConnection?.model || t('remote.model')}
              onClick={() => {
                if (client.modelPickerAvailable === false || (mobile.setPhoneDefault && !loading && !connections.length)) return mobile.onConfigure();
                setDefaultError(''); setModelOpen(true);
              }}>
              {selectedConnection && <ProviderIcon {...iconRoute(selectedConnection)} size="xs"/>}
              <span className="min-w-0 truncate">{modelSelection?.model || selectedConnection?.model || t('remote.model')}</span>
              <ChevronDown size={14}/>
            </button>
            <span className="native-composer-spacer"/>
            {client.composerOptionsAvailable !== false && !submittingSteer && <button type="button" className="mobile-plan-chip"
              aria-label={t('remote.modePlan')} title={t('remote.modePlan')} aria-pressed={composerSettings.executionMode === 'plan'}
              disabled={sending || running} onClick={() => setComposerSettings(current => ({ ...current, executionMode: current.executionMode === 'plan' ? 'normal' : 'plan' }))}>
              <ListChecks size={19}/>
            </button>}
          </>}
            {mobile?.fastControl?.enabled && !optionsOpen && !hasDraft && !dictating && !duplexActive && !running &&
              <button className="mobile-icon-button" type="button" aria-label={t('settings.fastOpenPhone')} data-testid="mobile-fast-open"
                aria-haspopup="dialog" onClick={mobile.fastControl.launch}><ComputerUseGlyph size={18}/></button>}
          {client.approvalModeAvailable && (!mobile || client.composerOptionsAvailable === false ||
            (!optionsOpen && composerSettings.toolApprovalMode && composerSettings.toolApprovalMode !== 'ask')) && approvalPicker}
          <DuplexMicrophone>{client.nativeSpeech && <NativeDictationInput controls={dictationControls} key={conversationId} speech={client.nativeSpeech} disabled={sending || duplexActive} onBusy={setDictating} onEvent={event => {
            const projected = applyVoiceDictationEvent(draftRef.current, voiceDraft.current, event);
            voiceDraft.current = projected.session; draftRef.current = projected.draft; setDraft(projected.draft);
          }}/>}
          {!inactive && !client.nativeSpeech && client.voiceAvailable !== false && <RemoteVoiceInput controls={dictationControls} key={conversationId} client={client} disabled={sending || duplexActive} onBusy={setDictating} onEvent={event => {
            const projected = applyVoiceDictationEvent(draftRef.current, voiceDraft.current, event);
            voiceDraft.current = projected.session; draftRef.current = projected.draft; setDraft(projected.draft);
          }} />}
          </DuplexMicrophone>
          <div className="remote-primary-slot gap-1" data-testid="mobile-composer-primary">
          {callAction ? <DuplexCallButton mode={agentMode} className={mobile ? 'native-send' : remoteButton + ' rounded-full !border-accent !bg-accent text-white'}/> :
            (!running || submittingSteer) && <button type={resumeAction ? 'button' : 'submit'}
              className={mobile ? 'native-send composer-submit' : remoteButton + ' composer-submit !border-accent !bg-accent text-white'}
              aria-label={submitLabel}
              onClick={resumeAction ? () => void launchSavedTurn('chat.continue', verifiedPause) : undefined}
              disabled={sending || preparing || dictating || (!resumeAction && (!connectionId || !hasDraft))}>
              <span className="composer-submit-icon">{resumeAction ? <Play size={20}/> : submittingSteer ? <CornerDownRight size={20}/> :
                sending ? <Loader2 size={18} className="animate-spin"/> : mobile ? <ArrowUp size={20}/> : <Send size={16}/>}</span>
              {!mobile && <span className="remote-primary-label">{submitLabel}</span>}
            </button>}
          {running && <button type="button" aria-label={t('remote.stop')} onClick={() => void stopRun()} disabled={stoppingRun}
            className={mobile ? 'native-stop' : remoteButton + ' text-danger'}>
            {stoppingRun ? <Loader2 size={19} className="animate-spin"/> : <CircleStop size={20}/>}
            {!mobile && <span className="remote-primary-label">{t('remote.stop')}</span>}
          </button>}
          </div>
        </div>
      </form>
      </ComposerDuplexProvider>
      {mobile && <p className="native-chat-caption">{draftProject ? t('project.newConversationHint', { name: draftProject.name }) : mobile.caption}</p>}
    </main>
  );
}

function PhoneQuestion({ item, retryTarget, onSubmit }: {
  item: Interaction;
  retryTarget?: SavedAnswerTarget;
  onSubmit: (response: {answers: InteractionAnswers} | {retrySaved: SavedAnswerTarget}) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState<Record<string, string[]>>({});
  const [custom, setCustom] = useState<Record<string, string>>({});
  const [skipped, setSkipped] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState('');
  const sending = useRef(false);
  const answers = Object.fromEntries(item.questions.flatMap<[string, string[]]>(q => {
    if (skipped.has(q.id)) return [[q.id, []]];
    const text = custom[q.id]?.trim();
    const values = [...new Set([...(selected[q.id] ?? []), ...(text ? [text] : [])])];
    return values.length ? [[q.id, values]] : [];
  }));
  const ready = Object.keys(answers).length > 0 &&
    (item.required === false || item.questions.every(q => Object.prototype.hasOwnProperty.call(answers, q.id)));
  const saved = item.status === 'submitted' || item.status === 'acknowledged';
  const submission = saved
    ? retryTarget && {retrySaved: retryTarget}
    : ready ? {answers} : undefined;
  const skip = (id: string, yes: boolean) => setSkipped(previous => {
    const next = new Set(previous);
    if (yes) next.add(id); else next.delete(id);
    return next;
  });
  return <form id={'attention-' + item.interactionId} className="min-w-0 shrink-0 space-y-3 rounded-2xl border border-border bg-surface-1 p-4 [overflow-wrap:anywhere]"
    aria-busy={busy} onSubmit={async event => {
      event.preventDefault();
      if (!submission || sending.current) return;
      sending.current = true;
      setBusy(true);
      setFailure('');
      try {
        await onSubmit(submission);
      } catch (error) {
        setFailure(error instanceof Error ? error.message : String(error));
        sending.current = false;
        setBusy(false);
      }
    }}>
    <h2 className="font-medium">{item.title}</h2>
    {item.description && <p className="text-sm text-text-secondary">{item.description}</p>}
    {saved ? <p role="status" className="text-sm text-text-secondary">
      {t(retryTarget ? 'chat.questionResponseHint' : 'remote.retrySavedOnComputer')}
    </p> : item.questions.map(q => {
      const multi = q.type === 'multi_choice';
      const checked = selected[q.id] ?? [];
      const omitted = skipped.has(q.id);
      return <fieldset key={q.id} disabled={busy} className="min-w-0 space-y-2">
        <legend className="mb-2 max-w-full text-sm">{q.question}</legend>
        {q.options?.map(option => <label key={option.label}
          className="phone-question-choice flex min-h-11 cursor-pointer touch-manipulation items-center gap-3 rounded-xl border border-transparent bg-surface-2 px-3 py-2 text-sm text-text-primary has-checked:border-accent has-focus-visible:ring-2 has-focus-visible:ring-accent">
          <input className="size-5 shrink-0 accent-accent" type={multi ? 'checkbox' : 'radio'} name={item.interactionId + '-' + q.id}
            checked={!omitted && checked.includes(option.label)}
            onChange={event => {
              const next = !multi ? [option.label] : event.currentTarget.checked
                ? [...checked, option.label] : checked.filter(value => value !== option.label);
              skip(q.id, false);
              if (!multi) setCustom(prev => ({ ...prev, [q.id]: '' }));
              setSelected(prev => ({ ...prev, [q.id]: next }));
            }}/>
          <span className="min-w-0">{option.label}
            {option.description && <small className="block text-text-secondary">{option.description}</small>}
          </span>
        </label>)}
        <textarea aria-label={q.question} className={remoteField + ' block min-h-11 text-base'}
          rows={q.type === 'long' ? 3 : 1} placeholder={t('remote.customAnswer')}
          value={omitted ? '' : custom[q.id] ?? ''} onChange={event => {
            const text = event.currentTarget.value;
            skip(q.id, false);
            if (!multi) setSelected(prev => ({ ...prev, [q.id]: [] }));
            setCustom(prev => ({ ...prev, [q.id]: text }));
          }}/>
        {item.kind === 'user_input' && q.type !== 'confirm' &&
          <button type="button" className="min-h-11 text-sm text-text-secondary" aria-pressed={omitted}
            onClick={() => skip(q.id, !omitted)}>{t(omitted ? 'chat.questionSkipped' : 'chat.questionSkip')}</button>}
      </fieldset>;
    })}
    {failure && <p role="alert" className="text-sm text-danger">{failure}</p>}
    {(!saved || retryTarget) && <button className={remoteButton + ' min-h-11 w-full touch-manipulation'} type="submit" disabled={!submission || busy}>
      {busy && <Loader2 size={16} className="animate-spin"/>}{t(saved ? 'remote.retrySavedAnswers' : 'remote.submit')}
    </button>}
  </form>;
}
