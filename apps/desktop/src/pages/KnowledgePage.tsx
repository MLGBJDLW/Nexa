import { useWorkspaceStudio } from '../lib/useWorkspaceStudio';
import { useActiveProject } from '../components/chat/ProjectSwitcher';
import { lazy, Suspense, useState, useEffect, useCallback, useMemo, useRef, type ReactNode } from 'react';
import { useNavigate, useSearchParams } from 'react-router';
import { motion } from 'framer-motion';
import {
  Brain,
  FileText,
  Activity,
  RefreshCw,
  AlertTriangle,
  Info,
  AlertCircle,
  Network,
  Layers,
  Library,
  CheckCircle2,
  Sparkles,
  Lightbulb,
  Check,
  X,
  RotateCcw,
  MessageSquare,
} from 'lucide-react';
import { toast } from 'sonner';
import * as api from '../lib/api';
import { useProgress, progressStore } from '../lib/progressStore';
import type {
  CompileStats,
  CompileResult,
  HealthReport,
  HealthIssue,
  Severity,
  CheckType,
} from '../types/knowledge';
import { useTranslation, type TranslationKey } from '../i18n';
import { Button } from '../components/ui/Button';
import { TabButton, TabStrip } from '../components/ui/TabStrip';
import { Badge, type BadgeVariant } from '../components/ui/Badge';
import { CardSkeleton } from '../components/ui/Skeleton';
import { EmptyState } from '../components/ui/EmptyState';
import { formatUserError } from '../lib/userError';
import { KnowledgeGraphView } from '../components/knowledge/KnowledgeGraphView';
import { KnowledgeLookup } from '../components/knowledge/KnowledgeLookup';
import { NexaSelect } from '../components/ui/overlay';

/* ── Constants ─────────────────────────────────────────────────────── */

const CollectionsPage = lazy(() => import('./CollectionsPage').then(module => ({ default: module.CollectionsPage })));
type Tab = 'compile' | 'map' | 'health' | 'insights' | 'collections';

interface DreamArtifactDraft {
  title: string;
  summary: string;
  payloadJson: string;
  evidenceJson: string;
  confidence: string;
}

const listContainer = {
  hidden: {},
  show: { transition: { staggerChildren: 0.008 } },
};

const listItem = {
  hidden: { opacity: 0, y: 12 },
  show: { opacity: 1, y: 0, transition: { duration: 0.25, ease: [0.16, 1, 0.3, 1] as const } },
};

function severityVariant(s: Severity): 'info' | 'warning' | 'danger' {
  if (s === 'critical') return 'danger';
  if (s === 'warning') return 'warning';
  return 'info';
}

function checkTypeIcon(ct: CheckType) {
  switch (ct) {
    case 'stale': return <AlertTriangle size={14} className="block shrink-0" />;
    case 'orphan': return <FileText size={14} className="block shrink-0" />;
    case 'duplicate': return <Layers size={14} className="block shrink-0" />;
    case 'gap': return <AlertCircle size={14} className="block shrink-0" />;
    case 'contradiction': return <AlertCircle size={14} className="block shrink-0" />;
  }
}

/* ── Component ─────────────────────────────────────────────────────── */

export function KnowledgePage() {
  const { activeProjectId } = useActiveProject();
  const [studio] = useWorkspaceStudio(activeProjectId);
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const requestedTab = params.get('tab');
  const activeTab: Tab = requestedTab === 'map' || requestedTab === 'health' || requestedTab === 'insights' || requestedTab === 'collections' ? requestedTab : 'compile';
  const setActiveTab = (tab: Tab) => setParams(current => {
    const next = new URLSearchParams(current);
    if (tab === 'compile') next.delete('tab');
    else next.set('tab', tab);
    return next;
  });

  // Compile state
  const [stats, setStats] = useState<CompileStats | null>(null);
  const [statsLoading, setStatsLoading] = useState(true);
  const [statsError, setStatsError] = useState('');
  const statsRequest = useRef(0);
  const [refresh, setRefresh] = useState(0);
  const [compilePending, setCompiling] = useState(false);
  const progress = useProgress();
  const compileJob = progress.knowledgeJobs.find((job) => job.kind === 'compile');
  // Refresh once on completion, including scans and compiles started on other pages.
  const indexRevision = progress.knowledgeJobs
    .filter(job => job.status !== 'running' && job.kind !== 'research')
    .map(job => job.id + '/' + job.revision).join(',') + '/' + refresh;
  const compiling = compilePending || compileJob?.status === 'running';
  const compileProgress = compileJob?.status === 'running' ? {
    current: compileJob.progress.current ?? 0, total: compileJob.progress.total ?? 0,
    documentId: compileJob.progress.documentId ?? '', documentTitle: compileJob.progress.documentTitle ?? null,
    phase: compileJob.progress.phase ?? 'compiling',
  } : progress.compileProgress;
  const [compileResults, setCompileResults] = useState<CompileResult[]>([]);

  // Health state
  const [healthReport, setHealthReport] = useState<HealthReport | null>(null);
  const [healthLoading, setHealthLoading] = useState(false);
  const [healthError, setHealthError] = useState('');
  const [severity, setSeverity] = useState<Severity | ''>('');
  const [visibleIssues, setVisibleIssues] = useState(40);

  // Dreaming / Insights state
  const [dreamRuns, setDreamRuns] = useState<api.DreamRun[]>([]);
  const [dreamArtifacts, setDreamArtifacts] = useState<api.DreamArtifact[]>([]);
  const [dreamLoading, setDreamLoading] = useState(false);
  const [dreamRevision, setDreamRevision] = useState(0);
  const [dreamError, setDreamError] = useState('');
  const [pendingCount, setPendingCount] = useState(0);
  const [artifactFilter, setArtifactFilter] = useState('');
  const [artifactLimit, setArtifactLimit] = useState(50);
  const dreamRequest = useRef(0);
  const [dreamStarting, setDreamStarting] = useState(false);
  const [artifactActionId, setArtifactActionId] = useState<string | null>(null);
  const [editingArtifactId, setEditingArtifactId] = useState<string | null>(null);
  const [artifactDraft, setArtifactDraft] = useState<DreamArtifactDraft | null>(null);

  /* ── Data fetchers ─────────────────────────────────────────────── */

  const loadStats = useCallback(async () => {
    const request = ++statsRequest.current;
    setStatsLoading(true);
    setStatsError('');
    try {
      const s = await api.getCompileStats();
      if (request === statsRequest.current) setStats(s);
    } catch (e) {
      if (request === statsRequest.current) setStatsError(formatUserError(t('knowledge.compileStats'), e));
    } finally {
      if (request === statsRequest.current) setStatsLoading(false);
    }
  }, [t]);

  const handleCompile = useCallback(async () => {
    setCompiling(true);
    progressStore.update('compileProgress', null);
    try {
      const results = await api.compilePendingDocuments(20);
      setCompileResults(results);
      const partial = results.some((result) => result.summary.coverage && !result.summary.coverage.complete);
      toast.success(partial ? t('knowledge.compilePartial') : `${t('knowledge.compiledDocs')}: ${results.length}`);
    } catch (e) {
      toast.error(formatUserError(t('knowledge.compilePending'), e));
    } finally {
      setCompiling(false);
      progressStore.update('compileProgress', null);
    }
  }, [t]);

  const handleHealthCheck = useCallback(async () => {
    setHealthLoading(true);
    setHealthError('');
    try {
      const report = await api.runKnowledgeHealthCheck();
      setHealthReport(report);
      setSeverity(''); setVisibleIssues(40);
    } catch (e) {
      setHealthError(formatUserError(t('knowledge.healthCheck'), e));
    } finally {
      setHealthLoading(false);
    }
  }, [t]);

  const showInsights = activeTab === 'insights';
  const loadDreaming = useCallback(async () => {
    const request = ++dreamRequest.current;
    setDreamLoading(true);
    setDreamError('');
    try {
      // A recent history page may contain no pending items even when an older
      // suggestion is waiting. Query the queue separately and lazily load history.
      const [runs, pending, artifacts] = await Promise.all([
        api.listDreamRuns(1),
        api.listDreamArtifacts({ status: 'pending', limit: showInsights ? Math.max(51, artifactLimit) : 1 }),
        showInsights && artifactFilter !== 'pending'
          ? api.listDreamArtifacts({ status: artifactFilter || undefined, limit: artifactLimit }) : null,
      ]);
      if (request !== dreamRequest.current) return;
      setDreamRuns(Array.isArray(runs) ? runs : []);
      const queue = Array.isArray(pending) ? pending : [];
      setPendingCount(queue.length);
      setDreamArtifacts(showInsights ? (artifacts ?? queue).slice(0, artifactLimit) : []);
    } catch (e) {
      if (request === dreamRequest.current) setDreamError(formatUserError(t('knowledge.dreamingLoad'), e));
    } finally {
      if (request === dreamRequest.current) setDreamLoading(false);
    }
  }, [t, showInsights, artifactFilter, artifactLimit]);

  const handleStartDream = useCallback(async () => {
    setDreamStarting(true);
    try {
      await api.startDream({
        triggerKind: 'manual',
        scopeJson: { surface: 'knowledge.insights' },
      });
      toast.success(t('knowledge.dreamingStarted'));
      setDreamRevision(current => current + 1);
    } catch (e) {
      toast.error(formatUserError(t('knowledge.dreamingStart'), e));
    } finally {
      setDreamStarting(false);
    }
  }, [t]);

  const handleArtifactAction = useCallback(async (artifact: api.DreamArtifact, action: 'apply' | 'reject' | 'undo') => {
    setArtifactActionId(artifact.id);
    try {
      if (action === 'apply') {
        await api.applyDreamArtifact(artifact.id);
        toast.success(t('knowledge.dreamingApplied'));
      } else if (action === 'reject') {
        await api.rejectDreamArtifact(artifact.id);
        toast.success(t('knowledge.dreamingRejected'));
      } else {
        await api.undoDreamArtifact(artifact.id);
        toast.success(t('knowledge.dreamingUndone'));
      }
      setDreamRevision(current => current + 1);
    } catch (e) {
      toast.error(formatUserError(t(action === 'apply' ? 'knowledge.dreamingApply' : action === 'reject' ? 'knowledge.dreamingReject' : 'knowledge.dreamingUndo'), e));
    } finally {
      setArtifactActionId(null);
    }
  }, [t]);

  const beginArtifactEdit = useCallback((artifact: api.DreamArtifact) => {
    setEditingArtifactId(artifact.id);
    setArtifactDraft({
      title: artifact.title,
      summary: artifact.summary,
      payloadJson: formatArtifactJson(artifact.payloadJson),
      evidenceJson: formatArtifactJson(artifact.evidenceJson),
      confidence: String(Math.round(artifact.confidence * 100)),
    });
  }, []);

  const cancelArtifactEdit = useCallback(() => {
    setEditingArtifactId(null);
    setArtifactDraft(null);
  }, []);

  const saveArtifactEdit = useCallback(async (artifact: api.DreamArtifact) => {
    if (!artifactDraft) return;
    let payloadJson: unknown;
    let evidenceJson: unknown;
    try {
      payloadJson = JSON.parse(artifactDraft.payloadJson);
      evidenceJson = JSON.parse(artifactDraft.evidenceJson);
    } catch {
      toast.error(t('knowledge.dreamingInvalidJson'));
      return;
    }

    setArtifactActionId(artifact.id);
    try {
      await api.updateDreamArtifact(artifact.id, {
        title: artifactDraft.title,
        summary: artifactDraft.summary,
        payloadJson,
        evidenceJson,
        confidence: Math.max(0, Math.min(1, (parseFloat(artifactDraft.confidence) || 0) / 100)),
      });
      toast.success(t('knowledge.dreamingUpdated'));
      cancelArtifactEdit();
      setDreamRevision(current => current + 1);
    } catch (e) {
      toast.error(formatUserError(t('knowledge.dreamingEdit'), e));
    } finally {
      setArtifactActionId(null);
    }
  }, [artifactDraft, cancelArtifactEdit, t]);

  const askAboutArtifact = useCallback((artifact: api.DreamArtifact) => {
    const payload = formatArtifactJson(artifact.payloadJson);
    const evidence = formatArtifactJson(artifact.evidenceJson);
    const prompt = [
      t('knowledge.dreamingAskPrompt'),
      '',
      `${t('knowledge.dreamingEditTitle')}: ${artifact.title}`,
      `${t('knowledge.dreamingKindLabel')}: ${artifactKindName(artifact.kind)}`,
      `${t('knowledge.dreamingConfidence')}: ${Math.round(artifact.confidence * 100)}%`,
      `${t('knowledge.dreamingEditSummary')}: ${artifact.summary}`,
      '',
      `${t('knowledge.dreamingPayload')}:`,
      payload.length > 3000 ? `${payload.slice(0, 3000)}...` : payload,
      '',
      `${t('knowledge.dreamingEvidence')}:`,
      evidence.length > 3000 ? `${evidence.slice(0, 3000)}...` : evidence,
    ].join('\n');
    navigate('/chat', {
      state: {
        initialMessage: prompt,
        sourceIds: artifactSourceIds(artifact),
      },
    });
  }, [navigate, t]);

  /* ── Load data on tab change ───────────────────────────────────── */

  useEffect(() => {
    if (activeTab === 'compile' && !compilePending) void loadStats();
    return () => { statsRequest.current++; };
  }, [activeTab, compilePending, indexRevision, loadStats]);

  useEffect(() => {
    void loadDreaming();
    return () => { dreamRequest.current++; };
  }, [loadDreaming, dreamRevision]);

  /* ── Grouped health issues ─────────────────────────────────────── */

  const allIssues: HealthIssue[] = useMemo(() => healthReport
    ? [
        ...(healthReport.staleDocuments ?? []),
        ...(healthReport.orphanDocuments ?? []),
        ...(healthReport.lowCoverageEntities ?? []),
        ...(healthReport.duplicateCandidates ?? []),
      ]
    : [], [healthReport]);
  const filteredIssues = useMemo(() => severity ? allIssues.filter(issue => issue.severity === severity) : allIssues, [allIssues, severity]);

  /* ── Tab buttons ───────────────────────────────────────────────── */

  const tabs: { key: Tab; label: string; icon: typeof FileText }[] = [
    { key: 'compile', label: t('knowledge.compile'), icon: FileText },
    { key: 'collections', label: t('evidence.collections'), icon: Library },
    { key: 'map', label: t('knowledge.knowledgeMap'), icon: Network },
    { key: 'health', label: t('knowledge.healthCheck'), icon: Activity },
    { key: 'insights', label: t('knowledge.insights'), icon: Sparkles },
  ];

  /* ── Progress percentage ───────────────────────────────────────── */

  const progressPct = stats && stats.totalDocs > 0
    ? Math.min(100, Math.round((stats.compiledDocs / stats.totalDocs) * 100))
    : 0;
  const latestDreamRun = dreamRuns[0] ?? null;
  const latestArtifactCount = getNumericStat(latestDreamRun?.statsJson, 'artifactsCreated');
  const breakdown = latestDreamRun?.statsJson?.byKind;
  const perKind = Array.isArray(breakdown) ? breakdown.filter(row => typeof row?.kind === 'string') : [];
  const learningStatus = getLearningStatus({
    compiling,
    compileProgressActive: progress.knowledgeJobs.some(job => job.status === 'running' && job.kind !== 'research'),
    dreamStarting,
    latestDreamRun,
    pendingArtifactCount: pendingCount,
  });

  const artifactKindLabel = useCallback((kind: string) => {
    switch (kind) {
      case 'knowledge_gap': return t('knowledge.dreamingKind.knowledgeGap');
      case 'health_fix': return t('knowledge.dreamingKind.healthFix');
      case 'project_memory_candidate': return t('knowledge.dreamingKind.projectMemory');
      case 'user_memory_candidate': return t('knowledge.dreamingKind.userMemory');
      case 'graph_relation_candidate': return t('knowledge.dreamingKind.graphRelation');
      case 'entity_merge_candidate': return t('knowledge.dreamingKind.entityMerge');
      case 'procedural_memory_candidate': return t('knowledge.dreamingKind.agentLearning');
      case 'skill_proposal_candidate': return t('knowledge.dreamingKind.skillProposal');
      default: return kind.replace(/_/g, ' ');
    }
  }, [t]);

  const artifactStatusLabel = useCallback((status: string) => {
    switch (status) {
      case 'pending': return t('knowledge.dreamingStatus.pending');
      case 'applied': return t('knowledge.dreamingStatus.applied');
      case 'rejected': return t('knowledge.dreamingStatus.rejected');
      case 'expired': return t('knowledge.dreamingStatus.expired');
      case 'undone': return t('knowledge.dreamingStatus.undone');
      case 'running': return t('remote.runRunning');
      case 'completed': return t('remote.runCompleted');
      case 'cancelled': return t('remote.runCancelled');
      case 'failed': return t('remote.runFailed');
      default: return status;
    }
  }, [t]);
  const pendingArtifactCount = pendingCount > 50 ? '50+' : pendingCount;

  return (
    <div className="flex h-full min-w-0 flex-col min-h-0">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3 py-3 sm:px-6 border-b border-border shrink-0">
        <div className="flex items-center gap-2.5">
          <Brain size={20} className="block shrink-0 text-accent" />
          <h2 className="text-base font-semibold text-text-primary">{t('knowledge.title')}</h2>
        </div>
        <button
          type="button"
          onClick={() => setActiveTab(learningStatus.labelKey === 'knowledge.learningStatus.indexing' ? 'compile' : 'insights')}
          className="flex items-center gap-2 rounded-md border border-border bg-surface-1 px-3 py-1.5 text-xs text-text-secondary transition-colors hover:border-border-hover hover:bg-surface-2 hover:text-text-primary"
        >
          <span className={`h-2 w-2 rounded-full ${dreamError && !compiling ? 'bg-danger' : learningStatus.dotClass}`} />
          <span>{t(dreamError && !compiling ? 'knowledge.learningStatus.error' : learningStatus.labelKey)}</span>
        </button>
      </div>

      {/* Tabs */}
      <TabStrip className="flex gap-1 overflow-x-auto px-3 pt-3 shrink-0 sm:px-6" indicator="inset-0 rounded-md bg-accent-subtle">
        {tabs.map(({ key, label, icon: Icon }) => (
          <TabButton
            key={key}
            selected={activeTab === key}
            onClick={() => setActiveTab(key)}
            className={`flex shrink-0 items-center gap-1.5 px-3 py-2 text-sm rounded-md
              ${activeTab === key
                ? 'text-accent-hover font-medium'
                : 'text-text-secondary hover:bg-surface-2 hover:text-text-primary'
              }`}
          >
            <Icon size={15} className="block shrink-0" />
            {label}
          </TabButton>
        ))}
      </TabStrip>

      {/* Content */}
      <div className={`flex-1 min-h-0 min-w-0 overflow-y-auto ${activeTab === 'map' ? 'p-3' : 'px-3 sm:px-6 py-4'}`}>
        <div key={activeTab} className="nexa-tab-panel h-full">
          {activeTab === 'collections' && <Suspense fallback={<CardSkeleton />}><CollectionsPage /></Suspense>}
          {activeTab === 'compile' && (
            <div className="mx-auto max-w-5xl space-y-5">
              <KnowledgeLookup revision={indexRevision}/>
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h3 className="text-sm font-semibold text-text-primary">{t('knowledge.compileStats')} · {t('knowledge.allSources')}</h3>
                <Button variant="ghost" icon={<RefreshCw size={14}/>} loading={statsLoading}
                  onClick={() => setRefresh(value => value + 1)}>{t('knowledge.refreshGraph')}</Button>
              </div>
              {statsError && <LoadFailure message={statsError} retry={loadStats}/>}
              {statsLoading && !stats ? (
                <div className="space-y-3">
                  <CardSkeleton />
                  <CardSkeleton />
                </div>
              ) : stats ? (
                <div className="space-y-4">
                  {/* Stats cards */}
                  <div className="grid grid-cols-2 gap-3 rounded-lg border border-border bg-surface-1 p-4 sm:grid-cols-4">
                    <StatCard label={t('knowledge.totalDocs')} value={stats.totalDocs} />
                    <StatCard label={t('knowledge.compiledDocs')} value={stats.compiledDocs} />
                    <StatCard label={t('knowledge.totalEntities')} value={stats.totalEntities} />
                    <StatCard label={t('knowledge.totalLinks')} value={stats.totalLinks} />
                  </div>

                  <div className="flex flex-wrap items-center gap-4">
                  <div className="min-w-0 flex-[1_1_15rem] space-y-2">
                    <div className="flex items-center justify-between gap-2 text-xs text-text-secondary">
                      <span>{t('knowledge.compiledDocs')} · {stats.compiledDocs} / {stats.totalDocs}</span>
                      <span className="tabular-nums">{progressPct}%</span>
                    </div>
                    <div role="progressbar" aria-label={t('knowledge.compiledDocs')} aria-valuenow={progressPct}
                      className="h-1.5 rounded-full bg-surface-3 overflow-hidden">
                      <div className="h-full rounded-full bg-accent transition-[width] motion-reduce:transition-none" style={{width: progressPct + '%'}}/>
                    </div>
                  </div>
                  <Button
                    variant="primary"
                    size="md"
                    loading={compiling}
                    icon={<RefreshCw size={15} />}
                    onClick={handleCompile}
                    disabled={compiling || statsLoading || !!statsError || stats.compiledDocs >= stats.totalDocs}
                  >
                    {compiling ? t('knowledge.compiling') : t('knowledge.compilePending')}
                  </Button>
                  </div>

                  {/* Compile progress detail */}
                  {compiling && compileProgress && compileProgress.total > 0 && (
                    <div className="p-3 rounded-lg bg-surface-2 border border-border space-y-2">
                      <div className="flex flex-wrap items-center justify-between text-xs text-text-secondary">
                        <span className="flex flex-wrap items-center gap-1.5">
                          {compileProgress.phase === 'error' ? (
                            <AlertTriangle size={12} className="block shrink-0 text-danger" />
                          ) : compileProgress.phase === 'timeout' ? (
                            <AlertCircle size={12} className="block shrink-0 text-warning" />
                          ) : (
                            <RefreshCw size={12} className="block shrink-0 animate-spin text-accent" />
                          )}
                          <span className="font-medium">
                            {compileProgress.phase === 'error'
                              ? t('knowledge.compilePhase.error')
                              : compileProgress.phase === 'timeout'
                                ? t('knowledge.compilePhase.timeout')
                                : t('knowledge.compilePhase.compiling')}
                          </span>
                          <span className="text-text-tertiary">
                            {t('knowledge.compileProgress', { current: compileProgress.current, total: compileProgress.total })}
                          </span>
                        </span>
                        <span className="text-[11px] font-medium text-accent">
                          {Math.round((compileProgress.current / compileProgress.total) * 100)}%
                        </span>
                      </div>
                      {(compileProgress.documentTitle || compileProgress.documentId) && (
                        <div className="text-[10px] text-text-tertiary truncate max-w-sm">
                          {compileProgress.documentTitle || compileProgress.documentId}
                        </div>
                      )}
                      <div className="w-full bg-surface-3 rounded-full h-2">
                        <div
                          className={`h-2 rounded-full transition-all duration-300 ease-out ${
                            compileProgress.phase === 'error' ? 'bg-danger' :
                            compileProgress.phase === 'timeout' ? 'bg-warning' : 'bg-accent'
                          }`}
                          style={{ width: `${Math.min(100, (compileProgress.current / compileProgress.total) * 100)}%` }}
                        />
                      </div>
                    </div>
                  )}

                  {stats.compiledDocs < stats.totalDocs && <p className="text-xs text-text-tertiary">{t('knowledge.compileBudget')}</p>}
                  {compileJob && (compileJob.status === 'failed' || compileJob.status === 'interrupted') && <div role="alert" className="rounded-lg border border-warning/30 p-3 text-xs text-warning">{compileJob.error === 'runtime_interrupted' ? t('sources.jobInterrupted') : compileJob.error} <button disabled={compiling} onClick={() => void handleCompile()}>{t('common.retry')}</button></div>}
                  {/* Recent compile results */}
                  {compileResults.length > 0 && (
                    <motion.div
                      variants={listContainer}
                      initial="hidden"
                      animate="show"
                      className="space-y-2"
                    >
                      {compileResults.map((r: CompileResult) => (
                        <motion.div
                          key={r.documentId}
                          variants={listItem}
                          className="space-y-2 p-3 rounded-lg border border-border bg-surface-1"
                        >
                          <div className="flex items-center gap-2 min-w-0">
                            {r.summary.coverage && !r.summary.coverage.complete ? <AlertTriangle size={14} className="block shrink-0 text-warning" /> : <CheckCircle2 size={14} className="block shrink-0 text-success" />}
                            <span className="text-sm text-text-primary break-words min-w-0">
                              {r.summary.summary || t('knowledge.documents') + ' ' + r.documentId.slice(0, 8)}
                            </span>
                          </div>
                          <div className="flex flex-wrap items-center gap-2">
                            {[...new Set(r.summary.tags)].map(tag => <button type="button" key={tag} className="break-all text-xs text-accent hover:underline"
                              onClick={() => navigate('/', { state: { query:tag, sourceIds:[] } })}>#{tag}</button>)}
                            {r.summary.coverage && <Badge variant={r.summary.coverage.complete ? 'success' : 'warning'}>{t('knowledge.sectionCoverage', { current: r.summary.coverage.completedSections, total: r.summary.coverage.totalSections })}</Badge>}
                            <Badge variant="info">{r.entitiesFound} {t('knowledge.totalEntities')}</Badge>
                            <Badge variant="default">{r.linksCreated} {t('knowledge.totalLinks')}</Badge>
                          </div>
                        </motion.div>
                      ))}
                    </motion.div>
                  )}
                </div>
              ) : null}
            </div>
          )}

          {activeTab === 'map' && (
            <div className="h-full min-h-0">
              <KnowledgeGraphView revision={indexRevision} onOpenInsights={() => setActiveTab('insights')} />
            </div>
          )}

          {activeTab === 'insights' && (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  <NexaSelect aria-label={t('knowledge.dreamingReviewQueue')} value={artifactFilter}
                    disabled={dreamStarting || artifactActionId !== null || !!editingArtifactId}
                    className="h-9 min-w-0 rounded-md border border-border bg-surface-1 px-3 text-xs"
                    onChange={event => { setArtifactFilter(event.target.value); setArtifactLimit(50); }}>
                    <option value="">{t('knowledge.entityFilter.all')}</option>
                    {['pending','applied','rejected','undone','expired'].map(status =>
                      <option key={status} value={status}>{artifactStatusLabel(status)}</option>)}
                  </NexaSelect>
                  <Button variant="ghost" icon={<RefreshCw size={14}/>} loading={dreamLoading}
                    disabled={dreamStarting || artifactActionId !== null || !!editingArtifactId}
                    onClick={() => void loadDreaming()}>{t('knowledge.refreshGraph')}</Button>
                </div>
                <Button
                  variant="secondary"
                  size="md"
                  loading={dreamStarting}
                  icon={<Lightbulb size={15} />}
                  onClick={handleStartDream}
                  disabled={dreamStarting || dreamLoading || latestDreamRun?.status === 'running' || !!editingArtifactId || artifactActionId !== null}
                >
                  {dreamStarting ? t('knowledge.dreamingRunning') : t('knowledge.dreamingStart')}
                </Button>
              </div>

              {dreamError && <LoadFailure message={dreamError} retry={loadDreaming}/>}
              <div className="grid grid-cols-2 gap-3 rounded-lg border border-border bg-surface-1 p-4 sm:grid-cols-3">
                <StatCard label={t('knowledge.dreamingPending')} value={pendingArtifactCount} />
                <StatCard
                  label={t('knowledge.dreamingLatestRun')}
                  value={latestDreamRun ? <Badge variant={runStatusVariant(latestDreamRun.status)}>{artifactStatusLabel(latestDreamRun.status)}</Badge> : '—'}
                />
                <StatCard label={t('knowledge.dreamingArtifacts')} value={latestArtifactCount} />
              </div>
              {perKind.length > 0 && (
                <details className="rounded-lg border border-border bg-surface-1 p-3 text-xs text-text-secondary">
                  <summary className="cursor-pointer font-medium text-text-primary">{t('knowledge.dreamingLatestRun')} · {t('knowledge.dreamingKindLabel')}</summary>
                  <div className="mt-2 overflow-x-auto">
                    <table className="w-full whitespace-nowrap text-right tabular-nums">
                      <thead><tr>
                        <th className="py-1 text-left">{t('knowledge.dreamingKindLabel')}</th>
                        <th className="pl-3">{t('knowledge.dreamingConsidered')}</th>
                        <th className="pl-3">{t('knowledge.dreamingArtifacts')}</th>
                        <th className="pl-3">{artifactStatusLabel('applied')}</th>
                        <th className="pl-3">{artifactStatusLabel('undone')}</th>
                      </tr></thead>
                      <tbody>{perKind.map(row => (
                        <tr key={row.kind} className="border-t border-border">
                          <td className="py-1.5 text-left">{artifactKindLabel(row.kind)}</td>
                          {['considered', 'created', 'applied', 'undone'].map(key => <td key={key}>{getNumericStat(row, key)}</td>)}
                        </tr>
                      ))}</tbody>
                    </table>
                  </div>
                </details>
              )}

              {dreamLoading ? (
                <div className="space-y-3">
                  <CardSkeleton />
                  <CardSkeleton />
                </div>
              ) : dreamError ? null : dreamArtifacts.length === 0 ? (
                <EmptyState
                  icon={<Sparkles size={32} />}
                  title={t(artifactFilter ? 'search.noResults' : 'knowledge.dreamingEmptyTitle')}
                  description={artifactFilter ? artifactStatusLabel(artifactFilter) : t('knowledge.dreamingEmptyDescription')}
                />
              ) : (
                <motion.div
                  variants={listContainer}
                  initial="hidden"
                  animate="show"
                  className="space-y-2"
                >
                  {dreamArtifacts.map((artifact) => (
                    <motion.div
                      key={artifact.id}
                      variants={listItem}
                      className="p-3 rounded-lg border border-border bg-surface-1 space-y-3"
                    >
                      {editingArtifactId === artifact.id && artifactDraft ? (
                        <div className="space-y-3">
                          <div className="grid gap-3 sm:grid-cols-[1fr_7rem]">
                            <label className="space-y-1">
                              <span className="text-xs text-text-tertiary">{t('knowledge.dreamingEditTitle')}</span>
                              <input
                                className="w-full rounded-md border border-border bg-surface-2 px-2 py-1.5 text-sm text-text-primary"
                                value={artifactDraft.title}
                                onChange={(event) => setArtifactDraft({ ...artifactDraft, title: event.target.value })}
                              />
                            </label>
                            <label className="space-y-1">
                              <span className="text-xs text-text-tertiary">{t('knowledge.dreamingConfidence')}</span>
                              <input
                                type="number"
                                min={0}
                                max={100}
                                className="w-full rounded-md border border-border bg-surface-2 px-2 py-1.5 text-sm text-text-primary"
                                value={artifactDraft.confidence}
                                onChange={(event) => setArtifactDraft({ ...artifactDraft, confidence: event.target.value })}
                              />
                            </label>
                          </div>
                          <label className="block space-y-1">
                            <span className="text-xs text-text-tertiary">{t('knowledge.dreamingEditSummary')}</span>
                            <textarea
                              className="min-h-16 w-full rounded-md border border-border bg-surface-2 px-2 py-1.5 text-sm text-text-primary"
                              value={artifactDraft.summary}
                              onChange={(event) => setArtifactDraft({ ...artifactDraft, summary: event.target.value })}
                            />
                          </label>
                          {studio && <div className="grid gap-3 lg:grid-cols-2">
                            <label className="block space-y-1">
                              <span className="text-xs text-text-tertiary">{t('knowledge.dreamingPayload')}</span>
                              <textarea
                                className="min-h-36 w-full rounded-md border border-border bg-surface-2 px-2 py-1.5 font-mono text-[11px] leading-relaxed text-text-primary"
                                value={artifactDraft.payloadJson}
                                onChange={(event) => setArtifactDraft({ ...artifactDraft, payloadJson: event.target.value })}
                              />
                            </label>
                            <label className="block space-y-1">
                              <span className="text-xs text-text-tertiary">{t('knowledge.dreamingEvidence')}</span>
                              <textarea
                                className="min-h-36 w-full rounded-md border border-border bg-surface-2 px-2 py-1.5 font-mono text-[11px] leading-relaxed text-text-primary"
                                value={artifactDraft.evidenceJson}
                                onChange={(event) => setArtifactDraft({ ...artifactDraft, evidenceJson: event.target.value })}
                              />
                            </label>
                          </div>}
                          <div className="flex justify-end gap-2">
                            <Button
                              variant="ghost"
                              size="sm"
                              onClick={cancelArtifactEdit}
                              disabled={artifactActionId !== null}
                            >
                              {t('knowledge.dreamingCancelEdit')}
                            </Button>
                            <Button
                              variant="secondary"
                              size="sm"
                              loading={artifactActionId === artifact.id}
                              onClick={() => saveArtifactEdit(artifact)}
                              disabled={artifactActionId !== null}
                            >
                              {t('knowledge.dreamingSaveEdit')}
                            </Button>
                          </div>
                        </div>
                      ) : (
                        <>
                          <div className="flex flex-wrap items-start justify-between gap-2">
                            <div className="min-w-0 flex-[1_1_20rem] space-y-1 [overflow-wrap:anywhere]">
                              <div className="flex flex-wrap items-center gap-2">
                                <Badge variant={artifactKindVariant(artifact.kind)}>
                                  {artifactKindLabel(artifact.kind)}
                                </Badge>
                                <Badge variant={artifactStatusVariant(artifact.status)}>
                                  {artifactStatusLabel(artifact.status)}
                                </Badge>
                                <Badge variant="default">
                                  {t('knowledge.dreamingConfidence')}: {Math.round(artifact.confidence * 100)}%
                                </Badge>
                              </div>
                              <h3 className="text-sm font-medium text-text-primary">{artifact.title}</h3>
                              <p className="text-xs text-text-secondary leading-relaxed">{artifact.summary}</p>
                            </div>
                            <div className="flex flex-wrap items-center gap-2">
                              {artifact.status === 'pending' && (
                                <>
                                  <Button
                                    variant="secondary"
                                    size="sm"
                                    loading={artifactActionId === artifact.id}
                                    icon={<Check size={13} />}
                                    onClick={() => handleArtifactAction(artifact, 'apply')}
                                    disabled={artifactActionId !== null || !!editingArtifactId || dreamStarting}
                                  >
                                    {t('knowledge.dreamingApply')}
                                  </Button>
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    onClick={() => beginArtifactEdit(artifact)}
                                    disabled={artifactActionId !== null || !!editingArtifactId || dreamStarting}
                                  >
                                    {t('knowledge.dreamingEdit')}
                                  </Button>
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    icon={<MessageSquare size={13} />}
                                    onClick={() => askAboutArtifact(artifact)}
                                    disabled={artifactActionId !== null || !!editingArtifactId || dreamStarting}
                                  >
                                    {t('knowledge.dreamingAsk')}
                                  </Button>
                                  <Button
                                    variant="ghost"
                                    size="sm"
                                    icon={<X size={13} />}
                                    onClick={() => handleArtifactAction(artifact, 'reject')}
                                    disabled={artifactActionId !== null || !!editingArtifactId || dreamStarting}
                                  >
                                    {t('knowledge.dreamingReject')}
                                  </Button>
                                </>
                              )}
                              {artifact.status === 'applied' && (
                                <Button
                                  variant="ghost"
                                  size="sm"
                                  loading={artifactActionId === artifact.id}
                                  icon={<RotateCcw size={13} />}
                                  onClick={() => handleArtifactAction(artifact, 'undo')}
                                  disabled={artifactActionId !== null || !!editingArtifactId || dreamStarting}
                                >
                                  {t('knowledge.dreamingUndo')}
                                </Button>
                              )}
                            </div>
                          </div>
                          <div className="flex flex-wrap items-center gap-2 text-[11px] text-text-tertiary">
                            <span>{new Date(artifact.createdAt).toLocaleString()}</span>
                          </div>
                          {studio && <details className="border-t border-border pt-2">
                            <summary className="cursor-pointer text-[11px] text-text-tertiary">
                              {t('knowledge.dreamingEvidence')}: {evidenceCount(artifact.evidenceJson)}
                            </summary>
                            <pre className="mt-2 max-h-44 overflow-auto whitespace-pre-wrap break-words rounded-md bg-surface-2 p-2 text-[11px] leading-relaxed text-text-secondary">
                              {formatArtifactJson(artifact.evidenceJson)}
                            </pre>
                          </details>}
                        </>
                      )}
                    </motion.div>
                  ))}
                </motion.div>
              )}
              {!dreamLoading && !dreamError && dreamArtifacts.length === artifactLimit && artifactLimit < 200 &&
                <Button variant="secondary" disabled={!!editingArtifactId || !!artifactActionId || dreamStarting}
                  onClick={() => setArtifactLimit(current => current + 50)}>{t('taskCenter.loadMore')}</Button>}
            </div>
          )}

          {activeTab === 'health' && (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="min-w-0 flex-[1_1_16rem] space-y-1">
                <p className="text-sm text-text-secondary">{t('knowledge.qualityHint')}</p>
                {healthReport && <p className="text-xs text-text-tertiary">{t('update.lastChecked', {time:new Date(healthReport.checkedAt).toLocaleString()})}</p>}
              </div>
              <Button
                variant="secondary"
                size="md"
                loading={healthLoading}
                icon={<Activity size={15} />}
                onClick={handleHealthCheck}
                disabled={healthLoading}
              >
                {healthLoading ? t('knowledge.checking') : t('knowledge.runCheck')}
              </Button>
              </div>
              {healthError && <LoadFailure message={healthError} retry={handleHealthCheck}/>}
              {healthReport && !healthError && !healthLoading && !!allIssues.length && <div className="flex flex-wrap gap-2">
                {(['', 'critical','warning','info'] as const).map(level => {
                  const count = level ? allIssues.filter(issue => issue.severity === level).length : allIssues.length;
                  return count > 0 && <button type="button" key={level} aria-pressed={severity === level}
                    className="rounded-md px-3 py-2 text-xs text-text-secondary hover:bg-surface-2 aria-pressed:bg-accent-subtle aria-pressed:text-accent"
                    onClick={() => { setSeverity(level); setVisibleIssues(40); }}>
                    {level ? t(`knowledge.${level}`) : t('knowledge.entityFilter.all')} · {count}
                  </button>;
                })}
              </div>}
              {healthLoading ? (
                <div className="space-y-3">
                  <CardSkeleton />
                  <CardSkeleton />
                </div>
              ) : healthReport && !healthError ? (
                allIssues.length === 0 ? (
                  <EmptyState
                    icon={<CheckCircle2 size={32} />}
                    title={t('knowledge.noIssues')}
                    description=""
                  />
                ) : (
                  <motion.div
                    variants={listContainer}
                    initial="hidden"
                    animate="show"
                    className="space-y-2"
                  >
                    {filteredIssues.slice(0,visibleIssues).map((issue) => (
                      <motion.div
                        key={issue.id}
                        variants={listItem}
                        className="p-3 rounded-lg border border-border bg-surface-1 space-y-1.5 [overflow-wrap:anywhere]"
                      >
                        <div className="flex flex-wrap items-center gap-2">
                          {checkTypeIcon(issue.checkType)}
                          <Badge variant={severityVariant(issue.severity)}>
                            {t(`knowledge.${issue.severity}`)}
                          </Badge>
                          <Badge variant="default">
                            {t(`knowledge.${issue.checkType}`)}
                          </Badge>
                        </div>
                        <p className="text-sm text-text-primary">{issue.description}</p>
                        {issue.suggestion && (
                          <p className="text-xs text-text-tertiary flex items-start gap-1">
                            <Info size={12} className="mt-0.5 block shrink-0" />
                            {issue.suggestion}
                          </p>
                        )}
                      </motion.div>
                    ))}
                    {filteredIssues.length > visibleIssues && <Button variant="secondary" onClick={() => setVisibleIssues(current => current + 40)}>{t('taskCenter.loadMore')}</Button>}
                  </motion.div>
                )
              ) : null}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/* ── Stat Card ─────────────────────────────────────────────────────── */

function LoadFailure({ message, retry }: { message: string; retry: () => void }) {
  const { t } = useTranslation();
  return <div role="alert" className="flex flex-wrap items-center gap-2 rounded-lg border border-warning/30 p-3 text-xs text-warning">
    <AlertTriangle size={14}/><span className="min-w-0 flex-1 break-words">{message}</span>
    <Button size="sm" variant="secondary" onClick={retry}>{t('common.retry')}</Button>
  </div>;
}

function StatCard({ label, value }: { label: string; value: ReactNode }) {
  const { locale } = useTranslation();
  return (
    <div className="min-w-0">
      <p className="text-xs text-text-secondary mb-1">{label}</p>
      <p className="text-lg font-semibold tabular-nums text-text-primary break-words">{typeof value === 'number' ? value.toLocaleString(locale) : value}</p>
    </div>
  );
}

function getNumericStat(stats: Record<string, unknown> | undefined, key: string): number {
  const value = stats?.[key];
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

function evidenceCount(evidence: unknown): number {
  if (Array.isArray(evidence)) return evidence.length;
  if (evidence && typeof evidence === 'object') {
    return Object.keys(evidence as Record<string, unknown>).length;
  }
  return 0;
}

function formatArtifactJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

function artifactKindName(kind: string): string {
  return kind.replace(/_/g, ' ');
}

function artifactSourceIds(artifact: api.DreamArtifact): string[] {
  const ids = new Set<string>();
  const payload = artifact.payloadJson;
  if (payload && typeof payload === 'object') {
    const record = payload as Record<string, unknown>;
    if (typeof record.sourceId === 'string' && record.sourceId.trim()) {
      ids.add(record.sourceId.trim());
    }
    if (Array.isArray(record.sourceIds)) {
      for (const value of record.sourceIds) {
        if (typeof value === 'string' && value.trim()) ids.add(value.trim());
      }
    }
  }
  return [...ids];
}

function getLearningStatus(input: {
  compiling: boolean;
  compileProgressActive: boolean;
  dreamStarting: boolean;
  latestDreamRun: api.DreamRun | null;
  pendingArtifactCount: number;
}): { labelKey: TranslationKey; dotClass: string; pendingArtifactCount: number } {
  if (input.compiling || input.compileProgressActive) {
    return {
      labelKey: 'knowledge.learningStatus.indexing',
      dotClass: 'bg-info animate-pulse',
      pendingArtifactCount: input.pendingArtifactCount,
    };
  }
  if (input.dreamStarting || input.latestDreamRun?.status === 'running') {
    return {
      labelKey: 'knowledge.learningStatus.dreaming',
      dotClass: 'bg-accent animate-pulse',
      pendingArtifactCount: input.pendingArtifactCount,
    };
  }
  if (input.latestDreamRun?.status === 'failed') {
    return {
      labelKey: 'knowledge.learningStatus.error',
      dotClass: 'bg-danger',
      pendingArtifactCount: input.pendingArtifactCount,
    };
  }
  if (input.pendingArtifactCount > 0) {
    return {
      labelKey: 'knowledge.learningStatus.needsReview',
      dotClass: 'bg-warning',
      pendingArtifactCount: input.pendingArtifactCount,
    };
  }
  return {
    labelKey: 'knowledge.learningStatus.idle',
    dotClass: 'bg-success',
    pendingArtifactCount: input.pendingArtifactCount,
  };
}

function artifactKindVariant(kind: string): BadgeVariant {
  switch (kind) {
    case 'knowledge_gap': return 'info';
    case 'health_fix': return 'warning';
    case 'entity_merge_candidate': return 'purple';
    case 'graph_relation_candidate': return 'cyan';
    case 'project_memory_candidate': return 'teal';
    case 'user_memory_candidate': return 'accent';
    case 'procedural_memory_candidate': return 'blue';
    case 'skill_proposal_candidate': return 'purple';
    default: return 'default';
  }
}

function artifactStatusVariant(status: string): BadgeVariant {
  switch (status) {
    case 'pending': return 'warning';
    case 'applied': return 'success';
    case 'rejected': return 'muted';
    case 'expired': return 'slate';
    case 'undone': return 'slate';
    default: return 'default';
  }
}

function runStatusVariant(status: string): BadgeVariant {
  switch (status) {
    case 'completed': return 'success';
    case 'running': return 'info';
    case 'failed': return 'danger';
    case 'cancelled': return 'muted';
    default: return 'default';
  }
}
