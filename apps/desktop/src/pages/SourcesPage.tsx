import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';
import {
  AlertTriangle, ArrowUp, BotMessageSquare, Cpu, Eye, EyeOff, Folder, FolderOpen,
  FolderPlus, FolderSearch, Info, Pencil, Plus, RefreshCw, ScanSearch, Search, Trash2,
} from 'lucide-react';
import { toast } from 'sonner';
import { listen } from '@tauri-apps/api/event';
import * as api from '../lib/api';
import type { Source, IngestResult } from '../types';
import type { KnowledgeJob, SourceIndexHealth } from '../types/ingest';
import { useProgress, progressStore } from '../lib/progressStore';
import { useTranslation } from '../i18n';
import { Button } from '../components/ui/Button';
import { TabButton, TabStrip } from '../components/ui/TabStrip';
import { ConfirmDialog } from '../components/ui/ConfirmDialog';
import { CardSkeleton } from '../components/ui/Skeleton';
import { EmptyState } from '../components/ui/EmptyState';
import { WindowedRows } from '../components/WindowedRows';
import { VideoProcessingProgress } from '../components/media/VideoProcessingProgress';
import { SourceFileTree } from '../components/sources/SourceFileTree';
import { SourceEditor } from '../components/sources/SourceEditor';
import { SourceCoverage, SourceDetails } from '../components/sources/SourceDetails';
import { EmbeddingTiming } from '../components/sources/EmbeddingTiming';
import { undoableAction } from '../lib/undoToast';
import { formatUserError } from '../lib/userError';
import { sourceMayIncludeMedia } from '../lib/mediaSourceScope';

type BatchAction = 'scanAll' | 'rebuildEmbeddings';
type Action = BatchAction | 'scan' | 'embed';
const INDEX_JOB_KINDS = new Set(['scan', 'embed', 'scan-all', 'rebuild-embeddings']);
const sourceKey = (source: Source) => source.id;
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() || path;

function AskSource({ source, empty }: { source: Source; empty: boolean }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [question, setQuestion] = useState('');
  const prompt = t('sources.askFolder', { name: folderName(source.rootPath) });
  const state = { sourceIds: [source.id] };
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-2">
      <form className="flex h-10 min-w-0 flex-[1_1_14rem] items-center gap-2 rounded-lg border border-border bg-surface-0 pl-3 pr-1 focus-within:border-accent"
        onSubmit={event => {
          event.preventDefault();
          if (!empty && question.trim()) navigate('/chat', { state: {
            ...state, initialMessage: question.trim() + '\n\n' + t('knowledge.answerWithEvidence'),
          } });
        }}>
        <BotMessageSquare size={16} className="shrink-0 text-accent" />
        <input className="min-w-0 flex-1 truncate bg-transparent text-sm text-text-primary outline-none placeholder:text-text-tertiary"
          placeholder={prompt} aria-label={prompt} value={question} onChange={event => setQuestion(event.target.value)} />
        <Button size="sm" type="submit" iconOnly icon={<ArrowUp size={16} />} title={t('chat.askAboutThis')}
          aria-label={t('chat.askAboutThis')} disabled={empty || !question.trim()} />
      </form>
      <Button variant="secondary" size="sm" icon={<Search size={14} />}
        onClick={() => navigate('/', { state: { ...state, query: question.trim() } })}>
        {t('sources.searchFolder')}
      </Button>
    </div>
  );
}

function JobProgress({ job }: { job: KnowledgeJob }) {
  const { t } = useTranslation();
  const { sourceIndex, sourceCount, current = 0, total = 0, currentFile, embedding } = job.progress;
  const label = job.kind === 'scan-all' ? 'sources.scanningAll' : job.kind === 'rebuild-embeddings'
    ? 'sources.rebuildingEmbeddings_progress' : job.kind === 'embed' ? 'sources.embed' : 'sources.scan';
  return (
    <div className="space-y-1.5 border-b border-border bg-accent/5 px-4 py-3 text-xs text-text-secondary">
      <div className="flex flex-wrap items-center gap-2">
        <RefreshCw size={13} className="animate-spin text-accent" />
        <span className="font-medium text-text-primary">{t(label)}</span>
        {!!sourceCount && <span>{t('sources.sourceProgress', { current: sourceIndex ?? 0, total: sourceCount })}</span>}
        {total > 0 && <span className="ml-auto tabular-nums">{current}/{total}</span>}
      </div>
      {currentFile && <p className="truncate text-text-tertiary" title={currentFile}>{currentFile}</p>}
      {total > 0 && <progress aria-label={t(label)} className="block h-1 w-full accent-accent" value={current} max={total} />}
      <EmbeddingTiming estimate={embedding} />
    </div>
  );
}

export function SourcesPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const location = useLocation();
  const progress = useProgress();
  const [sources, setSources] = useState<Source[]>([]);
  const [health, setHealth] = useState(new Map<string, SourceIndexHealth>());
  const [watchers, setWatchers] = useState<Map<string, string> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState('');
  const [healthError, setHealthError] = useState('');
  const [jobsError, setJobsError] = useState('');
  const [mediaDegraded, setMediaDegraded] = useState(false);
  const [selected, setSelected] = useState('');
  const [filter, setFilter] = useState('');
  const [tab, setTab] = useState<'files' | 'details'>('files');
  const [editor, setEditor] = useState<Source | 'new' | null>(null);
  const [pendingWatch, setPendingWatch] = useState('');
  const [pending, setPending] = useState<Record<string, Action>>({});
  const [removing, setRemoving] = useState(new Set<string>());
  const [batch, setBatch] = useState<BatchAction | null>(null);
  const [versions, setVersions] = useState(new Map<string, number>());
  const changed = useRef(new Set<string>());
  const generation = useRef(0);
  const timer = useRef<number | null>(null);
  const mounted = useRef(false);

  const available = useMemo(() => sources.filter(source => !removing.has(source.id)), [sources, removing]);
  const visible = useMemo(() => {
    const search = filter.trim().toLowerCase();
    return search ? available.filter(item => item.rootPath.toLowerCase().includes(search)) : available;
  }, [available, filter]);
  const source = visible.find(item => item.id === selected) ?? visible[0];
  const status = source && health.get(source.id);
  const revision = (versions.get(source?.id) ?? 0) + (versions.get('') ?? 0);
  const media = source && sourceMayIncludeMedia(source);

  const loadSources = useCallback(async () => {
    const token = ++generation.current;
    try {
      const list = await api.listSources();
      if (token !== generation.current) return;
      setSources(list);
      setLoadError('');
    } catch (error) {
      if (token === generation.current) setLoadError(formatUserError(t('sources.loadError'), error));
      return;
    } finally {
      if (token === generation.current) setLoading(false);
    }
    // Don't hold the directory browser behind the aggregate index query.
    void api.getWatcherStatus().then(rows => {
      if (token === generation.current) setWatchers(Array.isArray(rows) ? new Map(rows.map(row => [row.sourceId, row.rootPath])) : null);
    }).catch(() => { if (token === generation.current) setWatchers(null); });
    try {
      const rows = await api.getSourceIndexHealth();
      if (token !== generation.current) return;
      setHealth(new Map((rows ?? []).map(row => [row.sourceId, row])));
      setHealthError('');
    } catch (error) {
      if (token !== generation.current) return;
      setHealth(new Map());
      setHealthError(formatUserError(t('sources.indexStatusUnavailable'), error));
    }
  }, [t]);

  const refreshJobs = useCallback(async () => {
    const before = progressStore.getState().knowledgeJobs;
    try {
      const jobs = await api.listKnowledgeJobs();
      if (Array.isArray(jobs)) progressStore.mergeKnowledgeJobs(jobs, before);
      setJobsError('');
    } catch (error) {
      setJobsError(formatUserError(t('sources.jobsLoadError'), error));
    }
  }, [t]);

  // One scan may publish a job transition plus a file event per source.
  // Coalesce the burst without subscribing again for every source refresh.
  const refresh = useCallback((sourceId?: string) => {
    if (!mounted.current) return;
    if (sourceId != null) changed.current.add(sourceId);
    if (timer.current != null) return;
    timer.current = window.setTimeout(() => {
      timer.current = null;
      const updates = changed.current;
      changed.current = new Set();
      if (updates.size) setVersions(old => {
        const next = new Map(old);
        for (const id of updates) next.set(id, (old.get(id) ?? 0) + 1);
        return next;
      });
      void loadSources();
    }, 180);
  }, [loadSources]);

  useEffect(() => {
    mounted.current = true;
    void loadSources();
    void refreshJobs();
    const subscriptions = [
      listen<{ sourceId: string }>('file-changed', ({ payload }) => refresh(payload.sourceId)),
      listen<string>('knowledge:source-changed', ({ payload }) => refresh(payload)),
      listen<string>('knowledge:source-removed', ({ payload }) => {
        setSources(old => old.filter(item => item.id !== payload));
        refresh();
      }),
    ].map(subscription => subscription.catch(() => undefined));
    return () => {
      mounted.current = false;
      ++generation.current;
      if (timer.current != null) window.clearTimeout(timer.current);
      timer.current = null;
      for (const subscription of subscriptions) void subscription.then(stop => stop?.()).catch(() => {});
    };
  }, [loadSources, refreshJobs, refresh]);

  const indexing = progress.knowledgeJobs.filter(job => INDEX_JOB_KINDS.has(job.kind));
  const active = indexing.filter(job => job.status === 'running');
  const previousJobs = useRef(progress.knowledgeJobs);
  useEffect(() => {
    const running = new Set(previousJobs.current.filter(job => job.status === 'running').map(job => job.id));
    previousJobs.current = progress.knowledgeJobs;
    for (const job of progress.knowledgeJobs) {
      if (job.status === 'running' || job.kind === 'research' || !running.has(job.id)) continue;
      refresh(job.kind === 'scan-all' ? '' : job.kind === 'scan' ? job.sourceId ?? '' : undefined);
    }
  }, [progress.knowledgeJobs, refresh]);

  useEffect(() => {
    let current = true;
    if (media) {
      api.getMediaRuntimeStatus().then(runtime => {
        if (current) setMediaDegraded(Boolean(runtime?.enabled && (runtime.probe.degraded
          || runtime.transcription.degraded || runtime.visualAnalysis.degraded)));
      }).catch(() => { if (current) setMediaDegraded(false); });
    }
    return () => { current = false; };
  }, [media]);

  useEffect(() => {
    const action = (location.state as { pendingBatchAction?: BatchAction } | null)?.pendingBatchAction;
    if (!action) return;
    setBatch(action);
    navigate(location.pathname, { replace: true, state: null });
  }, [location.pathname, location.state, navigate]);

  const anyBusy = active.length > 0 || Object.keys(pending).length > 0;
  const batchBusy = !!pending[''] || active.some(job => !job.sourceId);
  const sourceJob = active.find(job => job.sourceId === source?.id);
  const busy = batchBusy || !!sourceJob || !!pending[source?.id];
  const runningIds = new Set(active.map(job => job.sourceId ?? job.progress.sourceId));
  const watcherMissing = source?.watchEnabled && watchers != null && watchers.get(source.id) !== source.rootPath;
  const watching = source?.watchEnabled && !watcherMissing;

  async function toggleWatch(target: Source) {
    setPendingWatch(target.id);
    try {
      if (watching) await api.stopWatching(target.id);
      else await api.startWatching(target.id);
      toast.success(t(watching ? 'sources.watcherStop' : 'sources.watcherStart'));
    } catch (reason) {
      toast.error(formatUserError(t(watching ? 'sources.updateError' : 'sources.watchFailed'), reason));
    } finally {
      await loadSources();
      setPendingWatch('');
    }
  }

  function remove(target: Source) {
    const restore = () => setRemoving(old => {
      const next = new Set(old);
      next.delete(target.id);
      return next;
    });
    setRemoving(old => new Set(old).add(target.id));
    undoableAction({
      message: t('sources.deleted'),
      undoLabel: t('common.undo'),
      onUndo: restore,
      onConfirm: async () => {
        try {
          await api.deleteSource(target.id);
          setSources(old => old.filter(item => item.id !== target.id));
          void refreshJobs();
        } catch (error) {
          toast.error(formatUserError(t('sources.deleteError'), error));
        } finally {
          restore();
          void loadSources();
        }
      },
    });
  }

  function scanSummary(result: IngestResult) {
    const parts = [t('sources.scanResult', { scanned: result.filesScanned })];
    if (result.filesAdded) parts.push(t('sources.scanAdded', { count: result.filesAdded }));
    if (result.filesUpdated) parts.push(t('sources.scanUpdated', { count: result.filesUpdated }));
    if (result.filesSkipped) parts.push(t('sources.scanSkipped', { count: result.filesSkipped }));
    if (result.filesFailed) parts.push(t('sources.scanFailed', { count: result.filesFailed }));
    return parts.join(' · ');
  }

  async function run(action: Action, id = '', indexNow = false) {
    const mark = (step: Action) => setPending(old => ({ ...old, [id]: step }));
    let step = action;
    mark(step);
    try {
      if (step === 'scanAll') {
        const results = await api.scanAllSources();
        const total = results.reduce((sum, item) => sum + item.filesScanned, 0);
        const added = results.reduce((sum, item) => sum + item.filesAdded, 0);
        const updated = results.reduce((sum, item) => sum + item.filesUpdated, 0);
        const failed = results.reduce((sum, item) => sum + item.filesFailed, 0);
        const summary = t('sources.scanAllComplete', { total, added, updated });
        if (failed) toast.warning(`${summary} · ${t('sources.scanFailed', { count: failed })}`);
        else toast.success(summary);
        return;
      }
      if (step === 'scan') {
        const result = await api.scanSource(id);
        if (result.filesFailed) toast.warning(scanSummary(result));
        else toast.success(scanSummary(result));
        if (!indexNow) return;
        step = 'embed';
        mark(step);
      }
      const result = step === 'embed' ? await api.embedSource(id) : await api.rebuildEmbeddings();
      toast.success(t('sources.embedResult', { embedded: result.chunksEmbedded, skipped: result.chunksSkipped, model: result.model }));
    } catch (error) {
      const message = { scanAll: 'sources.scanAllError', rebuildEmbeddings: 'sources.rebuildEmbedError',
        scan: 'sources.scanError', embed: 'sources.embedError' } as const;
      toast.error(formatUserError(t(message[step]), error));
    } finally {
      setPending(old => { const next = { ...old }; delete next[id]; return next; });
      refresh(action === 'scan' || action === 'scanAll' ? id : undefined);
    }
  }

  function saved(result: Source, indexNow: boolean) {
    setEditor(null);
    setFilter('');
    setSelected(result.id);
    setTab('files');
    setSources(old => [...old.filter(item => item.id !== result.id), result]);
    setHealth(old => { const next = new Map(old); next.delete(result.id); return next; });
    void loadSources();
    if (indexNow) void run('scan', result.id, true);
  }

  if (loading) return <div className="mx-auto w-full max-w-6xl p-5"><CardSkeleton /></div>;

  return (
    <div className="@container/sources h-full min-w-0 overflow-y-auto">
      <div className="mx-auto w-full max-w-6xl space-y-4 p-3 pb-20 sm:p-5 sm:pb-20">
        <header className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-lg font-semibold text-text-primary">{t('sources.title')}</h2>
          <div className="flex flex-wrap items-center gap-2 @max-[540px]/sources:[&>button:not(:last-child)>span:last-child]:hidden">
            <Button variant="ghost" size="sm" icon={<Cpu size={14} />} aria-label={t('settings.embeddingSection')}
              title={t('settings.embeddingSection')} onClick={() => navigate('/settings?tab=models_embedding')}>
              {t('settings.embeddingSection')}
            </Button>
            <Button variant="secondary" size="sm" icon={<ScanSearch size={14} />} disabled={!available.length || anyBusy}
              aria-label={t('sources.scanAll')} title={t('sources.scanAll')}
              onClick={() => setBatch('scanAll')}>{t('sources.scanAll')}</Button>
            <Button variant="secondary" size="sm" icon={<RefreshCw size={14} />} disabled={!available.length || anyBusy}
              aria-label={t('sources.rebuildEmbeddings')} title={t('sources.rebuildEmbeddings')}
              onClick={() => setBatch('rebuildEmbeddings')}>{t('sources.rebuildEmbeddings')}</Button>
            <Button size="sm" icon={<Plus size={14} />} onClick={() => setEditor('new')}>{t('sources.add')}</Button>
          </div>
        </header>

        {(loadError || healthError || jobsError || (media && mediaDegraded)) &&
          <div role="alert" className="space-y-1 rounded-lg border border-warning/30 bg-warning/5 px-3 py-2 text-xs text-warning">
            {(loadError || healthError) && <div className="break-all">{loadError || healthError} <Button variant="ghost" size="sm" onClick={loadSources}>{t('common.retry')}</Button></div>}
            {jobsError && <div className="break-all">{jobsError} <Button variant="ghost" size="sm" onClick={refreshJobs}>{t('common.retry')}</Button></div>}
            {media && mediaDegraded && <div className="flex items-center gap-2">
              <AlertTriangle size={14} className="shrink-0" /><span>{t('sources.mediaAnalysisDegraded')}</span>
              <Button variant="ghost" size="sm" className="ml-auto shrink-0" onClick={() => navigate('/settings?tab=media')}>{t('sources.goToSettings')}</Button>
            </div>}
          </div>}

        {indexing.filter((job, index) => (job.status === 'failed' || job.status === 'interrupted')
          && !indexing.slice(0, index).some(newer => newer.kind === job.kind && newer.sourceId === job.sourceId)
          && (!job.sourceId || available.some(item => item.id === job.sourceId))).map(job => (
          <div key={job.id} role="alert" className="flex items-center gap-2 rounded-lg border border-warning/30 p-3 text-xs text-warning">
            <span className="min-w-0 flex-1 break-words">
              <strong>{t(job.kind === 'scan' ? 'sources.scan' : job.kind === 'embed' ? 'sources.embed' : job.kind === 'scan-all' ? 'sources.scanAll' : 'sources.rebuildEmbeddings')}</strong>
              {job.sourceId && ` · ${available.find(item => item.id === job.sourceId)?.rootPath}`}
              {' — '}{job.error === 'runtime_interrupted' ? t('sources.jobInterrupted') : job.error}
            </span>
            <Button variant="secondary" size="sm" disabled={anyBusy} onClick={() => {
              if ((job.kind === 'scan' || job.kind === 'embed') && job.sourceId) void run(job.kind, job.sourceId);
              else setBatch(job.kind === 'scan-all' ? 'scanAll' : 'rebuildEmbeddings');
            }}>{t('common.retry')}</Button>
          </div>
        ))}
        {active.filter(job => !job.sourceId).map(job => <JobProgress key={job.id} job={job} />)}

        {!available.length && !loadError && <EmptyState icon={<FolderPlus size={32} />}
          title={t('sources.emptyTitle')} description={t('sources.emptyDesc')}
          action={{ label: t('sources.add'), onClick: () => setEditor('new') }} />}

        {available.length > 0 && (
          <div className="grid min-w-0 overflow-hidden rounded-xl border border-border bg-surface-1 @[760px]/sources:grid-cols-[minmax(13rem,24%)_minmax(0,1fr)]">
            <aside className="min-w-0 border-b border-border bg-surface-2/60 @[760px]/sources:border-b-0 @[760px]/sources:border-r">
              <label className={`${available.length < 4 && !filter ? 'hidden @[760px]/sources:flex' : 'flex'} mx-3 items-center gap-2 border-b border-border text-text-tertiary focus-within:text-accent`}>
                <Search size={14} className="shrink-0" />
                <input type="search" value={filter} onChange={event => setFilter(event.target.value)}
                  aria-label={t('sources.filterSources')} placeholder={t('sources.filterSources')}
                  className="h-11 min-w-0 flex-1 bg-transparent text-xs text-text-primary outline-none placeholder:text-text-tertiary" />
                <span className="text-xs tabular-nums">{visible.length}</span>
              </label>
              <div className="max-h-36 overflow-y-auto p-2 @[760px]/sources:max-h-[74vh]">
                <WindowedRows rows={visible} rowKey={sourceKey} estimate={62}>
                  {item => {
                    const current = item.id === source?.id;
                    const details = health.get(item.id);
                    const Icon = current ? FolderOpen : Folder;
                    return (
                      <button type="button" key={item.id} title={item.rootPath} aria-current={current || undefined}
                        onClick={() => { setSelected(item.id); setTab('files'); }}
                        className="flex w-full min-w-0 items-center gap-2.5 rounded-lg px-2.5 py-2.5 text-left text-text-secondary hover:bg-surface-3 aria-current:bg-accent/10 aria-current:text-accent">
                        <Icon size={16} className="shrink-0" />
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-sm font-medium">{folderName(item.rootPath)}</span>
                          <span className="mt-0.5 block truncate text-[11px] text-text-tertiary">
                            {details ? t('sources.indexedDocuments', { count: details.documents }) : item.rootPath}
                          </span>
                        </span>
                        {runningIds.has(item.id) || pending[item.id]
                          ? <RefreshCw size={14} className="shrink-0 animate-spin" aria-label={t('sources.indexingInProgress')} />
                          : details?.failedFiles ? <span title={t('sources.scanErrors')} className="flex items-center gap-1 text-xs text-warning">
                            <AlertTriangle size={13} />{details.failedFiles}</span>
                          : item.watchEnabled && <Eye size={13} className="shrink-0 text-text-tertiary" aria-label={t('sources.watch')} />}
                      </button>
                    );
                  }}
                </WindowedRows>
              </div>
            </aside>

            {!source ? <p className="p-8 text-center text-sm text-text-tertiary">{t('search.noResults')}</p> : (
              <section key={source.id} className="@container min-w-0">
                <div className="space-y-4 px-4 pt-4">
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div className="min-w-0 flex-[1_1_7rem]">
                      <h3 className="truncate text-base font-semibold text-text-primary">{folderName(source.rootPath)}</h3>
                      <p className="mt-1 select-text truncate font-mono text-[11px] text-text-tertiary" title={source.rootPath}>{source.rootPath}</p>
                    </div>
                    <div className="flex flex-wrap items-center gap-1">
                      <button type="button" aria-pressed={watching} disabled={!!pendingWatch}
                        title={t('sources.editModal.watch')} onClick={() => void toggleWatch(source)}
                        className="flex h-8 items-center gap-1.5 rounded-md px-2 text-xs text-text-secondary hover:bg-surface-2 aria-pressed:text-success disabled:opacity-50">
                        {pendingWatch === source.id ? <RefreshCw size={14} className="animate-spin" /> : watching ? <Eye size={14} /> : <EyeOff size={14} />}
                        {t(watching ? 'sources.watcherActive' : 'sources.watch')}
                      </button>
                      <Button size="sm" variant="ghost" iconOnly title={t('common.edit')} aria-label={t('common.edit')}
                        icon={<Pencil size={14} />} onClick={() => setEditor(source)} disabled={busy || pendingWatch === source.id} />
                      <Button size="sm" variant="ghost" iconOnly title={t('common.delete')} aria-label={t('common.delete')}
                        icon={<Trash2 size={14} />} onClick={() => remove(source)} disabled={busy || pendingWatch === source.id} />
                    </div>
                  </div>
                  {watcherMissing && <p className="text-xs text-warning">{t('sources.watchFailed')}</p>}
                  <AskSource source={source} empty={status?.documents === 0} />
                  {status && <SourceCoverage health={status} />}
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-border pb-2">
                    <TabStrip role="group" aria-label={t('sources.title')} className="inline-flex flex-wrap items-center gap-1" indicator="inset-0 rounded-md bg-accent/10">
                      <TabButton selected={tab === 'files'} onClick={() => setTab('files')}
                        className="flex h-8 items-center gap-1.5 px-2.5 text-xs text-text-secondary aria-pressed:text-accent">
                        <FolderSearch size={14} />{t('sources.fileBrowser')}
                      </TabButton>
                      <TabButton selected={tab === 'details'} onClick={() => setTab('details')}
                        className="flex h-8 items-center gap-1.5 px-2.5 text-xs text-text-secondary aria-pressed:text-accent">
                        {status?.failedFiles ? <span className="flex items-center gap-1.5 text-warning"><AlertTriangle size={14} />
                          {t('sources.scanErrorsBadge', { count: status.failedFiles })}</span> : <><Info size={14} />{t('sources.details')}</>}
                      </TabButton>
                    </TabStrip>
                    <div className="ml-auto flex flex-wrap gap-1">
                      <Button variant="ghost" size="sm" disabled={busy} loading={pending[source.id] === 'scan' || sourceJob?.kind === 'scan'}
                        icon={<ScanSearch size={14} />} onClick={() => void run('scan', source.id)}>{t('sources.scan')}</Button>
                      <Button variant="ghost" size="sm" disabled={busy} loading={pending[source.id] === 'embed' || sourceJob?.kind === 'embed'}
                        icon={<Cpu size={14} />} onClick={() => void run('embed', source.id)}>{t('sources.embed')}</Button>
                    </div>
                  </div>
                </div>
                {sourceJob && <JobProgress job={sourceJob} />}
                {progress.videoProcessing && (sourceJob || runningIds.has(source.id)) && <VideoProcessingProgress {...progress.videoProcessing} />}
                {tab === 'files'
                  ? <SourceFileTree key={JSON.stringify([source.rootPath, source.includeGlobs, source.excludeGlobs])}
                      sourceId={source.id} revision={revision} />
                  : <SourceDetails source={source} revision={revision} lastScan={status?.lastScan?.filesScanned}
                      onChanged={() => refresh(source.id)} />}
              </section>
            )}
          </div>
        )}
        <ConfirmDialog open={batch !== null} onClose={() => setBatch(null)}
          onConfirm={() => { if (batch && !anyBusy) void run(batch); setBatch(null); }}
          title={t(`sources.batchConfirm.${batch ?? 'scanAll'}.title`)}
          message={t(`sources.batchConfirm.${batch ?? 'scanAll'}.message`)}
          confirmText={t(`sources.batchConfirm.${batch ?? 'scanAll'}.confirm`)} variant="warning" />
        {editor && <SourceEditor source={editor === 'new' ? null : editor} onClose={() => setEditor(null)} onSaved={saved} />}
      </div>
    </div>
  );
}
