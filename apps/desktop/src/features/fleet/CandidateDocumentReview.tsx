import { useState } from 'react';
import { useTranslation } from '../../i18n';
import { createPreviewLabels, StructuredPreviewRenderer } from '../preview/StructuredPreview';
import { useFilePreview } from '../preview/filePreviewContext';
import type { CandidateDocument } from './fleetData';

export function CandidateDocumentReview({ document }: { document: CandidateDocument }) {
  const { t } = useTranslation();
  const { openWebLink } = useFilePreview();
  const [side, setSide] = useState<'before' | 'after'>(document.after ? 'after' : 'before');
  const view = document[side];
  return <section className="min-w-0 space-y-2 rounded-md border border-border bg-surface-0 p-2" aria-label={document.path}>
    <h4 className="break-all text-xs font-semibold">{document.path}</h4>
    {side === 'after' && !!document.citations?.length && <div className="space-y-1 text-xs">
      <h5 className="font-medium">{t('taskCenter.citations')}</h5>
      <ul className="max-h-32 overflow-y-auto">{document.citations.map(citation => <li key={citation.id} className="break-all">
        <code>{citation.id}</code>{' · '}<span className={citation.available ? 'text-success' : 'text-warning'}>
          {t(citation.available ? 'taskCenter.citationLinked' : 'taskCenter.citationUnavailable')}</span>
      </li>)}</ul>
    </div>}
    {(document.removed.length > 0 || document.added.length > 0) && <div className="max-h-36 overflow-auto font-mono text-[11px] leading-5">
      {document.removed.map((line, i) => <p key={'r' + i} className="whitespace-pre-wrap break-words text-danger">− {line}</p>)}
      {document.added.map((line, i) => <p key={'a' + i} className="whitespace-pre-wrap break-words text-success">+ {line}</p>)}
    </div>}
    {view && <><div className="flex gap-1">
      {(['before', 'after'] as const).map(key => <button key={key} type="button" disabled={!document[key]} aria-pressed={side === key} onClick={() => setSide(key)}
        className="rounded border border-border px-2 py-1 text-xs aria-pressed:border-accent aria-pressed:text-accent disabled:opacity-40">
        {t(key === 'before' ? 'taskCenter.original' : 'taskCenter.candidateVersion')}</button>)}
    </div>
    {document.thumbnails?.[side] && <figure className="space-y-1">
      <img src={document.thumbnails[side] ?? undefined} alt={document.path} className="max-h-40 max-w-full object-contain"/>
      <figcaption className="text-xs text-text-secondary">{t('taskCenter.packagePreview')}</figcaption>
    </figure>}
    <div className="max-h-72 overflow-auto text-xs"><StructuredPreviewRenderer preview={view} labels={createPreviewLabels(t)} onMouseUp={() => {}} onOpenWebLink={openWebLink}/></div></>}
    {document.partial && <p className="text-xs text-warning">{t('chat.reviewPartial')}</p>}
  </section>;
}
