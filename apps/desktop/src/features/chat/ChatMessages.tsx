import { createStreamArtifactSelector, indexMessageTools } from './messageToolIndex';
import { WindowedRows } from '../../components/WindowedRows';
import { FlipStatusText } from '../../components/ui/FlipNumber';
import { WorkspaceErrorRecovery } from '../../components/chat/WorkspaceErrorRecovery';
import { AdvisorReviewRow } from '../../components/chat/AdvisorReviewRow';
import { readMoaRoles } from '../../lib/agentChatRequest';
import { useRunAdvisorReview } from '../../lib/useStreamSelector';
import { requestedWorkerName, workerReceipt } from '../../lib/workerLabels';
import type { AdvisorReview } from '../../lib/streaming/taskTimeline';
import {
  Fragment,
  memo,
  type ReactNode,
  type KeyboardEvent as ReactKeyboardEvent,
  useRef,
  useEffect,
  useMemo,
  useState,
  useCallback,
  useLayoutEffect,
} from "react";
import { motion, AnimatePresence } from "framer-motion";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ChevronDown,
  AlertCircle,
  Loader2,
  RotateCcw,
  X,
  BookOpen,
  CheckCircle2,
  Play,
} from "lucide-react";
import { useTranslation } from "../../i18n";
import { useDeveloperMode } from "../../lib/developerMode";
import { useConversationFileChanges, useWorkspaceToolActivity } from '../../lib/useConversationFileChanges';
import type { TimelineEntry } from '../../lib/conversationTimeline';
import { observeScrollFollow, type ScrollMetrics } from '../../lib/scrollFollow';
import { observeAnswerPaint } from '../../lib/frontendPaintTelemetry';
import { streamStore } from '../../lib/streamStore';
import { hasInlineChatPreview } from '../../lib/markdownCodeProtection';
import { visibleToolProgress } from '../../lib/thinkingSummary';
import { TurnFileChanges } from '../../components/chat/TurnFileChanges';
import { ToolStepScope, ToolStepRewind } from '../../components/chat/ToolStepRewind';
import type { ToolStep } from '../../lib/api';
import type { Conversation } from '../../types/conversation';
import { hasTimeGap } from "../../lib/relativeTime";
import {
  buildCitationMap,
} from "../../lib/citationParser";
import type { CitationCardData } from "../../lib/citationParser";
import { SOFT_FADE_TRANSITION, useReducedMotionPreference as useReducedMotion } from "../../lib/uiMotion";
import { isCompactionSummaryMessage, isGoalMessage, isSteeringMessage, isTurnPrompt } from "../../lib/chatMessageGuards";
import { getActiveGoalContext, type GoalSnapshot } from "../../lib/goalContext";
import type {
  StreamRoundEvent,
  ToolCallEvent,
  TraceEvent,
  TurnTiming,
} from "../../lib/streaming/protocol";
import {
  extractPersistedTraceItems,
  extractTurnTrace,
  isPersistedReasoningOnlyAssistant,
} from "../../lib/streaming/persistedTrace";
import {
  buildRoundTimelineSections,
  hasRenderableTimelineSections,
  normalizeThinking,
  persistedTraceItemsToTimelineSections,
  persistedTraceItemToTimelineSections,
  skillRefsFromTraceItems,
  toolCallToTimelineSection,
  projectLiveConversationTimeline,
  formatTurnDuration,
  turnLifecycleTimelineSections,
  type TimelineSkillRef,
  type TimelineSection,
} from "../../lib/streaming/timelineViewModel";
import {
  projectChatMessageVisibility,
  projectChatStreamingVisibility,
} from "../../lib/streaming/chatVisibility";
import {
  QuestionRequestTimelineRecord,
  ToolCallCard,
  TimelineToolCallCard,
} from "../../components/chat/ToolCallCard";
import { extractQuestionRequest } from "../../lib/questionCards";
import {
  FileDiffSummaryPanel,
  extractFileDiffArtifacts,
  mergeFileDiffArtifactsByPath,
  type FileDiffArtifact,
} from "../../components/chat/FileDiffPreview";
import { ThinkingBlock } from "../../components/chat/ThinkingBlock";
import { InteractionTrace, isInteractionStep, type InteractionStep } from '../../components/chat/InteractionTrace';
import { FileChangeTrace, groupFileToolCalls, type FileToolGroup } from '../../components/chat/FileChangeTrace';
import type { ThinkingSection } from "../../components/chat/ThinkingBlock";
import { MessageBubble } from "../../components/chat/MessageBubble";
import { StreamingMarkdown } from "../../components/chat/StreamingMarkdown";
import { Skeleton } from "../../components/ui/Skeleton";
import type {
  AgentTaskRun,
  ArtifactPayload,
  ConversationMessage,
  ConversationTurn,
  VisionTurnOverride,
} from "../../types/conversation";

interface ChatMessagesProps {
  goalSnapshot?: GoalSnapshot | null;
  onRewindBranch?: (conversation: Conversation) => void;
  conversationId?: string | null;
  messages: ConversationMessage[];
  turns: ConversationTurn[];
  timelineEntries?: TimelineEntry[];
  hasOlderMessages?: boolean;
  hasNewerMessages?: boolean;
  loadingOlderMessages?: boolean;
  onLoadOlderMessages?: () => Promise<void>;
  onLoadLatestMessages?: () => void | Promise<void>;
  onLoadTurnDetails?: (anchorId: string) => Promise<void>;
  focusMessageId?: string | null;
  focusNavigationKey?: string;
  streamText: string;
  streamRounds: StreamRoundEvent[];
  traceEvents: TraceEvent[];
  thinkingText: string;
  isThinking: boolean;
  waitingForSubagents?: boolean;
  toolCalls: ToolCallEvent[];
  taskRun?: AgentTaskRun | null;
  recentAdvisorReviews?: ReadonlyMap<string, AdvisorReview>;
  turnTiming?: TurnTiming | null;
  isStreaming: boolean;
  error?: string | null;
  onRetry?: (messageId?: string, visionTurnOverride?: VisionTurnOverride, refreshVision?: boolean) => void;
  onDismissError?: () => void;
  onDeleteMessage?: (messageId: string) => void;
  onEditAndResend?: (messageId: string, newContent: string) => void;
  onApprovePlan?: (planMarkdown: string, sourceMessageId: string) => void;
  onQuestionSubmit?: (message: string, artifact: ArtifactPayload) => void;
  onResumePaused?: () => void;
  loadingMsgs?: boolean;
  lastCached?: boolean;
  isCompacting?: boolean;
  compactCompleteVisible?: boolean;
  compactionPhaseLabel?: string;
  compactionElapsedSeconds?: number;
  compactionTerminalText?: string;
  onCancelCompaction?: () => void;
}

interface TurnNavigationItem {
  id: string;
  userMessageId: string;
  preview: string;
}

interface RenderedTurnNavigationItem {
  item: TurnNavigationItem;
  index: number;
}

const MAX_TURN_NAVIGATION_MARKERS = 160;
const ACTIVE_TURN_NAVIGATION_RADIUS = 8;

function sampleTurnNavigationItems(
  items: TurnNavigationItem[],
  activeIndex: number,
): RenderedTurnNavigationItem[] {
  if (items.length <= MAX_TURN_NAVIGATION_MARKERS) {
    return items.map((item, index) => ({ item, index }));
  }

  const indexes = new Set<number>([0, items.length - 1, activeIndex]);
  for (
    let index = Math.max(0, activeIndex - ACTIVE_TURN_NAVIGATION_RADIUS);
    index <= Math.min(items.length - 1, activeIndex + ACTIVE_TURN_NAVIGATION_RADIUS);
    index += 1
  ) {
    indexes.add(index);
  }

  const remaining = MAX_TURN_NAVIGATION_MARKERS - indexes.size;
  for (let slot = 0; slot < remaining; slot += 1) {
    const ratio = remaining <= 1 ? 0 : slot / (remaining - 1);
    indexes.add(Math.round(ratio * (items.length - 1)));
  }

  return [...indexes]
    .sort((left, right) => left - right)
    .slice(0, MAX_TURN_NAVIGATION_MARKERS)
    .map((index) => ({ item: items[index], index }));
}

function turnNavigationPreview(content: string): string {
  const compact = content.replace(/\s+/g, ' ').trim();
  if (!compact) return '…';
  return compact.length > 72 ? `${compact.slice(0, 69).trimEnd()}…` : compact;
}

const TurnNavigator = memo(function TurnNavigator({
  items,
  activeId,
  onSelect,
  messageAreaLabel,
}: {
  items: TurnNavigationItem[];
  activeId: string | null;
  onSelect: (id: string) => void;
  messageAreaLabel: string;
}) {
  const shouldReduceMotion = useReducedMotion();
  const navigatorRef = useRef<HTMLElement>(null);
  const pendingKeyboardFocusIndex = useRef<number | null>(null);
  const activeIndex = Math.max(0, items.findIndex((item) => item.id === activeId));
  const progress = items.length <= 1 ? 0 : activeIndex / (items.length - 1);
  const renderedItems = useMemo(
    () => sampleTurnNavigationItems(items, activeIndex),
    [activeIndex, items],
  );
  useEffect(() => {
    const pendingIndex = pendingKeyboardFocusIndex.current;
    if (pendingIndex == null) return;
    const target = navigatorRef.current?.querySelector<HTMLButtonElement>(
      `[data-turn-navigation-index="${pendingIndex}"]`,
    );
    if (!target) return;
    target.focus({ preventScroll: true });
    pendingKeyboardFocusIndex.current = null;
  }, [renderedItems]);
  if (items.length < 2) return null;

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    const target = (event.target as HTMLElement).closest<HTMLButtonElement>(
      '[data-turn-navigation-index]',
    );
    if (!target) return;

    const currentIndex = Number(target.dataset.turnNavigationIndex);
    let nextIndex: number | null = null;
    if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') {
      nextIndex = Math.max(0, currentIndex - 1);
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowRight') {
      nextIndex = Math.min(items.length - 1, currentIndex + 1);
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = items.length - 1;
    }
    if (nextIndex == null || nextIndex === currentIndex) return;

    event.preventDefault();
    const nextItem = items[nextIndex];
    pendingKeyboardFocusIndex.current = nextIndex;
    onSelect(nextItem.id);
  };

  return (
    <nav
      ref={navigatorRef}
      aria-label={`${messageAreaLabel} · ${items.length}`}
      aria-orientation="vertical"
      data-active-index={activeIndex}
      data-variant="thread-minimap"
      data-testid="chat-turn-navigator"
      className="pointer-events-none sticky top-1/2 z-20 ml-auto -mr-11 hidden h-px w-7 -translate-y-1/2 lg:block"
      onKeyDown={handleKeyDown}
    >
      <div className="group/rail pointer-events-auto absolute right-0 top-0 w-7 -translate-y-1/2 py-3">
        <div className="relative flex w-full flex-col items-end" style={{ height: `min(42vh, ${Math.min(280, renderedItems.length * 10)}px)` }}>
          <span
            className="absolute bottom-1 right-0 top-1 w-px overflow-hidden rounded-full bg-border/25"
            aria-hidden="true"
          >
            <motion.span
              data-testid="chat-turn-minimap-progress"
              className="block h-full w-full origin-top bg-accent/45"
              animate={{ scaleY: progress }}
              transition={shouldReduceMotion ? INSTANT_TRANSITION : { duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
            />
          </span>
          {renderedItems.map(({ item, index }) => {
            const active = item.id === activeId;
            const distance = Math.abs(index - activeIndex);
            const proximity = Math.max(0, 1 - distance / 5);
            const markerOpacity = active ? 1 : 0.3 + proximity * 0.2;
            const label = `#${index + 1} · ${item.preview}`;
            return (
              <button
                key={item.id}
                type="button"
                aria-label={label}
                aria-current={active ? 'step' : undefined}
                aria-posinset={index + 1}
                aria-setsize={items.length}
                data-turn-navigation-id={item.id}
                data-turn-navigation-index={index}
                className="group relative z-10 flex min-h-px w-7 flex-1 items-center justify-end pr-1 outline-none focus-visible:rounded focus-visible:ring-2 focus-visible:ring-accent/40"
                onClick={() => onSelect(item.id)}
              >
                <motion.span
                  data-testid="chat-turn-minimap-marker"
                  data-active={active ? 'true' : 'false'}
                  className={`relative z-10 rounded-full transition-colors duration-150 group-hover:bg-accent group-focus-visible:bg-accent ${
                    active
                      ? 'h-0.5 w-3.5 bg-accent'
                      : `h-px ${index % 5 === 0 ? 'w-2.5' : 'w-1.5'} bg-text-tertiary`
                  }`}
                  animate={{
                    opacity: markerOpacity,
                  }}
                  transition={shouldReduceMotion ? INSTANT_TRANSITION : { duration: 0.18, ease: [0.22, 1, 0.36, 1] }}
                  aria-hidden="true"
                />
                <span
                  className="pointer-events-none invisible absolute right-full top-1/2 mr-2 w-52 -translate-y-1/2 rounded-lg border border-border/60 bg-surface-1 px-3 py-2 text-left text-[11px] leading-4 text-text-secondary opacity-0 shadow-sm transition-opacity duration-150 group-hover:visible group-hover:opacity-100 group-focus-visible:visible group-focus-visible:opacity-100 motion-reduce:transition-none"
                  data-testid="chat-turn-preview"
                >
                  <span className="mb-0.5 block font-semibold tabular-nums text-accent/90">Turn {index + 1}</span>
                  <span className="line-clamp-2">{item.preview}</span>
                </span>
              </button>
            );
          })}
        </div>
      </div>
    </nav>
  );
});

const INSTANT_TRANSITION = { duration: 0 };

// Appending an answer rebuilds the timeline array, but completed trace rows
// still refer to the same immutable sections. Avoid recreating every tool
// element (including folded tools) while the trailing answer is changing.
const LiveTraceRow = memo(function LiveTraceRow({
  id, sections, streaming, active, groups, render,
}: {
  id: string;
  sections: TimelineSection[];
  streaming: boolean;
  active: boolean;
  groups: Map<ToolCallEvent, FileToolGroup>;
  render: (
    key: string, sections: TimelineSection[], streaming: boolean, active: boolean,
    forceExpanded: boolean, groups: Map<ToolCallEvent, FileToolGroup>,
  ) => ReactNode;
}) {
  return render(id, sections, streaming, active, false, groups);
}, (prev, next) => prev.id === next.id && prev.render === next.render
  && prev.streaming === next.streaming && prev.active === next.active && prev.groups === next.groups
  && prev.sections.length === next.sections.length
  && prev.sections.every((section, index) => section === next.sections[index]));
const NEAR_BOTTOM_THRESHOLD = 96;
const WAITING_MOODS = [
  "(｡•́‿•̀｡)",
  "(づ｡◕‿‿◕｡)づ",
  "(๑>◡<๑)",
  "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧",
  "(ᵔ◡ᵔ)",
  "(｡•̀ᴗ-)✧",
  "(っ˘ω˘ς )",
  "(๑˃ᴗ˂)ﻭ",
  "(ง •̀_•́)ง",
  "(´｡• ᵕ •｡`)",
  "(✿◠‿◠)",
  "(๑•̀ㅂ•́)و✧",
];

function randomMood(moods: readonly string[]): string {
  return moods[Math.floor(Math.random() * moods.length)] ?? moods[0] ?? "";
}

function WaitingMoodBadge() {
  const mood = useMemo(() => randomMood(WAITING_MOODS), []);
  return (
    <span
      aria-hidden="true"
      className="thinking-mood-badge hidden rounded-md px-1.5 py-0.5 font-mono text-[11px] sm:inline-block"
    >
      {mood}
    </span>
  );
}

interface TurnSkillDisplayRef {
  key: string;
  label: string;
  description?: string;
  shortDescription?: string;
  builtin?: boolean;
  sourcePath?: string | null;
  implicit?: boolean;
  activated?: boolean;
}

const TURN_SKILL_VISIBLE_LIMIT = 6;

function asObjectRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function titleCaseSkillSlug(value: string): string {
  const normalized = value
    .replace(/^builtin[-_:]/i, "")
    .replace(/[_-]+/g, " ")
    .trim();
  if (!normalized) return value.trim();
  return normalized.replace(/\b[a-z]/g, (char) => char.toUpperCase());
}

function skillLabelKey(
  id: unknown,
  name: unknown,
  displayName: unknown,
): { label: string; key: string } | null {
  const display = typeof displayName === "string" ? displayName.trim() : "";
  const skillName = typeof name === "string" ? name.trim() : "";
  const skillId = typeof id === "string" ? id.trim() : "";
  const rawLabel = display || skillName || skillId;
  if (!rawLabel) return null;

  const label = display ? display : titleCaseSkillSlug(rawLabel);
  const key = (skillId || skillName || label).toLowerCase();
  return { label, key };
}

function turnSkillFromTimeline(skill: TimelineSkillRef): TurnSkillDisplayRef {
  return {
    key: skill.key,
    label: skill.label,
    description: skill.description,
    shortDescription: skill.shortDescription,
    builtin: skill.builtin,
    sourcePath: skill.sourcePath ?? null,
    implicit: skill.implicit,
    activated: skill.activated,
  };
}

function selectedSkillRefFromRecord(
  skill: Record<string, unknown>,
): TurnSkillDisplayRef | null {
  if (skill.enabled === false) return null;
  const ref = skillLabelKey(skill.id, skill.name, skill.displayName);
  if (!ref) return null;
  return {
    ...ref,
    description:
      typeof skill.description === "string" ? skill.description : undefined,
    shortDescription:
      typeof skill.shortDescription === "string"
        ? skill.shortDescription
        : undefined,
    builtin: typeof skill.builtin === "boolean" ? skill.builtin : undefined,
    sourcePath:
      typeof skill.sourcePath === "string" ? skill.sourcePath : undefined,
    implicit: typeof skill.implicit === "boolean" ? skill.implicit : undefined,
    activated: false,
  };
}

function findSelectedSkillsArtifact(
  artifacts: AgentTaskRun["artifacts"],
): Record<string, unknown> | null {
  if (Array.isArray(artifacts)) {
    for (const item of artifacts) {
      const selected = findSelectedSkillsArtifact(item as AgentTaskRun["artifacts"]);
      if (selected) return selected;
    }
    return null;
  }

  const record = asObjectRecord(artifacts);
  if (!record) return null;
  if (record.kind === "selectedSkills") return record;

  const nested = asObjectRecord(record.selectedSkills);
  return nested?.kind === "selectedSkills" ? nested : null;
}

function extractTaskRunSelectedSkills(
  artifacts: AgentTaskRun["artifacts"],
): TurnSkillDisplayRef[] {
  const selected = findSelectedSkillsArtifact(artifacts);
  if (!selected || !Array.isArray(selected.skills)) return [];

  const skills: TurnSkillDisplayRef[] = [];
  const seen = new Set<string>();
  for (const rawSkill of selected.skills) {
    const skill = asObjectRecord(rawSkill);
    const ref = skill ? selectedSkillRefFromRecord(skill) : null;
    if (!ref || seen.has(ref.key)) continue;
    seen.add(ref.key);
    skills.push(ref);
  }
  return skills;
}

function isActiveTaskRunStatus(status: string | null | undefined): boolean {
  return (
    status === "queued" ||
    status === "running" ||
    status === "waiting_approval" ||
    status === "cancelling"
  );
}

function TurnSkillStrip({
  skills,
  live,
}: {
  skills: TurnSkillDisplayRef[];
  live: boolean;
}) {
  const { t } = useTranslation();
  if (skills.length === 0) return null;

  const visibleSkills = skills.slice(0, TURN_SKILL_VISIBLE_LIMIT);
  const hiddenCount = Math.max(0, skills.length - visibleSkills.length);

  return (
    <div className="mb-2 flex justify-start" data-testid="turn-skill-strip">
      <div className="w-full min-w-0 rounded-lg border border-border/70 bg-surface-1/75 px-3 py-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex min-w-0 items-center gap-1.5 text-xs font-medium text-text-secondary">
            <BookOpen className="h-3.5 w-3.5 shrink-0 text-accent" />
            <span className="truncate">
              {t(live ? "chat.turnSkillsLiveTitle" : "chat.turnSkillsTitle")}
            </span>
          </span>
          <span className="rounded-md bg-accent/10 px-1.5 py-0.5 text-[11px] font-medium text-accent">
            {t("chat.turnSkillsCount", { count: String(skills.length) })}
          </span>
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5">
            {visibleSkills.map((skill) => {
              const detail =
                skill.shortDescription ||
                skill.description ||
                skill.sourcePath ||
                skill.label;
              return (
                <span
                  key={skill.key}
                  className="inline-flex min-w-0 max-w-full items-center gap-1.5 rounded-md border border-border/70 bg-surface-0/70 px-2 py-1 text-xs text-text-primary"
                  title={detail}
                >
                  <CheckCircle2
                    className={`h-3.5 w-3.5 shrink-0 ${
                      skill.activated ? "text-success" : "text-accent"
                    }`}
                  />
                  <span className="min-w-0 max-w-[12rem] truncate">
                    {skill.label}
                  </span>
                  <span className="hidden shrink-0 text-[10px] text-text-tertiary sm:inline">
                    {skill.activated
                      ? t("chat.turnSkillsActivated")
                      : t("chat.turnSkillsSelected")}
                  </span>
                </span>
              );
            })}
            {hiddenCount > 0 && (
              <span className="rounded-md border border-border/70 bg-surface-0/50 px-2 py-1 text-xs text-text-secondary">
                {t("chat.turnSkillsMore", { count: String(hiddenCount) })}
              </span>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

type MessageTraceGroup =
  | {
      type: "anchor";
      traceKey: string;
      sections: TimelineSection[];
      rootMessageId: string;
      missingAnswer: boolean;
      skills?: TurnSkillDisplayRef[];
      hideMessageBubble?: boolean;
      memberIndexes?: number[];
    }
  | { type: "member" };

const PersistedTrace = memo(function PersistedTrace({ group, expanded, renderTrace, onRetry }: {
  group: Extract<MessageTraceGroup, { type: "anchor" }>;
  expanded: boolean;
  renderTrace: (key: string, sections: TimelineSection[], streaming: boolean, active: boolean, expanded: boolean) => ReactNode;
  onRetry: ChatMessagesProps["onRetry"];
}) {
  const { t } = useTranslation();
  return <>
    {group.sections.length > 0 && renderTrace(group.traceKey, group.sections, false, false, expanded)}
    {group.missingAnswer && (
      <div
        className="mb-3 flex justify-start"
        role="status"
      >
        <div className="flex max-w-[80%] items-start gap-2 rounded-lg border border-amber-500/20 bg-amber-500/10 px-3.5 py-2.5 text-xs text-amber-200/90">
          <AlertCircle className="mt-0.5 h-4 w-4 shrink-0 text-amber-300" />
          <div className="min-w-0 flex-1">
            <p>{t("chat.finalAnswerMissing")}</p>
            {onRetry && group.rootMessageId && !group.rootMessageId.startsWith('duplex:') && (
              <button
                type="button"
                onClick={() => onRetry(group.rootMessageId)}
                className="mt-2 rounded-md border border-amber-400/30 px-2 py-1 text-amber-100 transition-colors hover:bg-amber-400/10"
              >
                {t("chat.retryFinalAnswer")}
              </button>
            )}
          </div>
        </div>
      </div>
    )}
  </>;
});

interface GeneratedImagePreviewItem {
  id: string;
  assistantIdx: number;
  callId: string;
  toolName: string;
  arguments: string;
  owner?: ToolCallEvent["owner"];
  content?: string;
  isError?: boolean;
  artifacts: ArtifactPayload;
}

function sameGeneratedImageSource(left: ArtifactPayload, right: ArtifactPayload): boolean {
  if (Array.isArray(left) || Array.isArray(right)) return false;
  if (left === right) return true;
  for (const key of ['previewPath', 'path', 'dataUrl', 'providerImageUrl']) {
    const source = left[key];
    if (typeof source === 'string' && source.length > 0 && source === right[key]) return true;
  }
  return false;
}

function collectArtifactValues(value: unknown, out: unknown[]) {
  if (!value) return;
  if (Array.isArray(value)) {
    for (const item of value) collectArtifactValues(item, out);
    return;
  }
  if (typeof value !== "object") {
    out.push(value);
    return;
  }
  const obj = value as Record<string, unknown>;
  out.push(obj);
  for (const key of ["evidenceCards", "cards", "results", "items"]) {
    if (Array.isArray(obj[key])) {
      collectArtifactValues(obj[key], out);
    }
  }
}

function isGeneratedImageArtifact(value: unknown): value is ArtifactPayload {
  return Boolean(
    value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    (value as Record<string, unknown>).kind === "generatedImage",
  );
}

function TraceStatusRow({
  text,
  tone = "muted",
}: {
  text: string;
  tone?: "muted" | "success" | "error";
}) {
  const toneClass =
    tone === "error"
      ? "text-danger"
      : tone === "success"
        ? "text-success"
        : "text-text-tertiary";
  const dotClass =
    tone === "error"
      ? "bg-danger"
      : tone === "success"
        ? "bg-success"
        : "bg-text-tertiary/60";

  return (
    <div
      className={`flex max-w-full items-start gap-2 py-1 text-[11px] leading-relaxed ${toneClass}`}
      role="status"
      title={text}
    >
      <span className={`mt-1.5 h-1 w-1 shrink-0 rounded-full ${dotClass}`} />
      <span className="min-w-0 break-words"><FlipStatusText text={text} /></span>
    </div>
  );
}

function TraceSteeringRow({
  text,
  label,
}: {
  text: string;
  label: string;
}) {
  return (
    <div className="mb-3 flex justify-end" data-testid="chat-steering-message">
      <div className="max-w-[80%] rounded-lg bg-accent/20 px-3.5 py-2.5 text-sm leading-relaxed text-text-primary">
        <span className="mb-1 block text-[10px] font-medium uppercase tracking-[0.12em] text-accent/80">{label}</span>
        <span className="whitespace-pre-wrap [overflow-wrap:anywhere]">{text}</span>
      </div>
    </div>
  );
}

function collectQuestionResponses(
  value: unknown,
  output: Map<string, Record<string, unknown>>,
  depth = 0,
) {
  if (depth > 6 || value == null) return;
  if (Array.isArray(value)) {
    value.forEach((item) => collectQuestionResponses(item, output, depth + 1));
    return;
  }
  if (typeof value !== 'object') return;
  const record = value as Record<string, unknown>;
  if (record.kind === 'questionResponse' && typeof record.requestCallId === 'string') {
    output.set(record.requestCallId, record);
  }
  Object.values(record).forEach((item) => collectQuestionResponses(item, output, depth + 1));
}

function advisorNames(launch: ArtifactPayload | null | undefined) {
  if (launch && !Array.isArray(launch)) return readMoaRoles(launch.moaRoles)?.advisors?.map(item => item.name);
}

export function ChatMessages(props: ChatMessagesProps) {
  const [rewindStep, setRewindStep] = useState<ToolStep | null>(null);
  useEffect(() => setRewindStep(null), [props.conversationId]);
  const {
    conversationId,
    turns,
    streamText,
    thinkingText,
    isThinking,
    waitingForSubagents,
    toolCalls,
    taskRun,
    isStreaming,
    error,
    onRetry,
    onDismissError,
    onDeleteMessage,
    onEditAndResend,
    onApprovePlan,
    onQuestionSubmit,
    onResumePaused,
    loadingMsgs,
    lastCached,
    isCompacting = false,
    compactCompleteVisible = false,
    compactionPhaseLabel,
    compactionElapsedSeconds,
    compactionTerminalText,
    onCancelCompaction,
  } = props;
  const fileTools = useWorkspaceToolActivity(toolCalls);
  const [expandedDetailAnchors, setExpandedDetailAnchors] = useState<ReadonlySet<string>>(new Set());
  const detailEntries = useMemo(() => new Map((props.timelineEntries ?? []).map(entry => [entry.anchor.messageId, entry])), [props.timelineEntries]);
  useEffect(() => { setExpandedDetailAnchors(new Set()); }, [props.conversationId]);
  const [developerMode] = useDeveloperMode();
  const streamingVisibility = useMemo(
    () => projectChatStreamingVisibility({
      isStreaming,
      streamRounds: props.streamRounds,
      traceEvents: props.traceEvents,
    }),
    [isStreaming, props.streamRounds, props.traceEvents],
  );
  const messageVisibility = useMemo(
    () => projectChatMessageVisibility({
      isStreaming,
      messages: props.messages,
    }),
    [isStreaming, props.messages],
  );
  const messages = messageVisibility.historyMessages;
  const retainedReview = useRunAdvisorReview(conversationId, taskRun?.id);
  const liveAdvisorNames = useMemo(() => {
    if (!taskRun?.userMessageId) return;
    return advisorNames(messages.find(message => message.id === taskRun.userMessageId)?.artifacts);
  }, [messages, taskRun?.userMessageId]);
  const streamRounds = streamingVisibility.streamRounds;
  const traceEvents = streamingVisibility.traceEvents;
  const displayedGoal = useMemo(() => props.goalSnapshot === undefined
    ? getActiveGoalContext(messages) : props.goalSnapshot, [messages, props.goalSnapshot]);
  const questionResponses = useMemo(() => {
    const responses = new Map<string, Record<string, unknown>>();
    // Question responses are intentionally removed from the visible transcript,
    // but their artifacts still drive the compact answered record.
    props.messages.forEach((message) => collectQuestionResponses(message.artifacts, responses));
    return responses;
  }, [props.messages]);
  const { t } = useTranslation();
  const shouldReduceMotion = useReducedMotion();
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const scrollContentRef = useRef<HTMLDivElement>(null);
  const autoScrollFrameRef = useRef<number | null>(null);
  const shouldAutoFollowRef = useRef(true);
  const [isNearBottom, setIsNearBottom] = useState(true);
  const [hasOverflow, setHasOverflow] = useState(false);
  const [unreadCount, setUnreadCount] = useState(0);
  const prevMsgCountRef = useRef(messages.length);
  const chunkIdCacheRef = useRef<Map<string, string[]>>(new Map());
  const pendingChunkIdsRef = useRef<string[]>([]);
  const turnAnchorRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const turnNavigationFrameRef = useRef<number | null>(null);
  const turnByUserMessageId = useMemo(
    () => new Map(turns.map((turn) => [turn.userMessageId, turn])),
    [turns],
  );
  const turnByAssistantMessageId = useMemo(
    () => new Map(turns.map(turn => [turn.assistantMessageId, turn.id])),
    [turns],
  );
  const rewindConversationId = props.onRewindBranch && !isCompacting ? conversationId : null;
  const turnNavigationItems = useMemo<TurnNavigationItem[]>(
    () => messages
      .filter((message) => message.role === 'user' && !isSteeringMessage(message))
      .map((message) => ({
        id: turnByUserMessageId.get(message.id)?.id ?? `message-${message.id}`,
        userMessageId: message.id,
        preview: turnNavigationPreview(message.content),
      })),
    [messages, turnByUserMessageId],
  );
  const turnNavigationByMessageId = useMemo(
    () => new Map(turnNavigationItems.map((item) => [item.userMessageId, item])),
    [turnNavigationItems],
  );
  const [activeTurnNavigationId, setActiveTurnNavigationId] = useState<string | null>(
    turnNavigationItems[0]?.id ?? null,
  );

  useEffect(() => {
    setActiveTurnNavigationId((current) =>
      current && turnNavigationItems.some((item) => item.id === current)
        ? current
        : (turnNavigationItems[0]?.id ?? null),
    );
  }, [turnNavigationItems]);

  const selectStreamArtifacts = useMemo(createStreamArtifactSelector, []);
  const streamArtifacts = useMemo(() => selectStreamArtifacts(toolCalls), [selectStreamArtifacts, toolCalls]);
  const prevMessagesLenRef = useRef(messages.length);
  useEffect(() => {
    chunkIdCacheRef.current.clear();
    pendingChunkIdsRef.current = [];
    prevMessagesLenRef.current = messages.length;
  }, [conversationId]);

  useEffect(() => {
    const ids: string[] = [];
    for (const { artifacts, done } of streamArtifacts) {
      if (!done) continue;
      const items: unknown[] = [];
      collectArtifactValues(artifacts, items);
      for (const item of items) {
        if (
          item &&
          typeof item === "object" &&
          "chunkId" in (item as Record<string, unknown>)
        ) {
          ids.push((item as Record<string, unknown>).chunkId as string);
        }
      }
    }
    if (ids.length > 0) {
      pendingChunkIdsRef.current = ids;
    }
  }, [streamArtifacts]);

  useEffect(() => {
    if (
      messages.length > prevMessagesLenRef.current &&
      pendingChunkIdsRef.current.length > 0
    ) {
      for (let i = messages.length - 1; i >= 0; i -= 1) {
        if (messages[i].role === "assistant") {
          chunkIdCacheRef.current.set(messages[i].id, [
            ...pendingChunkIdsRef.current,
          ]);
          pendingChunkIdsRef.current = [];
          break;
        }
      }
    }
    prevMessagesLenRef.current = messages.length;
  }, [messages]);

  const displayedText = streamText;
  const displayedThinkingText = thinkingText;

  const streamingCitationLookup = useMemo(() => {
    const map = buildCitationMap(streamArtifacts);
    return { getCard: (id: string) => map.get(id) };
  }, [streamArtifacts]);

  const { messageToolCalls, messageCitationLookups, allToolCitationLookup } = useMemo(
    () => indexMessageTools(messages),
    [messages],
  );

  const reportAnswer = conversationId && !loadingMsgs && !error
    ? streamStore.answerPaintReporter(conversationId)
    : undefined;
  const liveReplyRef = useCallback((node: HTMLDivElement | null) => {
    if (node && reportAnswer) return observeAnswerPaint(node, reportAnswer);
  }, [reportAnswer]);

  const renderTraceReplyNode = useCallback(
    (
      key: string,
      content: string,
      isStreaming = false,
      citationLookup?: { getCard: (id: string) => CitationCardData | undefined },
      finalAnswer = false,
      liveReply = false,
    ) => {
      const effectiveCitationLookup = citationLookup ?? allToolCitationLookup;
      return (
        <div key={key} className="flex justify-start mb-4">
          <div ref={liveReply ? liveReplyRef : undefined} className={`chat-assistant-reply w-full min-w-0 text-sm leading-relaxed ${finalAnswer ? 'rounded-xl border border-border/60 bg-surface-1/65 px-4 py-3' : ''}`}>
            <StreamingMarkdown
              content={content}
              isStreaming={isStreaming}
              liveAnswer={liveReply}
              citationLookup={effectiveCitationLookup}
              reduceMotion={Boolean(shouldReduceMotion)}
            />
          </div>
        </div>
      );
    },
    [
      allToolCitationLookup,
      shouldReduceMotion,
      liveReplyRef,
    ],
  );

  const renderThinkingTraceNode = useCallback(
    (
      key: string,
      sections: ThinkingSection[],
      isStreaming = false,
      forceExpanded = false,
    ) => (
      <div key={key} className="flex justify-start mb-1">
        <div className="w-full min-w-0">
          <ThinkingBlock
            content=""
            sections={sections}
            isStreaming={isStreaming}
            defaultExpanded={forceExpanded}
            collapseOnFinish={!forceExpanded}
          />
        </div>
      </div>
    ),
    [],
  );

  const renderTimelineSection = useCallback(
    (section: TimelineSection, parentRunActive = false): ThinkingSection | null => {
      switch (section.kind) {
        case "thinking":
          return section.text.trim().length > 0 ? { text: section.text } : null;
        case "status":
          return {
            text: "",
            summary: section.text,
            node: (
              <TraceStatusRow
                key={section.id}
                text={section.text}
                tone={section.tone}
              />
            ),
          };
        case "steering":
          return {
            text: "",
            node: (
              <TraceSteeringRow
                key={section.id}
                text={section.text}
                label={t("chat.steeringLabel")}
              />
            ),
          };
        case "reply":
          return {
            text: "",
            node: renderTraceReplyNode(section.id, section.text),
          };
        case "tool":
          return {
            text: "",
            summary: requestedWorkerName(section.toolCall.toolName, section.toolCall.arguments)
              || workerReceipt(visibleToolProgress(section.toolCall.progressNote), t('chat.helperDefaultLabel'))
              || section.toolCall.toolName.replace(/_/g, ' '),
            node: (
              <TimelineToolCallCard
                key={section.id}
                conversationId={conversationId}
                toolCall={section.toolCall}
                parentRunActive={parentRunActive}
                trace={section.trace}
                questionAnswered={questionResponses.has(section.toolCall.callId)}
                questionResponse={questionResponses.get(section.toolCall.callId)}
                onQuestionSubmit={onQuestionSubmit}
              />
            ),
          };
        default:
          return null;
      }
    },
    [conversationId, onQuestionSubmit, questionResponses, renderTraceReplyNode, t],
  );

  const renderTimelineSections = useCallback(
    (sections: TimelineSection[], parentRunActive = false, fileGroups?: Map<ToolCallEvent, FileToolGroup>): ThinkingSection[] => {
      const result: ThinkingSection[] = [];
      const groups = fileGroups ?? groupFileToolCalls(sections.flatMap(section => section.kind === 'tool' ? [section.toolCall] : []));
      let interactionSteps: InteractionStep[] = [];
      const flushInteractionSteps = () => {
        if (interactionSteps.length === 0) return;
        const latest = interactionSteps[interactionSteps.length - 1].toolCall;
        result.push({ text: '', summary: visibleToolProgress(latest.progressNote) || latest.toolName.replace(/_/g, ' '), node: <InteractionTrace key={interactionSteps[0].id} steps={interactionSteps} conversationId={conversationId} parentRunActive={parentRunActive} /> });
        interactionSteps = [];
      };
      for (const section of sections) {
        const fileGroup = section.kind === 'tool' ? groups.get(section.toolCall) : undefined;
        if (fileGroup) {
          flushInteractionSteps();
          if (section.kind === 'tool' && fileGroup.calls[0] === section.toolCall) {
            result.push({ text: '', summary: section.toolCall.toolName.replace(/_/g, ' '), node: <FileChangeTrace key={section.id} group={fileGroup} conversationId={conversationId} parentRunActive={parentRunActive} /> });
          }
          continue;
        }
        if (isInteractionStep(section)) {
          interactionSteps.push(section);
        } else {
          flushInteractionSteps();
          const rendered = renderTimelineSection(section, parentRunActive);
          if (rendered) result.push(rendered);
        }
      }
      flushInteractionSteps();
      return result;
    },
    [conversationId, renderTimelineSection],
  );

  const renderTimelineTraceNode = useCallback(
    (
      key: string,
      sections: TimelineSection[],
      isStreaming = false,
      parentRunActive = isStreaming,
      forceExpanded = false,
      fileGroups?: Map<ToolCallEvent, FileToolGroup>,
    ) => {
      if (sections.length === 0) return <Fragment key={key} />;
      const groups = fileGroups ?? groupFileToolCalls(sections.flatMap(section => section.kind === 'tool' ? [section.toolCall] : []));
      const ordered: Array<
        | { kind: 'trace'; id: string; sections: TimelineSection[] }
        | { kind: 'steering'; id: string; text: string }
        | Extract<TimelineSection, { kind: 'reply' }>
        | Extract<TimelineSection, { kind: 'advisorReview' }>
        | { kind: 'image'; id: string; section: Extract<TimelineSection, { kind: 'tool' }> }
        | {
            kind: 'answeredQuestion';
            id: string;
            request: NonNullable<ReturnType<typeof extractQuestionRequest>>;
            response: Record<string, unknown>;
          }
        | {
            kind: 'pendingQuestion';
            id: string;
            section: Extract<TimelineSection, { kind: 'tool' }>;
          }
      > = [];
      const seenQuestions = new Set<string>();
      let traceSegment: TimelineSection[] = [];
      const flushTrace = () => {
        if (traceSegment.length === 0) return;
        ordered.push({
          kind: 'trace',
          id: `${key}-trace-${ordered.length}`,
          sections: traceSegment,
        });
        traceSegment = [];
      };

      for (const section of sections) {
        if (section.kind === 'reply' && (hasInlineChatPreview(section) || (section.messageId && section.messageId === props.focusMessageId))) {
          flushTrace();
          ordered.push(section);
          continue;
        }
        // The image's generation state and result remain visible even when
        // the surrounding working trace is fully folded.
        if (section.kind === 'tool' && (section.toolCall.toolName === 'generate_image' || section.toolCall.renderKind === 'image')) {
          flushTrace();
          ordered.push({ kind: 'image', id: section.id, section });
          continue;
        }
        // A collapsed reasoning block must not hide the people working on
        // this turn or leave a previous tool looking like the current step.
        if (section.kind === 'steering' || section.kind === 'advisorReview') {
          flushTrace();
          ordered.push(section);
          continue;
        }
        if (section.kind !== 'tool' || section.toolCall.toolName !== 'request_user_input') {
          traceSegment.push(section);
          continue;
        }
        const response = questionResponses.get(section.toolCall.callId);
        const request = extractQuestionRequest(
          section.toolCall.callId,
          section.toolCall.arguments,
          section.toolCall.artifacts,
        );
        if (!request) {
          traceSegment.push(section);
          continue;
        }
        if (seenQuestions.has(request.callId)) continue;
        seenQuestions.add(request.callId);
        flushTrace();
        if (response && request.interactionId) {
          ordered.push({
            kind: 'answeredQuestion',
            id: `${key}-answered-${request.interactionId}`,
            request,
            response,
          });
        } else {
          ordered.push({
            kind: 'pendingQuestion',
            id: `${key}-pending-${request.callId}`,
            section,
          });
        }
      }
      flushTrace();
      let lastTraceIndex = -1;
      ordered.forEach((item, index) => {
        if (item.kind === 'trace') lastTraceIndex = index;
        if (item.kind === 'advisorReview') lastTraceIndex = -1;
      });

      return (
        <Fragment key={key}>
          {ordered.map((item, index) => item.kind === 'trace'
            ? renderThinkingTraceNode(
                item.id,
                renderTimelineSections(item.sections, parentRunActive, groups),
                isStreaming && index === lastTraceIndex,
                forceExpanded,
              )
            : item.kind === 'advisorReview'
              ? <AdvisorReviewRow key={item.id} receipts={item.review.receipts} timeoutSecs={item.review.timeoutSecs}
                  active={parentRunActive && index === ordered.length - 1 && isStreaming}
                  names={parentRunActive ? liveAdvisorNames : item.names} />
            : item.kind === 'reply'
              ? <div key={item.id} data-chat-message-id={item.messageId}>{renderTraceReplyNode(item.id, item.text)}</div>
              : item.kind === 'image' ? (
                <Fragment key={item.id}>{renderTimelineSection({ ...item.section, trace: false }, parentRunActive)?.node}</Fragment>
              ) : item.kind === 'steering' ? (
                <TraceSteeringRow key={item.id} text={item.text} label={t('chat.steeringLabel')} />
              ) : item.kind === 'answeredQuestion' ? (
                <div key={item.id} className="mb-1 flex justify-start">
                  <div className="w-full min-w-0">
                    <QuestionRequestTimelineRecord
                      request={item.request}
                      answered
                      response={item.response}
                    />
                  </div>
                </div>
              ) : (
                <div key={item.id} className="mb-1 flex justify-start">
                  <div className="w-full min-w-0">
                    {renderTimelineSections([item.section], parentRunActive)[0]?.node}
                  </div>
                </div>
              ))}
        </Fragment>
      );
    },
    [props.focusMessageId, questionResponses, renderThinkingTraceNode, renderTimelineSection, renderTimelineSections, renderTraceReplyNode, t, liveAdvisorNames],
  );

  const messageThinkingText = useMemo(() => {
    const map = new Map<number, string>();
    let lastUserIdx = -1;

    for (let i = 0; i < messages.length; i += 1) {
      const msg = messages[i];
      if (msg.role === "user") {
        lastUserIdx = i;
        continue;
      }
      if (msg.role !== "assistant" || !msg.thinking) continue;

      let renderableThinking = normalizeThinking(msg.thinking);
      if (msg.toolCalls.length === 0) {
        const priorToolRoundThinking: string[] = [];
        for (let j = lastUserIdx + 1; j < i; j += 1) {
          const prev = messages[j];
          if (
            prev.role !== "assistant" ||
            !prev.thinking ||
            prev.toolCalls.length === 0
          )
            continue;
          const segment = normalizeThinking(prev.thinking);
          if (segment) {
            priorToolRoundThinking.push(segment);
          }
        }

        const knownPrefix = priorToolRoundThinking.join("\n").trim();
        if (knownPrefix && renderableThinking.startsWith(knownPrefix)) {
          renderableThinking = renderableThinking
            .slice(knownPrefix.length)
            .replace(/^\s+/, "");
        }
      }

      if (renderableThinking) {
        map.set(i, renderableThinking);
      }
    }

    return map;
  }, [messages]);

  const messageIndexById = useMemo(() => {
    const map = new Map<string, number>();
    messages.forEach((message, index) => {
      map.set(message.id, index);
    });
    return map;
  }, [messages]);

  const reasoningOnlyAssistantIndexes = useMemo(() => {
    const indexes = new Set<number>();
    for (const turn of turns) {
      if (!turn.assistantMessageId) continue;
      const assistantIdx = messageIndexById.get(turn.assistantMessageId);
      if (assistantIdx == null) continue;
      const message = messages[assistantIdx];
      const traceItems = extractTurnTrace(turn.trace)?.items
        ?? extractPersistedTraceItems(message.artifacts);
      if (isPersistedReasoningOnlyAssistant(message, traceItems)) {
        indexes.add(assistantIdx);
      }
    }
    messages.forEach((message, index) => {
      if (indexes.has(index)) return;
      if (
        isPersistedReasoningOnlyAssistant(
          message,
          extractPersistedTraceItems(message.artifacts),
        )
      ) {
        indexes.add(index);
      }
    });
    return indexes;
  }, [messageIndexById, messages, turns]);

  const liveTaskRunSkills = useMemo(() => {
    if (!developerMode) return null;
    if (!taskRun || !isActiveTaskRunStatus(taskRun.status)) return null;
    const userIdx = messageIndexById.get(taskRun.userMessageId);
    if (userIdx == null) return null;
    const skills = extractTaskRunSelectedSkills(taskRun.artifacts);
    if (skills.length === 0) return null;
    return {
      turnId: taskRun.turnId,
      userIdx,
      skills,
    };
  }, [developerMode, messageIndexById, taskRun]);

  const turnRenderMap = useMemo(() => {
    const anchors = new Map<
      number,
      { turn: ConversationTurn; assistantIdx: number | null }
    >();
    const members = new Set<number>();

    for (const turn of turns) {
      const userIdx = messageIndexById.get(turn.userMessageId);
      if (userIdx == null) continue;
      const assistantIdx = turn.assistantMessageId
        ? (messageIndexById.get(turn.assistantMessageId) ?? null)
        : null;

      // A turn containing in-flight user input cannot be collapsed into the
      // original user row: that moves its final answer ahead of the steering
      // rows. Keep these messages in their durable order, including same-second
      // messages for which timestamps cannot identify the insertion boundary.
      if (assistantIdx != null && messages.slice(userIdx + 1, assistantIdx).some(isSteeringMessage)) continue;

      anchors.set(userIdx, { turn, assistantIdx });
      if (assistantIdx != null) {
        members.add(assistantIdx);
      }
    }

    return { anchors, members };
  }, [messageIndexById, messages, turns]);

  const messageTraceGroups = useMemo(() => {
    const map = new Map<number, MessageTraceGroup>();
    const finalAssistantIndexes = new Set<number>();
    const statusSectionsByAssistant = new Map<number, TimelineSection[]>();
    const fallbackSectionsByAssistant = new Map<number, TimelineSection[]>();
    const skillsByAssistant = new Map<number, TurnSkillDisplayRef[]>();

    for (const turn of turns) {
      if (!turn.assistantMessageId) continue;
      const assistantIdx = messageIndexById.get(turn.assistantMessageId);
      if (assistantIdx == null) continue;

      finalAssistantIndexes.add(assistantIdx);

      const trace = extractTurnTrace(turn.trace);
      skillsByAssistant.set(
        assistantIdx,
        skillRefsFromTraceItems(trace?.items ?? null).map(turnSkillFromTimeline),
      );
      const sections = turnLifecycleTimelineSections({
        turn,
        routeKind: trace?.routeKind,
        traceItems: trace?.items ?? null,
        formatSkillsSummary: (names) =>
          names.length > 0
            ? t('chat.skillsActivated', { names: names.join(', ') })
            : t('chat.skillsActivatedNone'),
        includeDeveloper: developerMode,
      });
      const fallbackSections: TimelineSection[] = [];

      for (const [itemIdx, item] of (trace?.items ?? []).entries()) {
        const itemSections = persistedTraceItemToTimelineSections({
          item,
          id: `turn-${turn.id}-${item.kind}-${itemIdx}`,
          trace: Boolean(trace),
          includeDeveloper: developerMode,
        });
        if (item.kind === "status") {
          if (item.advisorReview) {
            const userIdx = messageIndexById.get(turn.userMessageId);
            const names = userIdx == null ? undefined : advisorNames(messages[userIdx]?.artifacts);
            for (const section of itemSections) if (section.kind === 'advisorReview') section.names = names;
          }
          sections.push(...itemSections);
          continue;
        }
        fallbackSections.push(...itemSections);
      }

      statusSectionsByAssistant.set(assistantIdx, sections);
      fallbackSectionsByAssistant.set(assistantIdx, fallbackSections);
    }

    let currentGroup: number[] = [];
    let currentGroupRoot: string | null = null;

    const flushGroup = () => {
      if (currentGroup.length === 0) return;

      const persistedTraceCarrierIdx = [...currentGroup]
        .reverse()
        .find((idx) => Boolean(extractPersistedTraceItems(messages[idx].artifacts)));
      const finalAssistantIdx = [...currentGroup]
        .reverse()
        .find((idx) => finalAssistantIndexes.has(idx));
      const finalContentAssistantIdx = [...currentGroup]
        .reverse()
        .find((idx) => {
          const message = messages[idx];
          return message.content.trim().length > 0
            && message.toolCalls.length === 0
            && !reasoningOnlyAssistantIndexes.has(idx);
        });
      const anchorIdx = finalAssistantIdx
        ?? finalContentAssistantIdx
        ?? persistedTraceCarrierIdx
        ?? currentGroup[0];
      const persistedTraceCarrier =
        persistedTraceCarrierIdx == null ? null : messages[persistedTraceCarrierIdx];
      const persistedTraceItems =
        persistedTraceCarrier == null
          ? null
          : extractPersistedTraceItems(persistedTraceCarrier.artifacts);

      const persistedTraceSections: TimelineSection[] =
        persistedTraceItems == null
          ? []
          : persistedTraceItemsToTimelineSections({
              items: persistedTraceItems,
              idPrefix: `persisted-${persistedTraceCarrier?.id ?? "trace"}`,
              trace: true,
              includeDeveloper: developerMode,
            });
      const persistedSkills = skillRefsFromTraceItems(persistedTraceItems).map(
        turnSkillFromTimeline,
      );
      const turnTraceSkills = skillsByAssistant.get(anchorIdx);
      const traceSkills =
        turnTraceSkills && turnTraceSkills.length > 0
          ? turnTraceSkills
          : persistedSkills;

      const statusSections =
        statusSectionsByAssistant.get(anchorIdx) ?? persistedTraceSections;
      const hiddenMembers = new Set<number>();
      const traceSections: TimelineSection[] = [...statusSections];
      let renderedTraceActivity = false;

      for (const idx of currentGroup) {
        const msg = messages[idx];
        const thinking = messageThinkingText.get(idx) ?? "";
        const inlineToolSections = msg.toolCalls.flatMap((tc, toolIdx) => {
          const toolResult = messageToolCalls.get(idx)?.get(tc.id);
          const status: ToolCallEvent["status"] = toolResult ? "done" : "running";
          const argumentsText = tc.arguments || "";
          return toolCallToTimelineSection({
            id: `persisted-trace-${msg.id}-${tc.id || tc.name || toolIdx}`,
            trace: true,
            toolCall: {
              callId: tc.id || `${msg.id}-${toolIdx}`,
              toolName: tc.name || "unknown_tool",
              arguments: argumentsText,
              status,
              owner: tc.owner,
              argsStatus: status === "done" ? "done" : "ready",
              argsBytes: argumentsText.length,
              content: toolResult?.content,
              artifacts: toolResult?.artifacts ?? undefined,
            },
          });
        });

        if (thinking) {
          renderedTraceActivity = true;
          traceSections.push({
            kind: "thinking",
            id: `message-thinking-${msg.id}`,
            text: thinking,
          });
        }

        const shouldRenderInlineReply =
          msg.content.trim().length > 0 &&
          !reasoningOnlyAssistantIndexes.has(idx) &&
          !(idx === anchorIdx && msg.toolCalls.length === 0);
        if (shouldRenderInlineReply) {
          traceSections.push({
            kind: "reply",
            id: `trace-reply-${msg.id}`,
            messageId: msg.id,
            text: msg.content,
          });
        }

        if (inlineToolSections.length > 0) {
          renderedTraceActivity = true;
          traceSections.push(...inlineToolSections);
        }

        if (idx !== anchorIdx) {
          hiddenMembers.add(idx);
        }
      }

      const fallbackSectionsForAnchor =
        fallbackSectionsByAssistant.get(anchorIdx) ?? [];
      if (!renderedTraceActivity && fallbackSectionsForAnchor.length > 0) {
        traceSections.push(...fallbackSectionsForAnchor);
      }

      const hasTrace = hasRenderableTimelineSections(traceSections);
      const fallback = hasTrace ? [] : [...statusSections, ...fallbackSectionsForAnchor];
      const sections = hasTrace ? traceSections : hasRenderableTimelineSections(fallback) ? fallback : [];
      const missingAnswer = reasoningOnlyAssistantIndexes.has(anchorIdx);
      if (sections.length > 0 || missingAnswer || traceSkills.length > 0) {
        map.set(anchorIdx, {
          type: "anchor",
          traceKey: `${hasTrace ? 'turn-working-trace' : 'trace-fallback'}-${messages[anchorIdx].id}`,
          sections,
          rootMessageId: currentGroupRoot ?? '',
          missingAnswer,
          skills: traceSkills,
          hideMessageBubble:
            messages[anchorIdx].toolCalls.length > 0
            || reasoningOnlyAssistantIndexes.has(anchorIdx),
          memberIndexes: [...currentGroup],
        });
      }

      for (const idx of hiddenMembers) {
        map.set(idx, { type: "member" });
      }

      currentGroup = [];
    };

    for (let i = 0; i < messages.length; i += 1) {
      const msg = messages[i];
      if (msg.role === "user") {
        flushGroup();
        if (isTurnPrompt(msg)) currentGroupRoot = msg.id;
        continue;
      }
      if (msg.role === "assistant") {
        currentGroup.push(i);
      }
    }
    flushGroup();

    return map;
  }, [
    developerMode,
    messageIndexById,
    messageThinkingText,
    messageToolCalls,
    messages,
    reasoningOnlyAssistantIndexes,
    t,
    turns,
  ]);

  const renderableMessageIndexes = useMemo(() => messages.flatMap((message, index) => {
    if (message.role === "system") {
      return isCompactionSummaryMessage(message) ? [index] : [];
    }
    if (message.role === "tool" || turnRenderMap.members.has(index)) return [];
    const traceGroup = message.role === "assistant"
      ? messageTraceGroups.get(index)
      : undefined;
    return traceGroup?.type === "member" ? [] : [index];
  }), [messageTraceGroups, messages, turnRenderMap.members]);

  // A new key resolver invalidates the virtualizer's measurements. Answer
  // deltas leave the durable message list and its row identities untouched.
  const historyRowKey = useCallback((virtualIndex: number) => {
    const messageIndex = renderableMessageIndexes[virtualIndex];
    const turn = turnRenderMap.anchors.get(messageIndex);
    return turn ? `turn-${turn.turn.id}` : messages[messageIndex]?.id ?? virtualIndex;
  }, [renderableMessageIndexes, turnRenderMap.anchors, messages]);
  const rowVirtualizer = useVirtualizer({
    count: renderableMessageIndexes.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 280,
    overscan: 8,
    getItemKey: historyRowKey,
  });
  const visibleFileChangeTurnIds = [...new Set([
    ...(taskRun?.turnId ? [taskRun.turnId] : turns.length ? [turns[turns.length - 1].id] : []),
    ...rowVirtualizer.getVirtualItems().flatMap(row => {
      const anchor = turnRenderMap.anchors.get(renderableMessageIndexes[row.index]);
      return anchor ? [anchor.turn.id] : [];
    }),
  ])];
  const recordedFileChanges = useConversationFileChanges(
    props.conversationId, isStreaming && fileTools.active, `${isStreaming}:${fileTools.revision}`, visibleFileChangeTurnIds,
  );
  const dockedFileChanges = useMemo(() => {
    if (!recordedFileChanges.size) return;
    const current = taskRun?.turnId && recordedFileChanges.get(taskRun.turnId);
    if (current) return current;
    for (let index = turns.length - 1; index >= 0; index--) {
      const previous = recordedFileChanges.get(turns[index].id);
      if (previous) return previous;
    }
    return [...recordedFileChanges.values()].pop();
  }, [turns, recordedFileChanges, taskRun?.turnId]);

  const pendingPrependAnchor = useRef<{ key: string; top: number } | null>(null);
  const loadOlderMessages = useCallback(async () => {
    const container = scrollContainerRef.current;
    if (!container || !props.onLoadOlderMessages || props.loadingOlderMessages) return;
    shouldAutoFollowRef.current = false;
    const bounds = container.getBoundingClientRect();
    const visible = [...container.querySelectorAll<HTMLElement>('[data-timeline-key]')]
      .find(element => element.getBoundingClientRect().bottom > bounds.top);
    if (visible) pendingPrependAnchor.current = { key: visible.dataset.timelineKey!, top: visible.getBoundingClientRect().top - bounds.top };
    await props.onLoadOlderMessages();
  }, [props.onLoadOlderMessages, props.loadingOlderMessages]);

  useLayoutEffect(() => {
    const anchor = pendingPrependAnchor.current;
    const container = scrollContainerRef.current;
    if (!anchor || !container || props.loadingOlderMessages) return;
    pendingPrependAnchor.current = null;
    const index = renderableMessageIndexes.findIndex(messageIndex => {
      const turn = turnRenderMap.anchors.get(messageIndex);
      return (turn ? `turn-${turn.turn.id}` : messages[messageIndex]?.id) === anchor.key;
    });
    if (index < 0) return;
    rowVirtualizer.scrollToIndex(index, { align: 'start' });
    const frame = requestAnimationFrame(() => {
      const element = container.querySelector<HTMLElement>(`[data-timeline-key="${CSS.escape(anchor.key)}"]`);
      if (element) container.scrollTop += element.getBoundingClientRect().top - container.getBoundingClientRect().top - anchor.top;
    });
    return () => cancelAnimationFrame(frame);
  }, [messages, props.loadingOlderMessages, renderableMessageIndexes, rowVirtualizer, turnRenderMap.anchors]);

  const turnVirtualIndexById = useMemo(() => {
    const indexes = new Map<string, number>();
    renderableMessageIndexes.forEach((messageIndex, virtualIndex) => {
      const message = messages[messageIndex];
      if (message?.role !== 'user') return;
      const navigationItem = turnNavigationByMessageId.get(message.id);
      if (navigationItem) indexes.set(navigationItem.id, virtualIndex);
    });
    return indexes;
  }, [messages, renderableMessageIndexes, turnNavigationByMessageId]);

  const {
    visibleTraceEvents,
    currentTimelineSections,
    liveTraceTimeline,
    currentTraceActive,
    collapsedLiveTrace,
  } = useMemo(
    () => projectLiveConversationTimeline({
      traceEvents,
      streamRounds,
      isStreaming,
      isThinking,
      waitingForSubagents,
      thinkingText: displayedThinkingText,
      toolCalls,
      streamText,
      displayedText,
      includeDeveloper: developerMode,
    }),
    [
      displayedText,
      displayedThinkingText,
      developerMode,
      isStreaming,
      isThinking,
      waitingForSubagents,
      streamRounds,
      streamText,
      toolCalls,
      traceEvents,
    ],
  );

  const liveFileToolGroups = useMemo(() => groupFileToolCalls(toolCalls), [toolCalls]);


  const updateActiveTurnNavigation = useCallback(() => {
    const container = scrollContainerRef.current;
    if (!container || turnNavigationItems.length === 0) return;

    // Programmatic navigation to the first turn lands at the absolute top.
    // Keep that explicit selection stable even when a compact first turn is
    // shorter than the viewport probe used for ordinary scroll tracking.
    if (container.scrollTop <= 1) {
      const firstId = turnNavigationItems[0].id;
      setActiveTurnNavigationId((current) => current === firstId ? current : firstId);
      return;
    }

    const marker = container.scrollTop + Math.min(container.clientHeight * 0.34, 220);
    let nextActive = activeTurnNavigationId ?? turnNavigationItems[0].id;
    let nextTop = Number.NEGATIVE_INFINITY;
    const containerTop = container.getBoundingClientRect().top;
    for (const [id, anchor] of turnAnchorRefs.current) {
      const anchorTop = anchor.getBoundingClientRect().top - containerTop + container.scrollTop;
      if (anchorTop <= marker && anchorTop > nextTop) {
        nextTop = anchorTop;
        nextActive = id;
      }
    }
    setActiveTurnNavigationId((current) => current === nextActive ? current : nextActive);
  }, [activeTurnNavigationId, turnNavigationItems]);

  const scheduleTurnNavigationUpdate = useCallback(() => {
    if (turnNavigationFrameRef.current != null) return;
    turnNavigationFrameRef.current = requestAnimationFrame(() => {
      turnNavigationFrameRef.current = null;
      updateActiveTurnNavigation();
    });
  }, [updateActiveTurnNavigation]);

  const registerTurnAnchor = useCallback((id: string, element: HTMLDivElement | null) => {
    if (element) {
      turnAnchorRefs.current.set(id, element);
    } else {
      turnAnchorRefs.current.delete(id);
    }
  }, []);

  const scrollToTurn = useCallback((id: string) => {
    const container = scrollContainerRef.current;
    const anchor = turnAnchorRefs.current.get(id);
    if (!container) return;

    shouldAutoFollowRef.current = false;
    setActiveTurnNavigationId(id);
    if (autoScrollFrameRef.current != null) {
      cancelAnimationFrame(autoScrollFrameRef.current);
      autoScrollFrameRef.current = null;
    }
    const virtualIndex = turnVirtualIndexById.get(id);
    if (virtualIndex != null) {
      if (virtualIndex === 0) {
        container.scrollTo({ top: 0, behavior: 'auto' });
      } else {
        rowVirtualizer.scrollToIndex(virtualIndex, { align: 'start' });
      }
      return;
    }
    if (!anchor) return;
    const top = Math.max(
      0,
      anchor.getBoundingClientRect().top
        - container.getBoundingClientRect().top
        + container.scrollTop
        - Math.min(120, container.clientHeight * 0.16),
    );
    container.scrollTo({
      top,
      behavior: shouldReduceMotion ? 'auto' : 'smooth',
    });
  }, [rowVirtualizer, shouldReduceMotion, turnVirtualIndexById]);

  const getScrollMetrics = useCallback(() => {
    const el = scrollContainerRef.current;
    if (!el) {
      return { distanceFromBottom: 0, nearBottom: true, overflow: false };
    }
    const distanceFromBottom = Math.max(
      0,
      el.scrollHeight - el.scrollTop - el.clientHeight,
    );
    return {
      distanceFromBottom,
      nearBottom: distanceFromBottom <= NEAR_BOTTOM_THRESHOLD,
      overflow: el.scrollHeight > el.clientHeight + 8,
    };
  }, []);

  useEffect(() => {
    shouldAutoFollowRef.current = true;
    setIsNearBottom(true);
    setUnreadCount(0);
  }, [props.conversationId]);

  const scrollToContainerBottom = useCallback((behavior: ScrollBehavior) => {
    const el = scrollContainerRef.current;
    if (!el) return;

    if (autoScrollFrameRef.current != null) {
      cancelAnimationFrame(autoScrollFrameRef.current);
    }

    autoScrollFrameRef.current = requestAnimationFrame(() => {
      autoScrollFrameRef.current = null;
      if (!shouldAutoFollowRef.current) return;
      el.scrollTo({ top: el.scrollHeight, behavior });
      setHasOverflow(el.scrollHeight > el.clientHeight + 8);
      setIsNearBottom(true);
      setUnreadCount(0);
      autoScrollFrameRef.current = null;
    });
  }, []);

  useEffect(
    () => () => {
      if (autoScrollFrameRef.current != null) {
        cancelAnimationFrame(autoScrollFrameRef.current);
      }
      if (turnNavigationFrameRef.current != null) {
        cancelAnimationFrame(turnNavigationFrameRef.current);
      }
    },
    [],
  );

  const handleScroll = useCallback(({ nearBottom, overflow }: ScrollMetrics) => {
    scheduleTurnNavigationUpdate();
    setHasOverflow(overflow);
    setIsNearBottom(!overflow || nearBottom);
    if (!overflow || nearBottom) setUnreadCount(0);
  }, [scheduleTurnNavigationUpdate]);

  useEffect(() => {
    const container = scrollContainerRef.current;
    const content = scrollContentRef.current;
    if (!container || !content) return;
    return observeScrollFollow(container, content, shouldAutoFollowRef, handleScroll, NEAR_BOTTOM_THRESHOLD);
  }, [handleScroll, loadingMsgs, props.conversationId, messages.length > 0, isStreaming]);

  useEffect(() => {
    const newCount = messages.length - prevMsgCountRef.current;
    if (newCount > 0 && hasOverflow && !shouldAutoFollowRef.current) {
      setUnreadCount((count) => count + newCount);
    }
    prevMsgCountRef.current = messages.length;
  }, [messages.length, hasOverflow]);

  useEffect(() => {
    if (!shouldAutoFollowRef.current) {
      const { nearBottom, overflow } = getScrollMetrics();
      setHasOverflow(overflow);
      setIsNearBottom(nearBottom);
      return;
    }

    scrollToContainerBottom("auto");
    scheduleTurnNavigationUpdate();
  }, [
    // Text, activity and tool progress can arrive faster than rendered
    // geometry changes. The resize observer above owns those updates.
    messages,
    isStreaming,
    streamRounds.length,
    traceEvents.length,
    toolCalls.length,
    isCompacting,
    compactCompleteVisible,
    getScrollMetrics,
    scrollToContainerBottom,
    scheduleTurnNavigationUpdate,
  ]);

  const scrollToBottom = useCallback(() => {
    shouldAutoFollowRef.current = true;
    scrollToContainerBottom(shouldReduceMotion ? "auto" : "smooth");
  }, [scrollToContainerBottom, shouldReduceMotion]);

  const pendingLatest = useRef<string | null>(null);
  function loadLatestMessages() {
    if (!props.onLoadLatestMessages) return;
    pendingLatest.current = props.conversationId ?? null;
    void props.onLoadLatestMessages();
  }
  useLayoutEffect(() => {
    if (props.focusMessageId) {
      pendingLatest.current = props.conversationId ?? null;
      return;
    }
    if (!pendingLatest.current || pendingLatest.current !== props.conversationId) {
      pendingLatest.current = null;
      return;
    }
    // Navigation may resolve while the old page is mounted or a loading view
    // owns the scroll area. Seek only after the current tail has a scroll root.
    if (loadingMsgs || props.hasNewerMessages || !scrollContainerRef.current) return;
    pendingLatest.current = null;
    shouldAutoFollowRef.current = true;
    rowVirtualizer.scrollToEnd();
    scrollToContainerBottom('auto');
  }, [loadingMsgs, props.conversationId, props.focusMessageId, props.hasNewerMessages, rowVirtualizer, scrollToContainerBottom]);

  const focusRow = useMemo(() => {
    const index = props.focusMessageId ? messageIndexById.get(props.focusMessageId) : undefined;
    if (index == null) return -1;
    return renderableMessageIndexes.findIndex(rowIndex => {
      const assistant = turnRenderMap.anchors.get(rowIndex)?.assistantIdx ?? rowIndex;
      const group = messageTraceGroups.get(assistant);
      return rowIndex === index || assistant === index || (group?.type === 'anchor' && group.memberIndexes?.includes(index));
    });
  }, [messageIndexById, messageTraceGroups, props.focusMessageId, renderableMessageIndexes, turnRenderMap.anchors]);
  useEffect(() => {
    const container = scrollContainerRef.current;
    const id = props.focusMessageId;
    if (!container || !id || loadingMsgs || focusRow < 0) return;
    shouldAutoFollowRef.current = false;
    const listeners = new AbortController();
    const selector = `[data-chat-message-id="${CSS.escape(id)}"]`;
    const align = () => {
      const bubble = container.querySelector<HTMLElement>(selector);
      if (!bubble) return;
      const offset = bubble.getBoundingClientRect().top - container.getBoundingClientRect().top - 16;
      if (Math.abs(offset) > 1) rowVirtualizer.scrollToOffset(Math.max(0, container.scrollTop + offset));
      return bubble;
    };
    // A remounted prompt can collapse or resize after its answer first appears.
    // Preserve the selected bubble's position until the reader takes control.
    const sizes = new ResizeObserver(align);
    const mounts = new MutationObserver(reveal);
    function reveal() {
      const element = align()?.closest('[data-chat-virtual-row]');
      if (!element) return false;
      mounts.disconnect();
      sizes.observe(element);
      return true;
    }
    const release = () => { mounts.disconnect(); sizes.disconnect(); listeners.abort(); };
    for (const event of ['pointerdown', 'wheel', 'keydown']) {
      window.addEventListener(event, release, { capture: true, passive: true, signal: listeners.signal });
    }
    if (!reveal()) {
      mounts.observe(container, { childList: true, subtree: true });
      rowVirtualizer.scrollToIndex(focusRow, { align: 'start' });
    }
    return release;
  }, [focusRow, loadingMsgs, props.conversationId, props.focusMessageId, props.focusNavigationKey, rowVirtualizer]);

  const renderDeferredActivity = (anchorId: string) => {
    const entry = detailEntries.get(anchorId);
    if (!entry?.hasDetails || entry.detailsLoaded || !props.onLoadTurnDetails) return null;
    const owner = turnByUserMessageId.get(anchorId);
    const turn = owner?.id === entry.turnId ? owner : null;
    const current = taskRun?.userMessageId === anchorId;
    const summary = turn && !turn.trace && turn.userMessageId === anchorId && !(current && (isStreaming || traceEvents.length))
      ? props.recentAdvisorReviews?.get(turn.id) ?? (current ? retainedReview : undefined)
      : undefined;
    const userIdx = messageIndexById.get(anchorId);
    return <div className="mb-3" data-testid={`deferred-activity-${anchorId}`}>
      {summary && <AdvisorReviewRow receipts={summary.receipts} active={false}
        names={userIdx == null ? undefined : advisorNames(messages[userIdx]?.artifacts)} />}
      <button type="button" disabled={entry.detailsLoading} className="flex items-center gap-2 rounded-md px-2 py-1 text-xs text-text-secondary hover:bg-surface-2 disabled:opacity-60"
        onClick={() => {
          setExpandedDetailAnchors(previous => new Set([...previous, anchorId]));
          void props.onLoadTurnDetails?.(anchorId);
        }}>
        <ChevronDown className="h-3.5 w-3.5" aria-hidden="true" />
        {entry.detailsLoading ? t('common.loading') : t('chat.loadTurnActivity')}
        {turn?.status === 'failed' && <span className="text-danger">{t('taskCenter.failed')}</span>}
      </button>
      {entry.detailError && <p role="alert" className="break-words text-xs text-danger">{entry.detailError}</p>}
    </div>;
  };

  const lastAssistantIdx = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i -= 1) {
      if (messages[i].role === "assistant") return i;
      if (isTurnPrompt(messages[i])) break;
    }
    return -1;
  }, [messages]);

  const lastRenderableMessageRole = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i -= 1) {
      const msg = messages[i];
      if (msg.role === "tool" || msg.role === "system") continue;
      if (msg.role === "assistant" && msg.content.trim().length === 0) continue;
      return msg.role;
    }
    return null;
  }, [messages]);

  const latestUserIdx = useMemo(() => {
    for (let i = messages.length - 1; i >= 0; i -= 1) {
      if (isTurnPrompt(messages[i])) return i;
    }
    return -1;
  }, [messages]);

  const fileDiffGroups = useMemo(() => {
    const ownerByToolCallId = new Map<string, number>();
    messages.forEach((msg, idx) => {
      if (msg.role !== "assistant") return;
      for (const toolCall of msg.toolCalls) {
        if (toolCall.id) ownerByToolCallId.set(toolCall.id, idx);
      }
    });

    const assignedToolMessageIndexes = new Set<number>();
    const byTurnId = new Map<string, FileDiffArtifact[]>();

    for (const turn of turns) {
      const userIdx = messageIndexById.get(turn.userMessageId);
      if (userIdx == null) continue;

      let nextUserIdx = messages.length;
      for (let idx = userIdx + 1; idx < messages.length; idx += 1) {
        if (messages[idx].role === "user" && !isSteeringMessage(messages[idx])) {
          nextUserIdx = idx;
          break;
        }
      }

      const diffs: FileDiffArtifact[] = [];
      for (let idx = userIdx + 1; idx < nextUserIdx; idx += 1) {
        const msg = messages[idx];
        if (msg.role !== "tool") continue;
        const messageDiffs = extractFileDiffArtifacts(msg.artifacts ?? undefined);
        if (messageDiffs.length === 0) continue;
        diffs.push(...messageDiffs);
        assignedToolMessageIndexes.add(idx);
      }

      if (diffs.length > 0) {
        byTurnId.set(turn.id, diffs);
      }
    }

    const byAssistantIdx = new Map<number, FileDiffArtifact[]>();
    for (let idx = 0; idx < messages.length; idx += 1) {
      if (assignedToolMessageIndexes.has(idx)) continue;
      const msg = messages[idx];
      if (msg.role !== "tool" || !msg.toolCallId) continue;
      const ownerIdx = ownerByToolCallId.get(msg.toolCallId);
      if (ownerIdx == null) continue;
      const messageDiffs = extractFileDiffArtifacts(msg.artifacts ?? undefined);
      if (messageDiffs.length === 0) continue;
      const current = byAssistantIdx.get(ownerIdx) ?? [];
      current.push(...messageDiffs);
      byAssistantIdx.set(ownerIdx, current);
    }

    return { byTurnId, byAssistantIdx };
  }, [messageIndexById, messages, turns]);

  const generatedImagePreviewsByAssistantIdx = useMemo(() => {
    const ownerByToolCallId = new Map<
      string,
      {
        assistantIdx: number;
        toolCall: ConversationMessage["toolCalls"][number];
      }
    >();

    const byAssistantIdx = new Map<number, GeneratedImagePreviewItem[]>();
    messages.forEach((msg, idx) => {
      // Provider call IDs can be reused. Resolve each result against the
      // preceding assistant in its own user turn, never a later occurrence.
      if (msg.role === 'user' && !isSteeringMessage(msg)) ownerByToolCallId.clear();
      if (msg.role === 'assistant') {
        for (const toolCall of msg.toolCalls) {
          if (toolCall.id) ownerByToolCallId.set(toolCall.id, { assistantIdx: idx, toolCall });
        }
      }
      if (
        msg.role !== "tool" ||
        !msg.toolCallId ||
        !isGeneratedImageArtifact(msg.artifacts)
      ) {
        return;
      }

      const owner = ownerByToolCallId.get(msg.toolCallId);
      if (!owner) return;

      const items = byAssistantIdx.get(owner.assistantIdx) ?? [];
      items.push({
        id: `generated-image-${msg.id}`,
        assistantIdx: owner.assistantIdx,
        callId: msg.toolCallId,
        toolName: owner.toolCall.name || "generate_image",
        arguments: owner.toolCall.arguments || "",
        owner: owner.toolCall.owner,
        content: msg.content,
        artifacts: msg.artifacts,
      });
      byAssistantIdx.set(owner.assistantIdx, items);
    });

    return byAssistantIdx;
  }, [messages]);

  const shouldRenderLiveTraceTimeline =
    liveTraceTimeline.length > 0 && (
      isStreaming || streamRounds.length === 0 || collapsedLiveTrace !== null
    );
  const shouldRenderStreamRounds =
    streamRounds.length > 0 && (isStreaming || !shouldRenderLiveTraceTimeline);

  const liveGeneratedImages = useMemo(() => {
    const byCall = new Map<string, ToolCallEvent[]>();
    // This index only suppresses duplicate persisted previews. The live
    // image card itself is rendered directly by its trace section.
    if (!generatedImagePreviewsByAssistantIdx.size) return byCall;
    const consider = (call: ToolCallEvent) => {
      if (call.toolName !== 'generate_image' && call.renderKind !== 'image') return;
      if (call.isError || !isGeneratedImageArtifact(call.artifacts)) return;
      const occurrences = byCall.get(call.callId) ?? [];
      if (!occurrences.includes(call)) occurrences.push(call);
      byCall.set(call.callId, occurrences);
    };
    // Use the exact projection chosen by the JSX below. A retained round is
    // not an image owner when the ordered trace has replaced that round.
    if (shouldRenderLiveTraceTimeline) {
      for (const item of liveTraceTimeline) if (item.kind === 'thinking') {
        for (const section of item.sections) if (section.kind === 'tool') consider(section.toolCall);
      }
    } else {
      if (shouldRenderStreamRounds) for (const round of streamRounds) {
        for (const section of buildRoundTimelineSections(round)) if (section.kind === 'tool') consider(section.toolCall);
      }
      for (const section of currentTimelineSections) if (section.kind === 'tool') consider(section.toolCall);
    }
    return byCall;
  }, [generatedImagePreviewsByAssistantIdx, shouldRenderLiveTraceTimeline, shouldRenderStreamRounds, liveTraceTimeline, currentTimelineSections, streamRounds]);

  const generatedImagePreviewsForIndexes = useCallback(
    (indexes: number[]): GeneratedImagePreviewItem[] =>
      indexes.flatMap((idx) => generatedImagePreviewsByAssistantIdx.get(idx) ?? []),
    [generatedImagePreviewsByAssistantIdx],
  );

  const renderFileDiffPreviews = useCallback(
    (diffs: FileDiffArtifact[] | undefined, _keyPrefix: string) => {
      if (!diffs || diffs.length === 0) return null;
      const mergedDiffs = mergeFileDiffArtifactsByPath(diffs);
      return (
        <div className="my-2 flex justify-start" data-testid="turn-file-diff-previews">
          <div className="w-full min-w-0">
            <FileDiffSummaryPanel diffs={mergedDiffs} />
          </div>
        </div>
      );
    },
    [],
  );

  const renderGeneratedImagePreviews = useCallback(
    (items: GeneratedImagePreviewItem[] | undefined) => {
      if (!items || items.length === 0) return null;
      // Retain the live card through history hydration. Once the live trace
      // clears, the saved preview takes ownership without duplicating pixels.
      const visible = items.filter(item => item.assistantIdx <= latestUserIdx || !(liveGeneratedImages.get(item.callId) ?? []).some(call =>
        call.arguments === item.arguments && call.artifacts && sameGeneratedImageSource(item.artifacts, call.artifacts),
      ));
      if (visible.length === 0) return null;
      return (
        <div className="my-2 flex justify-start" data-testid="message-generated-image-previews">
          <div className="w-full max-w-[min(100%,40rem)] space-y-2">
            {visible.map((item) => (
              <ToolCallCard
                key={item.id}
                toolName={item.toolName}
                arguments={item.arguments}
                status="done"
                owner={item.owner}
                renderKind="image"
                content={item.content}
                isError={item.isError}
                artifacts={item.artifacts}
                argsStatus="done"
                argsBytes={item.arguments.length}
              />
            ))}
          </div>
        </div>
      );
    },
    [latestUserIdx, liveGeneratedImages],
  );

  const shouldShowStreamingText =
    !shouldRenderLiveTraceTimeline &&
    (isStreaming ||
      (streamText.trim().length > 0 &&
        (lastRenderableMessageRole == null ||
          lastRenderableMessageRole === "user")));
  const shouldRenderInlineError = Boolean(
    error && !isStreaming && traceEvents.length === 0,
  );
  const renderCompactStatus = useCallback((active: boolean, key: string) => {
    const statusText = active
      ? `${compactionPhaseLabel ?? t("chat.compacting")}${compactionElapsedSeconds != null ? ` · ${compactionElapsedSeconds}s` : ""}`
      : compactionTerminalText ?? t("chat.compactComplete");
    return (
    <motion.div
      key={key}
      initial={shouldReduceMotion ? false : { opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={shouldReduceMotion ? INSTANT_TRANSITION : SOFT_FADE_TRANSITION}
      className="my-6 flex w-full justify-center px-2"
    >
      <div
        data-testid="chat-compact-status"
        data-reduce-motion={shouldReduceMotion ? "true" : "false"}
        className="chat-compact-status-line"
        role="status"
        aria-label={statusText}
      >
        <span className="chat-compact-status-rule" aria-hidden="true" />
        <span className="chat-compact-status-text">
          <FlipStatusText text={statusText} />{" "}
          <span className="font-mono">{active ? "(>_<)" : "(｡•̀ᴗ-)✧"}</span>
        </span>
        {active && onCancelCompaction && (
          <button
            type="button"
            data-testid="chat-compact-cancel"
            onClick={onCancelCompaction}
            className="rounded border border-border/60 px-1.5 py-0.5 text-[10px] text-text-secondary transition-colors hover:border-danger/50 hover:text-danger"
          >
            {t("chat.cancel")}
          </button>
        )}
        <span className="chat-compact-status-rule" aria-hidden="true" />
      </div>
    </motion.div>
    );
  }, [compactionElapsedSeconds, compactionPhaseLabel, compactionTerminalText, onCancelCompaction, shouldReduceMotion, t]);

  if (
    messages.length === 0 &&
    !isStreaming &&
    !loadingMsgs &&
    !shouldRenderInlineError &&
    !isCompacting &&
    !compactCompleteVisible
  ) {
    return <div className="min-h-0 flex-1" data-testid="chat-empty-message-space" aria-hidden="true" />;
  }

  if (loadingMsgs) {
    return (
      <div className="chat-scrollbar min-h-0 flex-1 space-y-4 overflow-x-hidden overflow-y-auto px-4 py-4">
        <div className="flex justify-end">
          <div className="max-w-[60%] rounded-lg bg-accent-subtle px-3.5 py-2.5">
            <Skeleton className="h-4 w-48" />
          </div>
        </div>
        <div className="flex justify-start">
          <div className="max-w-[80%] rounded-lg bg-surface-2 px-3.5 py-2.5 space-y-2">
            <Skeleton className="h-4 w-64" />
            <Skeleton className="h-4 w-56" />
            <Skeleton className="h-4 w-40" />
          </div>
        </div>
        <div className="flex justify-end">
          <div className="max-w-[60%] rounded-lg bg-accent-subtle px-3.5 py-2.5">
            <Skeleton className="h-4 w-36" />
          </div>
        </div>
      </div>
    );
  }

  return (
    <>
    <div
      ref={scrollContainerRef}
      data-chat-scroll-root="true"
      className="chat-scrollbar relative min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-4 py-4 lg:pr-14 [overflow-anchor:none]"
      role="log"
      aria-live="polite"
      aria-label={t("chat.messageArea")}
    >
      <div ref={scrollContentRef} data-chat-follow-content="true" className="flow-root min-w-0">
      {props.hasOlderMessages && <div className="mb-3 flex justify-center"><button type="button" data-testid="chat-load-older" disabled={props.loadingOlderMessages} onClick={() => void loadOlderMessages()} className="rounded-md border border-border px-3 py-1.5 text-xs text-text-secondary hover:bg-surface-2 disabled:opacity-60">{props.loadingOlderMessages ? t('common.loading') : t('chat.loadOlderMessages')}</button></div>}
      {props.hasNewerMessages && <div className="mb-3 flex justify-center"><button type="button" data-testid="chat-load-latest" onClick={loadLatestMessages} className="rounded-md border border-border px-3 py-1.5 text-xs text-text-secondary hover:bg-surface-2">{t('chat.loadLatestMessages')}</button></div>}
      <TurnNavigator
        items={turnNavigationItems}
        activeId={activeTurnNavigationId}
        onSelect={scrollToTurn}
        messageAreaLabel={t("chat.messageArea")}
      />
      <div
        data-chat-virtual-list="true"
        style={{
          height: `${rowVirtualizer.getTotalSize()}px`,
          position: 'relative',
          width: '100%',
        }}
      >
      <AnimatePresence initial={false}>
        {rowVirtualizer.getVirtualItems().map((virtualRow) => {
          const idx = renderableMessageIndexes[virtualRow.index];
          const msg = messages[idx];
          const trace = messageTraceGroups.get(idx);
          const rewindTurn = turnByUserMessageId.get(msg.id)?.id ?? turnByAssistantMessageId.get(msg.id)
            ?? (trace?.type === 'anchor' ? turnByUserMessageId.get(trace.rootMessageId)?.id : undefined);
          const content = (() => {
          if (msg.role === "system") {
            return isCompactionSummaryMessage(msg)
              ? renderCompactStatus(false, `compact-status-${msg.id}`)
              : null;
          }
          if (msg.role === "tool") return null;
          if (turnRenderMap.members.has(idx)) return null;

          const turnRender = turnRenderMap.anchors.get(idx);
          if (turnRender && msg.role === "user") {
            const assistantMsg =
              turnRender.assistantIdx != null
                ? messages[turnRender.assistantIdx]
                : null;
            const assistantIdx = turnRender.assistantIdx ?? -1;
            const traceGroup =
              assistantIdx >= 0
                ? messageTraceGroups.get(assistantIdx)
                : undefined;
            const chunkIds = assistantMsg
              ? chunkIdCacheRef.current.get(assistantMsg.id)
              : undefined;
            const turnDiffs =
              isStreaming && idx === latestUserIdx
                ? undefined
                : fileDiffGroups.byTurnId.get(turnRender.turn.id);
            const assistantImagePreviews =
              assistantIdx >= 0
                ? generatedImagePreviewsForIndexes(
                    traceGroup?.type === "anchor" && traceGroup.memberIndexes
                      ? traceGroup.memberIndexes
                      : [assistantIdx],
                  )
                : undefined;
            const traceSkills =
              traceGroup?.type === "anchor" ? (traceGroup.skills ?? []) : [];
            const liveSkills =
              liveTaskRunSkills?.turnId === turnRender.turn.id
                ? liveTaskRunSkills.skills
                : [];
            const visibleSkills = developerMode
              ? traceSkills.length > 0 ? traceSkills : liveSkills
              : [];
            const skillsAreLive =
              traceSkills.length === 0 && liveSkills.length > 0;

            return (
              <div
                key={`turn-${turnRender.turn.id}`}
                ref={(element) => registerTurnAnchor(turnRender.turn.id, element)}
                data-chat-turn-id={turnRender.turn.id}
              >
                <MessageBubble
                  msg={msg}
                  alwaysShowTimestamp={(() => {
                    for (let p = idx - 1; p >= 0; p -= 1) {
                      const prev = messages[p];
                      if (prev.role !== "tool" && prev.role !== "system") {
                        return hasTimeGap(prev.createdAt, msg.createdAt);
                      }
                    }
                    return false;
                  })()}
                  onDeleteMessage={onDeleteMessage}
                  onRetry={onRetry}
                  onEditAndResend={onEditAndResend}
                  onApprovePlan={onApprovePlan}
                  goalStatus={
                    isGoalMessage(msg)
                      ? displayedGoal?.sourceMessageId === msg.id
                        ? displayedGoal.status
                        : "set"
                      : undefined
                  }
                />

                {renderDeferredActivity(msg.id)}
                {visibleSkills.length > 0 && (
                  <TurnSkillStrip skills={visibleSkills} live={skillsAreLive} />
                )}

                {traceGroup?.type === "anchor" && (
                  <PersistedTrace group={traceGroup} expanded={expandedDetailAnchors.has(traceGroup.rootMessageId)} renderTrace={renderTimelineTraceNode} onRetry={onRetry} />
                )}

                {renderGeneratedImagePreviews(assistantImagePreviews)}

                {assistantMsg &&
                  assistantMsg.role === "assistant" &&
                  assistantMsg.content.trim().length > 0 &&
                  !(traceGroup?.type === "anchor" && traceGroup.hideMessageBubble) && (
                    <MessageBubble
                      msg={assistantMsg}
                      chunkIds={chunkIds}
                      queryText={msg.content}
                      citationLookup={
                        assistantIdx >= 0
                          ? messageCitationLookups.get(assistantIdx)
                          : undefined
                      }
                      isLastAssistant={
                        assistantIdx === lastAssistantIdx && !isStreaming
                      }
                      lastCached={
                        assistantIdx === lastAssistantIdx
                          ? lastCached
                          : undefined
                      }
                      onRetry={onRetry}
                      alwaysShowTimestamp={hasTimeGap(
                        msg.createdAt,
                        assistantMsg.createdAt,
                      )}
                      onDeleteMessage={onDeleteMessage}
                      onEditAndResend={onEditAndResend}
                      onApprovePlan={onApprovePlan}
                      turnDurationLabel={formatTurnDuration(turnRender.turn)}
                    />
                  )}

                {props.conversationId && recordedFileChanges.has(turnRender.turn.id) ? (
                  turnRender.turn.id !== dockedFileChanges?.turnId && !(isStreaming && idx === latestUserIdx) && <TurnFileChanges conversationId={props.conversationId} summary={recordedFileChanges.get(turnRender.turn.id)!} />
                ) : renderFileDiffPreviews(
                  turnDiffs,
                  `turn-diff-${turnRender.turn.id}`,
                )}
              </div>
            );
          }

          const queryText =
            msg.role === "assistant"
              ? (messages
                  .slice(0, idx)
                  .reverse()
                  .find((m) => m.role === "user")?.content ?? "")
              : "";
          const chunkIds = chunkIdCacheRef.current.get(msg.id);
          const traceGroup =
            msg.role === "assistant" ? messageTraceGroups.get(idx) : undefined;
          if (traceGroup?.type === "member") return null;
          const traceSkills =
            traceGroup?.type === "anchor" ? (traceGroup.skills ?? []) : [];
          const liveUserSkills =
            msg.role === "user" && liveTaskRunSkills?.userIdx === idx
              ? liveTaskRunSkills.skills
              : [];
          const hasRenderableAssistantContent =
            msg.role !== "assistant" ||
            (msg.content.trim().length > 0 &&
              !(traceGroup?.type === "anchor" && traceGroup.hideMessageBubble));
          const assistantDiffs = (() => {
            if (
              msg.role !== "assistant" ||
              (isStreaming && latestUserIdx >= 0 && idx > latestUserIdx)
            ) {
              return undefined;
            }
            if (traceGroup?.type === "anchor" && traceGroup.memberIndexes) {
              const diffs = traceGroup.memberIndexes.flatMap(
                (memberIdx) => fileDiffGroups.byAssistantIdx.get(memberIdx) ?? [],
              );
              return diffs.length > 0 ? diffs : undefined;
            }
            return fileDiffGroups.byAssistantIdx.get(idx);
          })();
          const assistantImagePreviews =
            msg.role === "assistant"
              ? generatedImagePreviewsForIndexes(
                  traceGroup?.type === "anchor" && traceGroup.memberIndexes
                    ? traceGroup.memberIndexes
                    : [idx],
                )
              : undefined;

          const navigationItem = msg.role === 'user'
            ? turnNavigationByMessageId.get(msg.id)
            : undefined;

          return (
            <div
              key={msg.id}
              ref={navigationItem
                ? (element) => registerTurnAnchor(navigationItem.id, element)
                : undefined}
              data-chat-turn-id={navigationItem?.id}
            >
              {developerMode && traceSkills.length > 0 && (
                <TurnSkillStrip skills={traceSkills} live={false} />
              )}

              {traceGroup?.type === "anchor" && (
                <PersistedTrace group={traceGroup} expanded={expandedDetailAnchors.has(traceGroup.rootMessageId)} renderTrace={renderTimelineTraceNode} onRetry={onRetry} />
              )}

              {renderGeneratedImagePreviews(assistantImagePreviews)}

              {hasRenderableAssistantContent && (
                <MessageBubble
                  msg={msg}
                  chunkIds={chunkIds}
                  queryText={queryText}
                  citationLookup={messageCitationLookups.get(idx)}
                  turnDurationLabel={(() => {
                    const completedTurn = turns.find(turn => turn.assistantMessageId === msg.id);
                    return completedTurn ? formatTurnDuration(completedTurn) : undefined;
                  })()}
                  isLastAssistant={idx === lastAssistantIdx && !isStreaming}
                  lastCached={idx === lastAssistantIdx ? lastCached : undefined}
                  onRetry={onRetry}
                  alwaysShowTimestamp={(() => {
                    for (let p = idx - 1; p >= 0; p -= 1) {
                      const prev = messages[p];
                      if (prev.role !== "tool" && prev.role !== "system") {
                        return hasTimeGap(prev.createdAt, msg.createdAt);
                      }
                    }
                    return false;
                  })()}
                  onDeleteMessage={onDeleteMessage}
                  onEditAndResend={onEditAndResend}
                  onApprovePlan={onApprovePlan}
                  goalStatus={
                    isGoalMessage(msg)
                      ? displayedGoal?.sourceMessageId === msg.id
                        ? displayedGoal.status
                        : "set"
                      : undefined
                  }
                />
              )}

              {developerMode && liveUserSkills.length > 0 && (
                <TurnSkillStrip skills={liveUserSkills} live />
              )}

              {msg.role === 'user' && renderDeferredActivity(msg.id)}

              {renderFileDiffPreviews(assistantDiffs, `message-diff-${msg.id}`)}
            </div>
          );
          })();
          return (
            <div
              key={virtualRow.key}
              ref={rowVirtualizer.measureElement}
              data-index={virtualRow.index}
              data-chat-virtual-row="true"
              data-timeline-key={String(virtualRow.key)}
              style={{
                left: 0,
                position: 'absolute',
                top: 0,
                transform: `translateY(${virtualRow.start}px)`,
                width: '100%',
              }}
            >
              <ToolStepScope conversationId={rewindConversationId} turnId={rewindTurn} onSelect={setRewindStep}>
                {content}
              </ToolStepScope>
            </div>
          );
        })}
      </AnimatePresence>
      </div>

      {/* ── Interleaved per-round rendering ─────────────────────────── */}
      <ToolStepScope conversationId={rewindConversationId} turnId={taskRun?.turnId} onSelect={setRewindStep}>
      {shouldRenderLiveTraceTimeline && collapsedLiveTrace && (
        <>
          {renderTimelineTraceNode(
            "current-turn-working-trace",
            collapsedLiveTrace.historySections,
            false,
            isStreaming,
            false,
            liveFileToolGroups,
          )}
          {renderTraceReplyNode(
            collapsedLiveTrace.finalItem.id,
            collapsedLiveTrace.finalItem.content,
            collapsedLiveTrace.finalItem.isStreaming,
            streamingCitationLookup,
            true,
            true,
          )}
        </>
      )}

      {shouldRenderLiveTraceTimeline &&
        !collapsedLiveTrace &&
        <WindowedRows rows={liveTraceTimeline} estimate={120} rowKey={item => item.id}>{item => (
          <motion.div
            key={item.id}
            initial={shouldReduceMotion || isStreaming ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            layout={shouldReduceMotion || isStreaming ? false : "position"}
            transition={shouldReduceMotion ? INSTANT_TRANSITION : SOFT_FADE_TRANSITION}
          >
            {item.kind === "thinking"
              ? <LiveTraceRow id={item.id} sections={item.sections} streaming={item.isStreaming}
                  active={isStreaming} groups={liveFileToolGroups} render={renderTimelineTraceNode} />
              : renderTraceReplyNode(
                  item.id,
                  item.content,
                  item.isStreaming,
                  streamingCitationLookup,
                  false,
                  true,
                )}
          </motion.div>
        )}</WindowedRows>}

      {!shouldRenderLiveTraceTimeline &&
        shouldRenderStreamRounds &&
        <WindowedRows rows={streamRounds} estimate={180} rowKey={round => round.id}>{round => {
          const roundSections = buildRoundTimelineSections(round);
          const hasThinking = roundSections.length > 0;
          const hasReply = round.reply.trim().length > 0;
          if (!hasThinking && !hasReply) return null;
          return (
            <Fragment key={`round-${round.id}`}>
              {hasThinking &&
                renderTimelineTraceNode(
                  `round-thinking-${round.id}`,
                  roundSections,
                  false,
                  isStreaming,
                  false,
                  liveFileToolGroups,
                )}
              {hasReply &&
                renderTraceReplyNode(
                  `round-reply-${round.id}`,
                  round.reply,
                  false,
                  streamingCitationLookup,
                  false,
                  true,
                )}
            </Fragment>
          );
        }}</WindowedRows>}

      {/* ── Current in-progress thinking (not yet in a round) ──────── */}
      {!shouldRenderLiveTraceTimeline && currentTimelineSections.length > 0 && (
        <motion.div
          initial={shouldReduceMotion || isStreaming ? false : { opacity: 0 }}
          animate={{ opacity: 1 }}
          layout={shouldReduceMotion || isStreaming ? false : "position"}
          transition={shouldReduceMotion ? INSTANT_TRANSITION : SOFT_FADE_TRANSITION}
          className="flex justify-start mb-3"
        >
          <div className="w-full min-w-0">
            {renderTimelineTraceNode('current-thinking', currentTimelineSections, currentTraceActive, isStreaming, false, liveFileToolGroups)}
          </div>
        </motion.div>
      )}
      </ToolStepScope>

      {shouldShowStreamingText &&
        streamText.trim().length > 0 &&
        renderTraceReplyNode(
          "fallback-stream-reply",
          displayedText,
          true,
          streamingCitationLookup,
          false,
          true,
        )}

      {isStreaming && waitingForSubagents && (
        <div role="status" data-testid="chat-waiting-for-subagents" className="mb-3 flex items-center gap-2 text-sm text-text-secondary">
          <Loader2 size={14} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
          {t("chat.taskPhaseWaitingSubagents")}
        </div>
      )}

      {isStreaming && !waitingForSubagents &&
        !traceEvents.some(event => event.kind === 'status' && event.code?.startsWith('external_agent_')) &&
        !streamText &&
        streamRounds.length === 0 &&
        visibleTraceEvents.length === 0 &&
        toolCalls.length === 0 &&
        !displayedThinkingText &&
        !isThinking && (
          <motion.div
            initial={shouldReduceMotion || isStreaming ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            transition={shouldReduceMotion ? INSTANT_TRANSITION : undefined}
            className="flex justify-start mb-3"
          >
            <div
              className="rounded-lg px-3.5 py-2.5 bg-surface-2"
              role="status"
              aria-label={t("chat.thinking")}
            >
              <div className="flex items-center gap-2 text-sm text-text-tertiary">
                <WaitingMoodBadge />
                <span
                  className={`thinking-status-text ${shouldReduceMotion ? "" : "thinking-status-text-active"}`}
                >
                  {t("chat.thinking")}
                </span>
              </div>
            </div>
          </motion.div>
        )}

      {taskRun?.status === 'paused' && onResumePaused && (
        <div
          className="mb-3 flex justify-start"
          data-testid="chat-paused-resume"
          role="status"
        >
          <div className="flex items-center gap-3 rounded-lg border border-accent/25 bg-accent/10 px-3.5 py-2.5 text-sm">
            <span className="text-text-secondary">{t('taskCenter.paused')}</span>
            <button
              type="button"
              onClick={onResumePaused}
              className="inline-flex items-center gap-1.5 rounded-md border border-accent/35 bg-surface-1 px-2.5 py-1 text-xs font-medium text-accent hover:bg-surface-2"
            >
              <Play className="h-3.5 w-3.5" />
              {t('taskCenter.resume')}
            </button>
          </div>
        </div>
      )}

      {(isCompacting || compactCompleteVisible) &&
        renderCompactStatus(isCompacting, "compact-status-current")}

      {shouldRenderInlineError && (
        <motion.div
          initial={shouldReduceMotion ? false : { opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={
            shouldReduceMotion ? { opacity: 0, y: 0 } : { opacity: 0, y: 8 }
          }
          transition={shouldReduceMotion ? INSTANT_TRANSITION : undefined}
          className="flex justify-start mb-3"
        >
          <div className="max-w-[80%] rounded-lg px-3.5 py-2.5 bg-red-500/10 border border-red-500/20 text-sm">
            <div className="flex items-start gap-2">
              <AlertCircle className="h-4 w-4 text-red-400 mt-0.5 shrink-0" />
              <div className="flex-1 min-w-0">
                <p className="text-red-400 font-medium text-xs mb-1">
                  {t("chat.errorOccurred")}
                </p>
                <p className="text-red-300/80 text-xs break-words">{error}</p>
                <div className="flex items-center gap-2 mt-2">
                  <WorkspaceErrorRecovery error={error} />
                  {onRetry && (
                    <button
                      type="button"
                      onClick={() => onRetry()}
                      className="inline-flex items-center gap-1 px-2 py-1 text-xs font-medium rounded-md bg-red-500/20 text-red-300 hover:bg-red-500/30 transition-colors cursor-pointer"
                    >
                      <RotateCcw className="h-3 w-3" />
                      {t("chat.retry")}
                    </button>
                  )}
                  {onDismissError && (
                    <button
                      type="button"
                      onClick={onDismissError}
                      className="inline-flex items-center gap-1 px-2 py-1 text-xs font-medium rounded-md bg-surface-2 text-text-tertiary hover:text-text-secondary transition-colors cursor-pointer"
                    >
                      <X className="h-3 w-3" />
                      {t("chat.dismiss")}
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>
        </motion.div>
      )}

      </div>
      <AnimatePresence>
        {hasOverflow && !isNearBottom && (
          <motion.button
            initial={shouldReduceMotion ? false : { opacity: 0, y: 12 }}
            animate={{ opacity: 1, y: 0 }}
            exit={
              shouldReduceMotion ? { opacity: 0, y: 0 } : { opacity: 0, y: 12 }
            }
            transition={
              shouldReduceMotion
                ? INSTANT_TRANSITION
                : { duration: 0.18, ease: "easeOut" }
            }
            type="button"
            onClick={scrollToBottom}
            title={t("chat.scrollToBottom")}
            className="sticky bottom-3 left-1/2 -translate-x-1/2 mx-auto flex items-center gap-1.5 rounded-full bg-surface-3 hover:bg-surface-4 text-text-primary shadow-md px-3 py-2 transition-colors cursor-pointer z-10"
          >
            <ChevronDown className="h-4 w-4" />
            {unreadCount > 0 && (
              <span className="text-xs font-medium tabular-nums">
                {unreadCount}
              </span>
            )}
          </motion.button>
        )}
      </AnimatePresence>
    </div>
    {props.conversationId && dockedFileChanges && <div className="relative z-30 flex shrink-0 justify-center px-4 pb-2 pt-1" data-testid="file-changes-dock">
      <TurnFileChanges key={`${props.conversationId}:${dockedFileChanges.turnId}`} conversationId={props.conversationId} summary={dockedFileChanges} docked />
    </div>}
    {rewindStep?.conversationId === props.conversationId && rewindStep && props.onRewindBranch &&
      <ToolStepRewind key={JSON.stringify(rewindStep)} step={rewindStep} onClose={() => setRewindStep(null)} onBranch={props.onRewindBranch}/>}
    </>
  );
}
