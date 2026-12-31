import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, type ReactNode } from 'react';
import { ChatWorkspaceDock, useNarrowDock } from './ChatWorkspaceDock';
import { Link } from 'react-router';
import { invoke } from '@tauri-apps/api/core';
import { Activity, ArrowUpRight, ClipboardCheck, GitBranch, Globe, Layers3, MessageCircleQuestion } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { workerNames, workerReceipt } from '../../lib/workerLabels';
import { useAttentionInbox } from '../../lib/useAttentionInbox';
import { runAppCommand } from '../../lib/appCommands';
import type { Conversation } from '../../types/conversation';
import { CandidateCards } from './CandidateCards';
import { AttentionRows, FleetLane } from './FleetBoard';
import { candidateKey, desktopCandidates, loadFleetRuns, undecided, useFleetRead } from './fleetData';
import './fleet.css';

export interface ChatFleetContext {
  projectId?: string | null;
  host: HTMLElement | null;
  open: boolean;
  setOpen: (open: boolean) => void;
  conversations: Conversation[];
  running: ReadonlySet<string>;
  onBrowser: () => void;
  readOnly?: boolean;
  otherDock?: 'capsule' | 'browser' | null;
}

const presented = new Set<string>();

function useFleetPresentation(keys: string, narrow: boolean, open: boolean, setOpen: (value: boolean) => void) {
  const firstSeen = useRef(new Map<string, number>());
  useEffect(() => {
    const now = Date.now();
    const events: [string, number][] = JSON.parse(keys);
    const ids = new Set(events.map(([id]) => id));
    for (const id of firstSeen.current.keys()) if (!ids.has(id)) firstSeen.current.delete(id);
    let next = Infinity;
    for (const [id, delay] of events) {
      const seen = firstSeen.current.get(id) ?? now;
      firstSeen.current.set(id, seen);
      if (open) presented.add(id);
      if (!presented.has(id)) next = Math.min(next, seen + delay);
    }
    if (narrow || open || !Number.isFinite(next)) return;
    const timer = window.setTimeout(() => {
      for (const [id, delay] of events) {
        if ((firstSeen.current.get(id) ?? now) + delay <= Date.now()) presented.add(id);
      }
      setOpen(true);
    }, Math.max(0, next - now));
    return () => clearTimeout(timer);
  }, [keys, narrow, open, setOpen]);
}

export function ChatFleet({ context, conversationId, consulting, liveWorkers, streaming, isolated, revision, renderCapsule, children }: {
  context: ChatFleetContext;
  consulting?: boolean;
  conversationId: string;
  liveWorkers: string[];
  streaming: boolean;
  isolated: boolean;
  revision: string;
  renderCapsule: (openFleet?: () => void, expanded?: boolean) => ReactNode;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const { conversations, host, open, running, setOpen } = context;
  const projectId = context.projectId ?? conversations.find(chat => chat.id === conversationId)?.projectId;
  const projectChats = useMemo(() => new Map(conversations.filter(chat =>
    chat.id === conversationId || (projectId && chat.projectId === projectId)).map(chat => [chat.id, chat])), [projectId, conversationId, conversations]);
  const readCandidates = useCallback(() => desktopCandidates.list(projectId ? undefined : conversationId, projectId), [projectId, conversationId]);
  const active = open || streaming || liveWorkers.length > 0 || [...running].some(id => projectChats.has(id));
  const pollMs = active ? 10_000 : 30_000;
  const records = useFleetRead(readCandidates, revision, true, pollMs);
  const readActive = useCallback(async () => {
    const [active, waiting] = await Promise.all([loadFleetRuns('active', projectId), loadFleetRuns('attention', projectId)]);
    return { active, waiting };
  }, [projectId]);
  const activeRuns = useFleetRead(projectId ? readActive : null, revision, true, pollMs);
  const readWorktree = useCallback(async () => {
    if (projectId) return (await invoke<{conversationId: string; title: string; branch: string}[]>('list_project_worktree_bindings_cmd', {projectId})) ?? [];
    const current = await invoke<{status: string; branch: string} | null>('get_chat_worktree_cmd', { conversationId });
    return current && current.status !== 'archived' ? [{conversationId, title:'', branch: current.branch}] : [];
  }, [projectId, conversationId]);
  const worktree = useFleetRead(readWorktree, undefined, true, pollMs);
  const leases = worktree.value ?? [];
  const runChats = new Map([...running].filter(id => id === conversationId || projectChats.has(id)).map(id => [id, projectChats.get(id)?.title || id]));
  const workerCounts = new Map<string, number>();
  for (const { run, conversationTitle, subtaskRunning, workerNames: names } of activeRuns.value?.active ?? []) {
    const workers = run.conversationId === conversationId ? '' : workerNames(names);
    runChats.set(run.conversationId, [conversationTitle || run.title, workers].filter(Boolean).join(' · '));
    workerCounts.set(run.conversationId, (workerCounts.get(run.conversationId) ?? 0) + subtaskRunning);
  }
  workerCounts.set(conversationId, Math.max(liveWorkers.length, workerCounts.get(conversationId) ?? 0));
  const runningCount = runChats.size + [...workerCounts.values()].reduce((sum, count) => sum + count, 0);
  const waitingChats = new Set(activeRuns.value?.waiting.map(item => item.run.conversationId));
  const inProject = (id: string) => id === conversationId || projectChats.has(id) || runChats.has(id) || waitingChats.has(id);
  const candidates = (records.value ?? []).filter(undecided);
  const attention = useAttentionInbox().filter(item => inProject(item.conversationId));
  const narrow = useNarrowDock();
  const events = JSON.stringify([
    ...(streaming ? liveWorkers.map(id => [`worker:${conversationId}:${id}`, 0]) : []),
    ...candidates.filter(candidate => candidate.status === 'ready').map(candidate => ['candidate:' + candidateKey(candidate), 0]),
    ...attention.map(item => [item.conversationId + ':' + item.id, 3000]),
  ]);
  const manual = useRef(true);
  const present = useCallback((value: boolean) => { manual.current = false; setOpen(value); }, [setOpen]);
  useFleetPresentation(events, narrow || !!context.otherDock, open, present);
  const visible = consulting || liveWorkers.length > 0 || runningCount >= 2 || isolated || leases.length > 0 || candidates.length > 0 || attention.length > 0;
  // The dock is portalled into the same corner. Keep the original board mounted
  // for focus and local expansion state, but never paint two capsules there.
  const covered = !!host && (open || context.otherDock === 'capsule');
  const trigger = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    // The dock unmounts before React unhides the trigger, so returning focus
    // from the dock's own cleanup can be too early.
    if (covered || !trigger.current) return;
    if (trigger.current.isConnected && document.activeElement === document.body) {
      trigger.current.focus({ preventScroll: true });
    }
    trigger.current = null;
  }, [covered]);
  const close = () => { manual.current = true; setOpen(false); };
  const toggle = () => {
    manual.current = true;
    if (!open && document.activeElement instanceof HTMLElement) trigger.current = document.activeElement;
    setOpen(!open);
  };
  const placeCapsule = (node: ReactNode) => <div className={covered ? 'hidden' : 'contents'}>{node}</div>;
  if (!visible && !open) return placeCapsule(renderCapsule());
  const pill = placeCapsule(renderCapsule(toggle, open) ?? <button type="button" data-testid="fleet-pill" data-theme-surface="overlay" aria-controls="chat-fleet" aria-expanded={open}
    onClick={toggle} className="absolute right-3 top-14 z-20 flex max-w-[calc(100%-1.5rem)] items-center gap-2 rounded-full border border-accent/30 bg-surface-1 px-3 py-2 text-xs font-semibold shadow-sm hover:bg-surface-2">
    <Layers3 size={15} className="text-accent"/>{t('taskCenter.fleet')}
    {runningCount > 0 && <span className="text-text-secondary">{t('taskCenter.running')} {runningCount}</span>}
    {candidates.length + attention.length > 0 && <span className="rounded-full bg-accent/10 px-1.5 text-accent">{candidates.length + attention.length}</span>}
  </button>);
  if (!open || !host) return pill;
  const content = <div id="chat-fleet" data-testid="fleet-content" className="min-w-0 space-y-5 p-4">
    {children}
    <nav className="flex flex-wrap gap-2 text-xs text-accent">
      <Link className="inline-flex min-h-8 items-center gap-1" to="/tasks?view=fleet"><ArrowUpRight size={14}/>{t('taskCenter.fullBoard')}</Link>
      <button className="inline-flex min-h-8 items-center gap-1" onClick={context.onBrowser}><Globe size={14}/>{t('shortcuts.toggleBrowser')}</button>
      {!context.readOnly && <button className="inline-flex min-h-8 items-center gap-1" onClick={() => runAppCommand('chat.orchestrator')}><Layers3 size={14}/>{t('workflows.orchestrator')}</button>}
      {!context.readOnly && <button className="inline-flex min-h-8 items-center gap-1" onClick={() => { close(); runAppCommand('chat.review'); }}><GitBranch size={14}/>{t('chat.reviewTitle')}</button>}
    </nav>
    {records.error && <p role="alert" className="break-words text-xs text-danger">{records.error}</p>}
    {candidates.length > 0 && <FleetLane title={t('taskCenter.candidates')} icon={<ClipboardCheck size={15}/>} count={candidates.length}>
      <CandidateCards candidates={candidates} onDecision={records.refresh}/>
    </FleetLane>}
    {attention.length > 0 && <FleetLane title={t('taskCenter.waitingUser')} icon={<MessageCircleQuestion size={15}/>} count={attention.length}>
      <AttentionRows items={attention} onOpen={close}/>
    </FleetLane>}
    {runChats.size > 0 && <FleetLane title={t('taskCenter.running')} icon={<Activity size={15}/>} count={runningCount}>
      {[...runChats].map(([id, title]) => <Link key={id} to={'/chat/' + encodeURIComponent(id)} onClick={close}
        className="block truncate rounded-lg border border-border px-3 py-2 text-sm hover:bg-surface-2">{workerReceipt(title, t('chat.helperDefaultLabel'))}</Link>)}
    </FleetLane>}
    {leases.length > 0 && <FleetLane title={t('chat.worktreeTitle')} icon={<GitBranch size={15}/>} count={leases.length}>
      {leases.map(lease => lease.conversationId === conversationId
        ? <button key={lease.conversationId} className="block break-all text-xs text-accent" onClick={() => { runAppCommand('chat.worktree'); }}>{lease.title || t('chat.worktreeTitle')} · {lease.branch}</button>
        : <Link key={lease.conversationId} className="block break-all text-xs text-accent" onClick={close} to={'/chat/' + encodeURIComponent(lease.conversationId)}>{lease.title} · {lease.branch}</Link>)}
    </FleetLane>}
  </div>;
  return <>{pill}<ChatWorkspaceDock focusOnOpen={manual.current} host={host} title={t('taskCenter.fleet')} onClose={close}>{content}</ChatWorkspaceDock></>;
}
