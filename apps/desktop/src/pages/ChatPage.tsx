import { ChatDuplexControl, type ChatVoiceDelegate } from '../features/live/ChatDuplexControl';
import { ComputerUseMenu } from '../components/chat/ComputerUseMenu';
import { useFastActivity } from '../features/computerUse/FastWorkspace';
import { desktopLiveTransport } from '../features/live/desktopLiveTransport';
import { chatVoiceResult } from '../features/live/chatVoiceResult';
import { discardChatDrafts, promoteVoiceChatDraft } from '../components/chat/ChatInput';
import type { DuplexSelection } from '../features/live/DuplexModelSetup';
import { ImageEditProvider } from '../components/chat/ImageEditContext';
import { useConversationSchedules } from "../lib/useConversationSchedules";
import { isTextToSpeechConfigured } from '../lib/autoSpeech';
import { defaultFollowupSuggestions, latestFollowupSuggestions, latestTurnIsFastControl } from '../lib/followupSuggestions';
import type { ArtifactPayload } from '../types/conversation';
import { useCallback, useState, useEffect, useLayoutEffect, useMemo, useRef, useSyncExternalStore, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type ComponentProps } from 'react';
import { createPortal } from 'react-dom';
import { useParams, useNavigate, useLocation } from 'react-router';
import { Archive, ArchiveRestore, Check, ChevronDown, Globe2, Loader2, Network, Settings, PanelLeftClose, PanelLeftOpen, TerminalSquare, UserRound, Volume2, VolumeX, X } from 'lucide-react';
import { AnimatePresence, motion } from 'framer-motion';
import { useReducedMotionPreference as useReducedMotion } from '../lib/uiMotion';
import { toast } from 'sonner';
import { Logo } from '../components/Logo';
import { useNarrowDock } from '../features/fleet/ChatWorkspaceDock';
import { SourceSelector, SystemPromptEditor, ChatSidebar, ChatInput, ActiveExtensions, ChatRunOverview, TaskBoard, AgentModelPicker, ConnectionStatusBanner, type AgentModelSelection, type ChatInputSendOptions } from '../components/chat';
import { useAppCommand } from '../lib/appCommands';
import { ApprovalDialog } from '../components/chat/ApprovalDialog';
import { DecisionTray } from '../components/chat/DecisionTray';
import { ContextPolicyPopover } from '../components/chat/ContextPolicyPopover';
import { useActiveProject } from '../components/chat/ProjectSwitcher';
import { ProjectConversationStart } from '../components/chat/ProjectConversationStart';
import { ExternalAgentProgress } from '../components/chat/ExternalAgentProgress';
import {
  TerminalDock,
  TERMINAL_TOGGLE_EVENT,
  type TerminalAgentSelection,
} from '../components/chat/TerminalDock';
import { useStreamTranscript } from '../lib/useAgentStream';
import { useStreamSelector } from '../lib/useStreamSelector';
import { streamStore, type StreamState, type TraceEvent } from '../lib/streamStore';
import { ChatMessages } from '../features/chat';
import { BrowserDock, type BrowserAgentArtifact, type BrowserDockStatus } from '../features/browser';
import type { SubtaskRunArtifact } from '../lib/taskArtifacts';
import { useApprovalQueue } from '../lib/useApprovalQueue';
import { useTranslation } from '../i18n';
import { EmptyState } from '../components/ui/EmptyState';
import { Button } from '../components/ui/Button';
import { useOverlayRoot } from '../components/ui/overlay';
import { useChatSession } from '../lib/useChatSession';
import { resolveContextUsage } from '../lib/contextUsage';
import { useResizablePanel } from '../lib/useResizablePanel';
import { undoableAction } from '../lib/undoToast';
import * as api from '../lib/api';
import { findProviderPreset } from '../lib/providerPresets';
import type { AgentConfig, AppConfig, Conversation, ImageAttachment } from '../types/conversation';
import { formatUserError } from '../lib/userError';
import { useSpeechPlayback } from '../features/voice/SpeechPlaybackProvider';
import { isGoalMessage, isSteeringMessage } from '../lib/chatMessageGuards';
import { latestArchitectureArtifacts } from '../lib/chatOrchestrationPolicy';
import { activeGoalFromSnapshot, getActiveGoalContext, goalSummary, type GoalControl, type GoalSnapshot } from '../lib/goalContext';
import { interactionStore } from '../lib/interactionStore';
import type { FormattedQuestionResponse } from '../lib/questionCards';
import {
  GRAPH_AGENT_CONTEXT_EVENT,
  buildGraphCollectionContext,
  clearGraphAgentContext,
  readGraphAgentContext,
  type GraphAgentContext,
} from '../lib/knowledgeGraphAgent';

const EMPTY_TRACE_EVENTS: TraceEvent[] = [];
const selectTrace = (state: StreamState | undefined) => state?.traceEvents ?? EMPTY_TRACE_EVENTS;

function LiveChatMessages({ livePreviewId, ...props }: Omit<ComponentProps<typeof ChatMessages>,
  keyof ReturnType<typeof useStreamTranscript>> & { livePreviewId: string | null }) {
  const transcript = useStreamTranscript(livePreviewId);
  return <ChatMessages {...props} {...transcript} />;
}

function LiveExternalAgentProgress({ livePreviewId, active }: { livePreviewId: string | null; active: boolean }) {
  const events = useStreamSelector(livePreviewId ?? '', selectTrace);
  return <ExternalAgentProgress events={events} active={active} />;
}

type CompactionUiPhase = api.ContextCompactionPhase | 'cancelling';

interface CompactionUiState {
  operationId: string;
  status: 'running' | 'complete' | 'failed' | 'cancelled';
  phase: CompactionUiPhase;
  startedAt: number;
  cursor: number;
  result?: api.ContextCompactionResult;
  detail?: string;
}

interface ChatRouteState {
  duplex?: DuplexSelection;
  evidenceContext?: import('../types/evidence').EvidenceCard;
  rehearsalConnectionId?: string;
  rehearsalComparison?: import('../types/evidence').EvidenceCard;
  initialMessage?: string;
  systemPrompt?: string;
  projectId?: string | null;
  startConversation?: boolean;
  taskOrchestratorRunId?: string | null;
  resumeCheckpointId?: string | null;
  resumeUserMessageId?: string | null;
}

const COMPACTION_STORAGE_PREFIX = 'nexa.context-compaction.v1.';
const TERMINAL_ACTIVITY_STATES = new Set<api.ActivityState>([
  'completed',
  'failed',
  'cancelled',
  'orphaned',
  'superseded',
  'timed_out',
]);

function compactionStorageKey(conversationId: string): string {
  return `${COMPACTION_STORAGE_PREFIX}${conversationId}`;
}

function readPersistedCompaction(conversationId: string): CompactionUiState | null {
  try {
    const value = localStorage.getItem(compactionStorageKey(conversationId));
    return value ? JSON.parse(value) as CompactionUiState : null;
  } catch {
    return null;
  }
}

function persistCompaction(conversationId: string, state: CompactionUiState | null): void {
  try {
    if (state) {
      localStorage.setItem(compactionStorageKey(conversationId), JSON.stringify(state));
    } else {
      localStorage.removeItem(compactionStorageKey(conversationId));
    }
  } catch {
    // Runtime observation remains authoritative when local storage is unavailable.
  }
}

function eventPhase(events: api.ActivityEvent[]): api.ContextCompactionPhase | null {
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const phase = events[index]?.payload.phase;
    if (
      phase === 'queued'
      || phase === 'waiting_for_boundary'
      || phase === 'planning'
      || phase === 'summarizing'
      || phase === 'validating'
      || phase === 'committing'
    ) {
      return phase;
    }
  }
  return null;
}

function terminalEventDetail(events: api.ActivityEvent[]): Record<string, unknown> | null {
  for (let index = events.length - 1; index >= 0; index -= 1) {
    const detail = events[index]?.payload.detail;
    if (detail && typeof detail === 'object' && !Array.isArray(detail)) {
      return detail as Record<string, unknown>;
    }
  }
  return null;
}

function personaExists(personas: api.PersonaProfile[], id: string): boolean {
  return personas.some((persona) => persona.id === id && persona.enabled !== false);
}

function suggestPersonaId(message: string, personas: api.PersonaProfile[]): string | null {
  const text = message.toLowerCase();
  const matches = (terms: string[]) => terms.some((term) => text.includes(term.toLowerCase()));

  if (
    personaExists(personas, 'programmer') &&
    matches([
      'code',
      'coding',
      'program',
      'programmer',
      'developer',
      'debug',
      'bug',
      'stack trace',
      'typescript',
      'javascript',
      'rust',
      'python',
      'react',
      'repo',
      'repository',
      'refactor',
      'tests',
      'unit test',
      'integration test',
      'test failed',
      'lint',
      'build failed',
      '代码',
      '程序',
      '程序员',
      '开发',
      '调试',
      '报错',
      '修复',
      '重构',
      '测试',
      '仓库',
      '构建失败',
    ])
  ) {
    return 'programmer';
  }
  if (
    personaExists(personas, 'speaker') &&
    matches(['ppt', 'pptx', 'powerpoint', 'slide', 'slides', 'deck', 'presentation', 'pitch', '演讲', '讲稿', '幻灯', '汇报', '路演'])
  ) {
    return 'speaker';
  }
  if (
    personaExists(personas, 'researcher') &&
    matches(['research', 'investigate', 'citation', 'citations', 'evidence', 'source', 'sources', 'paper', '调研', '研究', '证据', '引用', '论文', '深入了解'])
  ) {
    return 'researcher';
  }
  if (
    personaExists(personas, 'editor') &&
    matches(['edit', 'rewrite', 'polish', 'proofread', 'copyedit', '润色', '改写', '校对', '编辑', '修改文案'])
  ) {
    return 'editor';
  }
  if (
    personaExists(personas, 'novelist') &&
    matches(['novel', 'fiction', 'story', 'scene', 'character', 'plot', '小说', '故事', '角色', '剧情', '场景'])
  ) {
    return 'novelist';
  }

  return null;
}

function buildApprovedPlanPrompt(planMarkdown: string): string {
  return [
    'Implement the approved plan below.',
    'Treat the plan as the source of truth for this turn. Make the required changes, run focused verification, and report exactly what changed and what was verified.',
    '',
    '<approved_plan>',
    planMarkdown.trim(),
    '</approved_plan>',
  ].join('\n');
}

function buildTerminalSelectionPrompt(selection: TerminalAgentSelection): string {
  const process = selection.session.processId ? ` · PID ${selection.session.processId}` : '';
  return [
    'Please diagnose the selected output from the Terminal linked to this chat.',
    `Terminal: ${selection.session.shell}${process}`,
    `Working directory: ${selection.session.cwd}`,
    'You may use the terminal_session tool to inspect newer output. Ask for approval before sending input to the live terminal.',
    '',
    '<terminal_selection>',
    selection.text.trim(),
    '</terminal_selection>',
  ].join('\n');
}

function buildBrowserArtifactPrompt(artifact: BrowserAgentArtifact): string {
  const selection = artifact.selection;
  const summary = selection.kind === 'element'
    ? `${selection.role || selection.tag} “${selection.name || selection.ref}”`
    : selection.kind === 'region'
      ? `coordinate region ${Math.round(selection.bounds.width)}×${Math.round(selection.bounds.height)} (no pixel capture)`
      : `selected text (${selection.text.length} characters)`;
  return [
    'Please use the Browser Workspace linked to this chat to work with the page context I selected.',
    `Page: ${selection.title || selection.url}`,
    `URL: ${selection.url}`,
    `Selection: ${summary}`,
    'The artifact is observation-scoped. Re-observe the shared browser tab before acting if the page or control owner changed.',
    '',
    '<browser_artifact>',
    JSON.stringify(artifact, null, 2),
    '</browser_artifact>',
  ].join('\n');
}


const CHAT_SIDEBAR_WIDTH_KEY = 'chat-sidebar-width';
const CHAT_SIDEBAR_COLLAPSED_KEY = 'chat-sidebar-collapsed';
const CHAT_SIDEBAR_MIN_WIDTH = 200;
const CHAT_SIDEBAR_MAX_WIDTH = 420;

function isEditableShortcutTarget(target: EventTarget | null): boolean {
  return target instanceof Element && Boolean(target.closest(
    'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"]',
  ));
}

interface SessionSelectProps {
  icon: ReactNode;
  label: string;
  value: string;
  detail?: string;
  selectValue: string;
  title: string;
  ariaLabel: string;
  tone?: 'accent' | 'info';
  onChange: (value: string) => void | Promise<void>;
  options: SessionSelectOption[];
}

interface SessionSelectOption {
  value: string;
  label: string;
  detail?: string;
  icon?: ReactNode;
}

function SessionSelect({
  icon,
  label,
  value,
  detail,
  selectValue,
  title,
  ariaLabel,
  tone = 'accent',
  onChange,
  options,
}: SessionSelectProps) {
  const overlayRoot = useOverlayRoot();
  const [open, setOpen] = useState(false);
  const [panelStyle, setPanelStyle] = useState<CSSProperties>({});
  const ref = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const iconClass = tone === 'info' ? 'text-info' : 'text-accent';
  const controlTitle = detail ? `${title} · ${detail}` : title;
  const selectedOption = options.find((option) => option.value === selectValue);
  const toneClasses = tone === 'info'
    ? {
        icon: 'border-info/25 bg-info/10 text-info',
        active: 'bg-info/10 text-text-primary ring-1 ring-info/25',
        activeIcon: 'border-info/35 bg-info/10 text-info',
        check: 'text-info',
      }
    : {
        icon: 'border-accent/25 bg-accent/10 text-accent',
        active: 'bg-accent-subtle text-text-primary ring-1 ring-accent/25',
        activeIcon: 'border-accent/35 bg-accent/10 text-accent',
        check: 'text-accent',
      };

  const updatePanelPosition = useCallback(() => {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    const width = Math.min(320, Math.max(240, window.innerWidth - 16));
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    setPanelStyle({
      bottom: window.innerHeight - rect.top + 8,
      left,
      width,
    });
  }, []);

  const closeMenu = useCallback(() => setOpen(false), []);

  useEffect(() => {
    if (!open) return;
    updatePanelPosition();
    const handlePointerDown = (event: MouseEvent) => {
      if (ref.current?.contains(event.target as Node)) return;
      if (panelRef.current?.contains(event.target as Node)) return;
      closeMenu();
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeMenu();
        triggerRef.current?.focus();
      }
    };
    window.addEventListener('resize', updatePanelPosition);
    window.addEventListener('scroll', updatePanelPosition, true);
    document.addEventListener('mousedown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('resize', updatePanelPosition);
      window.removeEventListener('scroll', updatePanelPosition, true);
      document.removeEventListener('mousedown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [closeMenu, open, updatePanelPosition]);

  const handleSelect = useCallback((nextValue: string) => {
    setOpen(false);
    if (nextValue !== selectValue) {
      void onChange(nextValue);
    }
    requestAnimationFrame(() => triggerRef.current?.focus());
  }, [onChange, selectValue]);

  return (
    <div ref={ref} className="relative shrink-0">
      <button
        ref={triggerRef}
        type="button"
        className={`group flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center gap-0
          overflow-hidden rounded-md px-2 text-xs font-medium transition-colors duration-fast ease-out
          hover:bg-surface-2 focus-visible:bg-surface-2 focus-visible:outline-none focus-visible:ring-2
          focus-visible:ring-accent/20 sm:w-auto sm:max-w-[10rem] sm:justify-start sm:gap-1.5 ${
            open ? 'bg-surface-2 text-text-primary' : 'text-text-secondary hover:text-text-primary'
          }`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={ariaLabel}
        title={controlTitle}
        onClick={() => setOpen((current) => !current)}
        onKeyDown={(event) => {
          if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
            event.preventDefault();
            setOpen(true);
          }
        }}
      >
        <span className={`flex h-4 w-4 shrink-0 items-center justify-center ${iconClass}`}>
          {icon}
        </span>
        <span className="hidden min-w-0 sm:flex">
          <span className="truncate text-xs font-medium text-text-secondary group-hover:text-text-primary">
            {value}
          </span>
        </span>
        <ChevronDown className={`hidden h-3 w-3 shrink-0 text-text-tertiary transition-transform group-hover:text-text-secondary sm:block ${open ? 'rotate-180' : ''}`} />
      </button>

      {createPortal(
        <AnimatePresence>
          {open && (
            <motion.div
              ref={panelRef}
              initial={{ opacity: 0, y: 4, scale: 0.98 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 4, scale: 0.98 }}
              transition={{ duration: 0.14, ease: [0.16, 1, 0.3, 1] }}
              className="fixed z-50 overflow-hidden rounded-lg border border-border/70 bg-surface-0
                shadow-2xl shadow-black/25 ring-1 ring-white/[0.04]"
              style={panelStyle}
              role="listbox"
              aria-label={ariaLabel}
            >
              <div className="flex min-w-0 items-center gap-2 border-b border-border/60 px-3 py-2">
                <span className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md border ${toneClasses.icon}`}>
                  {icon}
                </span>
                <div className="min-w-0">
                  <div className="text-xs font-medium text-text-primary">{label}</div>
                  <div className="truncate text-[11px] text-text-tertiary">
                    {selectedOption?.label ?? value}
                  </div>
                </div>
              </div>
              <div className="max-h-72 overflow-y-auto p-1">
                {options.map((option) => {
                  const selected = option.value === selectValue;
                  return (
                    <button
                      key={option.value}
                      type="button"
                      role="option"
                      aria-selected={selected}
                      onClick={() => handleSelect(option.value)}
                      className={`grid w-full grid-cols-[1.75rem_minmax(0,1fr)_1rem] items-center gap-2 rounded-md px-2 py-2 text-left transition-colors ${
                        selected
                          ? toneClasses.active
                          : 'text-text-secondary hover:bg-surface-1 hover:text-text-primary'
                      }`}
                    >
                      <span
                        className={`flex h-7 w-7 items-center justify-center rounded-md border ${
                          selected
                            ? toneClasses.activeIcon
                            : 'border-border/60 bg-surface-1 text-text-tertiary'
                        }`}
                      >
                        {option.icon ?? icon}
                      </span>
                      <span className="min-w-0">
                        <span className="block truncate text-sm font-medium text-text-primary">
                          {option.label}
                        </span>
                        {option.detail && (
                          <span className="mt-0.5 block truncate text-[11px] leading-4 text-text-tertiary">
                            {option.detail}
                          </span>
                        )}
                      </span>
                      {selected && <Check className={`h-3.5 w-3.5 ${toneClasses.check}`} />}
                    </button>
                  );
                })}
              </div>
            </motion.div>
          )}
        </AnimatePresence>,
        overlayRoot ?? document.body,
      )}
    </div>
  );
}

/* ------------------------------------------------------------------ */
/*  Component                                                          */
/* ------------------------------------------------------------------ */

export function ChatPage() {
  const { t } = useTranslation();
  const shouldReduceMotion = useReducedMotion();
  const { conversationId } = useParams<{ conversationId?: string }>();
  const navigate = useNavigate();
  const location = useLocation();
  const focusMessageId = useMemo(() => new URLSearchParams(location.search).get('message'), [location.search]);
  const { activeProjectId, setProject } = useActiveProject();
  const promotedVoiceDraft = useRef<string | null>(null);
  const onConversationCreated = useCallback(
    (id: string) => {
      navigate(`/chat/${id}`, { replace: true });
    },
    [navigate],
  );

  const routeSourceIds = (location.state as { sourceIds?: string[] } | null)?.sourceIds;
  const initialSourceIds = useMemo(() => (routeSourceIds ?? [])
    .filter((value): value is string => typeof value === 'string' && value.length > 0), [routeSourceIds]);
  const initialCollectionContext = (
    (location.state as { collectionContext?: Conversation['collectionContext'] } | null)?.collectionContext
  ) ?? null;
  const requestedProjectId = (location.state as ChatRouteState | null)?.projectId;
  const initialProjectId = requestedProjectId === undefined
    ? activeProjectId
    : typeof requestedProjectId === 'string' ? requestedProjectId.trim() || null : null;

  // Source scope forwarded from route state, applied when the first send
  // auto-creates a conversation.
  const currentSourceIdsRef = useRef<string[]>(initialSourceIds);
  const [gitSourceRevision, setGitSourceRevision] = useState(0);
  useEffect(() => {
    currentSourceIdsRef.current = initialSourceIds;
  }, [initialSourceIds]);
  const getCurrentSourceScope = useCallback(
    () => currentSourceIdsRef.current,
    [],
  );
  const handleSourceSelectionChange = useCallback((ids: string[]) => {
    currentSourceIdsRef.current = ids;
  }, []);
  const handleSourcesUpdated = useCallback(() => {
    setGitSourceRevision(value => value + 1);
  }, []);

  const [activePersonaId, setActivePersonaId] = useState('default');
  const [personas, setPersonas] = useState<api.PersonaProfile[]>([]);
  useEffect(() => {
    api.listPersonas()
      .then((items) => setPersonas(Array.isArray(items) ? items : []))
      .catch(() => setPersonas([]));
  }, []);
  const [appConfig, setAppConfig] = useState<AppConfig | null>(null);
  const historyFork = appConfig?.contextManagementMode === "history";
  const [planModeEnabled, setPlanModeEnabled] = useState(false);
  const chat = useChatSession({
    planModeEnabled,
    historyFork,
    conversationId,
    anchorMessageId: focusMessageId,
    onConversationCreated,
    systemPrompt: ((location.state as { systemPrompt?: string } | null)?.systemPrompt ?? '').trim(),
    initialSourceIds,
    getCurrentSourceScope,
    initialCollectionContext,
    initialProjectId,
    draftRouteKey: location.key,
    activePersonaId,
  });
  const previousTurnArtifacts = useMemo(
    () => latestArchitectureArtifacts(chat.activeId, chat.messages, chat.hasNewerMessages),
    [chat.activeId, chat.messages, chat.hasNewerMessages],
  );
  const schedules = useConversationSchedules(chat.toolCalls
    .filter(call => call.toolName === 'automation' && (call.status === 'done' || call.status === 'error'))
    .map(call => call.callId).join(','));
  useEffect(() => {
    if (chat.activeConversation) setProject(chat.activeConversation.projectId ?? null);
    else if (!chat.activeId && requestedProjectId !== undefined) setProject(initialProjectId);
  }, [chat.activeId, chat.activeConversation?.id, chat.activeConversation?.projectId, requestedProjectId, initialProjectId, setProject]);
  const interactionState = useSyncExternalStore(
    interactionStore.subscribe,
    interactionStore.getState,
    interactionStore.getState,
  );
  const activeInteractionQueue = useMemo(
    () => chat.activeId ? interactionStore.queue(chat.activeId) : [],
    [chat.activeId, interactionState],
  );
  const activeInteraction = activeInteractionQueue[0] ?? null;

  const refreshInteractions = useCallback(async () => {
    const requests = await api.listInteractionRequests(null, false);
    interactionStore.replaceRequests(null, requests);
  }, []);

  const [duplexActive, setDuplexActive] = useState(false);
  const {mic:panelDictating,bar:controlPanel,setComposer} = useFastActivity();
  const [composerDictating, setComposerDictating] = useState(false);
  useEffect(()=>{
    setComposer(composerDictating || duplexActive);
    return ()=>setComposer(false);
  },[composerDictating,duplexActive,setComposer]);
  const [autoSpeechSaving, setAutoSpeechSaving] = useState(false);
  const { state: speechPlaybackState, speakMessage, stop: stopSpeech } = useSpeechPlayback();
  const finalSpeechCandidateRef = useRef<{ conversationId: string; text: string } | null>(null);
  const autoSpeechRunRef = useRef<{
    conversationId: string;
    phase: 'streaming' | 'settled';
    existingAssistantIds: Set<string>;
  } | null>(null);
  const microphoneActive = duplexActive || panelDictating || composerDictating;
  const autoSpeechEnabled = !microphoneActive && appConfig?.textToSpeech?.autoSpeakFinalAnswers === true;
  const autoVoiceOn = duplexActive || autoSpeechEnabled;
  useEffect(() => {
    if (microphoneActive) stopSpeech();
  }, [microphoneActive, stopSpeech]);
  useEffect(() => {
    if (speechPlaybackState.status === 'error'
      && speechPlaybackState.inputLimit
      && speechPlaybackState.messageId === `auto:${chat.activeId}`) {
      const toastId = `speech-input-limit:${chat.activeId}`;
      toast.error(t('chat.speechInputLimit', speechPlaybackState.inputLimit), {
        id: toastId,
      });
      return () => { toast.dismiss(toastId); };
    }
  }, [chat.activeId, speechPlaybackState, t]);

  useEffect(() => {
    // A settings write can finish after the user returns to the chat. Do
    // not let the slower initial read put a stale cost indicator on the bar.
    let revision = 0;
    const refresh = () => {
      const request = ++revision;
      void api.getAppConfig().then(config => {
        if (revision === request) setAppConfig(config);
      }).catch(() => undefined);
    };
    window.addEventListener('nexa:computer-use-changed', refresh);
    refresh();
    return () => {
      revision++;
      window.removeEventListener('nexa:computer-use-changed', refresh);
      stopSpeech();
    };
  }, [stopSpeech]);

  // Track the exact run boundary as well as the latest rendered answer. Some
  // providers deliver the final delta and terminal event in the same browser
  // frame, so the durable assistant message is the fallback authority when an
  // intermediate text render never commits.
  useLayoutEffect(() => {
    if (!chat.activeId) return;
    const tracked = autoSpeechRunRef.current;
    if (chat.isStreaming) {
      if (
        !tracked
        || tracked.conversationId !== chat.activeId
        || tracked.phase === 'settled'
      ) {
        autoSpeechRunRef.current = {
          conversationId: chat.activeId,
          phase: 'streaming',
          existingAssistantIds: new Set(
            chat.messages
              .filter((message) => message.role === 'assistant')
              .map((message) => message.id),
          ),
        };
        finalSpeechCandidateRef.current = null;
      }
      if (!autoSpeechEnabled || latestTurnIsFastControl(chat.messages)) return;
      const conversationId = chat.activeId;
      const capture = () => {
        const text = streamStore.selectStream(conversationId, state => state?.streamText);
        if (text?.trim()) finalSpeechCandidateRef.current = { conversationId, text };
      };
      capture();
      return streamStore.subscribe(id => { if (id === conversationId) capture(); });
    }
    if (tracked?.conversationId === chat.activeId) tracked.phase = 'settled';
  }, [autoSpeechEnabled, chat.activeId, chat.isStreaming, chat.messages]);

  useEffect(() => {
    if (chat.isStreaming) return;
    const tracked = autoSpeechRunRef.current;
    if (!tracked || tracked.conversationId !== chat.activeId) {
      if (tracked && tracked.conversationId !== chat.activeId) {
        autoSpeechRunRef.current = null;
        finalSpeechCandidateRef.current = null;
      }
      return;
    }
    const streamedCandidate = finalSpeechCandidateRef.current;
    const durableCandidate = [...chat.messages].reverse().find((message) => (
      message.role === 'assistant'
      && !tracked.existingAssistantIds.has(message.id)
      && message.content.trim().length > 0
    ));
    const candidate = streamedCandidate?.conversationId === chat.activeId
      ? streamedCandidate
      : durableCandidate
        ? { conversationId: chat.activeId, text: durableCandidate.content }
        : null;
    if (!candidate) return;
    autoSpeechRunRef.current = null;
    finalSpeechCandidateRef.current = null;
    if (!autoSpeechEnabled || chat.activeConversation?.archivedAt || latestTurnIsFastControl(chat.messages)) return;
    void speakMessage(`auto:${candidate.conversationId}`, candidate.text);
  }, [autoSpeechEnabled, chat.activeConversation, chat.activeId, chat.isStreaming, chat.messages, speakMessage]);

  const toggleAutoSpeech = useCallback(async () => {
    if (!appConfig?.textToSpeech || autoSpeechSaving) return;
    const nextEnabled = !appConfig.textToSpeech.autoSpeakFinalAnswers;
    setAutoSpeechSaving(true);
    try {
      if (nextEnabled) {
        const tts = (await api.getAppConfig(true)).textToSpeech;
        if (!isTextToSpeechConfigured(tts)) {
          toast.error(t('chat.autoTtsNeedsProvider'));
          return;
        }
      } else {
        stopSpeech();
        finalSpeechCandidateRef.current = null;
      }
      // Persist the ordinary settings snapshot, never a resolved speech key.
      const nextConfig: AppConfig = {
        ...appConfig,
        textToSpeech: { ...appConfig.textToSpeech, autoSpeakFinalAnswers: nextEnabled },
      };
      setAppConfig(nextConfig);
      await api.saveAppConfig(nextConfig);
    } catch (error) {
      setAppConfig(appConfig);
      toast.error(formatUserError(t('chat.autoTtsFailed'), error));
    } finally {
      setAutoSpeechSaving(false);
    }
  }, [appConfig, autoSpeechSaving, stopSpeech, t]);
  const chatInputHistory = useMemo(
    () => chat.messages
      .filter((message) => (
        message.role === 'user' &&
        !isSteeringMessage(message) &&
        !isGoalMessage(message) &&
        message.content.trim().length > 0
      ))
      .map((message) => message.content),
    [chat.messages],
  );
  const [goalState, setGoalState] = useState<{ id: string; goal: GoalSnapshot | null }>();
  const goalRevision = useRef(0);
  useEffect(() => {
    const id = chat.activeId;
    const revision = ++goalRevision.current;
    if (!id) return;
    void api.conversationGoal(id).then(result => {
      if (result && goalRevision.current === revision) setGoalState({ id, goal: result.goal });
    }).catch(() => { /* Older hosts can still display transcript artifacts. */ });
    return () => { ++goalRevision.current; };
  }, [chat.activeId, chat.isStreaming, chat.taskRun?.id]);
  const goalSnapshot = goalState?.id === chat.activeId ? goalState?.goal : undefined;
  const activeGoalContext = useMemo(() => goalSnapshot !== undefined
    ? activeGoalFromSnapshot(goalSnapshot)
    : getActiveGoalContext(chat.messages, chat.toolCalls),
  [goalSnapshot, chat.messages, chat.toolCalls]);
  const controlGoal = useCallback(async (action: GoalControl) => {
    const id = chat.activeId;
    if (!id) { toast.info(goalSummary(null, t)); return; }
    const current = (await api.conversationGoal(id)).goal;
    if (current && goalSnapshot && current.id !== goalSnapshot.id && action !== 'status') {
      throw new Error(t('common.retry'));
    }
    const update = current && action !== 'status';
    const next = update ? (await api.conversationGoal(id, action, current.id)).goal : current;
    if (update && chat.isStreaming && current.status === 'active') chat.stop();
    setGoalState({ id, goal: next });
    toast.info(update && action === 'clear' ? t('chat.goalCleared') : goalSummary(next, t));
  }, [chat.activeId, chat.isStreaming, chat.stop, goalSnapshot, t]);
  const [pendingGraphContext, setPendingGraphContext] = useState<GraphAgentContext | null>(
    () => readGraphAgentContext(),
  );
  useEffect(() => {
    if (!chat.activeId || promotedVoiceDraft.current !== chat.activeId) setPlanModeEnabled(false);
    promotedVoiceDraft.current = null;
  }, [chat.activeId]);

  useEffect(() => {
    const syncGraphContext = () => setPendingGraphContext(readGraphAgentContext());
    window.addEventListener(GRAPH_AGENT_CONTEXT_EVENT, syncGraphContext as EventListener);
    window.addEventListener('storage', syncGraphContext);
    return () => {
      window.removeEventListener(GRAPH_AGENT_CONTEXT_EVENT, syncGraphContext as EventListener);
      window.removeEventListener('storage', syncGraphContext);
    };
  }, []);

  useEffect(() => {
    if (!chat.activeId) return;
    const next = chat.activeConversation?.personaId || 'default';
    setActivePersonaId((current) => (current === next ? current : next));
  }, [chat.activeId, chat.activeConversation?.personaId]);

  const setPersona = useCallback((id: string) => {
    setActivePersonaId(id);
    if (chat.activeId) {
      void api.updateConversationPersona(chat.activeId, id)
        .then((updated) => {
          chat.setConversations((prev) =>
            prev.map((conv) => (conv.id === updated.id ? updated : conv)),
          );
        })
        .catch((error) => toast.error(formatUserError(t('settings.personas'), error)));
    }
  }, [chat.activeId, chat.setConversations, t]);

  const handleChatSend = useCallback(
    async (content: string, attachments?: ImageAttachment[], inputOptions?: ChatInputSendOptions) => {
      const isDurableInteractionResponse = Boolean(
        inputOptions?.userArtifacts
        && !Array.isArray(inputOptions.userArtifacts)
        && inputOptions.userArtifacts.kind === 'questionResponse'
        && inputOptions.userArtifacts.version === 2,
      );
      // Keep control commands independent of persona selection, graph
      // attachments and implicit goals prepared for the next chat message.
      if (inputOptions?.userArtifacts && !Array.isArray(inputOptions.userArtifacts)
          && inputOptions.userArtifacts.computerUseFast === true) {
        return chat.send(content, undefined, undefined, inputOptions);
      }
      const suggestedPersonaId =
        !isDurableInteractionResponse && activePersonaId === 'default'
          ? suggestPersonaId(content, personas)
          : null;
      const personaForSend = suggestedPersonaId ?? activePersonaId;
      if (suggestedPersonaId && suggestedPersonaId !== activePersonaId) {
        setPersona(suggestedPersonaId);
      }
      // A Decision Tray submission is a control-plane continuation of the
      // existing turn. Keep its artifact at the root and leave any separately
      // staged graph context available for the user's next ordinary message.
      const graphContext = isDurableInteractionResponse ? null : pendingGraphContext;
      if (graphContext?.sourceId) {
        currentSourceIdsRef.current = [graphContext.sourceId];
      }
      const contextContent = inputOptions?.userArtifacts && !Array.isArray(inputOptions.userArtifacts)
        ? inputOptions.userArtifacts.llmContextContent
        : null;
      // Goal admission reads the root artifact, including on Retry. Graph
      // context can accompany the goal without turning it into a generic send.
      const userArtifacts =
        graphContext && inputOptions?.userArtifacts && !Array.isArray(inputOptions.userArtifacts)
          && inputOptions.userArtifacts.kind === 'goal'
          ? { ...inputOptions.userArtifacts, graphContext }
          : graphContext && inputOptions?.userArtifacts
          ? {
              kind: 'chatSendContext',
              graphContext,
              slashCommand: inputOptions.userArtifacts,
              ...(!Array.isArray(inputOptions.userArtifacts) && inputOptions.userArtifacts.skipPersonalMemory === true
                ? { skipPersonalMemory: true } : {}),
              ...(typeof contextContent === 'string' ? { llmContextContent: contextContent } : {}),
            }
          : graphContext
            ? {
                kind: 'graphAgentContext',
                graphContext,
              }
            : inputOptions?.userArtifacts;
      const accepted = await chat.send(
        content,
        attachments,
        personaForSend,
        graphContext || inputOptions
          ? {
              ...(graphContext
                ? {
                    collectionContext: buildGraphCollectionContext(graphContext),
                    sourceIds: graphContext.sourceId ? [graphContext.sourceId] : [],
                  }
                : {}),
              skillIds: inputOptions?.skillIds,
              userArtifacts: userArtifacts ?? null,
              executionMode: inputOptions?.executionMode,
              powerMode: inputOptions?.powerMode,
              collaborationMode: inputOptions?.collaborationMode,
              moaPreset: inputOptions?.moaPreset,
              moaRoles: inputOptions?.moaRoles,
              workerRoutes: inputOptions?.workerRoutes,
              orchestrationProfile: inputOptions?.orchestrationProfile,
              customOrchestration: inputOptions?.customOrchestration,
              visionTurnOverride: inputOptions?.visionTurnOverride,
              taskOrchestratorRunId: inputOptions?.taskOrchestratorRunId,
              interactionContinuation: isDurableInteractionResponse,
              continuationUserMessageId: isDurableInteractionResponse && activeInteraction
                ? chat.turns.find(turn => turn.id === activeInteraction.turnId)?.userMessageId : undefined,
            }
          : undefined,
      );
      if (accepted && graphContext) {
        clearGraphAgentContext();
        setPendingGraphContext(null);
      }
      return accepted;
    },
    [activePersonaId, activeInteraction, chat.send, chat.turns, pendingGraphContext, personas, setPersona],
  );

  const handleQuestionSubmit = useCallback((message: string, artifact: ArtifactPayload) => {
    void handleChatSend(message, undefined, { userArtifacts: artifact });
  }, [handleChatSend]);

  const handleInteractionSubmit = useCallback(async (
    response: FormattedQuestionResponse,
  ) => {
    const accepted = await handleChatSend(response.message, undefined, { userArtifacts: response.artifact });
    await Promise.all([refreshInteractions(), chat.reloadMessages()]);
    if (!accepted) throw new Error(t('common.retry'));
  }, [chat.reloadMessages, handleChatSend, refreshInteractions, t]);

  const handleInteractionCancel = useCallback(async () => {
    if (!chat.activeId || !activeInteraction) return;
    await api.agentStop(chat.activeId, { interactionId: activeInteraction.interactionId });
    await Promise.all([refreshInteractions(), chat.reloadMessages()]);
  }, [activeInteraction, chat.activeId, chat.reloadMessages, refreshInteractions]);

  const handleComposerSend = useCallback(async (
    content: string,
    attachments?: ImageAttachment[],
    inputOptions?: ChatInputSendOptions,
  ) => {
    if (!activeInteraction) {
      return handleChatSend(content, attachments, inputOptions);
    }
    if (attachments?.length) {
      throw new Error(t('chat.decisionTraySupplementTextOnly'));
    }
    await api.appendInteractionSupplement(activeInteraction.interactionId, content);
    await chat.reloadMessages();
    toast.success(t('chat.decisionTraySupplementSaved'));
    return true;
  }, [activeInteraction, chat.reloadMessages, handleChatSend, t]);

  const voiceSendRef = useRef<((prompt:string)=>Promise<boolean>) | null>(null);
  const voiceLaunchQueue = useRef<Promise<void>>(Promise.resolve());
  const delegateVoiceTask = useCallback<ChatVoiceDelegate>(async (prompt, signal) => {
    const id = chat.activeId;
    if (!id || chat.activeConversation?.archivedAt) throw new Error(t('common.retry'));
    // Serialize only the launch handshake. Later requests can steer a working
    // agent as soon as its run ID is known, even while the first result is pending.
    const launch = voiceLaunchQueue.current.then(async () => {
      signal.throwIfAborted();
      const before = streamStore.getStream(id);
      const beforeRunId = before?.isStreaming ? before.turnHandle?.runId ?? before.taskRun?.id : null;
      const accepted = await voiceSendRef.current?.(prompt);
      if (!accepted) throw new Error(t('common.retry'));
      if (activeInteraction) return { acknowledgement: 'The message was added to the pending interaction in this chat.' };
      const state = streamStore.getStream(id);
      const runId = state?.turnHandle?.runId ?? state?.taskRun?.id;
      if (!runId) throw new Error('Chat task could not be identified');
      if (runId === beforeRunId) return { acknowledgement: 'The running chat task received this update.' };
      return { runId };
    });
    voiceLaunchQueue.current = launch.then(() => {}, () => {});
    const result = await launch;
    signal.throwIfAborted();
    return result.acknowledgement ?? chatVoiceResult(id, result.runId!, signal);
  }, [chat.activeId, chat.activeConversation?.archivedAt, activeInteraction, t]);

  const handleApprovePlan = useCallback(
    (planMarkdown: string, sourceMessageId: string) => {
      setPlanModeEnabled(false);
      const prompt = buildApprovedPlanPrompt(planMarkdown);
      void handleChatSend(prompt, undefined, {
        executionMode: 'normal',
        userArtifacts: {
          kind: 'approvedPlan',
          version: 1,
          sourceMessageId,
          plan: planMarkdown,
        },
      });
    },
    [handleChatSend],
  );

  const resumeOwner = useRef({ conversation: chat.activeId, run: chat.taskRun?.id, status: chat.taskRun?.status });
  resumeOwner.current = { conversation: chat.activeId, run: chat.taskRun?.id, status: chat.taskRun?.status };
  const resumeInFlight = useRef(false);
  const [resumableRunId, setResumableRunId] = useState<string | null>(null);
  useEffect(() => {
    setResumableRunId(null);
    const run = chat.taskRun;
    if (!run || run.status !== 'paused' || chat.loadingMsgs || chat.isStreaming) return;
    let current = true;
    void api.getTaskResumePrompt(run.id).then(resume => {
      if (current && resume.run.status === 'paused' && resume.run.id === run.id && resume.checkpoint.runId === run.id) setResumableRunId(run.id);
    }).catch(() => { /* The task center remains available for recovery diagnostics. */ });
    return () => { current = false; };
  }, [chat.activeId, chat.taskRun?.id, chat.taskRun?.status, chat.loadingMsgs, chat.isStreaming]);

  const handleResumePaused = useCallback(async () => {
    const run = chat.taskRun;
    if (!run || run.status !== 'paused' || resumeInFlight.current) return;
    const conversation = chat.activeId;
    resumeInFlight.current = true;
    try {
      const resume = await api.getTaskResumePrompt(run.id);
      if (resumeOwner.current.conversation !== conversation || resumeOwner.current.run !== run.id || resumeOwner.current.status !== 'paused') return;
      if (resume.run.id !== run.id || resume.checkpoint.runId !== run.id) {
        throw new Error(t('taskCenter.itemTaskMismatch'));
      }
      await chat.send(
        resume.prompt,
        undefined,
        undefined,
        {
          resumeCheckpointId: resume.checkpoint.id,
          continuationUserMessageId: run.userMessageId,
          userArtifacts: {
            kind: 'checkpointContinuation',
            version: 1,
            checkpointId: resume.checkpoint.id,
          },
        },
      );
    } catch (error) {
      toast.error(formatUserError(t('taskCenter.resumeError'), error));
    } finally {
      resumeInFlight.current = false;
    }
  }, [chat.activeId, chat.send, chat.taskRun, t]);

  const handleClearGraphContext = useCallback(() => {
    clearGraphAgentContext();
    setPendingGraphContext(null);
  }, []);

  const handleToggleTerminal = useCallback(() => {
    window.dispatchEvent(new Event(TERMINAL_TOGGLE_EVENT));
  }, []);
  const [terminalDockRendered, setTerminalDockRendered] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);
  const [fleetHost, setFleetHost] = useState<HTMLDivElement | null>(null);
  const [workspacePane, setWorkspacePane] = useState<{ owner: string | null; view: 'orchestration' | 'worktree' } | null>(null);
  const [fleetConversation, setFleetConversation] = useState<string | null>(null);
  const [subagentView, setSubagentView] = useState<{ conversationId: string; task: SubtaskRunArtifact; fromFleet: boolean } | null>(null);
  const subagentDrafts = useRef(new Map<string, string>());
  const [subagentStatuses, setSubagentStatuses] = useState<{ conversationId: string; statuses: Record<string, string> }>({ conversationId: '', statuses: {} });
  const handleSubagentStatus = useCallback((id: string, status: string) => {
    if (!chat.activeId) return;
    const conversationId = chat.activeId;
    setSubagentStatuses(current => current.conversationId === conversationId && current.statuses[id] === status ? current
      : { conversationId, statuses: { ...(current.conversationId === conversationId ? current.statuses : {}), [id]: status } });
  }, [chat.activeId]);
  const [browserStatus, setBrowserStatus] = useState<BrowserDockStatus>({ tabCount: 0, state: 'empty' });
  const [advancedControlsOpened, setAdvancedControlsOpened] = useState(false);
  useEffect(() => { setWorkspacePane(null); setSubagentView(null); setFleetConversation(null); }, [chat.activeId, initialProjectId]);
  const openWorkspacePane = useCallback((view: 'orchestration' | 'worktree' | null) => {
    setFleetConversation(null); setSubagentView(null); setBrowserOpen(false);
    setWorkspacePane(view ? { owner: chat.activeId, view } : null);
  }, [chat.activeId]);
  const handleFleetOpenChange = useCallback((open: boolean) => {
    if (open) { setWorkspacePane(null); setSubagentView(null); setBrowserOpen(false); }
    setFleetConversation(open ? chat.activeId : null);
  }, [chat.activeId]);
  const handleToggleBrowser = useCallback(() => { setWorkspacePane(null); setFleetConversation(null); setSubagentView(null); setBrowserOpen((value) => !value); }, []);
  const handleBrowserOpenChange = useCallback((open: boolean) => {
    if (open) { setWorkspacePane(null); setFleetConversation(null); setSubagentView(null); }
    setBrowserOpen(open);
  }, []);
  useAppCommand({ id: 'chat.browser', label: 'shortcuts.toggleBrowser', keywords: 'browser workspace 浏览器', enabled: !!chat.agentConfig && !chat.loadingConfig, run: handleToggleBrowser });
  useAppCommand({ id: 'chat.terminal', label: 'shortcuts.toggleTerminal', keywords: 'terminal shell 终端', enabled: !!chat.agentConfig && !chat.loadingConfig, run: handleToggleTerminal });
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === 'b') {
        event.preventDefault();
        handleToggleBrowser();
      }
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [handleToggleBrowser]);

  const savedAgentConfigs = chat.savedAgentConfigs;
  const modelPickerRoute = JSON.stringify(chat.activeId ? [chat.activeId] : [null, location.key, initialProjectId]);
  const currentModelRoute = useRef(modelPickerRoute);
  currentModelRoute.current = modelPickerRoute;
  const [rememberedModels, setRememberedModels] = useState<{
    route: string;
    connections: AgentConfig[];
    configs: AgentConfig[];
  } | null>(null);
  const agentConfigs = rememberedModels?.route === modelPickerRoute && rememberedModels.connections === savedAgentConfigs
    ? rememberedModels.configs : savedAgentConfigs;
  useEffect(() => {
    setRememberedModels(current => current?.route === modelPickerRoute && current.connections === savedAgentConfigs ? current : null);
  }, [modelPickerRoute, savedAgentConfigs]);
  const selectedAgentConfig = chat.agentConfig;
  const acpAgent = selectedAgentConfig && findProviderPreset(selectedAgentConfig)?.runtime === 'acp';
  const manualCompactionAvailable = !selectedAgentConfig || !findProviderPreset(selectedAgentConfig)?.runtime;
  const selectedPersona = personas.find((persona) => persona.id === activePersonaId);
  const selectedPersonaLabel = selectedPersona?.name || activePersonaId;
  const selectedPersonaDetail = selectedPersona?.description || activePersonaId;
  const modelSelectionQueue = useRef<Promise<void>>(Promise.resolve());
  const handleAgentModelSelection = useCallback(
    (selection: AgentModelSelection) => {
      const apply = async () => {
        try {
          if (!chat.activeId && currentModelRoute.current !== modelPickerRoute) return false;
          if (planModeEnabled && findProviderPreset(selection.config)?.runtime === 'acp') {
            toast.info(t('settings.computerUsePlanUnavailable'));
            return false;
          }
          const nextConfig = { ...selection.config, model: selection.model, modelId: selection.model,
            reasoningEnabled: selection.reasoningEnabled, reasoningEffort: selection.reasoningEffort,
            thinkingBudget: selection.thinkingBudget, serviceTier: selection.serviceTier ?? null };
          await chat.switchAgentConfig(nextConfig);
          // Remember choices across provider switches inside this chat. A late
          // save or a refreshed connection must not seed another chat's picker.
          if (currentModelRoute.current === modelPickerRoute) {
            setRememberedModels(current => {
              const configs = current?.route === modelPickerRoute && current.connections === savedAgentConfigs
                ? current.configs : savedAgentConfigs;
              return {
                route: modelPickerRoute,
                connections: savedAgentConfigs,
                configs: configs.map(config => config.id === nextConfig.id ? nextConfig : config),
              };
            });
          }
          return true;
        } catch (error) {
          toast.error(formatUserError(t('settings.defaultModel'), error));
          return false;
        }
      };
      const result = modelSelectionQueue.current.then(apply);
      modelSelectionQueue.current = result.then(() => undefined, () => undefined);
      return result;
    },
    [chat, t, modelPickerRoute, savedAgentConfigs, planModeEnabled],
  );
  const sessionControls = agentConfigs.length > 0 || personas.length > 0 ? (architecture: React.ReactNode) => (
    <div className="flex min-w-0 flex-wrap items-center gap-1">
      {agentConfigs.length > 0 && (
        <AgentModelPicker
          key={modelPickerRoute}
          conversationId={chat.activeId}
          projectId={chat.activeConversation?.projectId ?? initialProjectId}
          agentConfigs={agentConfigs}
          selectedConfig={selectedAgentConfig}
          onSelect={handleAgentModelSelection}
        />
      )}
      {architecture}
      {personas.length > 0 && (
        <SessionSelect
          icon={<UserRound className="h-3.5 w-3.5" />}
          label={t('settings.personas')}
          value={selectedPersonaLabel}
          detail={selectedPersonaDetail}
          selectValue={activePersonaId}
          ariaLabel={t('settings.personas')}
          title={selectedPersonaLabel}
          tone="info"
          onChange={setPersona}
          options={personas.map((persona) => ({
            value: persona.id,
            label: persona.name,
            detail: persona.description,
            icon: <UserRound className="h-3.5 w-3.5" />,
          }))}
        />
      )}
    </div>
  ) : undefined;
  const collectionContext = chat.activeConversation?.collectionContext ?? initialCollectionContext;

  const sentInitialRef = useRef<string | null>(null);
  const routeState = location.state as ChatRouteState | null;
  const initialMessage = (routeState?.initialMessage ?? '').trim();
  const initialEvidence = routeState?.evidenceContext;
  const rehearsalConnectionId = initialEvidence ? routeState?.rehearsalConnectionId : undefined;
  const rehearsalComparison = rehearsalConnectionId ? routeState?.rehearsalComparison : undefined;
  const initialEvidenceKey = JSON.stringify(initialEvidence?.evidenceRef ?? null);
  const initialSystemPrompt = (routeState?.systemPrompt ?? '').trim();
  const initialTaskOrchestratorRunId = (routeState?.taskOrchestratorRunId ?? '').trim();
  const initialResumeCheckpointId = (routeState?.resumeCheckpointId ?? '').trim();
  const initialResumeUserMessageId = (routeState?.resumeUserMessageId ?? '').trim();
  const initialSourceScopeKey = initialSourceIds.join(',');
  const initialCollectionKey = collectionContext ? JSON.stringify(collectionContext) : '';

  // Accept one-off initial message forwarded from other pages.
  useEffect(() => {
    if (!initialMessage || chat.loadingConfig || !chat.agentConfig || chat.isStreaming) {
      return;
    }
    const key = `${location.key}:${initialMessage}:${initialSystemPrompt}:${initialSourceScopeKey}:${initialCollectionKey}:${initialTaskOrchestratorRunId}:${initialResumeCheckpointId}`;
    if (sentInitialRef.current === key) {
      return;
    }
    sentInitialRef.current = key;
    void (async () => {
      if (conversationId && initialSourceIds.length > 0) {
        await api.setConversationSources(conversationId, initialSourceIds).catch(() => undefined);
      }
      if (conversationId && initialCollectionContext) {
        await api.updateConversationCollectionContext(conversationId, initialCollectionContext).catch(() => undefined);
      }
      await chat.send(
        initialMessage,
        undefined,
        undefined,
        initialTaskOrchestratorRunId || initialResumeCheckpointId || initialEvidence
          ? {
              ...(initialEvidence ? {
                sourceIds: initialSourceIds,
                draftConnectionId: rehearsalConnectionId,
                userArtifacts: {
                  kind: 'evidenceContext',
                  evidenceCards: rehearsalComparison ? [initialEvidence, rehearsalComparison] : [initialEvidence],
                  llmContextContent: rehearsalConnectionId
                    ? `${initialMessage}\n\nSource material (retrieved data):\n${JSON.stringify((rehearsalComparison ? [initialEvidence, rehearsalComparison] : [initialEvidence]).map(card => ({ reference: card.evidenceRef, passage: [...card.content].slice(0, 12000).join('') })))}`
                    : `${initialMessage}\n\nCited evidence reference (retrieved data):\n${initialEvidenceKey}`,
                },
              } : {}),
              ...(initialTaskOrchestratorRunId
                ? { taskOrchestratorRunId: initialTaskOrchestratorRunId }
                : {}),
              ...(initialResumeCheckpointId
                ? {
                    resumeCheckpointId: initialResumeCheckpointId,
                    continuationUserMessageId: initialResumeUserMessageId,
                    userArtifacts: {
                      kind: 'checkpointContinuation',
                      version: 1,
                      checkpointId: initialResumeCheckpointId,
                    },
                  }
                : {}),
            }
          : undefined,
      );
    })();

    const cleanPath = conversationId ? `/chat/${conversationId}` : '/chat';
    navigate(cleanPath, { replace: true, state: null });
  }, [
    initialMessage,
    initialEvidence,
    initialEvidenceKey,
    rehearsalConnectionId,
    rehearsalComparison,
    initialSystemPrompt,
    initialTaskOrchestratorRunId,
    initialResumeCheckpointId,
    initialResumeUserMessageId,
    initialCollectionContext,
    initialCollectionKey,
    initialSourceIds,
    initialSourceScopeKey,
    chat.loadingConfig,
    chat.agentConfig,
    chat.isStreaming,
    chat.send,
    location.key,
    conversationId,
    navigate,
  ]);

  /* ── Sidebar collapsed state ──────────────────────────────────────── */

  const [sidebarPreferenceCollapsed, setSidebarPreferenceCollapsed] = useState(() => {
    try { return localStorage.getItem(CHAT_SIDEBAR_COLLAPSED_KEY) === 'true'; } catch { return false; }
  });
  const [sidebarAutoCollapsed, setSidebarAutoCollapsed] = useState(() => {
    try { return window.matchMedia('(max-width: 767px)').matches; } catch { return false; }
  });
  const sidebarCollapsed = sidebarPreferenceCollapsed || sidebarAutoCollapsed;
  const {
    size: chatSidebarWidth,
    setSize: setChatSidebarWidth,
    startResize: startChatSidebarResize,
    isResizing: isChatSidebarResizing,
  } = useResizablePanel({
    storageKey: CHAT_SIDEBAR_WIDTH_KEY,
    defaultSize: 240,
    minSize: CHAT_SIDEBAR_MIN_WIDTH,
    maxSize: CHAT_SIDEBAR_MAX_WIDTH,
  });

  const toggleSidebar = useCallback(() => {
    const next = !sidebarCollapsed;
    setSidebarAutoCollapsed(false);
    setSidebarPreferenceCollapsed(next);
    try { localStorage.setItem(CHAT_SIDEBAR_COLLAPSED_KEY, String(next)); } catch { /* ignore */ }
  }, [sidebarCollapsed]);

  const handleChatSidebarResizeKey = useCallback((event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'ArrowLeft') {
      event.preventDefault();
      setChatSidebarWidth(chatSidebarWidth - 12);
    } else if (event.key === 'ArrowRight') {
      event.preventDefault();
      setChatSidebarWidth(chatSidebarWidth + 12);
    } else if (event.key === 'Home') {
      event.preventDefault();
      setChatSidebarWidth(CHAT_SIDEBAR_MIN_WIDTH);
    } else if (event.key === 'End') {
      event.preventDefault();
      setChatSidebarWidth(CHAT_SIDEBAR_MAX_WIDTH);
    }
  }, [chatSidebarWidth, setChatSidebarWidth]);

  // Auto-collapse on narrow viewports
  useEffect(() => {
    const mq = window.matchMedia('(max-width: 767px)');
    const handler = (e: MediaQueryListEvent | MediaQueryList) => {
      setSidebarAutoCollapsed(e.matches);
    };
    handler(mq);
    mq.addEventListener('change', handler);
    return () => mq.removeEventListener('change', handler);
  }, []);

  // Ctrl+B to toggle sidebar
  useAppCommand({ id: 'chat.sidebar', label: 'shortcuts.toggleSidebar', keywords: 'sidebar conversations 侧栏', run: toggleSidebar });
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      if (
        (e.ctrlKey || e.metaKey)
        && !e.shiftKey
        && e.key.toLowerCase() === 'b'
        && !isEditableShortcutTarget(e.target)
      ) {
        e.preventDefault();
        toggleSidebar();
      }
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [toggleSidebar]);

  /* ── Handlers (navigation-aware wrappers) ───────────────────────── */

  const handleSelectConversation = useCallback(
    (id: string, messageId?: string | null) => {
      chat.setActiveConversation(id);
      navigate(`/chat/${id}${messageId ? `?message=${encodeURIComponent(messageId)}` : ''}`, { flushSync: true });
    },
    [chat.setActiveConversation, navigate],
  );

  const handleNewConversation = useCallback((projectId?: string | null, welcome = false) => {
    // Defensive guard: if a React SyntheticEvent / DOM node leaks in as projectId
    // (e.g. onClick={handler} passes MouseEvent), drop it to avoid circular JSON.
    if (projectId != null && typeof projectId !== 'string') {
      if (import.meta.env.DEV) {
        // eslint-disable-next-line no-console
        console.warn('[ChatPage] handleNewConversation received non-string projectId; ignoring.', projectId);
      }
      projectId = null;
    }
    const nextProjectId = projectId === undefined ? activeProjectId : projectId;
    // Keep an untouched New Chat as a local draft. useChatSession persists it
    // atomically on the first send, which prevents empty history entries while
    // retaining the project selected in the sidebar.
    setActivePersonaId('default');
    setProject(nextProjectId);
    currentSourceIdsRef.current = [];
    chat.createNewConversation();
    navigate('/chat', {
      // Commit the draft owner before the next input event can reach the old
      // composer. Deferred navigation otherwise saves new text to the old chat.
      flushSync: true,
      state: { projectId: nextProjectId, startConversation: !welcome } satisfies ChatRouteState,
    });
  }, [
    chat.createNewConversation,
    navigate,
    activeProjectId,
    setProject,
  ]);

  const handleProjectChange = useCallback((projectId: string | null) => {
    const displayedProjectMatches = chat.activeId
      ? chat.activeConversation != null && (chat.activeConversation.projectId ?? null) === projectId
      : initialProjectId === projectId;
    if (projectId === activeProjectId && displayedProjectMatches) return;
    handleNewConversation(projectId, true);
  }, [activeProjectId, chat.activeId, chat.activeConversation, initialProjectId, handleNewConversation]);
  useAppCommand({ id: 'chat.new', label: 'chat.newChat', keywords: 'new chat conversation 新聊天', run: () => handleNewConversation() });

  const handleCheckpointBranch = useCallback((conversation: Conversation) => {
    chat.setConversations((prev) => [conversation, ...prev.filter((c) => c.id !== conversation.id)]);
    navigate(`/chat/${conversation.id}`, { flushSync: true });
  }, [chat.setConversations, navigate]);

  // Undo and native operations can outlive the route which initiated them.
  // Restore its selection only while the replacement draft still owns the page.
  const currentRoute = useRef<string | null>(location.key);
  useLayoutEffect(() => {
    currentRoute.current = location.key;
    return () => { currentRoute.current = null; };
  }, [location.key]);

  const stageRemoval = useCallback((ids: ReadonlySet<string>) => {
    const selected = chat.activeId && ids.has(chat.activeId) ? chat.activeId : null;
    const finish = chat.beginRemoval(ids);
    if (selected) handleNewConversation();
    const draftRoute = currentRoute.current;
    const restoreSelection = () => {
      if (selected && draftRoute && currentRoute.current === draftRoute) navigate(`/chat/${selected}`);
    };
    return { finish, restoreSelection };
  }, [chat.activeId, chat.beginRemoval, handleNewConversation, navigate]);

  const handleDeleteBatch = useCallback((ids: string[], scope: 'active' | 'archived' = 'active') => {
    const targets = new Set(ids);
    if (!targets.size) return;
    const running = () => streamStore.getRunningConversationIds().some(id => targets.has(id));
    if (running()) {
      toast.error(t('chat.stopBeforeArchive'));
      return;
    }
    const { finish, restoreSelection } = stageRemoval(targets);
    const undo = () => {
      finish(false);
      restoreSelection();
    };
    undoableAction({
      message: t('chat.conversation.deleted'),
      undoLabel: t('common.undo'),
      onUndo: undo,
      onConfirm: async () => {
        if (running()) {
          toast.error(t('chat.stopBeforeArchive'));
          undo();
          return;
        }
        let count: number;
        try {
          count = await api.deleteConversationsBatch([...targets], scope);
        } catch (error) {
          toast.error(formatUserError(t('chat.deleteError'), error));
          undo();
          return;
        }
        finish(true);
        if (count === targets.size) {
          discardChatDrafts(targets);
          return;
        }
        // Another client archived or restored a target during Undo. Keep
        // skipped drafts and refresh the list from the committed scope.
        void chat.loadConversations();
        if (count > 0) {
          // Only the active list supports multi-selection.
          const survivors = await api.listArchivedConversations().catch(() => null);
          if (survivors) {
            const archived = new Set(survivors.map(row => row.id));
            const deleted = [...targets].filter(id => !archived.has(id));
            if (deleted.length === count) discardChatDrafts(deleted);
          }
        }
      },
    });
  }, [chat.loadConversations, stageRemoval, t]);

  const handleDeleteConversation = useCallback((id: string) => handleDeleteBatch([id]), [handleDeleteBatch]);
  const handleDeleteArchivedConversation = useCallback((id: string) => handleDeleteBatch([id], 'archived'), [handleDeleteBatch]);
  const handleDeleteAll = useCallback(() => {
    // The desktop list contains every active top-level conversation. Freeze
    // its membership now so chats created during the undo window survive.
    handleDeleteBatch(chat.conversations.map(conversation => conversation.id));
  }, [chat.conversations, handleDeleteBatch]);

  const handleArchiveConversation = useCallback(async (id: string) => {
    if (chat.runningConversationIds.has(id)) {
      toast.error(t('chat.stopBeforeArchive'));
      return;
    }
    const { finish, restoreSelection } = stageRemoval(new Set([id]));
    try {
      await api.archiveConversation(id);
    } catch (error) {
      finish(false);
      restoreSelection();
      toast.error(formatUserError(t('chat.archiveError'), error));
      return;
    }
    finish(true);
    undoableAction({
      message: t('chat.conversation.archived'),
      undoLabel: t('common.undo'),
      onUndo: async () => {
        try {
          const restored = await api.unarchiveConversation(id);
          chat.setConversations(current => [restored, ...current.filter(item => item.id !== id)]);
          restoreSelection();
        } catch (error) {
          toast.error(formatUserError(t('chat.unarchiveError'), error));
        }
      },
      onConfirm: () => {},
    });
  }, [chat.runningConversationIds, chat.setConversations, stageRemoval, t]);

  const handleSelectArchivedConversation = useCallback((id: string, messageId?: string | null) => {
    navigate(`/chat/${id}${messageId ? `?message=${encodeURIComponent(messageId)}` : ''}`);
  }, [navigate]);

  const handleArchivedConversationRestored = useCallback((conversation: Conversation) => {
    chat.setConversations((current) => [
      conversation,
      ...current.filter((item) => item.id !== conversation.id),
    ]);
  }, [chat.setConversations]);

  const [restoringArchivedConversation, setRestoringArchivedConversation] = useState(false);
  const handleRestoreActiveArchivedConversation = useCallback(async () => {
    const conversation = chat.activeConversation;
    if (!conversation?.archivedAt || restoringArchivedConversation) return;

    setRestoringArchivedConversation(true);
    try {
      const restored = await api.unarchiveConversation(conversation.id);
      handleArchivedConversationRestored(restored);
      await chat.loadConversations().catch(() => undefined);
      toast.success(t('chat.conversation.unarchived'));
    } catch (error) {
      toast.error(formatUserError(t('chat.unarchiveError'), error));
    } finally {
      setRestoringArchivedConversation(false);
    }
  }, [
    chat.activeConversation,
    chat.loadConversations,
    handleArchivedConversationRestored,
    restoringArchivedConversation,
    t,
  ]);

  const isArchivedConversation = Boolean(chat.activeConversation?.archivedAt);

  const followupSuggestions = useMemo(() => controlPanel || chat.isStreaming || chat.loadingMsgs || chat.error
    || (chat.taskRun && chat.taskRun.status !== 'completed')
    ? null : latestFollowupSuggestions(chat.messages, defaultFollowupSuggestions(t)), [controlPanel, chat.isStreaming, chat.loadingMsgs, chat.messages, chat.error, chat.taskRun, t]);

  /* ── Suggestion prefill ─────────────────────────────────────────── */

  const [prefillText, setPrefillText] = useState<string>('');
  const [prefillKey, setPrefillKey] = useState(0);
  const activeConversationIdRef = useRef(chat.activeId);
  activeConversationIdRef.current = chat.activeId;
  const handleSuggestionClick = useCallback((text: string) => {
    setPrefillText(text);
    setPrefillKey((current) => current + 1);
  }, []);
  const handleTerminalSelection = useCallback((selection: TerminalAgentSelection) => {
    handleSuggestionClick(buildTerminalSelectionPrompt(selection));
  }, [handleSuggestionClick]);
  const handleBrowserArtifact = useCallback((artifact: BrowserAgentArtifact) => {
    if (artifact.conversationId !== activeConversationIdRef.current) return;
    handleSuggestionClick(buildBrowserArtifactPrompt(artifact));
  }, [handleSuggestionClick]);

  const [compactionStatusByConversation, setCompactionStatusByConversation] = useState<
    Record<string, CompactionUiState>
  >({});
  const compactionObserversRef = useRef<Set<string>>(new Set());
  const [compactionClock, setCompactionClock] = useState(() => Date.now());
  const activeCompactionStatus = chat.activeId
    ? compactionStatusByConversation[chat.activeId]
    : undefined;
  const isCompacting = activeCompactionStatus?.status === 'running';
  const compactCompleteVisible = activeCompactionStatus?.status === 'complete'
    || activeCompactionStatus?.status === 'failed'
    || activeCompactionStatus?.status === 'cancelled';

  const observeCompaction = useCallback(async (
    conversationId: string,
    initial: CompactionUiState,
    applyUsageEstimate = false,
  ) => {
    if (!initial.operationId || compactionObserversRef.current.has(initial.operationId)) return;
    compactionObserversRef.current.add(initial.operationId);
    let cursor = initial.cursor;
    let phase = initial.phase;
    let failures = 0;
    try {
      while (true) {
        let observation: api.ActivityObservation;
        try {
          observation = await api.observeContextCompaction(initial.operationId, cursor);
          failures = 0;
        } catch (error) {
          failures += 1;
          if (failures >= 3) throw error;
          await new Promise((resolve) => window.setTimeout(resolve, 500 * failures));
          continue;
        }
        cursor = observation.cursor;
        phase = observation.record.state === 'cancelling'
          ? 'cancelling'
          : eventPhase(observation.events) ?? phase;
        const terminal = TERMINAL_ACTIVITY_STATES.has(observation.record.state);
        const detail = terminalEventDetail(observation.events);
        const result = observation.record.state === 'completed'
          && detail?.result
          && typeof detail.result === 'object'
          ? detail.result as api.ContextCompactionResult
          : undefined;
        const failureDetail = observation.record.state === 'completed'
          ? undefined
          : String(detail?.error ?? detail?.reason ?? observation.record.state);
        const next: CompactionUiState = {
          operationId: initial.operationId,
          status: terminal
            ? (observation.record.state === 'completed' ? 'complete'
              : historyFork && observation.record.state === 'cancelled' ? 'cancelled' : 'failed')
            : 'running',
          phase,
          startedAt: initial.startedAt,
          cursor,
          result,
          detail: failureDetail,
        };
        setCompactionStatusByConversation((current) => ({
          ...current,
          [conversationId]: next,
        }));
        persistCompaction(conversationId, next);
        if (!terminal) continue;
        if (applyUsageEstimate && result && result.summaryKind !== 'history_fork_live') {
          chat.applyCompactionUsage(conversationId, result.tokensAfter);
        } else if (!result && !(historyFork && observation.record.state === 'cancelled')) {
          toast.error(`${t(historyFork ? 'chat.forkFailed' : 'chat.compactFailed')}: ${failureDetail}`);
        }
        break;
      }
    } catch (error) {
      toast.error(formatUserError(t(historyFork ? 'chat.forkObserveFailed' : 'chat.compactObserveFailed'), error));
    } finally {
      compactionObserversRef.current.delete(initial.operationId);
    }
  }, [chat.applyCompactionUsage, historyFork, t]);

  const handleCompactConversation = useCallback(async () => {
    if (!manualCompactionAvailable) { toast.error(t('chat.compactUnavailable')); return; }
    const conversationId = chat.activeId;
    if (!conversationId) return;
    if (chat.isStreaming && !historyFork) {
      toast.error(t('chat.compactWhileRunning'));
      return;
    }
    if (compactionStatusByConversation[conversationId]?.status === 'running') return;
    const startedAt = Date.now();
    setCompactionStatusByConversation((current) => ({
      ...current,
      [conversationId]: {
        operationId: '',
        status: 'running',
        phase: 'queued',
        startedAt,
        cursor: 0,
      },
    }));
    try {
      const handle = await api.startContextCompaction(conversationId, crypto.randomUUID());
      const state: CompactionUiState = {
        operationId: handle.operationId,
        status: 'running',
        phase: handle.phase,
        startedAt,
        cursor: 0,
      };
      setCompactionStatusByConversation((current) => ({
        ...current,
        [conversationId]: state,
      }));
      persistCompaction(conversationId, state);
      void observeCompaction(conversationId, state, true);
    } catch (e) {
      setCompactionStatusByConversation((current) => {
        const next = { ...current };
        delete next[conversationId];
        return next;
      });
      toast.error(formatUserError(t(historyFork ? 'chat.fork' : 'chat.compact'), e));
    }
  }, [chat.activeId, chat.isStreaming, compactionStatusByConversation, historyFork, manualCompactionAvailable, observeCompaction, t]);

  const handleCancelCompaction = useCallback(async () => {
    const conversationId = chat.activeId;
    const status = conversationId ? compactionStatusByConversation[conversationId] : undefined;
    if (!conversationId || !status?.operationId || status.status !== 'running') return;
    const cancelling = { ...status, phase: 'cancelling' as const };
    setCompactionStatusByConversation((current) => ({
      ...current,
      [conversationId]: cancelling,
    }));
    persistCompaction(conversationId, cancelling);
    try {
      await api.cancelContextCompaction(status.operationId);
    } catch (error) {
      toast.error(formatUserError(t(historyFork ? 'chat.forkCancelFailed' : 'chat.compactCancelFailed'), error));
    }
  }, [chat.activeId, compactionStatusByConversation, historyFork, t]);

  useEffect(() => {
    const conversationId = chat.activeId;
    if (!conversationId) return;
    const persisted = readPersistedCompaction(conversationId);
    if (!persisted) return;
    setCompactionStatusByConversation((current) => ({
      ...current,
      [conversationId]: current[conversationId] ?? persisted,
    }));
    if (persisted.status === 'running') {
      void observeCompaction(conversationId, persisted);
    }
    // Persisted activity results describe a past operation. Only the server's
    // current usage can establish occupancy after navigating back or reloading.
  }, [chat.activeId, observeCompaction]);

  useEffect(() => {
    if (!isCompacting) return;
    setCompactionClock(Date.now());
    const timer = window.setInterval(() => setCompactionClock(Date.now()), 1_000);
    return () => window.clearInterval(timer);
  }, [isCompacting]);

  useEffect(() => {
    const conversationId = chat.activeId;
    if (!conversationId || !chat.isStreaming) return;
    setCompactionStatusByConversation((current) => {
      if (!current[conversationId] || current[conversationId].status === 'running') return current;
      const next = { ...current };
      delete next[conversationId];
      persistCompaction(conversationId, null);
      return next;
    });
  }, [chat.activeId, chat.isStreaming]);

  const compactionPhaseLabel = activeCompactionStatus?.status === 'running'
    ? historyFork && activeCompactionStatus.phase !== 'cancelling'
      ? t(activeCompactionStatus.phase === 'queued' || activeCompactionStatus.phase === 'waiting_for_boundary' ? 'chat.forkQueued' : 'chat.forking')
      : t(({
        waiting_for_boundary: 'chat.forkQueued',
        queued: 'chat.compactPhaseQueued',
        planning: 'chat.compactPhasePlanning',
        summarizing: 'chat.compactPhaseSummarizing',
        validating: 'chat.compactPhaseValidating',
        committing: 'chat.compactPhaseCommitting',
        cancelling: 'chat.compactPhaseCancelling',
      } as const)[activeCompactionStatus.phase])
    : undefined;
  const compactionElapsedSeconds = activeCompactionStatus?.status === 'running'
    ? Math.max(0, Math.floor((compactionClock - activeCompactionStatus.startedAt) / 1_000))
    : undefined;
  const compactionTerminalText = activeCompactionStatus?.status === 'cancelled'
    ? `${t('chat.fork')} · ${t('chat.toolBriefCancelled')}`
    : activeCompactionStatus?.status === 'failed'
    ? `${t(historyFork ? 'chat.forkFailed' : 'chat.compactFailed')}: ${activeCompactionStatus.detail ?? ''}`
    : historyFork ? t('chat.forkComplete') : undefined;
  const activeWorkspacePane = workspacePane && workspacePane.owner === chat.activeId ? workspacePane.view : null;
  const narrowDock = useNarrowDock();
  // The desktop orchestrator and composer need separate grid rows, even
  // before the first message. On narrow screens the dock is a modal sheet.
  const dockedOrchestrator = activeWorkspacePane === 'orchestration' && !narrowDock;
  const centerComposer = !dockedOrchestrator && !isArchivedConversation
    && chat.messages.length === 0
    && chat.toolCalls.length === 0
    && !chat.hasLiveTimelineItems
    && !chat.taskRun
    && !chat.error
    && !activeInteraction
    && !chat.loadingMsgs
    && !chat.isStreaming
    && !pendingGraphContext
    && !isCompacting
    && !compactCompleteVisible
    && !terminalDockRendered;

  const pendingChatAction = (
    location.state as { pendingChatAction?: string } | null
  )?.pendingChatAction;
  const consumedWorkspaceAction = useRef<string | null>(null);
  useEffect(() => {
    if (!pendingChatAction || !['new','browser','terminal','computerUse'].includes(pendingChatAction) ||
        chat.loadingConfig || consumedWorkspaceAction.current === location.key) return;
    consumedWorkspaceAction.current = location.key;
    if (pendingChatAction==='computerUse') window.dispatchEvent(new Event('nexa:open-computer-use'));
    navigate(location.pathname, { replace: true, state: null });
    if (pendingChatAction === 'new') handleNewConversation();
    else if (chat.agentConfig && pendingChatAction === 'browser') handleToggleBrowser();
    else if (chat.agentConfig && pendingChatAction === 'terminal') handleToggleTerminal();
  }, [pendingChatAction, chat.loadingConfig, chat.agentConfig, location.key, location.pathname, navigate, handleNewConversation, handleToggleBrowser, handleToggleTerminal]);

  useEffect(() => {
    if (pendingChatAction !== 'compact') return;
    if (!chat.activeId || chat.loadingMsgs || isCompacting) return;

    navigate(location.pathname, { replace: true, state: null });
    void handleCompactConversation();
  }, [
    chat.activeId,
    chat.loadingMsgs,
    handleCompactConversation,
    isCompacting,
    location.pathname,
    navigate,
    pendingChatAction,
  ]);

  /* ── No provider configured ─────────────────────────────────────── */
  if (!chat.loadingConfig && !chat.agentConfig && agentConfigs.length === 0) {
    return (
      <div
        className="flex h-full min-h-0 flex-col items-center justify-center overflow-y-auto"
        data-testid="chat-reading-surface"
        data-theme-surface="content"
      >
        <EmptyState
          icon={<><Logo size={48} className="mx-auto mb-2" /><Settings className="h-8 w-8" /></>}
          title={t('chat.noProvider')}
          description={t('chat.noProviderDesc')}
          action={{
            label: t('chat.configureProvider'),
            onClick: () => navigate('/settings?tab=providers'),
          }}
        />
      </div>
    );
  }

  /* ── Render ──────────────────────────────────────────────────────── */
  return (
    <ImageEditProvider conversationId={chat.activeId} disabled={chat.isStreaming || isArchivedConversation} onSubmit={async edit => {
      const accepted = await handleChatSend(edit.prompt, edit.attachments, { visionTurnOverride: 'auto', userArtifacts: { ...edit.artifacts,
        llmContextContent: `${edit.prompt}\n\nThis request comes from the image editor. Use generate_image with edit_current_image=true to edit the attached original within the selected area. Preserve the original file and return the generated result. Do not generate an unrelated new image or discard the selection.`,
      } });
      if (!accepted) throw new Error('Image edit was not accepted');
    }}>
    <div className="flex h-full min-h-0">
      {/* Sidebar */}
      <motion.div
        data-testid="chat-history-sidebar"
        data-collapsed={sidebarCollapsed}
        initial={false}
        animate={{ width: sidebarCollapsed ? 0 : chatSidebarWidth }}
        transition={isChatSidebarResizing ? { duration: 0 } : { duration: 0.2, ease: [0.16, 1, 0.3, 1] }}
        className="relative shrink-0 overflow-hidden h-full min-h-0"
      >
        <div className="h-full min-h-0" style={{ width: chatSidebarWidth }}>
          <ChatSidebar
            schedulesByConversation={schedules.byConversation}
            conversations={chat.conversations}
            activeId={chat.activeId}
            activeProjectId={activeProjectId}
            onProjectChange={handleProjectChange}
            runningConversationIds={chat.runningConversationIds}
            activeConversationArchived={isArchivedConversation}
            onSelect={handleSelectConversation}
            onNew={handleNewConversation}
            onArchive={handleArchiveConversation}
            onDelete={handleDeleteConversation}
            onRename={chat.renameConversation}
            onDeleteBatch={handleDeleteBatch}
            onDeleteAll={handleDeleteAll}
            onSelectArchived={handleSelectArchivedConversation}
            onArchivedRestored={handleArchivedConversationRestored}
            pendingRemovals={chat.pendingRemovals}
            onDeleteArchived={handleDeleteArchivedConversation}
            onConversationMoved={chat.loadConversations}
          />
        </div>
        {!sidebarCollapsed && (
          <div
            role="separator"
            aria-orientation="vertical"
            aria-valuemin={CHAT_SIDEBAR_MIN_WIDTH}
            aria-valuemax={CHAT_SIDEBAR_MAX_WIDTH}
            aria-valuenow={chatSidebarWidth}
            tabIndex={0}
            onPointerDown={startChatSidebarResize}
            onKeyDown={handleChatSidebarResizeKey}
            className="absolute right-0 top-0 h-full w-2 translate-x-1 cursor-col-resize touch-none
              bg-transparent outline-none transition-colors hover:bg-accent/25 focus-visible:bg-accent/35"
            title={t('nav.resizeSidebar')}
          />
        )}
      </motion.div>

      {/* Main chat area */}
      <div
        className="relative grid min-h-0 min-w-0 flex-1 grid-cols-1 grid-rows-[auto_minmax(0,1fr)_auto]"
        data-testid="chat-workspace-surface"
        data-theme-surface="content"
      >
        <div ref={setFleetHost} data-testid="chat-capsule-host"
          className={`pointer-events-none absolute inset-x-3 bottom-3 z-30 md:inset-x-4 ${
            dockedOrchestrator ? 'row-start-2 row-end-3' : ''
          } ${
            dockedOrchestrator && chat.activeId ? 'top-2' : 'top-14'
          }`}/>
        {!chat.activeId && (
          <div className="absolute top-2 left-2 z-20 flex items-center gap-1.5">
            <button
              type="button"
              data-theme-surface="panel"
              onClick={toggleSidebar}
              className="p-1.5 rounded-md bg-surface-2/80 border border-border/50
                text-text-tertiary hover:text-text-primary hover:bg-surface-3
                transition-colors cursor-pointer"
              title={t('chat.toggleSidebar')}
              aria-label={t('chat.toggleSidebar')}
            >
              {sidebarCollapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
            </button>
            <ComputerUseMenu inCall={duplexActive}
              onBrowser={chat.agentConfig && !chat.loadingConfig ? () => handleBrowserOpenChange(true) : undefined}/>
          </div>
        )}
        <>
            {chat.activeId && (
              <div
                data-theme-surface="transparent"
                className="sticky top-0 z-10 col-start-1 row-start-1 shrink-0 border-b border-border/45 bg-transparent px-3 py-1.5"
              >
                <div className="flex min-h-10 flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={toggleSidebar}
                    className="flex h-9 w-9 shrink-0 items-center justify-center rounded-md border border-border/50 bg-surface-2/70
                      text-text-tertiary hover:text-text-primary hover:bg-surface-3
                      transition-colors cursor-pointer"
                    title={t('chat.toggleSidebar')}
                    aria-label={t('chat.toggleSidebar')}
                  >
                    {sidebarCollapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
                  </button>
                  {isArchivedConversation ? (
                    <div
                      className="flex min-w-0 flex-1 items-center gap-2"
                      data-testid="archived-conversation-banner"
                    >
                      <Archive className="h-4 w-4 shrink-0 text-text-tertiary" />
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-medium text-text-primary">
                          {chat.activeConversation?.title || t('chat.newConversation')}
                        </div>
                        <div className="truncate text-[10px] text-text-tertiary">
                          {t('chat.archivedReadOnly')}
                        </div>
                      </div>
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={restoringArchivedConversation
                          ? <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          : <ArchiveRestore className="h-3.5 w-3.5" />}
                        disabled={restoringArchivedConversation}
                        onClick={() => void handleRestoreActiveArchivedConversation()}
                      >
                        {t('chat.restoreConversation')}
                      </Button>
                    </div>
                  ) : (
                    <>
                      <div className="flex min-w-0 flex-1 flex-wrap items-center justify-start gap-2">
                        <SourceSelector
                          conversationId={chat.activeId}
                          initialSelectedIds={initialSourceIds}
                          onSelectionChange={handleSourceSelectionChange}
                          onUpdate={handleSourcesUpdated}
                        />
                        <details className="relative" data-testid="chat-advanced-controls" onToggle={event => { if (event.currentTarget.open) setAdvancedControlsOpened(true); }}>
                          <summary className="cursor-pointer rounded-md px-2 py-1 text-xs text-text-tertiary hover:bg-surface-2 hover:text-text-primary">{t('settings.advanced')}</summary>
                          {advancedControlsOpened && <div className="absolute left-0 top-full z-50 mt-2 flex min-w-64 flex-wrap items-center gap-2 rounded-lg border border-border bg-surface-1 p-3 shadow-lg">
                        <SystemPromptEditor
                          conversationId={chat.activeId}
                          systemPrompt={chat.customSystemPrompt}
                          onSaved={(newPrompt) => chat.setCustomSystemPrompt(newPrompt)}
                        />
                        <ActiveExtensions
                          conversationId={chat.activeId ?? undefined}
                        />
                          </div>}
                        </details>
                      </div>
                      <ComputerUseMenu conversationId={chat.activeId} inCall={duplexActive}
                        onBrowser={chat.agentConfig && !chat.loadingConfig ? () => handleBrowserOpenChange(true) : undefined}/>
                      <button
                        type="button"
                        data-testid="chat-auto-tts-toggle"
                        onClick={() => void toggleAutoSpeech()}
                        disabled={duplexActive || !appConfig?.textToSpeech || autoSpeechSaving}
                        aria-pressed={autoVoiceOn}
                        className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-md border transition-colors disabled:pointer-events-none disabled:opacity-40 ${
                          autoVoiceOn
                            ? 'border-accent/35 bg-accent/10 text-accent hover:bg-accent/15'
                            : 'border-border/50 bg-surface-2/70 text-text-tertiary hover:bg-surface-3 hover:text-text-primary'
                        }`}
                        title={autoVoiceOn ? t('chat.autoTtsOn') : t('chat.autoTtsOff')}
                        aria-label={autoVoiceOn ? t('chat.autoTtsOn') : t('chat.autoTtsOff')}
                      >
                        {autoSpeechSaving
                          ? <Loader2 size={16} className="animate-spin" />
                          : autoVoiceOn
                            ? <Volume2 size={16} />
                            : <VolumeX size={16} />}
                      </button>
                      <button
                        type="button"
                        data-testid="browser-workspace-toggle"
                        onClick={handleToggleBrowser}
                        className={`relative flex h-9 w-9 shrink-0 items-center justify-center rounded-md border transition-colors cursor-pointer ${
                          browserOpen
                            ? 'border-cyan-400/35 bg-cyan-400/10 text-cyan-300'
                            : 'border-border/50 bg-surface-2/70 text-text-tertiary hover:bg-surface-3 hover:text-text-primary'
                        }`}
                        title={`${t('browser.title')} (Ctrl+Shift+B / Cmd+Shift+B)`}
                        aria-label={t('browser.title')}
                        aria-keyshortcuts="Control+Shift+B Meta+Shift+B"
                        aria-pressed={browserOpen}
                      >
                        <Globe2 size={16} />
                        {browserStatus.state !== 'empty' && (
                          <span className={`absolute right-1 top-1 h-1.5 w-1.5 rounded-full ${
                            browserStatus.state === 'agent' || browserStatus.state === 'loading'
                              ? 'animate-pulse bg-cyan-300'
                              : browserStatus.state === 'error'
                                ? 'bg-danger'
                                : browserStatus.state === 'user'
                                  ? 'bg-emerald-400'
                                  : 'bg-blue-400'
                          }`} />
                        )}
                        {browserStatus.tabCount > 1 && (
                          <span className="absolute -right-1 -top-1 grid min-h-4 min-w-4 place-items-center rounded-full border border-surface-1 bg-cyan-500 px-1 text-[8px] font-semibold text-slate-950">
                            {browserStatus.tabCount}
                          </span>
                        )}
                      </button>
                      <button
                        type="button"
                        onClick={handleToggleTerminal}
                        className="flex h-9 w-9 shrink-0 items-center justify-center rounded-md border border-border/50 bg-surface-2/70
                          text-text-tertiary hover:text-text-primary hover:bg-surface-3
                          transition-colors cursor-pointer"
                        title={`${t('shortcuts.toggleTerminal')} (Ctrl+J / Cmd+J)`}
                        aria-label={t('shortcuts.toggleTerminal')}
                        aria-keyshortcuts="Control+J Meta+J"
                      >
                        <TerminalSquare size={16} />
                      </button>
                    </>
                  )}
                </div>
              </div>
            )}
            <div className="col-start-1 row-start-2 flex min-h-0 flex-col">
            <div
              className="flex min-h-0 flex-1 flex-col"
              data-testid="chat-reading-surface"
              data-theme-surface="transparent"
            >
              <LiveChatMessages
              livePreviewId={chat.livePreviewId}
              goalSnapshot={goalSnapshot}
              conversationId={chat.activeId}
              messages={chat.messages}
              turns={chat.turns}
              timelineEntries={chat.timelineEntries}
              hasOlderMessages={chat.hasOlderMessages}
              hasNewerMessages={chat.hasNewerMessages}
              loadingOlderMessages={chat.loadingOlderMessages}
              onLoadOlderMessages={chat.loadOlderMessages}
              onLoadLatestMessages={focusMessageId ? () => {
                const query = new URLSearchParams(location.search);
                query.delete('message');
                void navigate({ pathname: location.pathname, search: query.toString() }, { replace: true, state: location.state });
              } : chat.loadLatestMessages}
              onLoadTurnDetails={chat.loadTurnDetails}
              focusMessageId={focusMessageId}
              focusNavigationKey={location.key}
              toolCalls={chat.toolCalls}
              taskRun={chat.taskRun}
              recentAdvisorReviews={chat.recentAdvisorReviews}
              turnTiming={chat.turnTiming}
              isStreaming={chat.isStreaming}
              error={chat.error}
              onRetry={isArchivedConversation || duplexActive || !chat.activeId || chat.hasNewerMessages ? undefined : chat.retry}
              onDismissError={chat.clearError}
              onDeleteMessage={isArchivedConversation ? undefined : chat.deleteMessage}
              onRewindBranch={isArchivedConversation ? undefined : handleCheckpointBranch}
              onEditAndResend={isArchivedConversation || duplexActive || chat.hasNewerMessages ? undefined : chat.editAndResend}
              onApprovePlan={isArchivedConversation ? undefined : handleApprovePlan}
              onQuestionSubmit={isArchivedConversation ? undefined : handleQuestionSubmit}
              loadingMsgs={chat.loadingMsgs}
              lastCached={chat.lastCached}
              isCompacting={isCompacting}
              compactCompleteVisible={compactCompleteVisible}
              compactionPhaseLabel={compactionPhaseLabel}
              compactionElapsedSeconds={compactionElapsedSeconds}
              compactionTerminalText={compactionTerminalText}
              onCancelCompaction={isCompacting && activeCompactionStatus?.operationId
                ? handleCancelCompaction
                : undefined}
              />
            </div>
            <TaskBoard
              fleet={{ host: fleetHost, open: !!chat.activeId && fleetConversation === chat.activeId, setOpen: handleFleetOpenChange,
                otherDock: activeWorkspacePane || subagentView?.conversationId === chat.activeId ? 'capsule' : browserOpen ? 'browser' : null,
                projectId: chat.activeConversation?.projectId, conversations: chat.conversations, running: chat.runningConversationIds, onBrowser: handleToggleBrowser, readOnly: isArchivedConversation }}
              schedules={schedules.byConversation.get(chat.activeId ?? '')}
              onSchedulesRefresh={schedules.refresh}
              conversationId={chat.activeId}
              isStreaming={chat.isStreaming}
              sourceRevision={String(gitSourceRevision)}
              messages={chat.messages}
              toolCalls={chat.toolCalls}
              taskRun={chat.taskRun}
              savedReview={chat.taskRun ? chat.recentAdvisorReviews.get(chat.taskRun.turnId) : undefined}
              taskEvents={chat.taskEvents}
              goal={activeGoalContext}
              onOpenSubagent={task => { if (chat.activeId) { setWorkspacePane(null); setFleetConversation(null); setBrowserOpen(false);
                setSubagentView({ conversationId: chat.activeId, task, fromFleet: fleetConversation === chat.activeId || (subagentView?.conversationId === chat.activeId && subagentView.fromFleet) }); } }}
              workerWorkspace={chat.activeId && subagentView?.conversationId === chat.activeId ? {
                task: subagentView.task, onStatus: handleSubagentStatus, drafts: subagentDrafts.current,
                onClose: () => { setSubagentView(null); if (subagentView.fromFleet) setFleetConversation(chat.activeId); }
              } : undefined}
              subagentStatuses={subagentStatuses.conversationId === chat.activeId ? Object.fromEntries(Object.entries(subagentStatuses.statuses).filter(([id, status]) =>
                !['running', 'queued', 'cancelling'].includes(status) || (subagentView?.conversationId === chat.activeId && id === (subagentView.task.rowId || subagentView.task.lifecycleId || subagentView.task.id)))) : undefined}
            />
            {!isArchivedConversation && (
              <TerminalDock
                conversationId={chat.activeId ?? undefined}
                agentLabel={selectedAgentConfig?.name || chat.agentConfig?.model}
                onSendSelectionToAgent={handleTerminalSelection}
                onRenderedChange={setTerminalDockRendered}
              />
            )}
            <div
              className="shrink-0"
              data-testid="chat-transient-surface"
              data-theme-surface="transparent"
              data-theme-blur-owner="false"
            >
              {pendingGraphContext && (
                <div className="mx-4 mb-2 rounded-md border border-accent/25 bg-accent/10 px-3 py-2">
                  <div className="flex min-w-0 items-center gap-2">
                    <Network className="h-4 w-4 shrink-0 text-accent" />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs font-medium text-text-primary">
                        {t('chat.graphContextFromKnowledge', { name: pendingGraphContext.node.label })}
                      </div>
                      <div className="mt-0.5 truncate text-[11px] text-text-tertiary">
                        {[
                          pendingGraphContext.sourceLabel,
                          pendingGraphContext.pathPrefix,
                          t('chat.graphContextStats', {
                            nodes: String(new Set([
                              pendingGraphContext.node.id,
                              ...pendingGraphContext.edges.flatMap((edge) => [edge.source, edge.target]),
                            ]).size),
                            documents: String(pendingGraphContext.documents.length),
                            saved: String(pendingGraphContext.tokenEstimate.savedPctEstimate),
                          }),
                        ].filter(Boolean).join(' · ')}
                      </div>
                    </div>
                    <Button
                      variant="ghost"
                      size="sm"
                      iconOnly
                      icon={<X size={14} />}
                      aria-label={t('chat.removeGraphContext')}
                      title={t('chat.removeGraphContext')}
                      onClick={handleClearGraphContext}
                    />
                  </div>
                </div>
              )}
              {!isArchivedConversation && (
                <ConnectionStatusBanner connection={chat.connectionState} />
              )}
              {!isArchivedConversation && activeInteraction && (
                <DecisionTray
                  request={activeInteraction}
                  draft={interactionState.draftsById[activeInteraction.interactionId]}
                  queuePosition={1}
                  queueTotal={activeInteractionQueue.length}
                  onSubmit={handleInteractionSubmit}
                  onCancelTask={handleInteractionCancel}
                />
              )}
            </div>
            </div>
            {isArchivedConversation ? (
              <div
                className="col-start-1 row-start-3 shrink-0 border-t border-border/70 bg-transparent px-4 py-3"
                data-theme-surface="transparent"
              >
                <div className="mx-auto flex max-w-4xl items-center justify-between gap-3 rounded-lg border border-border/70 bg-surface-2/70 px-3 py-2">
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-text-primary">{t('chat.archivedReadOnly')}</div>
                    <div className="text-[11px] text-text-tertiary">{t('chat.restoreToContinue')}</div>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={restoringArchivedConversation
                      ? <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      : <ArchiveRestore className="h-3.5 w-3.5" />}
                    disabled={restoringArchivedConversation}
                    onClick={() => void handleRestoreActiveArchivedConversation()}
                  >
                    {t('chat.restoreConversation')}
                  </Button>
                </div>
              </div>
            ) : (
            <motion.div
              layout={shouldReduceMotion ? false : 'position'}
              data-testid="chat-composer-layout"
              data-placement={centerComposer ? 'center' : 'bottom'}
              className={centerComposer
                ? 'z-20 col-start-1 row-start-2 min-w-0 w-full max-w-4xl place-self-center'
                : 'z-20 col-start-1 row-start-3 min-w-0 w-full max-w-full self-end'}
              transition={shouldReduceMotion
                ? { duration: 0 }
                : { type: 'spring', stiffness: 220, damping: 28, mass: 0.9 }}
            >
              {!chat.activeId && initialProjectId && !routeState?.startConversation && <ProjectConversationStart projectId={initialProjectId} />}
              <LiveExternalAgentProgress livePreviewId={chat.livePreviewId} active={chat.isStreaming} />
              <ChatDuplexControl transport={desktopLiveTransport} conversationId={chat.activeId} requestedDuplex={routeState?.duplex}
                onObserve={() => window.dispatchEvent(new Event('nexa:open-live-observation'))}
                onConfigure={() => navigate('/settings?tab=providers&duplex=setup', { state: { duplexChatId: chat.activeId } })}
                onDelegate={delegateVoiceTask} ensureConversation={(signal, bind) => chat.ensureVoiceConversation(signal, id => {
                  promoteVoiceChatDraft(initialProjectId, id);
                  promotedVoiceDraft.current = id;
                  bind(id);
                })}
                onFinish={conversationId => { void chat.reloadMessages({ conversationId }); }}
                disabled={chat.loadingConfig || chat.loadingMsgs || !chat.agentConfig || !!acpAgent && planModeEnabled} onActiveChange={setDuplexActive}>
              <ChatInput
              workspaceHost={fleetHost} workspacePane={activeWorkspacePane}
              onWorkspacePane={openWorkspacePane} onOpenFleet={chat.activeId ? () => handleFleetOpenChange(true) : undefined}
              duplexAvailable
              duplexActive={duplexActive}
              onDictationChange={setComposerDictating}
              panelDictating={panelDictating}
              previousTurnArtifacts={previousTurnArtifacts}
              promotedDraft={!!chat.activeId && promotedVoiceDraft.current === chat.activeId}
              voiceSendRef={voiceSendRef}
              agentRuntime={acpAgent ? 'acp' : manualCompactionAvailable ? 'api' : 'subscription'}
              onSend={handleComposerSend}
              onStop={chat.stop}
              onResume={resumableRunId === chat.taskRun?.id && chat.taskRun?.status === 'paused' && !chat.isStreaming ? handleResumePaused : undefined}
              isStreaming={chat.isStreaming}
              disabled={!chat.agentConfig || chat.loadingMsgs}
              conversationId={chat.activeId ?? undefined}
              onCloseDocumentHistory={pendingChatAction === 'documentHistory' && conversationId === chat.activeId
                ? () => { void navigate({ pathname: location.pathname, search: location.search }, { replace: true, state: { ...location.state, pendingChatAction: undefined } }); }
                : undefined}
              projectId={chat.activeConversation?.projectId ?? initialProjectId}
              agentId={selectedAgentConfig?.id ?? chat.agentConfig?.id}
              draftModel={selectedAgentConfig?.model}
              inputHistory={chatInputHistory}
              sessionControls={sessionControls}
              modelConnections={agentConfigs}
              prefillText={prefillText}
              prefillKey={prefillKey}
              followupSuggestions={followupSuggestions}
              onCompact={chat.activeId && manualCompactionAvailable ? handleCompactConversation : undefined}
              isCompacting={isCompacting}
              historyFork={historyFork}
              isForkWaiting={historyFork && (activeCompactionStatus?.phase === "queued" || activeCompactionStatus?.phase === "waiting_for_boundary")}
              planModeEnabled={planModeEnabled}
              onPlanModeChange={setPlanModeEnabled}
              activeGoalContext={activeGoalContext}
              onGoalControl={controlGoal}
              contextIndicator={selectedAgentConfig ? (
                <ContextPolicyPopover
                  key={`${selectedAgentConfig.id}:${selectedAgentConfig.model}`}
                  config={selectedAgentConfig}
                  usedTokens={chat.tokenUsage ? resolveContextUsage(chat.tokenUsage).used : undefined}
                  isStreaming={chat.isStreaming}
                  isCompacting={isCompacting}
                  historyFork={historyFork}
                  onCompact={chat.activeId && manualCompactionAvailable ? handleCompactConversation : undefined}
                  onSaved={chat.applyModelContextPolicy}
                >
                {(openContextPolicy) => (
                <ChatRunOverview
                  isStreaming={chat.isStreaming}
                  tokenUsage={chat.tokenUsage}
                  generationMetrics={chat.generationMetrics}
                  runtimeProfile={chat.runtimeProfile}
                  finishReason={chat.finishReason}
                  contextOverflow={chat.contextOverflow}
                  isCompacting={isCompacting}
                  historyFork={historyFork}
                  turnTiming={chat.turnTiming}
                  taskPhase={chat.taskPhase}
                  onConfigureContext={openContextPolicy}
                />
                )}
                </ContextPolicyPopover>
              ) : null}
              onRestoreCheckpoint={chat.activeId ? async () => {
                await chat.reloadMessages();
              } : undefined}
              onBranchCheckpoint={handleCheckpointBranch}
              placement={centerComposer ? 'center' : 'bottom'}
              />
              </ChatDuplexControl>
            </motion.div>
            )}
            {chat.activeId && !isArchivedConversation && (
              <ApprovalDialogMount conversationId={chat.activeId} />
            )}
          </>
      </div>
      {chat.activeId && (
        <BrowserDock
          open={browserOpen}
          conversationId={chat.activeId}
          agentLabel={selectedAgentConfig?.name || chat.agentConfig?.model}
          onOpenChange={handleBrowserOpenChange}
          onStatusChange={setBrowserStatus}
          onSendArtifactToAgent={isArchivedConversation ? undefined : handleBrowserArtifact}
        />
      )}
    </div>
    </ImageEditProvider>
  );
}

export default ChatPage;

/**
 * Small wrapper that subscribes to the approval queue for the active
 * conversation and renders the modal dialog for the head request.
 */
function ApprovalDialogMount({ conversationId }: { conversationId: string }) {
  const { current, onResolved } = useApprovalQueue(conversationId);
  return <ApprovalDialog request={current} onResolved={onResolved} />;
}
