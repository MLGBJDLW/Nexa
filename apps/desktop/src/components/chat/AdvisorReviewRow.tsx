import { memo } from 'react';
import { ChevronDown, Clock3, GitFork, Loader2 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { advisorPending, type AdvisorReceipt } from '../../lib/streaming/taskTimeline';

const statusLabels = {
  queued: 'chat.taskRunQueued',
  running: 'chat.taskRunRunning',
  completed: 'chat.taskRunCompleted',
  failed: 'chat.taskRunFailed',
  timedOut: 'chat.taskRunTimedOut',
  cancelled: 'chat.taskRunCancelled',
  skipped: 'chat.advisorSkipped',
} as const;

// Advisor replies are untrusted text. Keep them out of Markdown, citations,
// speech and tool controls, even when the model returns links or HTML.
export const AdvisorReviewRow = memo(function AdvisorReviewRow({
  receipts, timeoutSecs, active, names, fleet = false,
}: {
  receipts: AdvisorReceipt[];
  timeoutSecs?: number;
  active: boolean;
  names?: string[];
  fleet?: boolean;
}) {
  const { t } = useTranslation();
  const completed = receipts.filter(row => row.status === 'completed').length;
  const pending = receipts.some(advisorPending);
  const partial = receipts.some(row => row.status === 'timedOut' || row.status === 'failed');
  return (
    <details open data-advisor-review data-testid={fleet ? 'team-review' : 'advisor-review'}
      className="group/review my-2 min-w-0 scroll-mt-20 rounded-xl border border-border/70 bg-surface-1/60 text-xs text-text-secondary">
      <summary className="flex min-h-10 cursor-pointer list-none flex-wrap items-center gap-x-2 gap-y-1 rounded-xl px-3 py-2 hover:bg-surface-2">
        {active && pending ? <Loader2 size={15} aria-hidden className="animate-spin text-accent motion-reduce:animate-none" />
          : <GitFork size={15} aria-hidden className="text-accent" />}
        <span className="font-medium text-text-primary">{!fleet && `${t('chat.subtasksLabel')} · `}{t('chat.advisorTab')}</span>
        <span>{t('chat.capabilityReadOnly')}</span>
        {active && pending && timeoutSecs && <span className="inline-flex items-center gap-1">
          <Clock3 size={12} aria-hidden />{t('chat.advisorWindow', { seconds: String(timeoutSecs) })}
        </span>}
        <span role="status" className="ml-auto tabular-nums">{completed}/{receipts.length} {t('chat.taskRunCompleted')}</span>
        <ChevronDown size={14} aria-hidden className="-rotate-90 group-open/review:rotate-0" />
      </summary>
      <ul className="divide-y divide-border/60 px-3">
        {receipts.map(row => {
          const { slot, status, tokens, summary } = row;
          const name = slot === 'architect' ? t('chat.architectRole') : slot === 'analyst' ? t('chat.analystRole')
            : slot === 'reviewer' ? t('chat.reviewerRole')
            : slot.startsWith('custom-') ? names?.[Number(slot.slice(7)) - 1] ?? `${t('chat.customAdvisor')} ${slot.slice(7)}`
            : `${t('chat.advisorTab')} ${slot.slice(8)}`;
          const label = !active && advisorPending(row) ? 'chat.subagentStatusUnverified' : statusLabels[status];
          const heading = <>
            <span className="font-medium text-text-primary [overflow-wrap:anywhere]">{name}</span>
            {(row.provider || row.model) && <bdi className="min-w-0 [overflow-wrap:anywhere]">{[row.provider, row.model].filter(Boolean).join(' · ')}</bdi>}
            <span className="ml-auto flex flex-wrap items-center gap-x-2">
              {tokens > 0 && <span>{t('chat.subtasksTokenBudget', { count: tokens.toLocaleString() })}</span>}
              <span className={status === 'completed' ? 'text-success' : status === 'timedOut' || status === 'failed' ? 'text-warning' : ''}>{t(label)}</span>
              {summary && <ChevronDown size={13} aria-hidden className="-rotate-90 group-open/opinion:rotate-0" />}
            </span>
          </>;
          return <li key={slot} data-advisor={slot} className="py-1">
            {summary ? <details className="group/opinion">
              <summary className="cursor-pointer list-none py-1.5">
                <span className="flex flex-wrap items-center gap-x-2 gap-y-1">{heading}</span>
                <span className="mt-1 block truncate group-open/opinion:hidden" aria-hidden>{summary}</span>
              </summary>
              <p dir="auto" className="mb-2 select-text whitespace-pre-wrap text-sm leading-relaxed text-text-primary [overflow-wrap:anywhere]">
                {summary}
                {row.truncated && <span className="block text-xs text-text-secondary">{t('chat.advisorExcerpt')}</span>}
              </p>
            </details> : <div className="flex flex-wrap items-center gap-x-2 gap-y-1 py-1.5">{heading}</div>}
          </li>;
        })}
      </ul>
      {active && !pending && partial && <p role="status" className="px-3 pb-3 pt-1">{t('chat.advisorContinue')}</p>}
    </details>
  );
});
