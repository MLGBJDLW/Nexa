import { useCallback, useEffect, useMemo, useState } from 'react';
import { Layers3 } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { workerNames, workerReceipt } from '../../lib/workerLabels';
import { CandidateCards } from '../fleet/CandidateCards';
import { type CandidateClient, useFleetRead, type WorkerCandidate } from '../fleet/fleetData';
import { MobileDialog } from './MobileChatShell';
import type { RemoteChatClient } from './remoteClient';
import '../fleet/fleet.css';

type Run = { id: string; conversationId: string; title: string; status: string; phase: string; workers: number; workerNames?: string[] };
type Binding = { conversationId: string; title: string };
type Props = {
  open: boolean;
  setOpen: (value: boolean) => void;
  controls?: import('react').ReactNode;
  client: RemoteChatClient;
  conversationId: string;
  revision: string;
  requests: { id: string; title: string }[];
  onChat: (id: string) => void;
};

export function MobileFleet(props: Props) {
  const [connected, setConnected] = useState(props.client.state.phase === 'connected');
  const [epoch, setEpoch] = useState(0);
  useEffect(() => {
    const off = props.client.subscribeConnection(state => {
      setConnected(state.phase === 'connected');
      if (state.phase !== 'connected') props.setOpen(false);
    });
    const stop = props.client.subscribe(event => {
      if (event.event === 'privacy:revoked' || event.event === 'connection:resync') { props.setOpen(false); setEpoch(value => value + 1); }
    });
    return () => { off(); stop(); };
  }, [props.client, props.setOpen]);
  return connected ? <MobileFleetContent key={epoch} {...props}/> : null;
}

function MobileFleetContent({ client, conversationId, revision, requests, onChat, open, setOpen, controls }: Props) {
  const { t } = useTranslation();
  const sharing = client.paired.device.capabilities?.includes('portable-workspace-v1') && client.paired.manifest.capabilities?.includes('portable-workspace-v1');
  const exchange = useCallback(<T,>(action: string, id?: string) => client.rpc<T>('workspace.exchange', { request: { action, conversationId, ...(id ? { id } : {}) } }), [client, conversationId]);
  const readRuns = useCallback(() => sharing ? exchange<Run[]>('fleetRuns') : client.rpc<Run[]>('chat.fleet', { conversationId }), [client, conversationId, exchange, sharing]);
  const hasSharedWorktrees = sharing && client.paired.manifest.capabilities?.includes('chat-fleet-worktrees-v1');
  const readBindings = useCallback(() => hasSharedWorktrees ? exchange<Binding[]>('fleetWorktrees') : Promise.resolve([]), [exchange, hasSharedWorktrees]);
  const candidates = useMemo<CandidateClient>(() => ({
    list: () => sharing ? exchange<WorkerCandidate[]>('fleetCandidates') : Promise.resolve([]),
    diff: candidate => exchange('fleetDiff', candidate.id),
  }), [exchange, sharing]);
  const runs = useFleetRead(readRuns, revision, false);
  const bindings = useFleetRead(readBindings, revision, false);
  const review = useFleetRead(candidates.list, revision, false);
  const waiting = (runs.value ?? []).filter(run => ['waiting_approval', 'awaiting_user_input', 'paused'].includes(run.status) || ['approval', 'awaiting_user_input', 'paused'].includes(run.phase));
  const active = (runs.value ?? []).filter(run => !waiting.includes(run));
  const count = new Set(active.map(run => run.conversationId)).size + active.reduce((sum, run) => sum + run.workers, 0);
  const waitingRuns = waiting.filter(run => run.conversationId !== conversationId || requests.length === 0);
  const pending = requests.length + waitingRuns.length + (review.value?.length ?? 0);
  const leases = bindings.value ?? [];
  if (count < 2 && !pending && !leases.length && !open) return null;
  const openRun = (run: Run) => { setOpen(false); onChat(run.conversationId); };
  return <>
    <button className="mobile-plan-chip mx-3 my-1 inline-flex w-fit items-center gap-2 self-end rounded-full border border-accent/30 bg-surface-1 px-3 py-2 text-xs font-semibold" data-testid="mobile-fleet-pill" aria-expanded={open} onClick={() => setOpen(true)}>
      <Layers3 size={15}/>{t('taskCenter.fleet')}<span>{count > 0 ? t('taskCenter.running') + ' ' + count : ''}{pending > 0 ? ' · ' + pending : ''}</span>
    </button>
    {open && <MobileDialog title={t('taskCenter.fleet')} onClose={() => setOpen(false)}>
      <div id="mobile-fleet" className="space-y-3 px-4 pb-4">
      {controls && <div className="flex flex-wrap items-center gap-3 py-2">{controls}</div>}
      {!count && !pending && !leases.length && !runs.error && <p className="mobile-section-hint">{t('taskCenter.emptyTitle')}</p>}
      {(runs.error || review.error || bindings.error) && <p role="alert" className="mobile-error">{runs.error || review.error || bindings.error}</p>}
      {(review.value?.length ?? 0) > 0 && <section className="space-y-2 py-2"><h3 className="font-semibold">{t('taskCenter.candidates')}</h3>
        <p className="mobile-section-hint">{t('taskCenter.desktopDecision')}</p>
        <CandidateCards candidates={review.value!} client={candidates} onDecision={review.refresh}/>
      </section>}
      {requests.length + waitingRuns.length > 0 && <section className="space-y-2 py-2"><h3 className="font-semibold">{t('taskCenter.waitingUser')}</h3>
        {requests.map(item => <button key={item.id} className="mobile-task-row" onClick={() => {
          setOpen(false);
          requestAnimationFrame(() => document.getElementById('attention-' + item.id)?.scrollIntoView({ block: 'center' }));
        }}>{item.title}</button>)}
        {waitingRuns.map(run => <button key={run.id} className="mobile-task-row" onClick={() => openRun(run)}>
          <span>{workerReceipt(run.title, t('chat.helperDefaultLabel'))}<small>{workerNames(run.workerNames)}</small></span>
        </button>)}
      </section>}
      {active.length > 0 && <section className="space-y-2 py-2"><h3 className="font-semibold">{t('taskCenter.running')}</h3>
        {active.map(run => <button key={run.id} className="mobile-task-row" onClick={() => openRun(run)}>
          <span><strong>{workerReceipt(run.title, t('chat.helperDefaultLabel'))}</strong>{run.workers > 0 && <small>{[t('chat.subtasksRunningCount', { count: String(run.workers) }), workerNames(run.workerNames)].filter(Boolean).join(' · ')}</small>}</span>
        </button>)}
      </section>}
      {leases.length > 0 && <section className="space-y-2 py-2"><h3 className="font-semibold">{t('chat.worktreeTitle')}</h3>
        {leases.map(lease => <button key={lease.conversationId} className="mobile-task-row" onClick={() => { setOpen(false); onChat(lease.conversationId); }}>{lease.title || t('chat.worktreeTitle')}</button>)}
      </section>}
      </div>
    </MobileDialog>}
  </>;
}
