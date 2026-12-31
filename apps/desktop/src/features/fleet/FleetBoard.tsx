import { Link } from 'react-router';
import { Activity, ClipboardCheck, MessageCircleQuestion } from 'lucide-react';
import { useCallback, type ReactNode } from 'react';
import { useTranslation } from '../../i18n';
import { workerNames, workerReceipt } from '../../lib/workerLabels';
import { useAttentionInbox } from '../../lib/useAttentionInbox';
import type { AttentionItem } from '../../lib/attentionInbox';
import type { AgentTaskRunListItem } from '../../types/conversation';
import { CandidateCards } from './CandidateCards';
import { desktopCandidates, loadFleetRuns, undecided, useFleetRead } from './fleetData';

export function FleetLane({ title, icon, count, children }: { title: string; icon: ReactNode; count: number; children: ReactNode }) {
  return <section className="min-w-0 space-y-2" aria-label={title}>
    <h2 className="flex items-center gap-2 text-sm font-semibold text-text-primary">
      <span className="text-accent">{icon}</span>{title}<span className="ml-auto text-xs font-normal tabular-nums text-text-tertiary">{count}</span>
    </h2>
    {children}
  </section>;
}

export function AttentionRows({ items, onOpen }: { items: readonly AttentionItem[]; onOpen?: () => void }) {
  return items.map(item => <Link key={item.id} onClick={onOpen} to={'/chat/' + encodeURIComponent(item.conversationId)}
    className="block min-w-0 rounded-lg border border-warning/30 bg-warning/5 px-3 py-2 hover:border-warning/60">
    <span className="block break-words text-sm font-medium text-text-primary">{item.title}</span>
    {item.description && <span className="mt-1 line-clamp-2 break-words text-xs text-text-secondary">{item.description}</span>}
  </Link>);
}

function RunRows({ runs }: { runs: AgentTaskRunListItem[] }) {
  const { t } = useTranslation();
  return runs.map(({ run, projectName, conversationTitle, subtaskRunning, workerNames: names }) => <Link key={run.id}
    to={'/tasks?runId=' + encodeURIComponent(run.id)} className="block space-y-1 rounded-lg border border-border bg-surface-1 p-3 hover:border-accent/45">
    <p className="break-words text-sm font-semibold">{workerReceipt(run.title || conversationTitle || t('remote.conversation'), t('chat.helperDefaultLabel'))}</p>
    <p className="break-words text-xs text-text-secondary">{[projectName, run.model].filter(Boolean).join(' · ')}</p>
    {subtaskRunning > 0 && <p className="break-words text-xs text-accent">{[t('chat.subtasksRunningCount', { count: String(subtaskRunning) }), workerNames(names)].filter(Boolean).join(' · ')}</p>}
  </Link>);
}

export function FleetBoard({ revision }: { revision: string }) {
  const { t } = useTranslation();
  const read = useCallback(async () => {
    const [active, attention] = await Promise.all([loadFleetRuns('active'), loadFleetRuns('attention')]);
    return { active, attention };
  }, []);
  const runs = useFleetRead(read, revision);
  const candidates = useFleetRead(desktopCandidates.list, revision);
  const inbox = useAttentionInbox();
  const review = (candidates.value ?? []).filter(undecided);
  const active = runs.value?.active ?? [];
  const waiting = (runs.value?.attention ?? []).filter(({ run }) => !inbox.some(item =>
    item.runId ? item.runId === run.id : item.conversationId === run.conversationId));
  const empty = <p className="rounded-lg border border-dashed border-border px-3 py-5 text-xs text-text-tertiary">{t('taskCenter.fleetEmpty')}</p>;
  return <main data-testid="fleet-board" className="min-h-0 flex-1 overflow-y-auto p-4">
    {(runs.error || candidates.error) && <p role="alert" className="mb-3 break-words text-xs text-danger">{[runs.error, candidates.error].filter(Boolean).join(' · ')}</p>}
    <div className="grid gap-5 lg:grid-cols-3">
      <FleetLane title={t('taskCenter.running')} icon={<Activity size={15}/>} count={active.length}>
        <RunRows runs={active}/>{runs.value && active.length === 0 && empty}
      </FleetLane>
      <FleetLane title={t('taskCenter.waitingUser')} icon={<MessageCircleQuestion size={15}/>} count={waiting.length + inbox.length}>
        <AttentionRows items={inbox}/><RunRows runs={waiting}/>{runs.value && waiting.length + inbox.length === 0 && empty}
      </FleetLane>
      <FleetLane title={t('taskCenter.candidates')} icon={<ClipboardCheck size={15}/>} count={review.length}>
        <CandidateCards candidates={review} onDecision={candidates.refresh}/>{candidates.value && review.length === 0 && empty}
      </FleetLane>
    </div>
  </main>;
}
