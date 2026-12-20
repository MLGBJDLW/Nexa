import { useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { AlertTriangle, FolderOpen, MessageSquare, Search } from 'lucide-react';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import type { Source } from '../../types';
import type { SourceIndexHealth } from '../../types/ingest';
import { Button } from '../ui/Button';
import { NexaSelect } from '../ui/overlay';
import { IndexCoverage } from './IndexCoverage';

/** Document processing is optional. Already indexed passages are searchable immediately. */
export function KnowledgeLookup({ revision }: { revision: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [sources, setSources] = useState<Source[] | null>(null);
  const [health, setHealth] = useState<SourceIndexHealth[] | null>(null);
  const [scope, setScope] = useState('');
  const [query, setQuery] = useState('');
  const composing = useRef(false);
  const [retry, setRetry] = useState(0);
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    let active = true;
    setLoading(true);
    // Populate scope first. Counting embeddings can take longer on large libraries.
    const list = api.listSources().catch(() => null).then(rows => {
      if (active) setSources(Array.isArray(rows) ? rows : null);
    });
    const index = api.getSourceIndexHealth().catch(() => null).then(rows => {
      if (active) setHealth(Array.isArray(rows) ? rows : null);
    });
    void Promise.all([list, index]).then(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [revision, retry]);

  const totals = useMemo(() => {
    if (!sources || !health) return null;
    const indexed = new Map(health.map(item => [item.sourceId, item]));
    const selected = scope ? sources.filter(item => item.id === scope) : sources;
    const sum = { documents: 0, chunks: 0, keywords: 0, embeddings: 0, compiled: 0, failures: 0, stale: 0, partial: 0, parse: 0, warnings: 0 };
    for (const source of selected) {
      const row = indexed.get(source.id);
      if (!row) return null;
      sum.documents += row.documents;
      sum.chunks += row.chunks;
      sum.keywords += row.keywordChunks;
      sum.embeddings += row.embeddedChunks;
      sum.compiled += row.compiledDocuments;
      sum.failures += row.failedFiles;
      sum.stale += row.staleDocuments;
      sum.partial += row.partialDocuments;
      sum.parse += row.needsReparse;
      sum.warnings += row.parseWarnings;
    }
    return sum;
  }, [health, sources, scope]);
  const missing = !!scope && !sources?.some(source => source.id === scope);
  const unavailable = !sources || missing || (!!sources.length && !totals);
  const trimmed = query.trim();
  const sourceIds = scope ? [scope] : [];
  const disabled = missing || !sources?.length || totals?.documents === 0;

  return <section className="space-y-4 rounded-xl border border-border bg-surface-1 p-4" aria-busy={loading}>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h3 className="flex items-center gap-2 text-sm font-semibold text-text-primary">
        <FolderOpen size={16} className="text-accent"/>{t('search.subtitle')}
      </h3>
      <Button variant="ghost" size="sm" onClick={() => navigate('/sources')}>{t('search.viewSources')}</Button>
    </div>
    {sources?.length === 0 ? <p className="text-sm text-text-secondary">{t('sources.emptyDesc')}</p> :
      <form className="space-y-3" onSubmit={event => {
        event.preventDefault();
        if (!composing.current && !disabled && trimmed) navigate('/', { state: { query: trimmed, sourceIds } });
      }}>
        <input className="h-11 w-full rounded-lg border border-border bg-surface-0 px-3 text-sm text-text-primary outline-none placeholder:text-text-tertiary focus:border-accent"
          type="search" aria-label={t('knowledge.lookup')} placeholder={t('knowledge.lookup')} value={query}
          onCompositionStart={() => { composing.current = true; }}
          onCompositionEnd={() => { composing.current = false; }}
          onKeyDown={event => {
            if (event.key === 'Enter' && (event.nativeEvent.isComposing || event.keyCode === 229)) event.preventDefault();
          }}
          onChange={event => setQuery(event.target.value)}/>
        <div className="flex flex-wrap items-center gap-2">
          <NexaSelect aria-label={t('knowledge.sourceScope')} value={scope} disabled={!sources}
            className="h-9 min-w-0 max-w-full flex-[1_1_14rem] rounded-md border border-border bg-surface-0 px-2 text-xs"
            onChange={event => setScope(event.target.value)}>
            <option value="">{t('knowledge.allSources')}</option>
            {missing && <option disabled value={scope}>{t('knowledge.scopeMissing')}</option>}
            {sources?.map(source => <option key={source.id} value={source.id}>{source.rootPath}</option>)}
          </NexaSelect>
          <div className="ml-auto flex max-w-full flex-wrap gap-2">
            <Button type="submit" variant="secondary" icon={<Search size={14}/>} disabled={disabled || !trimmed}>{t('nav.search')}</Button>
            <Button type="button" icon={<MessageSquare size={14}/>} disabled={disabled || !trimmed}
              onClick={() => navigate('/chat', { state: { sourceIds, initialMessage: trimmed + '\n\n' + t('knowledge.answerWithEvidence') } })}>
              {t('knowledge.askAgent')}
            </Button>
          </div>
        </div>
      </form>}
    {!loading && unavailable ? <div role="alert" className="flex flex-wrap items-center gap-2 text-xs text-warning">
      <AlertTriangle size={14}/>{t(!sources ? 'sources.loadError' : missing ? 'knowledge.scopeMissing' : 'sources.indexStatusUnavailable')}
      <Button size="sm" variant="ghost" onClick={() => setRetry(attempt => attempt + 1)}>{t('common.retry')}</Button>
    </div> : totals && !missing && !!sources?.length ? <>
      <div className="grid gap-4 border-t border-border pt-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,12rem),1fr))]">
        <IndexCoverage label={t('sources.keywordReady')} count={totals.keywords} total={totals.chunks}/>
        <IndexCoverage label={t('sources.semanticReady')} count={totals.embeddings} total={totals.chunks}/>
        <IndexCoverage label={t('sources.knowledgeReady')} count={totals.compiled} total={totals.documents}/>
      </div>
      {!totals.documents && <p className="text-xs text-text-secondary">{t('search.kbEmptyDesc')}</p>}
      {!!(totals.failures || totals.stale || totals.partial || totals.parse || totals.warnings) &&
        <p className="flex flex-wrap items-center gap-2 text-xs text-warning">
          <AlertTriangle size={14}/>{t('sources.indexNeedsAttention', { stale:totals.stale, partial:totals.partial, parse:totals.parse, warnings:totals.warnings })}
          {!!totals.failures && <span>{t('sources.failedIndexedFiles', {count:totals.failures})}</span>}
        </p>}
    </> : loading && <p className="text-xs text-text-tertiary">{t('common.loading')}</p>}
  </section>;
}
