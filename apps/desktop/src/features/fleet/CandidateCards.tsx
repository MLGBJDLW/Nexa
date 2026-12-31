import { lazy, Suspense, useId, useRef, useState } from 'react';
import { Link, useInRouterContext } from 'react-router';
import { Check, ChevronDown, FileDiff, FileText, GitBranch, Trophy, X } from 'lucide-react';
import { useTranslation } from '../../i18n';
import { distinctWorkerLabels, workerText } from '../../lib/workerLabels';
import { type CandidateClient, candidateKey, desktopCandidates, undecided, type WorkerCandidate } from './fleetData';
const CandidateDocumentReview = lazy(() => import('./CandidateDocumentReview').then(module => ({ default: module.CandidateDocumentReview })));

export function CandidateCards({ candidates, client = desktopCandidates, onDecision }: {
  candidates: WorkerCandidate[];
  client?: CandidateClient;
  onDecision: () => void;
}) {
  const { t } = useTranslation();
  const titles = distinctWorkerLabels(candidates.map(row => workerText(row.label) || t('taskCenter.candidates')));
  const pending = new Map(candidates.flatMap((row, i) => undecided(row) ? [[candidateKey(row), titles[i]] as const] : []));
  return <div className="grid min-w-0 grid-cols-1 items-start gap-2 md:[grid-template-columns:repeat(auto-fit,minmax(min(100%,10rem),1fr))]">
    {candidates.map((candidate, i) => {
      const prerequisites = (candidate.prerequisiteIds ?? []).flatMap(id => {
        const label = pending.get(candidateKey({ conversationId: candidate.conversationId, id }));
        return label ? [label] : [];
      });
      return <CandidateCard key={candidateKey(candidate) + (candidate.privacyRevision ?? '')} candidate={candidate} title={titles[i]} prerequisites={prerequisites} client={client} onDecision={onDecision}/>;
    })}
  </div>;
}

function CandidateCard({ candidate, title, prerequisites, client, onDecision }: { candidate: WorkerCandidate; title: string; prerequisites: string[]; client: CandidateClient; onDecision: () => void }) {
  const { t, locale } = useTranslation();
  const canNavigate = useInRouterContext();
  const blockerDescription = useId();
  const review = candidate.review;
  const latestGate = new Map<string, string>();
  for (const check of review?.checks ?? []) {
    for (const gate of check.gates ?? []) latestGate.set(gate, check.status);
  }
  const unmet = (review?.requiredChecks ?? []).filter(gate => latestGate.get(gate) !== 'completed');
  const blocked = prerequisites.length > 0 || unmet.length > 0;
  const duration = (ms: number) => Intl.NumberFormat(locale, { style: 'unit', unit: 'second', maximumFractionDigits: 2 }).format(ms / 1000);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [decided, setDecided] = useState(false);
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [diff, setDiff] = useState<Awaited<ReturnType<CandidateClient['diff']>>>();
  const [error, setError] = useState('');
  const diffRequest = useRef(0);
  const toggleDiff = async () => {
    const request = ++diffRequest.current;
    setOpen(!open);
    setLoadingDiff(!open);
    setDiff(undefined);
    setError('');
    if (open) return;
    try {
      const result = await client.diff(candidate);
      if (request === diffRequest.current) setDiff(result);
    } catch (cause) {
      if (request === diffRequest.current) setError(String(cause));
    } finally {
      if (request === diffRequest.current) setLoadingDiff(false);
    }
  };
  const decide = async (accept: boolean) => {
    if (busy || decided || !client.decide || (accept && blocked)) return;
    setBusy(true);
    setError('');
    try {
      await client.decide(candidate, accept);
      setDecided(true);
      onDecision();
      window.dispatchEvent(new CustomEvent('nexa:workspace-changed', { detail: { conversationId: candidate.conversationId } }));
    } catch (cause) { setError(String(cause)); }
    finally { setBusy(false); }
  };
  const Icon = candidate.mode === 'git_worktree' ? GitBranch : FileText;
  const button = 'inline-flex min-h-8 items-center gap-1 rounded-md px-2 text-xs font-medium hover:bg-surface-2 disabled:opacity-50';
  return <article aria-label={title} data-testid="fleet-candidate" className={'min-w-0 space-y-2 rounded-lg border border-border bg-surface-1 p-3' + (open ? ' md:col-span-full' : '')}>
    <h3 className="flex items-start gap-2 break-words text-sm font-semibold"><Icon size={15} className="mt-0.5 shrink-0 text-accent"/>{title}</h3>
    {canNavigate && candidate.conversationTitle && <Link className="block truncate text-xs text-accent hover:underline" to={'/chat/' + encodeURIComponent(candidate.conversationId)}>{candidate.conversationTitle}</Link>}
    {review && <div className="space-y-2 text-xs">
      <div className="flex flex-wrap gap-x-3 gap-y-1 text-text-secondary">
        <span>{t('evidence.duration')} {duration(review.durationMs)}</span>
        {review.totalTokens != null && <span>{t('usage.tokens')} {review.totalTokens.toLocaleString(locale)}</span>}
        {review.estimatedCostMicros != null && <span>{t('usage.estimatedCost')} {review.currency} {(review.estimatedCostMicros / 1_000_000).toLocaleString(locale, {maximumFractionDigits: 6})}</span>}
      </div>
      {review.checks.length > 0 && <ul className="space-y-1 border-l-2 border-border pl-2">{review.checks.map((check, index) => <li key={index} className="break-words">
        <code>{check.gates?.length ? check.gates.join(' + ') : check.tool}</code> · {check.status}{check.durationMs != null && ' · ' + duration(check.durationMs)}
        {check.detail && <p className="break-words text-text-secondary">{check.detail}</p>}
      </li>)}</ul>}
      {review.winner === true && <p className="flex items-center gap-1.5 font-medium text-accent"><Trophy size={14}/>{t('taskCenter.judgeWinner')}</p>}
      {review.winner === false && <p className="text-text-secondary">{t('taskCenter.judgeAlternate')}</p>}
      {review.verdict && <p className="break-words font-medium">{review.verdict}</p>}
      {review.rationale && <p className="whitespace-pre-line break-words text-text-secondary">{review.rationale}</p>}
    </div>}
    <pre className="max-h-32 overflow-auto whitespace-pre-wrap break-all text-[11px] leading-5 text-text-secondary">{candidate.summary}</pre>
    {client.decide && blocked && <div id={blockerDescription} className="space-y-1 break-words text-xs text-warning">
      {prerequisites.length > 0 && <div><p>{t('taskCenter.prerequisitesFirst')}</p><ul className="list-disc ps-4">{prerequisites.map((label, i) => <li key={i}>{label}</li>)}</ul></div>}
      {unmet.length > 0 && <div><p>{t('taskCenter.unmetChecks')}</p><ul className="list-disc ps-4">{unmet.map(gate => {
        const status = latestGate.get(gate);
        const label = !status ? t('taskCenter.gateMissing') : status === 'stale' ? t('taskCenter.gateStale') : status === 'failed' ? t('taskCenter.gateFailed') : status;
        return <li key={gate}>{gate} · {label}</li>;
      })}</ul></div>}
    </div>}
    <div className="flex flex-wrap items-center gap-1">
      {canNavigate && client === desktopCandidates && candidate.mode === 'artifact_staging' && candidate.status === 'applying' && candidate.hasBackup &&
        <Link className={button + ' text-accent'} to={'/chat/' + encodeURIComponent(candidate.conversationId)} state={{ pendingChatAction: 'documentHistory' }}>{t('chat.reviewDocumentBackups')}</Link>}
      {candidate.canPreview !== false && <button type="button" className={button} aria-expanded={open} onClick={() => void toggleDiff()}><FileDiff size={14}/>{t('taskCenter.changes')}<ChevronDown size={12}/></button>}
      {client.decide && <><button type="button" className={button + ' text-accent'} aria-describedby={blocked ? blockerDescription : undefined} disabled={busy || decided || blocked} onClick={() => void decide(true)}><Check size={14}/>{t(candidate.status === 'applying' ? 'taskCenter.resume' : 'taskCenter.applyCandidate')}</button>
      <button type="button" className={button + ' text-text-secondary'} disabled={busy || decided || candidate.status === 'applying'} onClick={() => void decide(false)}><X size={14}/>{t('taskCenter.discardCandidate')}</button></>}
    </div>
    {open && candidate.canPreview !== false && <div className="min-w-0">
      {loadingDiff && <p role="status" className="text-xs">{t('common.loading')}</p>}
      {diff && <div className="space-y-2">
        {diff.documents && <Suspense fallback={<p className="text-xs" role="status">{t('common.loading')}</p>}>
          {diff.documents.items.map(doc => <CandidateDocumentReview key={doc.path} document={doc}/>)}
        </Suspense>}
        <pre className="max-h-72 overflow-auto rounded bg-surface-0 p-2 font-mono text-[11px] leading-5 select-text">{diff.text}</pre>
        {(diff.truncated || diff.documents?.partial) && <p className="mt-1 text-xs text-warning">{t('chat.reviewPartial')}</p>}
      </div>}
    </div>}
    {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
  </article>;
}
