import { Fragment, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { Check, ChevronDown, CircleAlert, Loader2, Terminal } from 'lucide-react';
import { StreamingMarkdown } from '../../components/chat/StreamingMarkdown';
import { AdvisorReviewRow } from '../../components/chat/AdvisorReviewRow';
import { requestedWorkerName, workerReceipt } from '../../lib/workerLabels';
import type { AdvisorReview } from '../../lib/streaming/taskTimeline';
import { useTranslation } from '../../i18n';
import { stripFollowupBlocks } from '../../lib/followupSuggestions';
import { hasInlineChatPreview } from '../../lib/markdownCodeProtection';
import { compactActivityLabel, thinkingSummary, visibleToolProgress } from '../../lib/thinkingSummary';
import { completeReplayText } from './remoteHistory';
import { useReducedMotionPreference } from '../../lib/uiMotion';
import { isRoutineScratchpad, isUnsuccessfulToolCallStatus } from '../../lib/streaming/toolStatus';

export type RemoteTimelineItem = {
  id: string;
  sequence: number;
  onMore?: () => void;
  totalChars?: number;
  truncated?: boolean;
} & ({
  kind: 'answer';
  text: string;
} | {
  kind: 'thinking';
  text: string;
} | {
  kind: 'advisorReview';
  review: AdvisorReview;
} | {
  kind: 'tool';
  tool: { toolName: string; status: string; arguments?: string; content?: string; progressNote?: string; isError?: boolean };
});

function sameItem(a: RemoteTimelineItem, b: RemoteTimelineItem) {
  if (a.kind !== b.kind) return false;
  if (!('text' in a) || !('text' in b)) return a.id === b.id;
  return a.text === b.text || Boolean(a.onMore && b.text.startsWith(a.text))
    || Boolean(b.truncated && a.text.startsWith(b.text));
}

// Match persisted steps to replayed steps in order (identical repeated calls or
// text still have separate owners). The live tool carries its latest details.
function mergeActivity(saved: RemoteTimelineItem[], live: RemoteTimelineItem[]) {
  const merged: RemoteTimelineItem[] = [];
  // The phone history page attaches reviews to the prompt. The run journal
  // knows their position relative to tools, so retain its order during replay.
  const replayed = new Set<string>();
  const tools = new Map<string, number>();
  live.forEach((item, index) => {
    if (item.kind === 'advisorReview') replayed.add(item.review.reviewId);
    if (item.kind === 'tool') tools.set(item.id, index);
  });
  let cursor = 0;
  for (const item of saved) {
    if (item.kind === 'advisorReview' && replayed.has(item.review.reviewId)) continue;
    // The live projection owns one item per call ID. Thousands of saved
    // calls can precede the bounded live suffix on a long task.
    const match = item.kind === 'tool' ? tools.get(item.id) ?? -1
      : live.findIndex((candidate, index) => index >= cursor && sameItem(item, candidate));
    if (match < cursor) {
      merged.push(item);
    } else {
      const replay = live[match];
      const whole = item.onMore && 'text' in item && 'text' in replay && item.totalChars !== undefined
        && completeReplayText(item.text, item.totalChars, replay.text);
      const longerPage = replay.truncated && 'text' in item && 'text' in replay && item.text.length >= replay.text.length;
      const current = longerPage ? { ...item, id: replay.id } : item.onMore && !whole ? { ...replay, onMore: item.onMore } : replay;
      merged.push(...live.slice(cursor, match), current);
      cursor = match + 1;
    }
  }
  return [...merged, ...live.slice(cursor)];
}

function ToolStep({ tool, running }: { tool: Extract<RemoteTimelineItem, { kind: 'tool' }>['tool']; running: boolean }) {
  const { t } = useTranslation();
  const plan = tool.toolName === 'update_plan';
  const name = requestedWorkerName(tool.toolName, tool.arguments);
  const progress = workerReceipt(visibleToolProgress(tool.progressNote), name || t('chat.helperDefaultLabel'));
  const details = Boolean(progress || tool.arguments || tool.content);
  const label = <>
    {tool.isError || isUnsuccessfulToolCallStatus(tool.status)
      ? <CircleAlert size={15} className="shrink-0 text-danger" />
      : tool.status === 'completed' ? <Check size={15} className="shrink-0 text-success" />
        : running && tool.status !== 'recorded' ? <Loader2 size={15} className="shrink-0 animate-spin text-accent" />
          : <Terminal size={15} className="shrink-0 text-text-tertiary" />}
    <span className="min-w-0 flex-1 break-words font-mono text-xs">{plan ? t('chat.taskBoardDetails') : [tool.toolName, name].filter(Boolean).join(' · ')}</span>
  </>;
  if (!details) return <div className="remote-tool flex items-center gap-2.5" data-timeline-kind="tool">{label}</div>;
  return <details className="remote-tool" data-timeline-kind="tool">
    <summary className="flex cursor-pointer list-none items-center gap-2.5">
      {label}<ChevronDown size={14} className="shrink-0 text-text-tertiary" />
    </summary>
    {progress && <p className="mt-3 break-words text-xs leading-5 text-text-secondary">{progress}</p>}
    {tool.arguments && !(plan && tool.content) && <pre className="mt-3 max-h-40 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-surface-2 p-3 text-xs">{tool.arguments}</pre>}
    {tool.content && <div className="mt-3 max-h-80 overflow-auto"><StreamingMarkdown content={tool.content} isStreaming={false} reduceMotion /></div>}
  </details>;
}

function activitySummary(items: RemoteTimelineItem[]): string {
  for (let index = items.length - 1; index >= 0; index--) {
    const item = items[index];
    if (item.kind === 'tool') {
      const previous = items[index - 1];
      const note = compactActivityLabel(visibleToolProgress(item.tool.progressNote))
        || (previous?.kind === 'thinking' ? thinkingSummary(previous.text) : '');
      return requestedWorkerName(item.tool.toolName, item.tool.arguments) || note || compactActivityLabel(item.tool.toolName.replace(/_/g, ' '));
    }
    if (item.kind === 'thinking') {
      const summary = thinkingSummary(item.text);
      if (summary) return summary;
    }
  }
  return '';
}

type ActivityItem = Exclude<RemoteTimelineItem, { kind: 'advisorReview' }>;
function ActivityGroup({ items, running }: { items: ActivityItem[]; running: boolean }) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const summary = !expanded && workerReceipt(activitySummary(items), t('chat.helperDefaultLabel'));
  return <details className="remote-activity" data-testid="remote-turn-activity" onToggle={event => setExpanded(event.currentTarget.open)}>
    <summary className="flex cursor-pointer list-none items-center gap-1.5 text-xs text-text-secondary">
      <ChevronDown aria-hidden="true" size={14} className={expanded ? 'shrink-0' : 'shrink-0 -rotate-90'} />
      <span className="shrink-0">{t('remote.activity')}</span>
      {summary && <span title={summary} className="min-w-0 truncate text-text-tertiary">· {summary}</span>}
    </summary>
    {expanded && <div className="remote-run-timeline mt-4">
      {items.map(item => item.kind === 'tool' ? <ToolStep key={item.id} tool={item.tool} running={running}/> : (
        <section key={item.id} data-timeline-kind={item.kind} className="min-w-0 break-words">
          <StreamingMarkdown content={item.kind === 'answer' ? stripFollowupBlocks(item.text) : item.text} isStreaming={running} reduceMotion />
          {item.onMore && <button onClick={item.onMore}>{t('remote.moreText')}</button>}
        </section>
      ))}
      <button type="button" className="inline-flex min-h-10 items-center gap-1 self-start text-xs text-text-secondary"
        onClick={event => {
          const details = event.currentTarget.closest('details');
          if (details) { details.open = false; details.querySelector('summary')?.focus(); }
        }}><ChevronDown size={14} className="rotate-180"/>{t('common.collapse')}</button>
    </div>}
  </details>;
}

function TimelineAnswer({ item, streaming }: { item: Extract<RemoteTimelineItem, { kind: 'answer' }>; streaming: boolean }) {
  const { t } = useTranslation();
  const reduceMotion = useReducedMotionPreference();
  return <article className="remote-answer" data-timeline-kind="answer">
    <p className="mb-3 text-xs font-semibold text-accent">Nexa</p>
    <StreamingMarkdown content={stripFollowupBlocks(item.text)} isStreaming={streaming} partial={!!(item.onMore || item.truncated)} reduceMotion={reduceMotion} />
    {item.onMore && <button onClick={item.onMore}>{t('remote.moreText')}</button>}
  </article>;
}

function activityRows(saved: RemoteTimelineItem[], prior: RemoteTimelineItem[], running: boolean, latestId?: string) {
  const activity = mergeActivity(saved, prior);
  const rows: ReactNode[] = [];
  let group: ActivityItem[] = [];
  let latestPlan: Extract<RemoteTimelineItem, { kind: 'tool' }>['tool'] | undefined;
  function flushGroup() {
    if (!group.length) return;
    rows.push(<ActivityGroup key={'activity:' + group[0].id} items={group} running={running} />);
    group = [];
  }
  for (const item of activity) {
    if (item.kind === 'advisorReview') {
      flushGroup();
      rows.push(<AdvisorReviewRow key={item.id} receipts={item.review.receipts}
        timeoutSecs={item.review.timeoutSecs} active={running && latestId === item.id} />);
      continue;
    }
    if (item.kind === 'tool') {
      const { tool } = item;
      if (isRoutineScratchpad(tool.toolName, tool.status, tool.isError)) continue;
      if (tool.toolName === 'tool_search' && !tool.isError && !isUnsuccessfulToolCallStatus(tool.status)) continue;
      // Phones receive the canonical result text without desktop artifacts.
      // Keep only the latest successful checklist outside the activity fold.
      if (tool.toolName === 'update_plan' && !tool.isError && tool.status === 'completed' && tool.content) {
        latestPlan = tool;
        continue;
      }
    }
    if (item.kind === 'answer' && hasInlineChatPreview(item)) {
      flushGroup();
      rows.push(<TimelineAnswer key={item.id} item={item} streaming={running && latestId === item.id} />);
    } else {
      group.push(item);
    }
  }
  flushGroup();
  if (latestPlan) rows.push(<ToolStep key="plan" tool={latestPlan} running={false} />);
  return rows;
}

export function RemoteRunTimeline({ saved, live, running, finalText, children }: {
  saved: RemoteTimelineItem[]; live: RemoteTimelineItem[]; running: boolean;
  finalText?: string; children?: ReactNode;
}) {
  const last = live[live.length - 1];
  const savedAnswers = useMemo(() => saved.filter(item => item.kind === 'answer'), [saved]);
  const hasStreamAnswer = last?.kind === 'answer' && finalText === undefined && !savedAnswers.some(item => sameItem(item, last));
  const canonicalReplacesLast = last?.kind === 'answer' && finalText !== undefined
    && (last.text.startsWith(finalText) || finalText.startsWith(last.text));
  // Answer tokens replace only the tail object. Reuse the preceding items
  // and their disclosure/preview elements until an actual activity changes.
  const previous = useRef<RemoteTimelineItem[]>([]);
  const length = live.length - (hasStreamAnswer || canonicalReplacesLast ? 1 : 0);
  const prior = previous.current.length === length && previous.current.every((item, i) => item === live[i])
    ? previous.current : live.slice(0, length);
  useLayoutEffect(() => { previous.current = prior; }, [prior]);
  const activity = useMemo(() => activityRows(saved, prior, running, last?.id), [saved, prior, running, last?.id]);
  const rows = [...activity, <Fragment key="messages">{children}</Fragment>];
  if (hasStreamAnswer) rows.push(<TimelineAnswer key={last.id} item={last} streaming={running} />);
  return <div className="remote-run-timeline" data-testid={live.length ? 'remote-run-timeline' : undefined}>{rows}</div>;
}
