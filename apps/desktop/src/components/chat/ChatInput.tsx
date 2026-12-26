import { DuplexCallButton, DuplexMicrophone } from '../../features/live/ChatDuplexControl';
import { useImageEditor } from './ImageEditContext';
import { DraftImage } from './DraftImage';
import { VisionTurnSelector, useVisionDecision } from './VisionTurnSelector';
import { blobFromBase64, DraftAttachment, encodeDraftAttachments } from '../../lib/draftAttachments';
import { useState, useRef, useCallback, useEffect, useMemo, useImperativeHandle, type Ref, type ReactNode } from "react";
import {
  NexaPopover,
  NexaPopoverAnchor,
  NexaPopoverContent,
  NexaPopoverTrigger,
  NexaSelect,
} from "../ui/overlay";
import { TabButton, TabStrip } from "../ui/TabStrip";
import { AnimatePresence, motion, useReducedMotion } from "framer-motion";
import { ArrowUp, CornerDownRight, Square, Paperclip, X, FileText, Workflow, ClipboardList, ChevronDown, ArchiveRestore, Loader2, Command, BrainCircuit, Sparkles, CircleDollarSign, Timer, Users, ShieldCheck, TriangleAlert, Ellipsis } from "lucide-react";
import { toast } from "sonner";
import { useTranslation, type TranslationKey } from "../../i18n";
import type { ArtifactPayload, Conversation, ImageAttachment, VisionTurnOverride } from "../../types/conversation";
import type { Skill } from "../../types/extensions";
import type {
  AgentCollaborationMode,
  AgentExecutionMode,
  AgentPowerMode,
  CustomOrchestrationOptions,
  MoaPresetId,
  OrchestrationProfile,
  WorkflowCatalogTemplate,
} from "../../lib/api";
import * as api from "../../lib/api";
import {
  buildSlashCommandOptions,
  getMatchingSlashCommands,
  getSlashCommandTrigger,
  resolveSlashCommandMessage,
  resolveSlashCommandSelection,
  resolveComposerCommandInput,
  type SlashCommandKind,
  type SlashCommandOption,
} from "../../lib/slashCommands";
import type { ActiveGoalContext, GoalControl } from "../../lib/goalContext";
import { buildWorkflowBatchPrompt } from "../../lib/workflowPrompts";
import {
  collectPastedImageFiles,
  getAllowedAttachmentMediaType,
  getPastedImageDataUrl,
} from "../../lib/chatAttachments";
import { CheckpointMenu } from "./CheckpointMenu";
import { useHoldToDictate } from "../../features/voice/useHoldToDictate";
import { VoiceInputButton, type VoiceInputButtonHandle } from "./VoiceInputButton";
import { ScreenCaptureButton } from './ScreenCaptureButton';
import {
  applyVoiceDictationEvent,
  type VoiceDraftSession,
} from "../../features/voice/voiceDraftProjection";
import { EmojiPicker } from "./EmojiPicker";
import { Modal } from "../ui/Modal";
import { CollapsibleMotion } from "../ui/Motion";
import { Play } from 'lucide-react';
import { openCommandPalette, runAppCommand, useAppCommand, useAppCommands } from '../../lib/appCommands';
import { PromptUpgrade } from './PromptUpgrade';
import { MarkdownDraftEditor, type DraftEditorHandle } from './MarkdownDraftEditor';
import { McpContentPanel } from './McpContentPanel';
import { useWorkspaceStudio } from '../../lib/useWorkspaceStudio';
import { ChatWorkspaceDock } from '../../features/fleet/ChatWorkspaceDock';
import { ChatWorktreePanel } from './ChatWorktreePanel';
import { CodeReviewPanel } from './CodeReviewPanel';
import type { FollowupSuggestion } from '../../lib/followupSuggestions';
import { ArchitectureMenu } from './ArchitectureMenu';
import { readMoaRoles, type MoaRoleModels } from '../../lib/agentChatRequest';
import { TaskHome } from '../../features/chat/TaskHome';

const LLM_CONTEXT_CONTENT_ARTIFACT_KEY = "llmContextContent";

export interface ChatInputSendOptions {
  skillIds?: string[];
  userArtifacts?: ArtifactPayload | null;
  executionMode?: AgentExecutionMode;
  powerMode?: AgentPowerMode;
  collaborationMode?: AgentCollaborationMode;
  moaPreset?: MoaPresetId;
  moaRoles?: MoaRoleModels;
  orchestrationProfile?: OrchestrationProfile;
  customOrchestration?: CustomOrchestrationOptions | null;
  visionTurnOverride?: import('../../types/conversation').VisionTurnOverride | null;
  taskOrchestratorRunId?: string | null;
  /** Internal control-plane continuation; never route through live steering. */
  interactionContinuation?: boolean;
}

interface ChatInputProps {
  workspaceHost: HTMLElement | null;
  workspacePane: 'orchestration' | 'worktree' | null;
  onWorkspacePane: (view: 'orchestration' | 'worktree' | null) => void;
  onOpenFleet?: () => void;
  duplexAvailable?: boolean;
  duplexActive?: boolean;
  panelDictating?: boolean;
  onDictationChange?: (active: boolean) => void;
  promotedDraft?: boolean;
  voiceSendRef?: Ref<(prompt:string)=>Promise<boolean>>;
  onSend: (
    message: string,
    attachments?: ImageAttachment[],
    options?: ChatInputSendOptions,
  ) => Promise<boolean>;
  onStop: () => void;
  onResume?: () => Promise<void>;
  isStreaming: boolean;
  disabled: boolean;
  conversationId?: string;
  onCloseDocumentHistory?: () => void;
  projectId?: string | null;
  agentRuntime?: 'api' | 'subscription' | 'acp';
  agentId?: string;
  draftModel?: string;
  inputHistory?: string[];
  sessionControls?: ReactNode | ((architecture:ReactNode) => ReactNode);
  modelConnections?: import('../../types/conversation').AgentConfig[];
  onRestoreCheckpoint?: () => void;
  onBranchCheckpoint?: (conversation: Conversation) => void;
  prefillText?: string;
  prefillKey?: number;
  followupSuggestions?: { key: string; items: FollowupSuggestion[] } | null;
  onCompact?: () => void;
  isCompacting?: boolean;
  historyFork?: boolean;
  isForkWaiting?: boolean;
  planModeEnabled?: boolean;
  onPlanModeChange?: (enabled: boolean) => void;
  activeGoalContext?: ActiveGoalContext | null;
  onGoalControl?: (action: GoalControl) => Promise<void>;
  contextIndicator?: ReactNode;
  placement?: 'center' | 'bottom';
}

interface ChatDraftState {
  value: string;
  attachments: DraftAttachment[];
  activeSlashCommandId: string | null;
}

interface StoredChatDraftState {
  value: string;
  activeSlashCommandId?: string | null;
  updatedAt: number;
}

type SlashCommandTab = "all" | SlashCommandKind;

const NEW_CONVERSATION_DRAFT_KEY = "__new__";
function isNewConversationDraftKey(key: string) {
  return key === NEW_CONVERSATION_DRAFT_KEY || key.startsWith(`${NEW_CONVERSATION_DRAFT_KEY}:`);
}
const CHAT_INPUT_DRAFT_STORAGE_KEY = "chat-input-drafts-v1";
const CHAT_POWER_MODE_STORAGE_PREFIX = "chat-agent-power-mode-v1";
const CHAT_NEXUS_ACKNOWLEDGED_STORAGE_KEY = "chat-nexus-mode-acknowledged-v1";
const CHAT_ORCHESTRATION_STORAGE_PREFIX = "chat-orchestration-policy-v1";
const MAX_STORED_CHAT_INPUT_DRAFTS = 100;
const MAX_INPUT_HISTORY_ITEMS = 100;
const attachmentsByDraft = new Map<string, DraftAttachment[]>();
let storedText: Record<string, StoredChatDraftState> | undefined;
let pendingDraftFlush: ReturnType<typeof setTimeout> | undefined;

function readStoredPowerMode(key: string): AgentPowerMode | null {
  try {
    const value = localStorage.getItem(`${CHAT_POWER_MODE_STORAGE_PREFIX}:${key}`);
    return value === "nexus" || value === "standard" ? value : null;
  } catch {
    return null;
  }
}

function persistPowerMode(key: string, mode: AgentPowerMode) {
  try {
    localStorage.setItem(`${CHAT_POWER_MODE_STORAGE_PREFIX}:${key}`, mode);
  } catch {
    // Storage can be unavailable in privacy-restricted browser contexts.
  }
}

function hasAcknowledgedNexusMode(): boolean {
  try {
    return localStorage.getItem(CHAT_NEXUS_ACKNOWLEDGED_STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

function acknowledgeNexusMode() {
  try {
    localStorage.setItem(CHAT_NEXUS_ACKNOWLEDGED_STORAGE_KEY, "true");
  } catch {
    // Keep activation functional when persistent storage is unavailable.
  }
}

interface StoredOrchestrationPolicy {
  collaborationMode: AgentCollaborationMode;
  moaPreset: MoaPresetId;
  moaRoles?: MoaRoleModels;
  orchestrationProfile: OrchestrationProfile;
  customOrchestration: CustomOrchestrationOptions;
}

const DEFAULT_CUSTOM_ORCHESTRATION: CustomOrchestrationOptions = {
  maxIterations: null,
  maxParallel: 3,
  maxCallsPerTurn: null,
  delegatedTokenBudget: null,
  verificationReservePercent: 25,
  retryLimit: 2,
  minEvidenceSources: 2,
};

function readStoredOrchestrationPolicy(key: string): StoredOrchestrationPolicy {
  try {
    const parsed = JSON.parse(
      localStorage.getItem(`${CHAT_ORCHESTRATION_STORAGE_PREFIX}:${key}`) ?? "null",
    ) as Partial<StoredOrchestrationPolicy> | null;
    const collaborationMode = parsed?.collaborationMode === "mixtureOfAgents"
      ? "mixtureOfAgents"
      : "direct";
    const moaPreset = ["fastReview", "milestone", "deepResearch", "crossModelCodeReview", "custom"].includes(
      parsed?.moaPreset ?? "",
    ) ? parsed!.moaPreset as MoaPresetId : "fastReview";
    const orchestrationProfile = ["balanced", "deep", "codeUltra", "researchUltra", "custom"].includes(
      parsed?.orchestrationProfile ?? "",
    ) ? parsed!.orchestrationProfile as OrchestrationProfile : "balanced";
    return {
      collaborationMode,
      moaPreset,
      moaRoles:readMoaRoles(parsed?.moaRoles),
      orchestrationProfile,
      customOrchestration: { ...DEFAULT_CUSTOM_ORCHESTRATION, ...parsed?.customOrchestration },
    };
  } catch {
    return {
      collaborationMode: "direct",
      moaPreset: "fastReview",
      orchestrationProfile: "balanced",
      customOrchestration: { ...DEFAULT_CUSTOM_ORCHESTRATION },
    };
  }
}

function persistOrchestrationPolicy(key: string, policy: StoredOrchestrationPolicy) {
  try {
    localStorage.setItem(`${CHAT_ORCHESTRATION_STORAGE_PREFIX}:${key}`, JSON.stringify(policy));
  } catch {
    // Storage can be unavailable in privacy-restricted browser contexts.
  }
}

const SLASH_COMMAND_TABS: SlashCommandTab[] = ["all", "command", "skill", "workflow"];
const LOCALIZED_COMMON_SLASH_COMMANDS = new Set([
  "model", "options", "attach", "commands",
  "plan",
  "goal",
  "review",
  "debug",
  "refactor",
  "test",
  "docs",
  "research",
  "summarize",
  "compare",
  "tasks",
  "commit",
  "image",
  "skills",
  "workflow",
  "compact",
]);

function commonSlashCommandKey(name: string, field: "title" | "description"): TranslationKey | null {
  if (name === 'review') return field === 'description' ? 'chat.reviewHelp' : 'chat.reviewTitle';
  if (name === 'review-prompt') return `chat.slashCommand.review.${field}` as TranslationKey;
  if (field === 'description' && ['nexus', 'moa', 'quality'].includes(name)) return `chat.slashCommand.${name}.description` as TranslationKey;
  const composerKeys: Record<string, TranslationKey> = { model: 'settings.defaultModel', options: 'chat.moreOptions', attach: 'chat.attachImage', commands: 'nav.commandPalette' };
  Object.assign(composerKeys, { nexus: 'chat.nexusMode', moa: 'chat.moaMode', quality: 'chat.qualityProfile', normal: 'chat.normalLabel', voice: 'voice.startRecording', screen: 'chat.shareScreen', emoji: 'chat.insertEmoji', checkpoints: 'chat.checkpoints', stop: 'chat.stop', resume: 'chat.resumeTask' });
  if (composerKeys[name]) return composerKeys[name];
  return LOCALIZED_COMMON_SLASH_COMMANDS.has(name)
    ? (`chat.slashCommand.${name}.${field}` as TranslationKey)
    : null;
}

function readStoredChatInputDrafts(): Record<string, StoredChatDraftState> {
  try {
    const raw = sessionStorage.getItem(CHAT_INPUT_DRAFT_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object") return {};

    const drafts: Record<string, StoredChatDraftState> = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!key || !value || typeof value !== "object") continue;
      const row = value as Record<string, unknown>;
      if (typeof row.value !== "string") continue;
      const updatedAt = typeof row.updatedAt === "number" && Number.isFinite(row.updatedAt)
        ? row.updatedAt
        : 0;
      drafts[key] = {
        value: row.value,
        activeSlashCommandId: typeof row.activeSlashCommandId === "string" ? row.activeSlashCommandId : null,
        updatedAt,
      };
    }
    return drafts;
  } catch {
    return {};
  }
}

function writeStoredChatInputDrafts(drafts: Record<string, StoredChatDraftState>) {
  try {
    const entries = Object.entries(drafts)
      .sort(([, a], [, b]) => b.updatedAt - a.updatedAt)
      .slice(0, MAX_STORED_CHAT_INPUT_DRAFTS);
    if (entries.length === 0) {
      sessionStorage.removeItem(CHAT_INPUT_DRAFT_STORAGE_KEY);
      return;
    }
    sessionStorage.setItem(CHAT_INPUT_DRAFT_STORAGE_KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // ignore storage failures
  }
}

function textDrafts() {
  return storedText ??= readStoredChatInputDrafts();
}

function flushDrafts() {
  if (pendingDraftFlush === undefined) return;
  clearTimeout(pendingDraftFlush);
  pendingDraftFlush = undefined;
  writeStoredChatInputDrafts(textDrafts());
}

function scheduleDraftFlush() {
  pendingDraftFlush ??= setTimeout(flushDrafts, 300);
}

function readChatInputDraft(draftKey: string): ChatDraftState {
  const stored = textDrafts()[draftKey];
  return { value: stored?.value ?? "", activeSlashCommandId: stored?.activeSlashCommandId ?? null,
    attachments: attachmentsByDraft.get(draftKey) ?? [] };
}

function persistChatInputDraft(draftKey: string, draft: ChatDraftState) {
  const oldAttachments = attachmentsByDraft.get(draftKey);
  if (oldAttachments && oldAttachments !== draft.attachments) {
    for (const item of oldAttachments) if (!draft.attachments.includes(item)) item.dispose();
  }
  if (draft.attachments.length) attachmentsByDraft.set(draftKey, draft.attachments);
  else attachmentsByDraft.delete(draftKey);
  const drafts = textDrafts();
  const previous = drafts[draftKey];
  if (draft.value || draft.activeSlashCommandId) {
    if (previous?.value === draft.value && previous.activeSlashCommandId === draft.activeSlashCommandId) return;
    drafts[draftKey] = { value: draft.value, activeSlashCommandId: draft.activeSlashCommandId, updatedAt: Date.now() };
  } else {
    if (!previous) return;
    delete drafts[draftKey];
  }
  scheduleDraftFlush();
}

function conversationDraftKey(conversationId?: string | null, projectId?: string | null) {
  return conversationId ?? (projectId ? `${NEW_CONVERSATION_DRAFT_KEY}:${projectId}` : NEW_CONVERSATION_DRAFT_KEY);
}

/** Only call after durable deletion. Undo and archive retain unsent work. */
export function discardChatDrafts(conversationIds: Iterable<string>) {
  for (const id of conversationIds) {
    persistChatInputDraft(id, { value: '', attachments: [], activeSlashCommandId: null });
    try {
      localStorage.removeItem(`${CHAT_POWER_MODE_STORAGE_PREFIX}:${id}`);
      localStorage.removeItem(`${CHAT_ORCHESTRATION_STORAGE_PREFIX}:${id}`);
    } catch { /* Storage can be restricted. The in-memory draft is still gone. */ }
  }
  flushDrafts();
}

export function promoteVoiceChatDraft(projectId: string | null, conversationId: string) {
  const key = conversationDraftKey(null, projectId);
  const draft = readChatInputDraft(key);
  if (!draft.value && !draft.attachments.length && !draft.activeSlashCommandId) return;
  // Transfer ownership before clearing the old draft so attached files stay usable.
  attachmentsByDraft.delete(key);
  persistChatInputDraft(conversationId, draft);
  persistChatInputDraft(key, { value: '', attachments: [], activeSlashCommandId: null });
}

function normalizeInputHistory(inputHistory: readonly string[]): string[] {
  const normalized: string[] = [];
  for (const item of inputHistory) {
    const value = item.trim();
    if (!value) continue;
    if (normalized[normalized.length - 1] === value) continue;
    normalized.push(value);
  }
  return normalized.slice(-MAX_INPUT_HISTORY_ITEMS);
}

function isCaretAtInputHistoryBoundary(
  el: DraftEditorHandle,
  value: string,
  direction: "up" | "down",
): boolean {
  const { from, to } = el.getSelection();
  if (from !== to) return false;
  if (!value) return direction === "up";
  if (direction === "up") {
    return !value.slice(0, from).includes("\n");
  }
  return !value.slice(to).includes("\n");
}

export function ChatInput({
  workspaceHost, workspacePane, onWorkspacePane, onOpenFleet,
  duplexAvailable = false,
  duplexActive = false,
  panelDictating = false,
  onDictationChange,
  promotedDraft,
  voiceSendRef,
  onSend,
  onStop,
  onResume,
  isStreaming,
  disabled,
  conversationId,
  onCloseDocumentHistory,
  projectId,
  agentRuntime = 'api',
  agentId,
  draftModel,
  inputHistory = [],
  sessionControls,
  modelConnections = [],
  onRestoreCheckpoint,
  onBranchCheckpoint,
  prefillText,
  prefillKey,
  followupSuggestions,
  onCompact,
  isCompacting = false,
  historyFork = false,
  isForkWaiting = false,
  planModeEnabled,
  onPlanModeChange,
  activeGoalContext,
  onGoalControl,
  contextIndicator,
  placement = 'bottom',
}: ChatInputProps) {
  const { t } = useTranslation();
  const [studio,setStudio] = useWorkspaceStudio(projectId);
  const [reviewDisclosure,setReviewDisclosure] = useState(false);
  const [skipPersonalMemory, setSkipPersonalMemory] = useState(false);
  const privacyDraft = useRef(conversationId);
  useEffect(() => {
    if (privacyDraft.current !== conversationId && !promotedDraft) {
      setSkipPersonalMemory(false);
      setReviewDisclosure(false);
    }
    privacyDraft.current = conversationId;
  }, [conversationId, promotedDraft]);
  const shouldReduceMotion = useReducedMotion();
  const draftKey = conversationDraftKey(conversationId, projectId);

  const [value, setValue] = useState(() => readChatInputDraft(draftKey).value);
  const [dismissedFollowupKey, setDismissedFollowupKey] = useState<string | null>(null);
  const [attachments, setAttachments] = useState<DraftAttachment[]>(() => (
    readChatInputDraft(draftKey).attachments
  ));
  const [activeSlashCommandId, setActiveSlashCommandId] = useState<string | null>(
    () => readChatInputDraft(draftKey).activeSlashCommandId,
  );
  const editImage = useImageEditor();
  const [previewAttachment, setPreviewAttachment] = useState<DraftAttachment | null>(null);
  const [moreOptionsOpen, setMoreOptionsOpen] = useState(false);
  const [mcpContentOpen, setMcpContentOpen] = useState(false);
  const [reviewOpen, setReviewOpen] = useState(false);
  const closeReview = () => { setReviewOpen(false); onCloseDocumentHistory?.(); };
  useEffect(() => { setMcpContentOpen(false); }, [draftKey]);
  const [architectureOpen, setArchitectureOpen] = useState(false);
  const [moaRoles, setMoaRoles] = useState<MoaRoleModels | undefined>(() => readStoredOrchestrationPolicy(draftKey).moaRoles);
  const [moaPickerOpen, setMoaPickerOpen] = useState(false);
  const [qualityPickerOpen, setQualityPickerOpen] = useState(false);
  const appCommands = useAppCommands();
  useEffect(() => { setMoreOptionsOpen(false); }, [draftKey]);
  const [loadedDraftKey, setLoadedDraftKey] = useState(draftKey);
  const [isDragging, setIsDragging] = useState(false);
  const [workflowTemplates, setWorkflowTemplates] = useState<WorkflowCatalogTemplate[]>([]);
  const [activeSkills, setActiveSkills] = useState<Skill[]>([]);
  const [workflowCatalogOpen, setWorkflowCatalogOpen] = useState(false);
  const [taskToolsOpen, setTaskToolsOpen] = useState(false);
  useEffect(() => { setTaskToolsOpen(false); }, [draftKey]);
  useEffect(() => { if (!moreOptionsOpen) setTaskToolsOpen(false); }, [moreOptionsOpen]);
  const [workflowCatalogLoading, setWorkflowCatalogLoading] = useState(false);
  const [caretPosition, setCaretPosition] = useState(0);
  const [slashSelectedIndex, setSlashSelectedIndex] = useState(0);
  const [slashActiveTab, setSlashActiveTab] = useState<SlashCommandTab>("all");
  const [dismissedSlashToken, setDismissedSlashToken] = useState<string | null>(null);
  const [localPlanModeEnabled, setLocalPlanModeEnabled] = useState(false);
  const [powerMode, setPowerModeState] = useState<AgentPowerMode>(
    () => readStoredPowerMode(draftKey) ?? "standard",
  );
  const [collaborationMode, setCollaborationModeState] = useState<AgentCollaborationMode>(
    () => readStoredOrchestrationPolicy(draftKey).collaborationMode,
  );
  const [moaPreset, setMoaPresetState] = useState<MoaPresetId>(
    () => readStoredOrchestrationPolicy(draftKey).moaPreset,
  );
  const [orchestrationProfile, setOrchestrationProfileState] = useState<OrchestrationProfile>(
    () => readStoredOrchestrationPolicy(draftKey).orchestrationProfile,
  );
  const [customOrchestration, setCustomOrchestrationState] = useState<CustomOrchestrationOptions>(
    () => readStoredOrchestrationPolicy(draftKey).customOrchestration,
  );
  const [nexusDialogOpen, setNexusDialogOpen] = useState(false);
  const [nexusActivationVisible, setNexusActivationVisible] = useState(false);
  const askAboutVision = useVisionDecision(agentId);
  const [visionTurnOverride, setVisionTurnOverride] = useState<VisionTurnOverride | null>(null);
  const [sendPending, setSendPending] = useState(false);
  const editorRef = useRef<DraftEditorHandle>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [dictating, setDictating] = useState(false);
  useEffect(() => {
    onDictationChange?.(dictating);
    return () => onDictationChange?.(false);
  }, [dictating, onDictationChange]);
  const voiceInputRef = useRef<VoiceInputButtonHandle>(null);
  const slashOptionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const slashListRef = useRef<HTMLDivElement>(null);
  const draftAnchor = useRef<HTMLDivElement>(null);
  // Radix restores focus asynchronously. A second slash command may already
  // be in progress by the time the previous picker finishes closing.
  const preserveDraftFocus = (event: Event) => {
    if (draftAnchor.current?.contains(document.activeElement)) event.preventDefault();
  };
  const dragCounterRef = useRef(0);
  useEffect(() => {
    const onHidden = () => { if (document.hidden) flushDrafts(); };
    window.addEventListener('pagehide', flushDrafts);
    document.addEventListener('visibilitychange', onHidden);
    return () => {
      window.removeEventListener('pagehide', flushDrafts);
      document.removeEventListener('visibilitychange', onHidden);
      flushDrafts();
    };
  }, []);
  const historyDraftRef = useRef<{ value: string; cursor: number } | null>(null);
  const previousPowerModeKeyRef = useRef(draftKey);
  const currentDraftKeyRef = useRef(draftKey);
  currentDraftKeyRef.current = draftKey;
  const sendInFlightRef = useRef(false);
  const voiceDraftSessionRef = useRef<VoiceDraftSession | null>(null);
  const voiceDraftOwnerKeyRef = useRef<string | null>(null);
  // Compaction only locks actions that mutate conversation history. The draft
  // remains fully editable so the user can keep typing while the checkpoint is
  // being built, then send as soon as compaction completes.
  const hasImageAttachments = attachments.some((attachment) => attachment.mediaType.startsWith('image/'));
  const visionDecisionRequired = hasImageAttachments && askAboutVision && visionTurnOverride === null;
  const inputLocked = disabled || loadedDraftKey !== draftKey;
  const holdToDictate = useHoldToDictate({
    enabled: !inputLocked && !duplexActive && !panelDictating,
    pointerTypes: ['mouse'],
    onStart: () => voiceInputRef.current?.startHold(),
    onFinish: () => voiceInputRef.current?.finishHold(),
    onCancel: () => voiceInputRef.current?.cancelHold(),
  });
  const sendLocked = inputLocked || (isCompacting && !isForkWaiting) || visionDecisionRequired || sendPending;
  const visibleFollowups = !isStreaming && !sendLocked && !value && !attachments.length && !activeSlashCommandId
    && followupSuggestions?.key !== dismissedFollowupKey ? followupSuggestions : null;
  const ghostSuggestion = visibleFollowups?.items[0]?.prompt ?? '';
  // Attachments belong to the next draft, independent of the running turn.
  // The send boundary still rejects image steering until the turn finishes.
  const attachmentLocked = inputLocked;
  const nativeAgent = agentRuntime === 'acp';
  const effectivePlanModeEnabled = !nativeAgent && (planModeEnabled ?? localPlanModeEnabled);
  const inputHistoryEntries = useMemo(
    () => normalizeInputHistory(inputHistory),
    [inputHistory],
  );
  const [inputHistoryIndex, setInputHistoryIndex] = useState(-1);


  useEffect(() => {
    // A per-turn decision authorizes exactly the current attachment set. Any
    // add/remove/replace operation requires a fresh Ask-mode decision.
    setVisionTurnOverride(null);
  }, [attachments, agentId]);

  const resetInputHistoryNavigation = useCallback(() => {
    setInputHistoryIndex(-1);
    historyDraftRef.current = null;
  }, []);

  const setPlanMode = useCallback((enabled: boolean) => {
    if (planModeEnabled === undefined) {
      setLocalPlanModeEnabled(enabled);
    }
    onPlanModeChange?.(enabled);
  }, [onPlanModeChange, planModeEnabled]);

  const setPowerMode = useCallback((mode: AgentPowerMode) => {
    setPowerModeState(mode);
    persistPowerMode(draftKey, mode);
  }, [draftKey]);

  const persistRuntimePolicy = useCallback((next: Partial<StoredOrchestrationPolicy>) => {
    const policy: StoredOrchestrationPolicy = {
      collaborationMode: next.collaborationMode ?? collaborationMode,
      moaPreset: next.moaPreset ?? moaPreset,
      moaRoles: next.moaRoles ?? moaRoles,
      orchestrationProfile: next.orchestrationProfile ?? orchestrationProfile,
      customOrchestration: next.customOrchestration ?? customOrchestration,
    };
    setCollaborationModeState(policy.collaborationMode);
    setMoaPresetState(policy.moaPreset);
    setMoaRoles(policy.moaRoles);
    setOrchestrationProfileState(policy.orchestrationProfile);
    setCustomOrchestrationState(policy.customOrchestration);
    persistOrchestrationPolicy(draftKey, policy);
  }, [collaborationMode, customOrchestration, draftKey, moaPreset, moaRoles, orchestrationProfile]);

  const activateNexusMode = useCallback(() => {
    setPowerMode("nexus");
    acknowledgeNexusMode();
    setNexusDialogOpen(false);
    if (!shouldReduceMotion) {
      setNexusActivationVisible(true);
    }
  }, [setPowerMode, shouldReduceMotion]);

  const changeNexusMode = useCallback((argument?: string) => {
    const enabled = argument ? argument === 'on' : powerMode !== 'nexus';
    if (!enabled) { setPowerMode('standard'); setNexusDialogOpen(false); }
    else if (powerMode !== 'nexus') {
      if (hasAcknowledgedNexusMode()) activateNexusMode();
      else setNexusDialogOpen(true);
    }
  }, [activateNexusMode, powerMode, setPowerMode]);

  useEffect(() => {
    const previousKey = previousPowerModeKeyRef.current;
    let storedMode = readStoredPowerMode(draftKey);
    if (
      storedMode === null
      && isNewConversationDraftKey(previousKey)
      && !isNewConversationDraftKey(draftKey)
      && powerMode === "nexus"
    ) {
      storedMode = "nexus";
      persistPowerMode(draftKey, storedMode);
    }
    setPowerModeState(storedMode ?? "standard");
    let storedPolicy = readStoredOrchestrationPolicy(draftKey);
    if (
      isNewConversationDraftKey(previousKey)
      && !isNewConversationDraftKey(draftKey)
      && storedPolicy.collaborationMode === "direct"
      && storedPolicy.orchestrationProfile === "balanced"
      && (collaborationMode === "mixtureOfAgents" || orchestrationProfile !== "balanced")
    ) {
      storedPolicy = {
        collaborationMode,
        moaPreset,
        moaRoles,
        orchestrationProfile,
        customOrchestration,
      };
      persistOrchestrationPolicy(draftKey, storedPolicy);
    }
    setCollaborationModeState(storedPolicy.collaborationMode);
    setMoaPresetState(storedPolicy.moaPreset);
    setMoaRoles(storedPolicy.moaRoles);
    setArchitectureOpen(false);
    setOrchestrationProfileState(storedPolicy.orchestrationProfile);
    setCustomOrchestrationState(storedPolicy.customOrchestration);
    previousPowerModeKeyRef.current = draftKey;
  }, [draftKey]);

  const persistDraft = useCallback((
    nextValue: string,
    nextSlashCommandId: string | null = activeSlashCommandId,
  ) => {
    const draft = {
      value: nextValue,
      attachments: readChatInputDraft(draftKey).attachments,
      activeSlashCommandId: nextSlashCommandId,
    };
    persistChatInputDraft(draftKey, draft);
  }, [activeSlashCommandId, draftKey]);

  const handleVoiceDictationEvent = useCallback((event: Parameters<typeof applyVoiceDictationEvent>[2]) => {
    if (event.kind === 'start') voiceDraftOwnerKeyRef.current = draftKey;
    const ownerKey = voiceDraftOwnerKeyRef.current ?? draftKey;
    const ownerDraft = readChatInputDraft(ownerKey);
    const projected = applyVoiceDictationEvent(
      ownerDraft.value,
      voiceDraftSessionRef.current,
      event,
    );
    voiceDraftSessionRef.current = projected.session;
    voiceDraftOwnerKeyRef.current = projected.session ? ownerKey : null;
    if (projected.draft === ownerDraft.value) return;

    // Keep projection side effects outside React state updaters. Development
    // Strict Mode may invoke an updater twice; mutating the session ref there
    // can incorrectly transfer ownership after an empty replacement snapshot.
    const nextOwnerDraft = { ...ownerDraft, value: projected.draft };
    persistChatInputDraft(ownerKey, nextOwnerDraft);
    // A final transcript can outlive the render that started the recording.
    if (ownerKey === currentDraftKeyRef.current) setValue(projected.draft);
  }, [draftKey]);

  useEffect(() => {
    // useChatSession publishes a new conversation only after its first turn
    // is accepted. A different route always owns its own unsent attachments.
    const draft = readChatInputDraft(draftKey);
    resetInputHistoryNavigation();
    setLoadedDraftKey(draftKey);
    setValue(draft.value);
    setAttachments(draft.attachments);
    setActiveSlashCommandId(draft.activeSlashCommandId);
    setPreviewAttachment(null);
  }, [draftKey, resetInputHistoryNavigation]);

  useEffect(() => {
    if (loadedDraftKey !== draftKey) return;
    // Text edits and voice projection synchronously update the draft. A child
    // dictation effect can publish a newer snapshot before this parent effect
    // runs with the previous render's value. Never roll that authoritative text
    // back: the next snapshot would mistake the rollback for a manual edit.
    const currentDraft = readChatInputDraft(draftKey);
    persistDraft(currentDraft.value, activeSlashCommandId);
  }, [activeSlashCommandId, draftKey, loadedDraftKey, persistDraft, value]);

  // Accept prefilled text from outside (e.g. suggestion cards)
  useEffect(() => {
    if (prefillText != null && prefillText !== "") {
      resetInputHistoryNavigation();
      setValue(prefillText);
      persistDraft(prefillText);
      setTimeout(() => editorRef.current?.focus(), 0);
    }
  }, [persistDraft, prefillKey, prefillText, resetInputHistoryNavigation]);

  useEffect(() => {
    const appendLiveRecord = (event: Event) => {
      const record = (event as CustomEvent<unknown>).detail;
      if (typeof record !== 'string' || !record.trim()) return;
      const next = [readChatInputDraft(draftKey).value, record].filter(Boolean).join('\n\n');
      resetInputHistoryNavigation();
      setValue(next);
      persistDraft(next);
      requestAnimationFrame(() => editorRef.current?.focus());
    };
    window.addEventListener('nexa:live-handoff', appendLiveRecord);
    return () => window.removeEventListener('nexa:live-handoff', appendLiveRecord);
  }, [draftKey, persistDraft, resetInputHistoryNavigation]);

  const applyInputHistoryValue = useCallback((nextValue: string, cursor: "start" | "end" | number) => {
    setValue(nextValue);
    persistDraft(nextValue);
    const nextCursor = typeof cursor === "number"
      ? Math.max(0, Math.min(cursor, nextValue.length))
      : cursor === "start"
        ? 0
        : nextValue.length;
    setCaretPosition(nextCursor);
    requestAnimationFrame(() => {
      const el = editorRef.current;
      if (!el) return;
      el.focus();
      el.setCursor(nextCursor);
    });
  }, [persistDraft]);

  const navigateInputHistory = useCallback((direction: "up" | "down") => {
    if (inputLocked || inputHistoryEntries.length === 0) return false;
    const el = editorRef.current;
    if (!el || !isCaretAtInputHistoryBoundary(el, value, direction)) return false;

    if (direction === "up") {
      if (inputHistoryIndex >= inputHistoryEntries.length - 1) return false;
      const nextIndex = inputHistoryIndex + 1;
      if (inputHistoryIndex === -1) {
        historyDraftRef.current = {
          value,
          cursor: el.getSelection().from,
        };
      }
      setInputHistoryIndex(nextIndex);
      applyInputHistoryValue(inputHistoryEntries[inputHistoryEntries.length - 1 - nextIndex], "start");
      return true;
    }

    if (inputHistoryIndex === -1) return false;
    const nextIndex = inputHistoryIndex - 1;
    setInputHistoryIndex(nextIndex);
    if (nextIndex === -1) {
      const draft = historyDraftRef.current;
      applyInputHistoryValue(draft?.value ?? "", draft?.cursor ?? "end");
      historyDraftRef.current = null;
      return true;
    }
    applyInputHistoryValue(inputHistoryEntries[inputHistoryEntries.length - 1 - nextIndex], "end");
    return true;
  }, [
    applyInputHistoryValue,
    inputHistoryEntries,
    inputHistoryIndex,
    inputLocked,
    value,
  ]);

  useEffect(() => {
    setCaretPosition((current) => Math.min(current, value.length));
  }, [value.length]);

  useEffect(() => {
    let cancelled = false;
    setWorkflowCatalogLoading(true);
    api.listWorkflowTemplates()
      .then((templates) => {
        if (!cancelled && Array.isArray(templates)) {
          setWorkflowTemplates(templates);
        }
      })
      .catch((err) => {
        console.warn("Failed to load workflow templates:", err);
      })
      .finally(() => {
        if (!cancelled) {
          setWorkflowCatalogLoading(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    api.listActiveSkills()
      .then((skills) => {
        if (!cancelled && Array.isArray(skills)) {
          setActiveSkills(skills);
        }
      })
      .catch((err) => {
        console.warn("Failed to load skills for slash commands:", err);
      });

    return () => {
      cancelled = true;
    };
  }, []);

  const allSlashOptions = useMemo(
    () => buildSlashCommandOptions(activeSkills, workflowTemplates, appCommands.map(command => ({ id: command.id, title: t(command.label), keywords: command.keywords }))).flatMap(option => historyFork && option.action === "compact" ? [option, { ...option, name: "fork", title: t("chat.fork"), description: t("chat.forkDescription") }] : [option]),
    [activeSkills, workflowTemplates, appCommands, historyFork, t],
  );
  const slashOptions = useMemo(
    () => allSlashOptions.filter(option => {
      if (option.action === 'compact') return !nativeAgent && option.name === (historyFork ? 'fork' : 'compact');
      if (option.action === 'composer') {
        return option.name === 'commands' || appCommands.some(command => command.id === (option.appCommandId ?? `chat.${option.name}`) && command.enabled !== false);
      }
      return !nativeAgent || option.kind !== 'command';
    }),
    [allSlashOptions, nativeAgent, appCommands, historyFork],
  );
  const activeSlashCommand = useMemo(
    () => slashOptions.find((option) => option.id === activeSlashCommandId) ?? null,
    [activeSlashCommandId, slashOptions],
  );
  const slashTrigger = useMemo(
    () => getSlashCommandTrigger(value, caretPosition),
    [caretPosition, value],
  );
  const slashMatches = useMemo(
    () => slashTrigger ? getMatchingSlashCommands(slashOptions, slashTrigger.query, 64) : [],
    [slashOptions, slashTrigger],
  );
  const slashTabCounts = useMemo<Record<SlashCommandTab, number>>(() => ({
    all: slashMatches.length,
    command: slashMatches.filter((option) => option.kind === "command").length,
    skill: slashMatches.filter((option) => option.kind === "skill").length,
    workflow: slashMatches.filter((option) => option.kind === "workflow").length,
  }), [slashMatches]);
  const visibleSlashMatches = useMemo(
    () => slashActiveTab === "all"
      ? slashMatches
      : slashMatches.filter((option) => option.kind === slashActiveTab),
    [slashActiveTab, slashMatches],
  );
  const renderedSlashMatches = useMemo(
    () => visibleSlashMatches,
    [visibleSlashMatches],
  );
  const hiddenSlashMatchCount = Math.max(0, visibleSlashMatches.length - renderedSlashMatches.length);
  const slashEnabledTabs = useMemo(
    () => SLASH_COMMAND_TABS.filter((tab) => tab === "all" || slashTabCounts[tab] > 0),
    [slashTabCounts],
  );
  const slashMenuOpen = Boolean(
    slashTrigger &&
    !inputLocked &&
    dismissedSlashToken !== slashTrigger.token,
  );
  const activeSlashIndex = Math.min(slashSelectedIndex, Math.max(0, renderedSlashMatches.length - 1));
  const activeSlashOption = renderedSlashMatches[activeSlashIndex];

  useEffect(() => {
    setSlashSelectedIndex(0);
    setSlashActiveTab("all");
  }, [slashTrigger?.query, slashMatches.length]);

  useEffect(() => {
    setSlashSelectedIndex(0);
  }, [slashActiveTab]);

  useEffect(() => {
    if (slashMenuOpen && slashActiveTab !== "all" && slashTabCounts[slashActiveTab] === 0) {
      setSlashActiveTab("all");
    }
  }, [slashActiveTab, slashMenuOpen, slashTabCounts]);

  useEffect(() => {
    slashOptionRefs.current.length = renderedSlashMatches.length;
  }, [renderedSlashMatches.length]);

  useEffect(() => {
    if (!slashMenuOpen) return;
    const option = slashOptionRefs.current[activeSlashIndex];
    const list = slashListRef.current;
    if (!option || !list) return;
    const optionBounds = option.getBoundingClientRect();
    const listBounds = list.getBoundingClientRect();
    if (optionBounds.top < listBounds.top || optionBounds.bottom > listBounds.bottom) {
      option.scrollIntoView({ block: "nearest" });
    }
  }, [activeSlashIndex, slashMenuOpen, renderedSlashMatches]);

  const resumeTask = useCallback(async () => {
    if (!onResume || isStreaming || sendLocked || sendInFlightRef.current) return;
    sendInFlightRef.current = true;
    setSendPending(true);
    try { await onResume(); }
    catch (error) { toast.error(String(error)); }
    finally { sendInFlightRef.current = false; setSendPending(false); }
  }, [isStreaming, onResume, sendLocked]);

  const runComposerAction = useCallback((name: string, argument?: string, appCommandId?: string) => {
    if (inputLocked) return;
    if (name === 'model') runAppCommand('chat.model');
    if (name === 'commands') openCommandPalette();
    if (name === 'options') setMoreOptionsOpen(true);
    if (name === 'attach' && !attachmentLocked) fileInputRef.current?.click();
    if (name === 'nexus' && !nativeAgent) changeNexusMode(argument);
    if (name === 'normal' && !nativeAgent) setPlanMode(false);
    if (name === 'moa' && agentRuntime === 'api') {
      if (argument) persistRuntimePolicy(argument === 'off'
        ? { collaborationMode: 'direct' }
        : { collaborationMode: 'mixtureOfAgents', moaPreset: argument === 'on' ? moaPreset : argument as MoaPresetId });
      else { onWorkspacePane('orchestration'); setMoaPickerOpen(true); }
    }
    if (name === 'quality' && !nativeAgent) {
      if (argument) persistRuntimePolicy({ orchestrationProfile: argument as OrchestrationProfile });
      else { onWorkspacePane('orchestration'); setQualityPickerOpen(true); }
    }
    if (!['model', 'commands', 'options', 'attach', 'nexus', 'normal', 'moa', 'quality'].includes(name)) {
      if (name === 'emoji' || name === 'checkpoints') setMoreOptionsOpen(true);
      runAppCommand(appCommandId ?? `chat.${name}`);
    }
  }, [agentRuntime, attachmentLocked, changeNexusMode, inputLocked, moaPreset, nativeAgent, onWorkspacePane, persistRuntimePolicy, setPlanMode]);
  useAppCommand({ id: 'chat.mcp-context', label: 'chat.mcpContentTitle', keywords: '/mcp-context resources prompts 资源 提示模板', enabled: !inputLocked, run: () => setMcpContentOpen(true) });
  useAppCommand({ id: 'chat.orchestrator', label: 'workflows.orchestrator', keywords: 'multi-agent orchestration fleet agents 多智能体 编排', enabled: !inputLocked && (!nativeAgent || !!onOpenFleet), run: () => nativeAgent && onOpenFleet ? onOpenFleet() : onWorkspacePane('orchestration') });
  useAppCommand({ id: 'chat.worktree', label: 'chat.worktreeTitle', keywords: '/worktree git workspace 工作树', enabled: Boolean(conversationId) && !inputLocked, run: () => onWorkspacePane('worktree') });
  useAppCommand({ id: 'chat.review', label: 'chat.reviewTitle', keywords: '/review diff findings pr 审阅 评审', enabled: Boolean(conversationId) && !inputLocked, run: () => setReviewOpen(true) });
  useAppCommand({ id: 'chat.options', label: 'chat.moreOptions', keywords: '/options nexus moa quality 协作 质量 更多', enabled: !inputLocked, run: () => setMoreOptionsOpen(true) });
  useAppCommand({ id: 'chat.attach', label: 'chat.attachImage', keywords: '/attach file attachment 附件', enabled: !attachmentLocked, run: () => runComposerAction('attach') });
  useAppCommand({ id: 'chat.workflow', label: 'chat.workflows', keywords: '/workflow 工作流', enabled: !nativeAgent && !attachmentLocked, run: () => { setMoreOptionsOpen(true); setWorkflowCatalogOpen(true); } });
  useAppCommand({ id: 'chat.task-center', label: 'taskCenter.title', keywords: '/task-center history 任务 历史', enabled: !inputLocked, run: () => { setMoreOptionsOpen(true); setTaskToolsOpen(true); } });
  useAppCommand({ id: 'chat.compact', label: historyFork ? 'chat.forkNow' : 'chat.compactNow', keywords: '/fork /compact context 压缩 上下文', enabled: Boolean(conversationId && onCompact && !attachmentLocked && (historyFork || !isStreaming) && !isCompacting), run: () => onCompact?.() });
  useAppCommand({ id: 'chat.nexus', label: 'chat.nexusMode', keywords: '/nexus 协作', enabled: !nativeAgent && !inputLocked, run: () => changeNexusMode() });
  useAppCommand({ id: 'chat.moa', label: 'chat.moaMode', keywords: '/moa multi-model 多模型 协作', enabled: agentRuntime === 'api' && !inputLocked, run: () => runComposerAction('moa') });
  useAppCommand({ id: 'chat.quality', label: 'chat.qualityProfile', keywords: '/quality deep ultra 质量', enabled: !nativeAgent && !inputLocked, run: () => runComposerAction('quality') });
  useAppCommand({ id: 'chat.normal', label: 'chat.normalLabel', keywords: '/normal execute 普通 执行', enabled: !nativeAgent && !inputLocked, run: () => setPlanMode(false) });
  useAppCommand({ id: 'chat.plan', label: 'chat.planLabel', keywords: '/plan 计划', enabled: !nativeAgent && !inputLocked, run: () => setPlanMode(true) });
  useAppCommand({ id: 'chat.stop', label: 'chat.stop', keywords: '/stop 停止', enabled: isStreaming, run: onStop });
  useAppCommand({ id: 'chat.resume', label: 'chat.resumeTask', keywords: '/resume 继续', enabled: Boolean(onResume && !isStreaming && !sendLocked), run: () => { void resumeTask(); } });

  const applySlashOption = useCallback((option: SlashCommandOption) => {
    if (!slashTrigger) return;
    setDismissedSlashToken(null);

    if (option.action === "composer") {
      const before = value.slice(0, slashTrigger.start);
      const parsed = resolveComposerCommandInput(option.name, value.slice(slashTrigger.end));
      if (parsed.invalidArgument) {
        const key = commonSlashCommandKey(option.name, 'description');
        toast.error(key ? t(key) : option.description);
        return;
      }
      const nextValue = `${before}${parsed.message}`.trimStart();
      setValue(nextValue);
      setActiveSlashCommandId(null);
      persistDraft(nextValue, null);
      setCaretPosition(Math.min(slashTrigger.start, nextValue.length));
      requestAnimationFrame(() => {
        runComposerAction(option.name, parsed.argument, option.appCommandId);
      });
      return;
    }

    if (option.action === "openWorkflows") {
      const nextValue = `${value.slice(0, slashTrigger.start)}${value.slice(slashTrigger.end)}`.trimStart();
      setValue(nextValue);
      setActiveSlashCommandId(null);
      persistDraft(nextValue, null);
      setWorkflowCatalogOpen(true);
      setMoreOptionsOpen(true);
      requestAnimationFrame(() => {
        setCaretPosition(nextValue.length);
      });
      return;
    }

    if (option.action === "planMode") {
      const nextValue = `${value.slice(0, slashTrigger.start)}${value.slice(slashTrigger.end)}`.trimStart();
      setValue(nextValue);
      setActiveSlashCommandId(null);
      persistDraft(nextValue, null);
      setPlanMode(true);
      requestAnimationFrame(() => {
        editorRef.current?.focus();
        setCaretPosition(editorRef.current?.getSelection().from ?? nextValue.length);
      });
      return;
    }

    const nextValue = `${value.slice(0, slashTrigger.start)}${value.slice(slashTrigger.end)}`.trimStart();
    const nextCursor = Math.min(slashTrigger.start, nextValue.length);
    setValue(nextValue);
    setActiveSlashCommandId(option.id);
    persistDraft(nextValue, option.id);
    requestAnimationFrame(() => {
      const el = editorRef.current;
      if (el) {
        el.focus();
        el.setCursor(nextCursor);
        setCaretPosition(nextCursor);
      }
    });
  }, [persistDraft, setPlanMode, slashTrigger, value, runComposerAction, t]);

  const removeActiveSlashCommand = useCallback(() => {
    setActiveSlashCommandId(null);
    persistDraft(value, null);
    requestAnimationFrame(() => editorRef.current?.focus());
  }, [persistDraft, value]);

  const getSlashOptionTitle = useCallback((option: SlashCommandOption) => {
    const key = option.kind === "command" ? commonSlashCommandKey(option.name, "title") : null;
    return key ? t(key) : option.title;
  }, [t]);

  const getSlashOptionDescription = useCallback((option: SlashCommandOption) => {
    const key = option.kind === "command" ? commonSlashCommandKey(option.name, "description") : null;
    return key ? t(key) : option.description;
  }, [t]);

  const getSlashSourceLabel = useCallback((option: SlashCommandOption) => {
    if (option.kind === "skill") {
      return option.sourceLabel === "Built-in skill"
        ? t("chat.slashCommandBuiltInSkill")
        : t("chat.slashCommandUserSkill");
    }
    if (option.kind === "workflow") return t("chat.slashCommandKindWorkflow");
    return t("chat.slashCommandKindCommand");
  }, [t]);

  const getSlashTabLabel = useCallback((tab: SlashCommandTab) => {
    if (tab === "command") return t("chat.slashCommandTabCommands");
    if (tab === "skill") return t("chat.slashCommandTabSkills");
    if (tab === "workflow") return t("chat.slashCommandTabWorkflows");
    return t("chat.slashCommandTabAll");
  }, [t]);

  const clearDraft = useCallback(() => {
    const current = readChatInputDraft(draftKey);
    const next = {
      value: current.value === value ? "" : current.value,
      attachments: current.attachments.filter(item => !attachments.includes(item)),
      activeSlashCommandId: current.activeSlashCommandId === activeSlashCommandId ? null : current.activeSlashCommandId,
    };
    persistChatInputDraft(draftKey, next);
    if (currentDraftKeyRef.current !== draftKey) return;
    // A sent or locally consumed draft is a terminal boundary for dictation.
    // Stop the capture before clearing composer ownership so late provider
    // events cannot repopulate the next draft.
    voiceInputRef.current?.cancelCapture();
    voiceDraftSessionRef.current = null;
    voiceDraftOwnerKeyRef.current = null;
    resetInputHistoryNavigation();
    setValue(next.value);
    setAttachments(next.attachments);
    setActiveSlashCommandId(next.activeSlashCommandId);
    setPreviewAttachment(null);
    setDismissedSlashToken(null);
    setCaretPosition(0);
  }, [activeSlashCommandId, attachments, draftKey, resetInputHistoryNavigation, value]);

  const optionsForSend = useCallback((outgoingMessage: string, slashResolution: ReturnType<typeof resolveSlashCommandMessage>): ChatInputSendOptions => {
    const planModeArtifact: ArtifactPayload | null = effectivePlanModeEnabled
      ? {
          kind: "executionMode",
          mode: "plan",
          source: "toggle",
        }
      : null;
    const executionMode = slashResolution?.executionMode ?? (effectivePlanModeEnabled ? "plan" : undefined);
    const slashArtifact = slashResolution
      ? {
          ...slashResolution.artifact,
          ...(slashResolution.artifact.kind === "goal" && slashResolution.artifact.status === "resume"
            && activeGoalContext?.id && { goalId: activeGoalContext.id }),
          // The goal is projected from current durable state. Saving the
          // initial execution template in history could revive it after clear.
          ...(slashResolution.artifact.kind !== "goal" && slashResolution.message !== outgoingMessage
            ? { [LLM_CONTEXT_CONTENT_ARTIFACT_KEY]: slashResolution.message }
            : {}),
        }
      : null;
    // The runtime loads the durable goal at admission. Re-injecting it from
    // paged chat history can revive a stale objective after pause or clear.
    const userArtifacts = slashArtifact ?? planModeArtifact;
    return {
      skillIds: slashResolution?.skillIds,
      userArtifacts: (reviewDisclosure || skipPersonalMemory) && agentRuntime === 'api' ? {
        ...userArtifacts,
        ...(reviewDisclosure && {reviewNextDisclosure: true}),
        ...(skipPersonalMemory && {skipPersonalMemory: true}),
      } : userArtifacts,
      executionMode,
      powerMode: nativeAgent ? 'standard' : powerMode,
      collaborationMode: agentRuntime === 'api' ? collaborationMode : 'direct',
      moaPreset,
      moaRoles: agentRuntime==='api' && collaborationMode==='mixtureOfAgents' && moaPreset==='custom' ? moaRoles : undefined,
      orchestrationProfile: nativeAgent ? 'balanced' : orchestrationProfile,
      customOrchestration: !nativeAgent && orchestrationProfile === "custom" ? customOrchestration : null,
      visionTurnOverride,
    };
  }, [effectivePlanModeEnabled, activeGoalContext, agentRuntime, nativeAgent, reviewDisclosure, skipPersonalMemory, powerMode, collaborationMode, moaPreset, moaRoles, orchestrationProfile, customOrchestration, visionTurnOverride]);
  useImperativeHandle(voiceSendRef, () => async (prompt: string) => {
    if (agentRuntime === 'acp' && planModeEnabled) return false;
    if (inputLocked || sendInFlightRef.current || (isCompacting && !isForkWaiting)) return false;
    return onSend(prompt, undefined, {...optionsForSend(prompt, null), visionTurnOverride:null});
  }, [onSend, optionsForSend, inputLocked, isCompacting, isForkWaiting, agentRuntime, planModeEnabled]);

  const handleSend = useCallback(async (suggestion?: string) => {
    if (suggestion && (value.length > 0 || attachments.length > 0 || isStreaming)) return;
    if (inputLocked || sendInFlightRef.current) return;
    const trimmed = (suggestion ?? value).trim();
    const slashResolution = activeSlashCommand
      ? resolveSlashCommandSelection(activeSlashCommand, trimmed)
      : (trimmed ? resolveSlashCommandMessage(trimmed, nativeAgent ? allSlashOptions.filter(option => option.action === 'composer' || option.kind !== 'command') : allSlashOptions) : null);
    if (slashResolution?.localAction === "composer") {
      if (!slashOptions.some(option => option.id === slashResolution.command.id)) {
        toast.error(t('chat.commandUnavailable'));
        return;
      }
      const parsed = resolveComposerCommandInput(slashResolution.command.name, slashResolution.message);
      if (parsed.invalidArgument) {
        const key = commonSlashCommandKey(slashResolution.command.name, 'description');
        toast.error(key ? t(key) : slashResolution.command.description);
        return;
      }
      setValue(parsed.message);
      setActiveSlashCommandId(null);
      persistDraft(parsed.message, null);
      requestAnimationFrame(() => { runComposerAction(slashResolution.command.name, parsed.argument, slashResolution.command.appCommandId); });
      return;
    }
    if (slashResolution?.goalAction) {
      if (attachments.length > 0) { toast.error(t("chat.attachmentWhileRunning")); return; }
      if (slashResolution.goalAction === "usage" || !onGoalControl) {
        toast.info(t("chat.slashCommand.goal.description"));
        return;
      }
      sendInFlightRef.current = true;
      try {
        await onGoalControl(slashResolution.goalAction);
        if (currentDraftKeyRef.current === draftKey) clearDraft();
      } catch (error) {
        toast.error(String(error));
      } finally {
        sendInFlightRef.current = false;
      }
      return;
    }
    if (isStreaming && slashResolution?.artifact.kind === "goal") {
      toast.info(t("chat.goalPauseFirst"));
      return;
    }
    if (sendLocked) return;
    if (!isStreaming && onResume && !trimmed && attachments.length === 0 && !activeSlashCommand) {
      await resumeTask();
      return;
    }
    if (!trimmed && attachments.length === 0 && !activeSlashCommand) return;
    if (isStreaming && (!trimmed || attachments.length > 0)) {
      toast.error(t("chat.attachmentWhileRunning"));
      return;
    }
    if (slashResolution?.localAction === "openWorkflows") {
      setWorkflowCatalogOpen(true);
      setMoreOptionsOpen(true);
      const nextValue = slashResolution.message;
      setValue(nextValue);
      persistDraft(nextValue);
      setCaretPosition(nextValue.length);
      return;
    }
    if (slashResolution?.localAction === "companion") {
      if (attachments.length > 0) {
        toast.error(t("chat.attachmentWhileRunning"));
        return;
      }
      const commandInput = slashResolution.message;
      clearDraft();
      void api.executeCompanionCommand(commandInput)
        .then((result) => toast.success(result.message))
        .catch((error) => toast.error(String(error)));
      return;
    }
    if (slashResolution?.localAction === "compact") {
      if (!onCompact) { toast.error(t("chat.compactUnavailable")); return; }
      if (isStreaming && !historyFork) {
        toast.error(t("chat.compactWhileRunning"));
        return;
      }
      if (attachments.length === 0 && onCompact && slashResolution.message.length === 0) {
        onCompact();
        clearDraft();
        return;
      }
      toast.error(t(historyFork ? "chat.forkMustBeAlone" : "chat.compactMustBeAlone"));
      return;
    }
    if (nativeAgent && slashResolution?.executionMode === "plan") {
      toast.error(t('settings.externalAgentControls'));
      return;
    }
    if (slashResolution?.executionMode === "plan" && slashResolution.message.length === 0 && attachments.length === 0) {
      setPlanMode(true);
      clearDraft();
      return;
    }

    const outgoingMessage = slashResolution && !slashResolution.localAction
      ? (slashResolution.displayMessage || trimmed || slashResolution.message)
      : (slashResolution?.message || trimmed);
    const sendOptions = optionsForSend(outgoingMessage, slashResolution);
    if (sendOptions.executionMode === "plan") {
      setPlanMode(true);
    }
    sendInFlightRef.current = true;
    setSendPending(true);
    try {
      const uploads = attachments.length ? await encodeDraftAttachments(attachments) : undefined;
      if (currentDraftKeyRef.current !== draftKey) return;
      const accepted = await onSend(
        outgoingMessage,
        uploads,
        sendOptions,
      );
      if (accepted) {
        setReviewDisclosure(false);
        setSkipPersonalMemory(false);
        if (suggestion && followupSuggestions) setDismissedFollowupKey(followupSuggestions.key);
        clearDraft();
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      sendInFlightRef.current = false;
      setSendPending(false);
    }
  }, [draftKey, optionsForSend, activeSlashCommand, allSlashOptions, attachments, clearDraft, followupSuggestions, historyFork, inputLocked, isStreaming, nativeAgent, onCompact, onGoalControl, onResume, onSend, persistDraft, resumeTask, runComposerAction, sendLocked, setPlanMode, slashOptions, t, value]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.nativeEvent.isComposing || e.keyCode === 229) return;
      if (ghostSuggestion && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (e.key === 'Tab') {
          e.preventDefault();
          setValue(ghostSuggestion);
          persistDraft(ghostSuggestion);
          requestAnimationFrame(() => { editorRef.current?.setCursor(ghostSuggestion.length); });
          return;
        }
        if (e.key === 'Escape' && followupSuggestions) {
          e.preventDefault();
          setDismissedFollowupKey(followupSuggestions.key);
          return;
        }
      }
      if (slashMenuOpen && slashTrigger) {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          setSlashSelectedIndex((index) => Math.min(index + 1, Math.max(0, renderedSlashMatches.length - 1)));
          return;
        }
        if (e.key === "ArrowUp") {
          e.preventDefault();
          setSlashSelectedIndex((index) => Math.max(0, index - 1));
          return;
        }
        if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && slashEnabledTabs.length > 1) {
          e.preventDefault();
          const direction = e.key === "ArrowRight" ? 1 : -1;
          const currentIndex = Math.max(0, slashEnabledTabs.indexOf(slashActiveTab));
          const nextIndex = (currentIndex + direction + slashEnabledTabs.length) % slashEnabledTabs.length;
          setSlashActiveTab(slashEnabledTabs[nextIndex]);
          setSlashSelectedIndex(0);
          return;
        }
        if ((e.key === "Enter" || e.key === "Tab") && activeSlashOption) {
          e.preventDefault();
          applySlashOption(activeSlashOption);
          return;
        }
        if (e.key === "Escape") {
          e.preventDefault();
          setDismissedSlashToken(slashTrigger.token);
          return;
        }
      }
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        if (!sendLocked) {
          handleSend();
        }
        return;
      }
      if (
        (e.key === "ArrowUp" || e.key === "ArrowDown") &&
        !e.altKey &&
        !e.ctrlKey &&
        !e.metaKey &&
        !(e.nativeEvent as KeyboardEvent).isComposing
      ) {
        const navigated = navigateInputHistory(e.key === "ArrowUp" ? "up" : "down");
        if (navigated) {
          e.preventDefault();
        }
      }
    },
    [
      activeSlashOption,
      applySlashOption,
      handleSend,
      ghostSuggestion,
      followupSuggestions,
      persistDraft,
      sendLocked,
      navigateInputHistory,
      slashActiveTab,
      slashEnabledTabs,
      slashMenuOpen,
      slashTrigger,
      renderedSlashMatches.length,
    ],
  );

  const addAttachment = useCallback((blob: Blob, name: string): boolean => {
    const mediaType = getAllowedAttachmentMediaType(blob.type, name);
    if (!mediaType) return false;
    const ownerDraft = readChatInputDraft(draftKey);
    const next = { ...ownerDraft, attachments: [...ownerDraft.attachments, new DraftAttachment(blob, name, mediaType)] };
    persistChatInputDraft(draftKey, next);
    if (currentDraftKeyRef.current === draftKey) setAttachments(next.attachments);
    return true;
  }, [draftKey]);

  const addAttachmentFromDataUrl = useCallback((url: string, name: string): boolean => {
    const header = /^data:([^;]+);base64,/.exec(url);
    if (!header || !getAllowedAttachmentMediaType(header[1], name)) return false;
    try {
      return addAttachment(blobFromBase64(url.slice(header[0].length), header[1]), name);
    } catch { return false; }
  }, [addAttachment]);

  const handleFileSelect = useCallback(
    async (e: React.ChangeEvent<HTMLInputElement>) => {
      if (attachmentLocked) return;
      const files = e.target.files;
      if (!files) return;
      for (const file of Array.from(files)) {
        try {
          await addAttachment(file, file.name);
        } catch {
          // Silently skip files that fail to read
        }
      }
      e.target.value = "";
    },
    [addAttachment, attachmentLocked],
  );

  const removeAttachment = useCallback((removed: DraftAttachment) => {
    const current = readChatInputDraft(draftKey);
    const remaining = current.attachments.filter(item => item !== removed);
    persistChatInputDraft(draftKey, { ...current, attachments: remaining });
    setAttachments(remaining);
    if (previewAttachment === removed) setPreviewAttachment(null);
  }, [draftKey, previewAttachment]);

  useEffect(() => {
    // File drops outside the composer must not navigate the WebView away from Nexa.
    const preventFileNavigation = (event: DragEvent) => {
      if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
    };
    document.addEventListener("dragover", preventFileNavigation);
    document.addEventListener("drop", preventFileNavigation);
    return () => {
      document.removeEventListener("dragover", preventFileNavigation);
      document.removeEventListener("drop", preventFileNavigation);
    };
  }, []);

  useEffect(() => {
    dragCounterRef.current = 0;
    setIsDragging(false);
  }, [attachmentLocked, draftKey]);

  const handleDragOver = useCallback((e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = attachmentLocked ? "none" : "copy";
  }, [attachmentLocked]);

  const handleDragEnter = useCallback((e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.stopPropagation();
    if (attachmentLocked) return;
    dragCounterRef.current += 1;
    if (e.dataTransfer.types.includes("Files")) {
      setIsDragging(true);
    }
  }, [attachmentLocked]);

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.stopPropagation();
    dragCounterRef.current -= 1;
    if (dragCounterRef.current <= 0) {
      dragCounterRef.current = 0;
      setIsDragging(false);
    }
  }, []);

  const handleDrop = useCallback(
    async (e: React.DragEvent) => {
      if (!e.dataTransfer.types.includes("Files")) return;
      e.preventDefault();
      e.stopPropagation();
      dragCounterRef.current = 0;
      setIsDragging(false);
      if (attachmentLocked) return;
      const files = e.dataTransfer.files;
      if (!files) return;
      for (const file of Array.from(files)) {
        if (!getAllowedAttachmentMediaType(file.type, file.name)) continue;
        try {
          await addAttachment(file, file.name);
        } catch {
          // Silently skip
        }
      }
    },
    [addAttachment, attachmentLocked],
  );

  const handlePaste = useCallback(
    async (e: React.ClipboardEvent) => {
      if (attachmentLocked) return;
      const clipboardData = e.clipboardData;
      if (!clipboardData) return;

      const imageFiles = collectPastedImageFiles(clipboardData);
      if (imageFiles.length > 0) {
        e.preventDefault();
        for (const { file, name } of imageFiles) {
          try {
            await addAttachment(file, name);
          } catch (err) {
            console.error("Failed to add image attachment:", err);
            toast.error(t("chat.pasteImageFailed"));
          }
        }
        return;
      }

      const dataUrlImage = getPastedImageDataUrl(clipboardData);
      if (dataUrlImage) {
        if (addAttachmentFromDataUrl(dataUrlImage.dataUrl, dataUrlImage.name)) {
          e.preventDefault();
        }
      }
    },
    [addAttachment, addAttachmentFromDataUrl, attachmentLocked, t],
  );

  const applyWorkflowTemplate = useCallback((template: WorkflowCatalogTemplate) => {
    setValue((currentValue) => {
      const current = currentValue.trim();
      const batchGoal = current ? `${template.promptTemplate.trimEnd()}\n\n${current}` : undefined;
      const nextValue = buildWorkflowBatchPrompt(template, batchGoal);
      persistDraft(nextValue);
      return nextValue;
    });
    setWorkflowCatalogOpen(false);
    requestAnimationFrame(() => {
      editorRef.current?.focus();
    });
  }, [persistDraft]);

  const nexusRiskItems: Array<{
    Icon: typeof CircleDollarSign;
    key: TranslationKey;
  }> = [
    { Icon: CircleDollarSign, key: "chat.nexusCostRisk" },
    { Icon: Timer, key: "chat.nexusLatencyRisk" },
    { Icon: Users, key: "chat.nexusParallelRisk" },
    { Icon: ShieldCheck, key: "chat.nexusQualityRisk" },
  ];

  const workflowCatalogControl = (
    <NexaPopover
      open={workflowCatalogOpen && !slashMenuOpen}
      onOpenChange={setWorkflowCatalogOpen}
    >
      <NexaPopoverTrigger asChild>
        <button
          type="button"
          data-testid="workflow-catalog-trigger"
          disabled={attachmentLocked}
          className="flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs font-medium text-text-secondary transition-colors duration-fast ease-out hover:bg-surface-2 hover:text-text-primary disabled:pointer-events-none disabled:opacity-40"
          aria-label={t("chat.workflows")}
          aria-expanded={workflowCatalogOpen}
        >
          <Workflow className="h-3.5 w-3.5" />
          <span className="hidden sm:inline">{t("chat.workflows")}</span>
          <ChevronDown className={`h-3 w-3 transition-transform ${workflowCatalogOpen ? "rotate-180" : ""}`} />
        </button>
      </NexaPopoverTrigger>
      {workflowCatalogOpen && !slashMenuOpen && (
        <NexaPopoverContent
          data-testid="workflow-catalog-panel"
          side="top"
          align="start"
          collisionPadding={16}
          className="w-[min(64rem,calc(100vw-2rem))] overflow-hidden p-0"
        >
          <div className="flex items-center gap-2 border-b border-border/60 px-3 py-2">
            <Workflow className="h-4 w-4 text-accent" />
            <span className="text-sm font-medium text-text-primary">{t("chat.workflows")}</span>
            <span className="text-xs tabular-nums text-text-tertiary">
              {workflowCatalogLoading
                ? t("common.loading")
                : t("chat.workflowTemplateCount", { count: String(workflowTemplates.length) })}
            </span>
            <button
              type="button"
              onClick={() => setWorkflowCatalogOpen(false)}
              className="ml-auto flex h-7 w-7 items-center justify-center rounded-md text-text-tertiary transition-colors hover:bg-surface-2 hover:text-text-primary"
              aria-label={t("common.close")}
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="grid max-h-72 gap-2 overflow-y-auto p-2 sm:grid-cols-2 lg:grid-cols-3">
            {workflowTemplates.map((template) => (
              <button
                key={template.id}
                type="button"
                onClick={() => applyWorkflowTemplate(template)}
                className="min-h-[112px] rounded-lg border border-border/70 bg-surface-1/70 p-3 text-left transition-colors hover:border-accent/60 hover:bg-accent-subtle/40 focus:outline-none focus:ring-2 focus:ring-accent/30"
                aria-label={`${template.label} workflow`}
              >
                <div className="flex items-start justify-between gap-2">
                  <span className="text-sm font-medium leading-5 text-text-primary">
                    {template.label}
                  </span>
                  <span className="shrink-0 rounded-md border border-border/60 bg-surface-0 px-1.5 py-0.5 text-[10px] tabular-nums text-text-tertiary">
                    {t("chat.workflowTasks", { count: String(template.tasks.length) })}
                  </span>
                </div>
                <div className="mt-1.5 line-clamp-2 text-xs leading-5 text-text-secondary">
                  {template.description}
                </div>
                <div className="mt-2 flex flex-wrap gap-1">
                  {template.tasks.slice(0, 3).map((task) => (
                    <span
                      key={task.id}
                      className="rounded-md bg-surface-0 px-1.5 py-0.5 text-[10px] text-text-tertiary"
                    >
                      {task.roleLabel}
                    </span>
                  ))}
                </div>
              </button>
            ))}
            {!workflowCatalogLoading && workflowTemplates.length === 0 && (
              <div className="col-span-full px-3 py-6 text-center text-sm text-text-tertiary">
                {t("chat.workflowUnavailable")}
              </div>
            )}
          </div>
        </NexaPopoverContent>
      )}
    </NexaPopover>
  );

  const attachmentControl = (
    <button
      type="button"
      data-testid="chat-attachment-trigger"
      onClick={() => fileInputRef.current?.click()}
      disabled={attachmentLocked}
      className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors duration-fast ease-out cursor-pointer hover:bg-surface-2 hover:text-text-secondary disabled:pointer-events-none disabled:opacity-40"
      aria-label={t("chat.attachImage")}
    >
      <Paperclip className="h-3.5 w-3.5" />
    </button>
  );

  const modeIndicatorStyle = {
    width: "calc(50% + 0.25rem)",
    transform: effectivePlanModeEnabled ? "translateX(0)" : "translateX(calc(100% - 0.5rem))",
    borderRadius: effectivePlanModeEnabled ? "999px 2px 2px 999px" : "2px 999px 999px 2px",
    clipPath: effectivePlanModeEnabled
      ? "polygon(0 0, 100% 0, calc(100% - 0.5rem) 100%, 0 100%)"
      : "polygon(0.5rem 0, 100% 0, 100% 100%, 0 100%)",
  };

  const modeSegment = (
    <div className="flex h-7 items-center pl-1">
      <div
        data-testid="chat-mode-segment"
        className={`relative grid h-7 w-[8.75rem] shrink-0 grid-cols-2 overflow-hidden rounded-full border p-px text-[10px] font-semibold shadow-sm transition-colors duration-200 ${
          effectivePlanModeEnabled
            ? "border-accent/35 bg-accent/10 text-text-secondary"
            : "border-border/70 bg-surface-0/95 text-text-secondary"
        }`}
        role="group"
        aria-label="Message mode"
      >
        <span
          aria-hidden="true"
          data-testid="chat-mode-active-indicator"
          style={modeIndicatorStyle}
          className={`absolute bottom-px left-px top-px border shadow-sm transition-all duration-200 ease-out ${
            effectivePlanModeEnabled
              ? "border-accent/35 bg-accent text-on-accent shadow-accent/20"
              : "border-border/70 bg-surface-0 text-text-primary"
          }`}
        />
        <button
          type="button"
          data-testid="chat-plan-mode"
          onClick={() => setPlanMode(true)}
          disabled={attachmentLocked}
          aria-pressed={effectivePlanModeEnabled}
          className={`relative z-10 col-start-1 row-start-1 flex min-w-0 items-center justify-center rounded-full pl-2 pr-3 transition-colors duration-200 disabled:pointer-events-none disabled:opacity-45 ${
            effectivePlanModeEnabled ? "text-on-accent" : "text-text-tertiary hover:text-text-primary"
          }`}
        >
          <span className="truncate">{t("chat.planLabel")}</span>
        </button>
        <span
          aria-hidden="true"
          data-testid="chat-mode-divider"
          className={`pointer-events-none absolute inset-y-px left-1/2 z-20 flex w-3 -translate-x-1/2 items-center justify-center text-[10px] font-medium leading-none transition-colors duration-200 ${
            effectivePlanModeEnabled ? "text-accent/70" : "text-text-tertiary/70"
          }`}
        >
          /
        </span>
        <button
          type="button"
          data-testid="chat-normal-mode"
          onClick={() => setPlanMode(false)}
          disabled={attachmentLocked}
          aria-pressed={!effectivePlanModeEnabled}
          className={`relative z-10 col-start-2 row-start-1 flex min-w-0 items-center justify-center rounded-full pl-3 pr-2 transition-colors duration-200 disabled:pointer-events-none disabled:opacity-45 ${
            effectivePlanModeEnabled ? "text-text-tertiary hover:text-text-primary" : "text-text-primary"
          }`}
        >
          <span className="truncate">{t("chat.normalLabel")}</span>
        </button>
      </div>
    </div>
  );
  const planModeBanner = effectivePlanModeEnabled ? (
    <div
      data-testid="chat-plan-mode-banner"
      className="flex min-w-0 items-center gap-2 rounded-lg border border-accent/25 bg-accent/10 px-2.5 py-2 text-xs text-text-secondary"
    >
      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-accent/25 bg-surface-0/70 text-accent">
        <BrainCircuit className="h-3.5 w-3.5" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium text-text-primary">Plan mode</div>
        <div className="truncate text-[11px] text-text-tertiary">
          Read-only proposal. Approve the plan card to switch into implementation.
        </div>
      </div>
      <button
        type="button"
        onClick={() => setPlanMode(false)}
        className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors hover:bg-surface-0 hover:text-text-primary"
        aria-label={t("common.close")}
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  ) : null;
  const nexusModeEnabled = powerMode === "nexus";
  const nexusModeBanner = nexusModeEnabled ? (
    <div
      data-testid="chat-nexus-mode-banner"
      className="flex min-w-0 items-center gap-2 rounded-lg border border-violet-400/25 bg-linear-to-r from-violet-500/12 via-accent/8 to-transparent px-2.5 py-2 text-xs text-text-secondary"
    >
      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-violet-400/25 bg-surface-0/70 text-violet-300">
        <Sparkles className="h-3.5 w-3.5" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium text-text-primary">{t("chat.nexusMode")}</div>
        <div className="truncate text-[11px] text-text-tertiary">{t("chat.nexusBannerSummary")}</div>
      </div>
      <button
        type="button"
        onClick={() => setNexusDialogOpen(true)}
        className="shrink-0 rounded-md px-2 py-1 text-[11px] font-medium text-violet-300 transition-colors hover:bg-surface-0/70 hover:text-violet-200"
      >
        {t("chat.nexusDetails")}
      </button>
      <button
        type="button"
        onClick={() => setPowerMode("standard")}
        className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors hover:bg-surface-0 hover:text-text-primary"
        aria-label={t("chat.nexusDisable")}
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  ) : null;
  const moaModeEnabled = agentRuntime==='api' && collaborationMode === "mixtureOfAgents";
  const architecture = modelConnections.length ? <ArchitectureMenu key={draftKey}
    open={architectureOpen} onOpenChange={setArchitectureOpen}
    connections={modelConnections} mainId={agentId} mainModel={draftModel}
    supported={agentRuntime==='api'} disabled={inputLocked || isStreaming}
    active={moaModeEnabled} preset={moaPreset} roles={moaRoles}
    onApply={roles=>persistRuntimePolicy(roles
      ? {collaborationMode:'mixtureOfAgents',moaPreset:'custom',moaRoles:roles}
      : {collaborationMode:'direct'})}
    onAdvanced={()=>onWorkspacePane('orchestration')}
  /> : null;
  const moaModeBanner = moaModeEnabled ? (
    <div
      data-testid="chat-moa-mode-banner"
      className="flex min-w-0 items-center gap-2 rounded-lg border border-cyan-400/25 bg-cyan-500/8 px-2.5 py-2 text-xs text-text-secondary"
    >
      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-cyan-400/25 bg-surface-0/70 text-cyan-300">
        <Users className="h-3.5 w-3.5" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium text-text-primary">
          {t("chat.moaMode")} · {t(`chat.moaPreset.${moaPreset}` as TranslationKey)}
        </div>
        <div className="truncate text-[11px] text-text-tertiary">{t("chat.moaBannerSummary")}</div>
      </div>
      <span className="hidden shrink-0 rounded-full border border-cyan-400/20 px-2 py-0.5 text-[10px] text-cyan-300 sm:inline">
        {nexusModeEnabled ? t("chat.moaWithNexus") : t("chat.moaIndependent")}
      </span>
      <button
        type="button"
        onClick={() => persistRuntimePolicy({ collaborationMode: "direct" })}
        className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors hover:bg-surface-0 hover:text-text-primary"
        aria-label={t("chat.moaDisable")}
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  ) : null;
  const qualityProfileBanner = orchestrationProfile !== "balanced" ? (
    <div
      data-testid="chat-quality-profile-banner"
      className="rounded-lg border border-amber-400/25 bg-amber-500/8 px-2.5 py-2 text-xs text-text-secondary"
    >
      <div className="flex min-w-0 items-center gap-2">
        <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-amber-400/25 bg-surface-0/70 text-amber-300">
          <ShieldCheck className="h-3.5 w-3.5" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="truncate font-medium text-text-primary">
            {t(`chat.qualityProfile.${orchestrationProfile}` as TranslationKey)}
          </div>
          <div className="truncate text-[11px] text-text-tertiary">{t("chat.qualityProfileSummary")}</div>
        </div>
        <button
          type="button"
          onClick={() => persistRuntimePolicy({ orchestrationProfile: "balanced" })}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors hover:bg-surface-0 hover:text-text-primary"
          aria-label={t("chat.qualityProfileReset")}
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
      {orchestrationProfile === "custom" && (
        <div className="mt-2 grid grid-cols-2 gap-2 border-t border-amber-400/15 pt-2 sm:grid-cols-4">
          {([
            ["maxIterations", "chat.qualityCustomIterations", 0, 4294967295, 1],
            ["maxParallel", "chat.qualityCustomParallel", 1, 8, 1],
            ["maxCallsPerTurn", "chat.qualityCustomCalls", 1, 4294967295, 1],
            ["delegatedTokenBudget", "chat.qualityCustomTokenBudget", 1, 4294967295, 1],
            ["retryLimit", "chat.qualityCustomRetries", 0, 5, 1],
            ["minEvidenceSources", "chat.qualityCustomEvidence", 0, 8, 1],
            ["verificationReservePercent", "chat.qualityCustomReserve", 10, 50, 5],
          ] as const).map(([field, label, min, max, step]) => (
            <label key={field} className="min-w-0 text-[10px] text-text-tertiary">
              <span className="mb-1 block truncate">{t(label)}</span>
              <input
                data-testid={`chat-quality-custom-${field}`}
                type="number"
                min={min}
                max={max}
                step={step}
                placeholder={t("chat.contextPolicyAutomatic")}
                value={customOrchestration[field] ?? ""}
                onChange={(event) => {
                  const input = event.currentTarget;
                  const value = input.value === "" ? null :
                    Math.min(max, Math.max(min, Math.trunc(input.valueAsNumber)));
                  persistRuntimePolicy({
                    customOrchestration: { ...customOrchestration, [field]: value },
                  });
                }}
                className="h-7 w-full rounded-md border border-border/70 bg-surface-0 px-2 text-xs text-text-primary outline-none focus:border-amber-400/45"
              />
            </label>
          ))}
        </div>
      )}
    </div>
  ) : null;

  const hasDraft = Boolean(value.trim() || attachments.length || activeSlashCommand);
  const stopAction = isStreaming && (!hasDraft || attachments.length > 0);
  const resumeAction = !hasDraft && !isStreaming && !!onResume;
  const callAction = duplexAvailable && (duplexActive || !sendLocked) && !hasDraft && !isStreaming && !onResume;
  const agentMode = {executionMode: effectivePlanModeEnabled ? 'plan' as const : 'normal' as const,
    powerMode: nativeAgent ? 'standard' as const : powerMode,
    collaborationMode: agentRuntime === 'api' ? collaborationMode : 'direct' as const};
  const primaryLabel = stopAction ? t('chat.stop') : resumeAction ? t('chat.resumeTask') : t(isStreaming ? 'chat.steeringMessage' : 'chat.send');
  const primaryClass = 'flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-text-primary text-surface-0 transition-colors hover:bg-text-secondary focus-visible:ring-2 focus-visible:ring-accent disabled:bg-surface-2 disabled:text-text-tertiary';
  return (
    <NexaPopover
      open={slashMenuOpen}
      onOpenChange={(open) => {
        if (!open && slashTrigger) setDismissedSlashToken(slashTrigger.token);
      }}
    >
    <div
      data-testid="chat-input"
      data-theme-surface="transparent"
      data-placement={placement}
      data-dragging={isDragging ? "true" : "false"}
      className={`relative min-w-0 w-full max-w-full px-4 py-3 transition-colors ${
        isDragging ? "ring-2 ring-accent/50 bg-accent-subtle" : ""
      }`}
      onDragOver={handleDragOver}
      onDragEnter={handleDragEnter}
      onDragLeave={handleDragLeave}
      onDropCapture={handleDrop}
    >
      {isDragging && (
        <div className="absolute inset-0 z-10 flex items-center justify-center rounded-lg border-2 border-dashed border-accent bg-accent-subtle/50 pointer-events-none">
          <span className="text-sm font-medium text-accent">
            {t("chat.dragDropHint")}
          </span>
        </div>
      )}

      {visibleFollowups && <div data-testid="followup-suggestions" aria-label={t('chat.followupSuggestions')} className={`mb-2 grid grid-cols-1 gap-1.5 ${visibleFollowups.items.length === 2 ? 'sm:grid-cols-2' : 'sm:grid-cols-3'}`}>
        {visibleFollowups.items.map((item, index) => <button key={item.prompt} type="button" onClick={() => void handleSend(item.prompt)}
          className="group min-w-0 rounded-xl border border-border/60 bg-surface-1/70 px-3 py-2 text-left transition-colors hover:border-accent/45 hover:bg-accent-subtle focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40">
          <span className="flex items-center gap-1.5 text-xs font-medium text-text-primary"><Sparkles className={`h-3 w-3 shrink-0 ${index === 0 ? 'text-accent' : 'text-text-tertiary'}`} aria-hidden="true" />{item.label}</span>
          <span className="mt-1 line-clamp-2 block text-[11px] leading-4 text-text-secondary">{item.prompt}</span>
        </button>)}
      </div>}

      {slashMenuOpen && slashTrigger && (
        <NexaPopoverContent
          data-testid="slash-command-menu"
          side="top"
          align="start"
          collisionPadding={16}
          onOpenAutoFocus={(event) => event.preventDefault()}
          onCloseAutoFocus={(event) => event.preventDefault()}
          onFocusOutside={event => {
            // The native field and the hydrated editor are the same input.
            if (event.target instanceof Node && draftAnchor.current?.contains(event.target)) event.preventDefault();
          }}
          className="nexa-command-overlay w-[min(34rem,calc(100vw-2rem))] overflow-hidden p-0"
        >
          <div className="border-b border-border/60 px-2.5 py-1.5">
            <div className="flex min-h-7 items-center gap-2">
              <Command className="h-3.5 w-3.5 shrink-0 text-accent" />
              <div className="min-w-0">
                <div className="text-xs font-medium text-text-primary">{t("chat.slashCommands")}</div>
                <div className="truncate text-[10px] text-text-tertiary">/{slashTrigger.query}</div>
              </div>
              <div
                data-testid={hiddenSlashMatchCount > 0 ? "slash-command-hidden-count" : undefined}
                className="ml-auto rounded-md border border-border/60 bg-surface-1 px-1.5 py-0.5 text-[10px] uppercase text-text-tertiary"
                aria-label={t("chat.slashCommandCount", { count: String(visibleSlashMatches.length) })}
              >
                {visibleSlashMatches.length === 0
                  ? t("chat.slashCommandNoMatch")
                  : hiddenSlashMatchCount > 0
                    ? `${renderedSlashMatches.length} +${hiddenSlashMatchCount}`
                    : visibleSlashMatches.length}
              </div>
            </div>

            <TabStrip className="mt-1.5 grid grid-cols-4 gap-1 rounded-md border border-border/50 bg-surface-1 p-0.5"
              role="tablist" aria-label={t("chat.slashCommands")} indicator="inset-0 rounded bg-surface-0 shadow-sm ring-1 ring-border/60">
              {SLASH_COMMAND_TABS.map((tab) => {
                const selected = tab === slashActiveTab;
                const count = slashTabCounts[tab];
                const disabledTab = tab !== "all" && count === 0;
                return (
                  <TabButton
                    key={tab}
                    data-testid={`slash-command-tab-${tab}`}
                    role="tab"
                    selected={selected}
                    disabled={disabledTab}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => {
                      setSlashActiveTab(tab);
                      setSlashSelectedIndex(0);
                    }}
                    className={`flex min-w-0 items-center justify-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                      selected
                        ? "text-text-primary"
                        : "text-text-tertiary hover:bg-surface-2 hover:text-text-primary disabled:cursor-not-allowed disabled:opacity-35"
                    }`}
                  >
                    <span className="truncate">{getSlashTabLabel(tab)}</span>
                    <span className="shrink-0 tabular-nums text-[10px] opacity-70">{count}</span>
                  </TabButton>
                );
              })}
            </TabStrip>
          </div>

          {visibleSlashMatches.length > 0 ? (
            <>
              <div
                key={slashActiveTab}
                ref={slashListRef}
                data-testid="slash-command-list"
                className="nexa-tab-panel max-h-52 overflow-y-auto p-1"
                role="listbox"
                aria-label={t("chat.slashCommands")}
              >
                {renderedSlashMatches.map((option, index) => {
                const active = index === activeSlashIndex;
                const Icon = option.kind === "skill" ? BrainCircuit : option.kind === "workflow" ? Workflow : Command;
                const optionTitle = getSlashOptionTitle(option);
                const optionDescription = getSlashOptionDescription(option);
                return (
                  <button
                    key={option.id}
                    ref={(node) => {
                      slashOptionRefs.current[index] = node;
                    }}
                    type="button"
                    role="option"
                    aria-selected={active}
                    data-testid={`slash-command-option-${option.name}`}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => applySlashOption(option)}
                    className={`grid w-full grid-cols-[1.5rem_minmax(0,1fr)_auto] items-center gap-1.5 rounded-md px-1.5 py-1 text-left transition-colors ${
                      active
                        ? "bg-accent-subtle text-text-primary ring-1 ring-accent/25"
                        : "text-text-secondary hover:bg-surface-1 hover:text-text-primary"
                    }`}
                  >
                    <span
                      className={`flex h-6 w-6 items-center justify-center rounded-md border ${
                        active
                          ? "border-accent/35 bg-accent/10 text-accent"
                          : "border-border/60 bg-surface-1 text-text-tertiary"
                      }`}
                    >
                      <Icon className="h-3.5 w-3.5" />
                    </span>
                    <span className="min-w-0">
                      <span className="flex min-w-0 items-baseline gap-2">
                        <span className="shrink-0 font-mono text-[12px] text-accent">/{option.name}</span>
                        <span className="truncate text-xs font-medium text-text-primary">{optionTitle}</span>
                      </span>
                      <span className="mt-0.5 block truncate text-[10px] leading-3 text-text-tertiary">
                        {optionDescription}
                      </span>
                    </span>
                    <span className="hidden max-w-24 truncate rounded-md border border-border/50 bg-surface-1 px-1.5 py-0.5 text-[10px] text-text-tertiary sm:block">
                      {getSlashSourceLabel(option)}
                    </span>
                  </button>
                );
              })}
              </div>

              {activeSlashOption && (
                <div className="hidden border-t border-border/60 px-2.5 py-1.5 sm:block">
                  <div className="flex min-w-0 items-center gap-2 text-[11px]">
                    <span className="shrink-0 font-mono text-accent">/{activeSlashOption.name}</span>
                    <span className="shrink-0 rounded border border-border/50 bg-surface-1 px-1.5 py-0.5 text-[10px] text-text-tertiary">
                      {getSlashSourceLabel(activeSlashOption)}
                    </span>
                    <span className="truncate font-medium text-text-primary">
                      {getSlashOptionTitle(activeSlashOption)}
                    </span>
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-text-tertiary">
                    {getSlashOptionDescription(activeSlashOption)}
                  </div>
                </div>
              )}
            </>
          ) : (
            <div className="px-3 py-4 text-center text-xs text-text-tertiary">
              {t("chat.slashCommandNoResults")}
            </div>
          )}
        </NexaPopoverContent>
      )}

      <div className="space-y-2">
        <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-2 gap-y-1">
          <div
            data-testid="chat-composer-primary-controls"
            className="flex max-w-full flex-wrap items-center gap-1.5"
          >
            {!nativeAgent && modeSegment}
            {nativeAgent && <span className="text-xs text-text-tertiary" title={t('settings.externalAgentControls')}>{t('settings.externalAgents')}</span>}
          </div>
          {contextIndicator}
        </div>
        {planModeBanner}
        {!nativeAgent && nexusModeBanner}
        {agentRuntime === 'api' && moaModeBanner}
        {!nativeAgent && (orchestrationProfile !== 'custom' || workspacePane !== 'orchestration') && qualityProfileBanner}

        <div
          data-testid="chat-composer-surface"
          data-theme-surface="panel"
          data-theme-readable="true"
          style={{ boxShadow: 'none', outline: 'none' }}
          className={`chat-composer-surface overflow-visible rounded-xl border bg-surface-0 transition-colors duration-fast ${
            effectivePlanModeEnabled ? "border-accent/35" : "border-border/80"
          }`}
        >
        <CollapsibleMotion
          open={Boolean(activeSlashCommand)}
          testId="active-slash-command-motion"
          contentClassName="border-b border-border/35 bg-linear-to-r from-accent/10 via-accent/4 to-transparent"
        >
          {activeSlashCommand ? (
            <div
              data-testid="active-slash-command"
              className="flex items-center px-3 py-2"
            >
              <button
                type="button"
                data-testid="remove-active-slash-command"
                onClick={removeActiveSlashCommand}
                className="group inline-flex max-w-full items-center gap-2 rounded-full border border-accent/30 bg-accent/12 py-1 pl-2.5 pr-1.5 text-xs text-accent shadow-[0_4px_14px_rgba(80,100,255,0.12)] transition hover:border-accent/55 hover:bg-accent/18"
                aria-label={t('chat.removeActiveSlashCommand', { command: getSlashOptionTitle(activeSlashCommand) })}
              >
                <Sparkles size={12} className="shrink-0" />
                <span className="truncate font-medium">/{activeSlashCommand.name}</span>
                <span className="hidden truncate text-[10px] text-text-secondary sm:inline">
                  {getSlashOptionTitle(activeSlashCommand)}
                </span>
                <span className="grid h-5 w-5 shrink-0 place-items-center rounded-full text-text-tertiary transition group-hover:bg-surface-1 group-hover:text-text-primary">
                  <X size={11} />
                </span>
              </button>
            </div>
          ) : null}
        </CollapsibleMotion>
        {hasImageAttachments && <VisionTurnSelector ask={askAboutVision} value={visionTurnOverride} onChange={setVisionTurnOverride}/>}
        {attachments.length > 0 && (
          <div data-testid="chat-attachments" className="flex flex-wrap gap-1.5 px-3 pt-2">
            {attachments.map((att, i) => (
              <div key={i} className="relative group">
                {att.mediaType.startsWith("image/") ? (
                  <button
                    type="button"
                    data-testid="chat-attachment-thumbnail"
                    onClick={() => setPreviewAttachment(att)}
                    className="block h-10 w-10 overflow-hidden rounded-md border border-border bg-surface-2 transition-colors hover:border-accent/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/35"
                    aria-label={att.originalName}
                    title={att.originalName}
                  >
                    <DraftImage
                      attachment={att}
                      alt=""
                      className="h-full w-full object-cover"
                    />
                  </button>
                ) : (
                  <div className="flex h-10 w-10 items-center justify-center rounded-md border border-border bg-surface-2">
                    <FileText className="h-4 w-4 text-text-tertiary" />
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => removeAttachment(att)}
                  className="absolute -right-1.5 -top-1.5 flex h-4 w-4 items-center justify-center rounded-full bg-danger text-[10px] leading-none text-white opacity-0 transition-opacity cursor-pointer group-hover:opacity-100"
                  aria-label={t("chat.removeAttachment")}
                >
                  <X className="h-3 w-3" />
                </button>
                <span className="absolute bottom-0 left-0 right-0 truncate rounded-b-md bg-black/50 px-1 text-[9px] text-white">
                  {att.originalName}
                </span>
              </div>
            ))}
          </div>
        )}
        {isStreaming && attachments.length > 0 && <p role="status" className="px-3 py-1.5 text-xs text-text-tertiary">{t('chat.attachmentsNextMessage')}</p>}

        <input
          ref={fileInputRef}
          type="file"
          accept="image/jpeg,image/png,image/gif,image/webp,.jpg,.jpeg,.png,.gif,.webp,.pdf,.txt,.md,.csv,.json,.docx,.xlsx,.pptx,.doc,.xls,.ppt"
          multiple
          hidden
          onChange={handleFileSelect}
        />

        {!inputLocked && !isStreaming && !activeSlashCommandId && <PromptUpgrade key={JSON.stringify([draftKey, agentId, draftModel])} draft={value}
          model={agentRuntime === 'api' ? draftModel : undefined}
          refine={agentId && draftModel && agentRuntime === 'api' ? text => api.refineChatDraft(agentId, draftModel, text) : undefined} onApply={next => applyInputHistoryValue(next, 'end')}/>}
        <NexaPopoverAnchor asChild>
        <div ref={draftAnchor} className="relative">
        {ghostSuggestion && <div data-testid="chat-input-ghost" aria-hidden="true" className="pointer-events-none absolute inset-x-0 top-0 px-4 pb-3 pt-3.5 text-sm leading-6 text-text-tertiary/70">
          <span className="line-clamp-2">{ghostSuggestion}</span><kbd className="ml-1 rounded border border-border px-1 text-[10px]">Tab</kbd>
        </div>}
        <MarkdownDraftEditor
          testId="chat-input-textarea"
          draftKey={draftKey}
          editorRef={editorRef}
          {...holdToDictate}
          value={value}
          onChange={(nextValue) => {
            resetInputHistoryNavigation();
            setValue(nextValue);
            persistDraft(nextValue);
            setDismissedSlashToken(null);
          }}
          onKeyDownCapture={handleKeyDown}
          onCursor={setCaretPosition}
          onPasteCapture={handlePaste}
          placeholder={ghostSuggestion ? '' : isCompacting && !isForkWaiting ? `${t(historyFork ? "chat.forking" : "chat.compacting")} (>_<)` : t("chat.placeholder")}
          label={t("chat.placeholder")}
          description={[ghostSuggestion && t('chat.followupTabHint', { prompt: ghostSuggestion }), !inputLocked && t('voice.holdComposerToDictate')].filter(Boolean).join(' ') || undefined}
          disabled={inputLocked}
          className="desktop-draft w-full text-sm leading-6 text-text-primary"
        />
        </div>
        </NexaPopoverAnchor>

        <div id="chat-advanced-options" data-testid="chat-advanced-options" hidden={!moreOptionsOpen} className="border-t border-border/35 p-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <NexaPopover open={moreOptionsOpen && taskToolsOpen && !slashMenuOpen} onOpenChange={setTaskToolsOpen}>
              <NexaPopoverTrigger asChild>
                <button
                  type="button"
                  data-testid="chat-task-tools-trigger"
                  disabled={inputLocked}
                  className="flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs font-medium text-text-secondary hover:bg-surface-2 hover:text-text-primary disabled:pointer-events-none disabled:opacity-40"
                  aria-label={t('taskCenter.title')}
                >
                  <ClipboardList className="h-3.5 w-3.5" />
                  <span>{t('taskCenter.title')}</span>
                </button>
              </NexaPopoverTrigger>
              {moreOptionsOpen && taskToolsOpen && !slashMenuOpen && (
                <NexaPopoverContent
                  data-testid="chat-task-tools-panel"
                  aria-label={t('taskCenter.title')}
                  side="top"
                  align="start"
                  collisionPadding={16}
                  className="max-h-[var(--radix-popover-content-available-height)] w-[min(36rem,calc(100vw-2rem))] overflow-y-auto p-0"
                >
                  <TaskHome projectId={projectId} />
                </NexaPopoverContent>
              )}
            </NexaPopover>
            <label className="flex items-center gap-1 text-xs"><span>{t('evidence.projectMode')}</span><NexaSelect value={studio ? 'studio' : 'everyday'} onChange={event=>setStudio(event.target.value==='studio')}>
              <option value="everyday">{t('evidence.everyday')}</option><option value="studio">{t('evidence.studio')}</option></NexaSelect></label>
            {agentRuntime === 'api' && <label className="flex items-center gap-1.5 px-2 text-xs text-text-secondary">
              <input type="checkbox" checked={reviewDisclosure} onChange={event => setReviewDisclosure(event.target.checked)} />
              {t('evidence.reviewRequest')}
            </label>}
            {agentRuntime === 'api' && <label className="flex min-h-8 items-center gap-1.5 px-2 text-xs text-text-secondary"
              title={t('chat.skipPersonalMemoryHint')}>
              <input type="checkbox" checked={skipPersonalMemory} disabled={isStreaming || inputLocked}
                onChange={event => setSkipPersonalMemory(event.target.checked)} />
              {t('chat.skipPersonalMemory')}
            </label>}
            {!nativeAgent && workflowCatalogControl}
            <button type="button" disabled={inputLocked || (nativeAgent && !onOpenFleet)} className="flex min-h-8 items-center gap-1.5 rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2" onClick={() => runAppCommand('chat.orchestrator')}><Users size={14}/>{t('workflows.orchestrator')}</button>
            {conversationId && onCompact && (
              <button
                type="button"
                data-testid="chat-compact"
                onClick={onCompact}
                disabled={attachmentLocked || (!historyFork && isStreaming) || isCompacting}
                className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-text-tertiary transition-colors duration-fast ease-out cursor-pointer hover:bg-surface-2 hover:text-text-secondary disabled:pointer-events-none disabled:opacity-40"
                aria-label={t(historyFork ? "chat.fork" : "chat.compact")}
                title={t(historyFork ? "chat.forkDescription" : "chat.compactNow")}
              >
                {isCompacting ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <ArchiveRestore className="h-3.5 w-3.5" />
                )}
              </button>
            )}
            {conversationId && onRestoreCheckpoint && (
              <CheckpointMenu
                conversationId={conversationId}
                onRestore={onRestoreCheckpoint}
                onBranch={onBranchCheckpoint}
              />
            )}

            <EmojiPicker
              onEmojiSelect={(emoji) => {
                setValue((prev) => {
                  const nextValue = prev + emoji;
                  persistDraft(nextValue);
                  return nextValue;
                });
                editorRef.current?.focus();
              }}
              disabled={inputLocked}
            />
            <button type="button" disabled={inputLocked} onClick={() => runAppCommand('chat.mcp-context')} className="flex h-8 items-center rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2">{t('chat.mcpContentTitle')}</button>
            {conversationId && <button type="button" disabled={inputLocked} onClick={() => runAppCommand('chat.worktree')} className="flex h-8 items-center rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2">{t('chat.worktreeTitle')}</button>}
            {studio && <button type="button" disabled={inputLocked || !conversationId} onClick={() => runAppCommand('chat.review')} className="flex h-8 items-center rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2">{t('chat.reviewTitle')}</button>}
            <button type="button" onClick={openCommandPalette} className="flex h-8 items-center gap-1.5 rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2"><Command className="h-3.5 w-3.5" />{t('nav.commandPalette')}</button>
          </div>
        </div>
        <div data-testid="chat-input-toolbar" className="flex min-h-11 flex-wrap items-center justify-between gap-2 border-t border-border/35 px-2.5 py-2">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1">
            {typeof sessionControls === 'function' ? sessionControls(architecture) : sessionControls}
            {attachmentControl}
            <button type="button" data-testid="chat-more-options" aria-expanded={moreOptionsOpen} aria-controls="chat-advanced-options" aria-label={t("chat.moreOptions")} title={t("chat.moreOptions")} onClick={() => setMoreOptionsOpen(!moreOptionsOpen)} className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-text-secondary hover:bg-surface-2"><Ellipsis className="h-4 w-4" /></button>
          </div>

          <ScreenCaptureButton agentMode={agentMode} draftKey={draftKey} disabled={attachmentLocked} dictating={dictating || panelDictating} onCapture={addAttachmentFromDataUrl} />
          <DuplexMicrophone><VoiceInputButton
            ref={voiceInputRef}
            onDictationEvent={handleVoiceDictationEvent}
            onBusyChange={setDictating}
            disabled={inputLocked || panelDictating}
          /></DuplexMicrophone>

          {callAction ? <DuplexCallButton className={primaryClass} disabled={dictating || panelDictating} mode={agentMode}/> :
            <button type="button" onClick={stopAction ? onStop : () => void handleSend()}
              disabled={!stopAction && (sendLocked || (!hasDraft && !resumeAction) || (isStreaming && attachments.length > 0))}
              data-testid={stopAction ? 'chat-stop' : 'chat-send'} className={primaryClass}
              title={primaryLabel} aria-label={primaryLabel}>
              <span className="composer-submit-icon" key={primaryLabel}>{stopAction ? <Square size={14}/> : sendPending ? <Loader2 size={16} className="animate-spin"/> :
                resumeAction ? <Play size={14}/> : isStreaming ? <CornerDownRight size={16}/> : <ArrowUp size={16} strokeWidth={2.4}/>}</span>
            </button>}
        </div>
        </div>
      </div>
      <AnimatePresence>
        {nexusActivationVisible && (
          <motion.div
            data-testid="nexus-activation-effect"
            aria-hidden="true"
            className="pointer-events-none fixed inset-0 z-[70] overflow-hidden"
            style={{
              background:
                "radial-gradient(ellipse at 50% 74%, rgba(139, 92, 246, 0.13) 0%, rgba(14, 7, 30, 0.62) 34%, rgba(2, 1, 8, 0.82) 100%)",
            }}
            initial={{ opacity: 0 }}
            animate={{ opacity: [0, 1, 0.92, 0] }}
            transition={{ duration: 1.35, times: [0, 0.12, 0.72, 1], ease: "easeOut" }}
            onAnimationComplete={() => setNexusActivationVisible(false)}
          >
            <motion.div
              className="absolute inset-x-0 top-[74%] h-px origin-center bg-linear-to-r from-transparent via-violet-100 to-transparent shadow-[0_0_34px_8px_rgba(139,92,246,0.72)]"
              initial={{ scaleX: 0.01, opacity: 0 }}
              animate={{ scaleX: [0.01, 1.15, 0.7], opacity: [0, 1, 0] }}
              transition={{ duration: 1.05, times: [0, 0.38, 1], ease: [0.16, 1, 0.3, 1] }}
            />
            {[0, 0.12, 0.24].map((delay, index) => (
              <div
                key={delay}
                className="absolute left-1/2 top-[74%] h-64 w-64 -translate-x-1/2 -translate-y-1/2"
              >
                <motion.div
                  className="h-full w-full rounded-full border border-violet-300/80"
                  style={{ boxShadow: "0 0 38px rgba(139, 92, 246, 0.28), inset 0 0 24px rgba(196, 181, 253, 0.12)" }}
                  initial={{ scale: 0.06, opacity: 0 }}
                  animate={{ scale: [0.06, 0.18, 2.9 + index * 0.42], opacity: [0, 0.88, 0] }}
                  transition={{ duration: 1.1, delay, times: [0, 0.18, 1], ease: [0.16, 1, 0.3, 1] }}
                />
              </div>
            ))}
            <div className="absolute left-1/2 top-[74%] -translate-x-1/2 -translate-y-1/2">
              <motion.div
                className="h-44 w-px origin-center bg-white shadow-[0_0_18px_5px_rgba(196,181,253,0.9),0_0_64px_18px_rgba(109,40,217,0.68)]"
                initial={{ scaleY: 0, opacity: 0 }}
                animate={{ scaleY: [0, 1, 0.06], opacity: [0, 1, 0] }}
                transition={{ duration: 0.82, times: [0, 0.32, 1], ease: [0.16, 1, 0.3, 1] }}
              />
            </div>
            <motion.div
              className="absolute inset-x-0 top-[54%] text-center font-mono text-base font-semibold tracking-[0.55em] text-violet-50 drop-shadow-[0_0_16px_rgba(196,181,253,1)]"
              initial={{ opacity: 0, y: 10, filter: "blur(8px)" }}
              animate={{ opacity: [0, 1, 0], y: [10, 0, -8], filter: ["blur(8px)", "blur(0px)", "blur(5px)"] }}
              transition={{ duration: 1.1, times: [0, 0.32, 1], ease: "easeOut" }}
            >
              NEXUS
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
      <Modal
        open={previewAttachment !== null}
        onClose={() => setPreviewAttachment(null)}
        title={previewAttachment?.originalName ?? ""}
      >
        {previewAttachment && editImage && <button type="button" className="mb-3 rounded-lg bg-accent/10 px-3 py-2 text-sm text-accent" onClick={() => {
          const selected = previewAttachment;
          setPreviewAttachment(null);
          void selected.dataUrl().then(src => editImage({ src, name: selected.originalName })).catch(error => toast.error(String(error)));
        }}>{t('chat.imageEditTitle')}</button>}
        {previewAttachment && (
          <DraftImage
            data-testid="chat-attachment-preview"
            attachment={previewAttachment}
            alt={previewAttachment.originalName}
            className="mx-auto max-h-[68vh] max-w-full rounded-lg object-contain"
          />
        )}
      </Modal>
      <Modal
        open={nexusDialogOpen}
        onClose={() => setNexusDialogOpen(false)}
        title={t("chat.nexusDialogTitle")}
        surfaceClassName="bg-surface-0"
        footer={(
          <>
            <button
              type="button"
              onClick={() => setNexusDialogOpen(false)}
              className="rounded-md px-3 py-2 text-sm text-text-secondary transition-colors hover:bg-surface-3 hover:text-text-primary"
            >
              {t("common.cancel")}
            </button>
            <button
              type="button"
              data-testid="chat-nexus-confirm"
              onClick={() => {
                if (nexusModeEnabled) {
                  setPowerMode("standard");
                  setNexusDialogOpen(false);
                } else {
                  activateNexusMode();
                }
              }}
              className={`rounded-md px-3 py-2 text-sm font-medium transition-colors ${
                nexusModeEnabled
                  ? "bg-danger/12 text-danger hover:bg-danger/20"
                  : "bg-violet-500 text-white hover:bg-violet-400"
              }`}
            >
              {t(nexusModeEnabled ? "chat.nexusDisable" : "chat.nexusEnable")}
            </button>
          </>
        )}
      >
        <div data-testid="chat-nexus-dialog" className="space-y-4">
          <div className="rounded-lg border border-violet-400/20 bg-violet-500/8 p-3">
            <div className="flex items-start gap-2.5">
              <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0 text-violet-300" />
              <p className="text-sm leading-6 text-text-secondary">{t("chat.nexusDialogIntro")}</p>
            </div>
          </div>
          <div className="grid gap-2 sm:grid-cols-2">
            {nexusRiskItems.map(({ Icon, key }) => (
              <div key={key} className="flex gap-2.5 rounded-lg border border-border/70 bg-surface-1/70 p-3">
                <Icon className="mt-0.5 h-4 w-4 shrink-0 text-text-tertiary" />
                <p className="text-xs leading-5 text-text-secondary">{t(key)}</p>
              </div>
            ))}
          </div>
          <p className="text-xs leading-5 text-text-tertiary">{t("chat.nexusModelBound")}</p>
          <div className="grid gap-2 sm:grid-cols-2">
            <div className="rounded-lg border border-success/20 bg-success/8 p-3">
              <div className="mb-1 text-xs font-semibold text-success">{t("chat.nexusUseForTitle")}</div>
              <p className="text-xs leading-5 text-text-secondary">{t("chat.nexusUseFor")}</p>
            </div>
            <div className="rounded-lg border border-warning/20 bg-warning/8 p-3">
              <div className="mb-1 text-xs font-semibold text-warning">{t("chat.nexusAvoidForTitle")}</div>
              <p className="text-xs leading-5 text-text-secondary">{t("chat.nexusAvoidFor")}</p>
            </div>
          </div>
        </div>
      </Modal>
      <Modal open={mcpContentOpen} onClose={() => setMcpContentOpen(false)} title={t('chat.mcpContentTitle')}>
        {mcpContentOpen && <McpContentPanel onInsert={text => {
          const current = readChatInputDraft(draftKey).value;
          const next = current ? `${current}\n\n${text}` : text;
          resetInputHistoryNavigation(); setValue(next); persistDraft(next); setMcpContentOpen(false);
          requestAnimationFrame(() => editorRef.current?.focus());
        }} />}
      </Modal>
      {workspacePane && workspaceHost && <ChatWorkspaceDock host={workspaceHost} title={t(workspacePane === 'worktree' ? 'chat.worktreeTitle' : 'workflows.orchestrator')} onClose={() => onWorkspacePane(null)}>
        <div className="space-y-4 p-4">
          <TabStrip role="navigation" className="flex flex-wrap items-center gap-2 border-b border-border pb-3 text-sm" indicator="inset-0 rounded-md bg-surface-2">
            <TabButton selected={workspacePane === 'orchestration'} onClick={() => onWorkspacePane('orchestration')} className="rounded-md px-2 py-1">{t('workflows.orchestrator')}</TabButton>
            {conversationId && <TabButton selected={workspacePane === 'worktree'} onClick={() => onWorkspacePane('worktree')} className="rounded-md px-2 py-1">{t('chat.worktreeTitle')}</TabButton>}
            {onOpenFleet && <button type="button" onClick={onOpenFleet} className="rounded-md px-2 py-1 text-accent">{t('taskCenter.fleet')}</button>}
          </TabStrip>
          {workspacePane === 'worktree' && conversationId ? <div key="worktree" className="nexa-tab-panel"><ChatWorktreePanel conversationId={conversationId}/></div> :
            <div key="orchestration" className="nexa-tab-panel flex flex-wrap items-center gap-3">
            {agentRuntime === 'api' && <label
              data-testid="chat-moa-control"
              className={`flex h-8 shrink-0 items-center gap-1 rounded-md border px-1.5 text-xs transition-colors ${
                moaModeEnabled
                  ? "border-cyan-400/35 bg-cyan-500/10 text-cyan-300"
                  : "border-transparent text-text-tertiary hover:border-border/70 hover:bg-surface-2"
              }`}
            >
              <Users className="h-3.5 w-3.5" />
              <span>{t("chat.moaMode")}</span>
              <NexaSelect
                data-testid="chat-moa-preset"
                open={moaPickerOpen}
                onOpenChange={setMoaPickerOpen}
                onCloseAutoFocus={preserveDraftFocus}
                aria-label={t("chat.moaMode")}
                value={moaModeEnabled ? moaPreset : "direct"}
                disabled={inputLocked}
                onChange={(event) => {
                  if (event.target.value === "direct") {
                    persistRuntimePolicy({ collaborationMode: "direct" });
                  } else if (event.target.value === "custom" && modelConnections.length) {
                    setArchitectureOpen(true);
                  } else {
                    persistRuntimePolicy({
                      collaborationMode: "mixtureOfAgents",
                      moaPreset: event.target.value as MoaPresetId,
                    });
                  }
                }}
                className="max-w-24 bg-transparent text-[11px] outline-none"
              >
                <option value="direct">{t("chat.moaOff")}</option>
                <option value="fastReview">{t("chat.moaPreset.fastReview")}</option>
                <option value="milestone">{t("chat.moaPreset.milestone")}</option>
                <option value="deepResearch">{t("chat.moaPreset.deepResearch")}</option>
                <option value="crossModelCodeReview">{t("chat.moaPreset.crossModelCodeReview")}</option>
                <option value="custom">{t("chat.moaPreset.custom")}</option>
              </NexaSelect>
            </label>}

            {!nativeAgent && <label
              data-testid="chat-quality-control"
              className={`flex h-8 shrink-0 items-center gap-1 rounded-md border px-1.5 text-xs transition-colors ${
                orchestrationProfile !== "balanced"
                  ? "border-amber-400/35 bg-amber-500/10 text-amber-300"
                  : "border-transparent text-text-tertiary hover:border-border/70 hover:bg-surface-2"
              }`}
            >
              <ShieldCheck className="h-3.5 w-3.5" />
              <NexaSelect
                data-testid="chat-quality-profile"
                open={qualityPickerOpen}
                onOpenChange={setQualityPickerOpen}
                onCloseAutoFocus={preserveDraftFocus}
                aria-label={t("chat.qualityProfile")}
                value={orchestrationProfile}
                disabled={inputLocked}
                onChange={(event) => persistRuntimePolicy({
                  orchestrationProfile: event.target.value as OrchestrationProfile,
                })}
                className="max-w-24 bg-transparent text-[11px] outline-none"
              >
                <option value="balanced">{t("chat.qualityProfile.balanced")}</option>
                <option value="deep">{t("chat.qualityProfile.deep")}</option>
                <option value="codeUltra">{t("chat.qualityProfile.codeUltra")}</option>
                <option value="researchUltra">{t("chat.qualityProfile.researchUltra")}</option>
                <option value="custom">{t("chat.qualityProfile.custom")}</option>
              </NexaSelect>
            </label>}

            {!nativeAgent && <button
              type="button"
              data-testid="chat-nexus-mode"
              onClick={() => changeNexusMode()}
              disabled={inputLocked}
              aria-pressed={nexusModeEnabled}
              className={`flex h-8 shrink-0 items-center gap-1.5 rounded-md border px-2 text-xs font-medium transition-all duration-fast disabled:pointer-events-none disabled:opacity-40 ${
                nexusModeEnabled
                  ? "border-violet-400/35 bg-violet-500/12 text-violet-300 shadow-[0_0_16px_rgba(139,92,246,0.12)]"
                  : "border-transparent text-text-tertiary hover:border-border/70 hover:bg-surface-2 hover:text-text-primary"
              }`}
              aria-label={t("chat.nexusMode")}
            >
              <Sparkles className="h-3.5 w-3.5" />
              <span className="hidden sm:inline">Nexus</span>
            </button>}
              {orchestrationProfile === 'custom' && qualityProfileBanner}
            </div>}
        </div>
      </ChatWorkspaceDock>}
      <Modal open={reviewOpen || Boolean(onCloseDocumentHistory)} onClose={closeReview} title={t('chat.reviewTitle')} surfaceClassName="bg-surface-2 !w-[min(94vw,64rem)]">
        {(reviewOpen || onCloseDocumentHistory) && conversationId && <CodeReviewPanel key={conversationId} conversationId={conversationId} documentHistoryOpen={Boolean(onCloseDocumentHistory)} onInsert={packet => {
          const current = readChatInputDraft(draftKey).value;
          const next = current.includes(packet.marker) ? current : current ? `${current}\n\n${packet.text}` : packet.text;
          resetInputHistoryNavigation(); setValue(next); persistDraft(next); closeReview();
          requestAnimationFrame(() => editorRef.current?.focus());
        }} />}
      </Modal>
    </div>
    </NexaPopover>
  );
}
