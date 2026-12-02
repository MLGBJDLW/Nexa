import { useState } from 'react';
import { Check, ChevronDown, FileDiff, FileText, GitBranch, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { type CandidateClient, candidateKey, desktopCandidates, type WorkerCandidate } from './fleetData';

export function CandidateCards({ candidates, client = desktopCandidates, onDecision }: {
  candidates: WorkerCandidate[];
  client?: CandidateClient;
  onDecision: () => void;
}) {
  return <div className="grid min-w-0 gap-2 [grid-template-columns:repeat(auto-fit,minmax(min(100%,16rem),1fr))]">
    {candidates.map(candidate => <CandidateCard key={candidateKey(candidate) + (candidate.privacyRevision ?? '')} candidate={candidate} client={client} onDecision={onDecision} />)}
  </div>;
}

function CandidateCard({ candidate, client, onDecision }: { candidate: WorkerCandidate; client: CandidateClient; onDecision: () => void }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [diff, setDiff] = useState<Awaited<ReturnType<CandidateClient['diff']>>>();
  const [error, setError] = useState('');
  const toggleDiff = async () => {
    setOpen(!open);
    if (open || diff || loadingDiff) return;
    setLoadingDiff(true);
    setError('');
    try { setDiff(await client.diff(candidate)); }
    catch (cause) { setError(String(cause)); }
    finally { setLoadingDiff(false); }
  };
  const decide = async (accept: boolean) => {
    if (busy || !client.decide) return;
    setBusy(true);
    setError('');
    try {
      await client.decide(candidate, accept);
      onDecision();
      window.dispatchEvent(new CustomEvent('nexa:workspace-changed', { detail: { conversationId: candidate.conversationId } }));
    } catch (cause) { setError(String(cause)); }
    finally { setBusy(false); }
  };
  const Icon = candidate.mode === 'git_worktree' ? GitBranch : FileText;
  const button = 'inline-flex min-h-8 items-center gap-1 rounded-md px-2 text-xs font-medium hover:bg-surface-2 disabled:opacity-50';
  return <article data-testid="fleet-candidate" className="min-w-0 space-y-2 rounded-lg border border-border bg-surface-1 p-3">
    <h3 className="flex items-start gap-2 break-words text-sm font-semibold"><Icon size={15} className="mt-0.5 shrink-0 text-accent"/>{candidate.label || t('taskCenter.candidates')}</h3>
    <pre className="max-h-32 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-5 text-text-secondary">{candidate.summary}</pre>
    <div className="flex flex-wrap items-center gap-1">
      {candidate.canPreview !== false && <button type="button" className={button} aria-expanded={open} onClick={() => void toggleDiff()}><FileDiff size={14}/>{t('taskCenter.changes')}<ChevronDown size={12}/></button>}
      {client.decide && <><button type="button" className={button + ' text-accent'} disabled={busy} onClick={() => void decide(true)}><Check size={14}/>{t(candidate.status === 'applying' ? 'taskCenter.resume' : 'taskCenter.applyCandidate')}</button>
      <button type="button" className={button + ' text-text-secondary'} disabled={busy || candidate.status === 'applying'} onClick={() => void decide(false)}><X size={14}/>{t('taskCenter.discardCandidate')}</button></>}
    </div>
    {open && candidate.canPreview !== false && <div className="min-w-0">
      {loadingDiff && <p role="status" className="text-xs">{t('common.loading')}</p>}
      {diff && <><pre className="max-h-72 overflow-auto rounded bg-surface-0 p-2 font-mono text-[11px] leading-5 select-text">{diff.text}</pre>
        {diff.truncated && <p className="mt-1 text-xs text-warning">{t('chat.reviewPartial')}</p>}</>}
    </div>}
    {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
  </article>;
}
