import { useEffect, useState } from 'react';
import { AlertTriangle, LocateFixed, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import { useTranslation } from '../../i18n';
import * as api from '../../lib/api';
import { formatUserError } from '../../lib/userError';
import type { Source, ScanError } from '../../types';
import type { SourceIndexHealth } from '../../types/ingest';
import { IndexCoverage } from '../knowledge/IndexCoverage';
import { WindowedRows } from '../WindowedRows';
import { Button } from '../ui/Button';

export function SourceCoverage({ health }: { health: SourceIndexHealth }) {
  const { t } = useTranslation();
  return (
    <div data-testid={`source-health-${health.sourceId}`} className="space-y-2">
      <div className="grid grid-cols-1 gap-2 @md:grid-cols-3 @md:gap-5">
        <IndexCoverage label={t('sources.keywordReady')} count={health.keywordChunks} total={health.chunks} />
        <IndexCoverage label={t('sources.semanticReady')} count={health.embeddedChunks} total={health.chunks} />
        <IndexCoverage label={t('sources.knowledgeReady')} count={health.compiledDocuments} total={health.documents} />
      </div>
      {health.documents === 0 && <p className="text-xs text-text-tertiary">{t('sources.scanHint')}</p>}
      {health.staleDocuments + health.partialDocuments + health.needsReparse + health.parseWarnings > 0 &&
        <p className="text-xs text-warning">{t('sources.indexNeedsAttention', {
          stale: health.staleDocuments, partial: health.partialDocuments, parse: health.needsReparse, warnings: health.parseWarnings,
        })}</p>}
    </div>
  );
}

const errorKey = (item: ScanError) => item.path;

export function SourceDetails({ source, revision, lastScan, onChanged }: {
  source: Source;
  revision: number;
  lastScan?: number;
  onChanged: () => void;
}) {
  const { t, locale } = useTranslation();
  const [failures, setFailures] = useState<ScanError[] | null>(null);
  const [error, setError] = useState('');
  const [reload, setReload] = useState(0);
  const [clearing, setClearing] = useState<string | null>(null);

  // The aggregate health query already gives the count. Fetch paths only
  // for the source whose diagnostics the user has opened.
  useEffect(() => {
    let current = true;
    setError('');
    queueMicrotask(() => {
      if (!current) return;
      api.getScanErrors(source.id).then(result => {
        if (current) setFailures(result ?? []);
      }).catch(reason => {
        if (current) setError(formatUserError(t('sources.scanErrors'), reason));
      });
    });
    return () => { current = false; };
  }, [source.id, revision, reload, t]);

  async function clear(path?: string) {
    setClearing(path ?? '');
    try {
      if (path) await api.clearScanError(source.id, path);
      else await api.clearScanErrors(source.id);
      setFailures(old => path ? (old ?? []).filter(item => item.path !== path) : []);
      toast.success(t(path ? 'sources.scanErrorCleared' : 'sources.scanErrorsCleared'));
      onChanged();
    } catch (reason) {
      toast.error(formatUserError(t('sources.scanErrorsClearError'), reason));
    } finally {
      setClearing(null);
    }
  }

  return (
    <div className="space-y-4 p-4 text-xs text-text-secondary">
      {lastScan != null && <p>{t('sources.lastScanFiles', { count: lastScan })}</p>}
      {error && <div role="alert" className="flex flex-wrap items-center gap-2 break-all text-warning">
        {error}<Button variant="secondary" size="sm" onClick={() => setReload(n => n + 1)}>{t('common.retry')}</Button>
      </div>}
      {!error && !failures && <p>{t('common.loading')}</p>}
      {failures && failures.length > 0 && (
        <div>
          <div className="mb-1 flex flex-wrap items-center gap-2">
            <h4 className="flex items-center gap-1.5 font-medium text-warning">
              <AlertTriangle size={14} />{t('sources.scanErrorsBadge', { count: failures.length })}
            </h4>
            <Button className="ml-auto" size="sm" variant="danger" disabled={clearing !== null}
              loading={clearing === ''} icon={<Trash2 size={13} />} onClick={() => void clear()}>
              {t('sources.clearScanErrors')}
            </Button>
          </div>
          <p className="mb-2">{t('sources.scanErrorsDescription')}</p>
          <div className="max-h-[40vh] overflow-auto overscroll-contain">
            <WindowedRows rows={failures} estimate={92} rowKey={errorKey}>
              {failure => (
                <div className="flex items-start gap-2 border-t border-border py-2">
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="break-all font-mono text-text-primary">{failure.path}</p>
                    <p className="whitespace-pre-wrap break-words">{failure.errorMessage}</p>
                    <p className="text-[11px] text-text-tertiary">
                      {t('sources.scanErrorCount', { count: failure.errorCount })} · {t('sources.scanErrorLastFailed', {
                        time: new Date(failure.lastFailedAt).toLocaleString(locale),
                      })}
                    </p>
                  </div>
                  <div className="flex flex-wrap">
                    <Button size="sm" variant="ghost" iconOnly title={t('sources.showInFolder')} aria-label={t('sources.showInFolder')}
                      icon={<LocateFixed size={14} />} onClick={() => void api.showInFileExplorer(failure.path)
                        .catch(reason => toast.error(formatUserError(t('sources.showInFolder'), reason)))} />
                    <Button size="sm" variant="ghost" iconOnly title={t('sources.clearScanError')} aria-label={t('sources.clearScanError')}
                      disabled={clearing !== null} loading={clearing === failure.path}
                      icon={<Trash2 size={14} />} onClick={() => void clear(failure.path)} />
                  </div>
                </div>
              )}
            </WindowedRows>
          </div>
        </div>
      )}
      <dl className="grid gap-3">
        {([
          [t('sources.addModal.includeGlobs'), source.includeGlobs.join(', ') || '**/*'],
          [t('sources.addModal.excludeGlobs'), source.excludeGlobs.join(', ') || t('common.none')],
          [t('sources.addedAt'), new Date(source.createdAt).toLocaleString(locale)],
        ] as const).map(([label, value]) => (
          <div key={label}><dt className="mb-1 text-text-tertiary">{label}</dt>
            <dd className="break-all font-mono text-text-primary">{value}</dd></div>
        ))}
      </dl>
    </div>
  );
}
