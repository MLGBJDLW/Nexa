import { useEffect, useMemo, useState } from 'react';
import { requestedWorkerName, workerReceipt, workerText } from '../../lib/workerLabels';
import {
  Bot,
  ChevronDown,
  CheckCircle2,
  AlertTriangle,
  Wrench,
  BrainCircuit,
  Flag,
} from 'lucide-react';
import { subagentRouteIdentity, type SubagentRun } from '../../lib/subagentArtifacts';
import { getSubagentToolDescriptor } from '../../lib/subagentTools';
import { useTranslation } from '../../i18n';

interface SubagentCardProps {
  run: SubagentRun;
  compact?: boolean;
  defaultOpen?: boolean;
}

type TranslateFn = ReturnType<typeof useTranslation>['t'];

function statusCopy(status: SubagentRun['status'], t: TranslateFn) {
  switch (status) {
    case 'running':
      return {
        label: t('chat.subagentStatusRunning'),
        icon: null,
        chipClassName: 'border-accent/25 bg-accent/10 text-accent',
      };
    case 'error':
      return {
        label: t('chat.subagentStatusNeedsAttention'),
        icon: AlertTriangle,
        chipClassName: 'border-danger/25 bg-danger/10 text-danger',
      };
    case 'cancelled':
      return {
        label: t('chat.toolBriefCancelled'),
        icon: Flag,
        chipClassName: 'border-border/60 bg-surface-1/70 text-text-muted',
      };
    case 'done':
    default:
      return {
        label: t('chat.subagentStatusComplete'),
        icon: CheckCircle2,
        chipClassName: 'border-success/25 bg-success/10 text-success',
      };
  }
}

function toolLabel(name: string) {
  return getSubagentToolDescriptor(name)?.label ?? name;
}

function truncate(value: string, max = 220) {
  const text = value.trim();
  if (text.length <= max) return text;
  return `${text.slice(0, max).trimEnd()}...`;
}

function formatTokens(value: number | null | undefined, unknownLabel: string) {
  if (value == null) return unknownLabel;
  return value.toLocaleString();
}

function formatDurationMs(value: number) {
  if (value >= 60_000 && value % 60_000 === 0) {
    return `${(value / 60_000).toLocaleString()} min`;
  }
  if (value >= 1_000) return `${(value / 1_000).toLocaleString()} s`;
  return `${value.toLocaleString()} ms`;
}

function formatModelPolicy(value: string) {
  return value
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .replace(/_/g, ' ')
    .toLowerCase();
}

function contextAuthorityCopy(
  authority: NonNullable<SubagentRun['effectiveModelBudgets']>['contextAuthority'],
  t: TranslateFn,
) {
  if (authority === 'user_override') return t('chat.contextAuthorityUserOverride');
  if (authority === 'catalog') return t('chat.contextAuthorityCatalog');
  if (authority === 'model_profile') return t('chat.contextAuthorityModelProfile');
  return t('chat.contextAuthorityProviderManaged');
}

export function SubagentCard({
  run,
  compact = false,
  defaultOpen,
}: SubagentCardProps) {
  const { t } = useTranslation();
  const autoOpen = defaultOpen ?? (run.status === 'running' && run.runtimeState === 'live');
  const [expanded, setExpanded] = useState(autoOpen);
  const isInterrupted = run.runtimeState === 'interrupted';
  const isUnverified = run.runtimeState === 'unverified'
    || (run.status === 'running' && run.runtimeState !== 'live' && !isInterrupted);
  const status = isUnverified
    ? { label: t('chat.subagentStatusUnverified'), icon: Flag, chipClassName: 'border-warning/30 bg-warning/10 text-warning' }
    : isInterrupted
    ? {
        label: t('chat.subagentStatusInterrupted'),
        icon: Flag,
        chipClassName: 'border-warning/30 bg-warning/10 text-warning',
      }
    : run.status === 'running' && run.lifecyclePhase === 'queued'
      ? { label: t('chat.compactPhaseQueued'), icon: null, chipClassName: 'border-border/60 bg-surface-1/70 text-text-muted' }
      : run.status === 'running' && run.lifecyclePhase === 'cancelling'
        ? { label: t('chat.compactPhaseCancelling'), icon: Flag, chipClassName: '' }
        : statusCopy(run.status, t);
  const StatusIcon = status.icon;

  useEffect(() => {
    if (run.status === 'running' && run.runtimeState === 'live') {
      setExpanded(true);
    }
  }, [run.status, run.runtimeState]);

  const startedTools = useMemo(
    () => run.toolEvents.filter(event => event.phase === 'start'),
    [run.toolEvents],
  );
  const failedTools = useMemo(
    () => run.toolEvents.filter(event => event.phase === 'result' && event.isError),
    [run.toolEvents],
  );
  const displayRole = workerText(run.name, run.roleName, run.role, run.roleId) || t('chat.helperDefaultLabel');
  const summaryText = run.result
    ? truncate(run.result, compact ? 120 : 180)
    : run.content
      ? truncate(workerReceipt(run.content, displayRole), compact ? 120 : 180)
      : run.status === 'cancelled'
        ? t('chat.toolBriefCancelled')
        : t('chat.subagentInProgress');
  const isRunning = run.status === 'running' && run.runtimeState === 'live';
  const cardState = isRunning ? 'running' : run.status === 'error' ? 'error' : 'done';
  const identity = subagentRouteIdentity(run);
  const effectiveModel = identity?.model || run.effectiveModel?.trim() || null;
  const providerId = identity?.provider || null;
  const budget = run.effectiveModelBudgets;
  const assignment = budget?.assignment;
  const assignmentLabel = assignment && t(assignment === 'research' ? 'chat.workerResearch'
    : assignment === 'review' ? 'chat.workerReview' : 'chat.workerGeneral');
  const lifecycleTools = isRunning && run.lifecycleTools
    ? Object.values(run.lifecycleTools).filter((tool): tool is string => Boolean(tool))
    : [];
  const accessibleLabel = [
    displayRole,
    status.label,
    providerId,
    effectiveModel,
    startedTools.length > 0
      ? t('chat.subagentToolCount', { count: String(startedTools.length) })
      : null,
    run.task,
  ].filter(Boolean).join(' ');

  return (
    <div
      className={`chat-tool-card overflow-hidden rounded-lg border bg-surface-0/55 ${compact ? 'border-border/45' : 'border-border/60'}`}
      data-testid="subagent-card"
      data-tool-state={cardState}
      aria-busy={isRunning}
    >
      <button
        type="button"
        onClick={() => setExpanded(prev => !prev)}
        className={`flex w-full items-start gap-2 text-left transition-colors hover:bg-surface-0/45 ${compact ? 'px-2 py-1' : 'px-2.5 py-1.5'}`}
        aria-expanded={expanded}
        aria-label={accessibleLabel}
        data-testid="subagent-card-trigger"
      >
        <span className={`mt-0.5 inline-flex shrink-0 items-center justify-center rounded-md border border-border/55 bg-surface-1/70 text-accent ${compact ? 'h-5 w-5' : 'h-6 w-6'}`}>
          <Bot className={compact ? 'h-3 w-3' : 'h-3.5 w-3.5'} />
        </span>

        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 flex-wrap items-center gap-1">
            <span className={`${compact ? 'text-[11px]' : 'text-xs'} font-semibold text-text-primary`}>
              {displayRole}
            </span>
            {run.roleId && (
              <span className="inline-flex items-center rounded-full border border-border/60 bg-surface-1 px-2 py-0.5 text-[11px] text-text-tertiary">
                {run.roleId}
              </span>
            )}
            {(StatusIcon || (isRunning && run.lifecyclePhase === 'queued')) && (
              <span
                className={`inline-flex items-center gap-1 rounded-full border px-1.5 py-0.5 text-[10px] ${status.chipClassName}`}
                title={status.label}
              >
                {StatusIcon && <StatusIcon className="h-2.5 w-2.5" aria-hidden="true" />}
                {status.label}
              </span>
            )}
            {startedTools.length > 0 && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/60 bg-surface-1 px-1.5 py-0.5 text-[10px] text-text-secondary">
                <Wrench className="h-2.5 w-2.5" />
                {t('chat.subagentToolCount', { count: String(startedTools.length) })}
              </span>
            )}
            {failedTools.length > 0 && (
              <span className="inline-flex items-center gap-1 rounded-full border border-danger/25 bg-danger/10 px-1.5 py-0.5 text-[10px] text-danger">
                <AlertTriangle className="h-2.5 w-2.5" />
                {t('chat.subagentIssueCount', { count: String(failedTools.length) })}
              </span>
            )}
          </div>

          <div className={`mt-0.5 truncate text-text-primary ${compact ? 'text-[11px]' : 'text-xs'}`}>{run.task}</div>
          {(providerId || effectiveModel) && <div data-testid="subagent-route" className="mt-1 flex min-w-0 items-center gap-1.5 text-[10px] text-text-secondary">
            <BrainCircuit className="h-3 w-3 shrink-0 text-accent" aria-hidden="true" />
            {assignmentLabel && <span data-testid="worker-assignment" className="max-w-[44%] truncate text-accent">{assignmentLabel}</span>}
            {budget?.runtime === 'acp' && budget.provider === providerId && <span className="shrink-0 font-medium">ACP</span>}
            <span className="truncate" title={[providerId, effectiveModel].filter(Boolean).join(' · ')}>{[providerId, effectiveModel].filter(Boolean).join(' · ')}</span>
          </div>}
          {isUnverified && <p className="mt-1 text-[11px] leading-relaxed text-text-muted">{t('chat.subagentUnverifiedHint')}</p>}
          {!!run.preflight?.pendingParentVerification?.length && <p className="mt-1 text-[11px] leading-relaxed text-text-tertiary">{t('chat.subagentParentVerification')}</p>}
          {!isRunning && !expanded && (
            <div className={`mt-0.5 truncate text-text-tertiary ${compact ? 'text-[10px]' : 'text-[11px]'}`}>{summaryText}</div>
          )}
        </div>

        <ChevronDown
          className={`mt-1 h-3.5 w-3.5 shrink-0 text-text-tertiary transition-transform ${expanded ? 'rotate-180' : ''}`}
        />
      </button>

      {expanded && (
        <div className={`border-t border-border/40 ${compact ? 'px-2.5 py-2' : 'px-3 py-2.5'}`}>
          <div className="flex flex-wrap gap-1.5">
            {run.expectedOutput && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                <Flag className="h-3 w-3" />
                {run.expectedOutput}
              </span>
            )}
            {run.parallelGroup && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {t('chat.subagentParallel', { value: run.parallelGroup })}
              </span>
            )}
            {run.deliverableStyle && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {t('chat.subagentStyle', { value: run.deliverableStyle })}
              </span>
            )}
            {run.finishReason && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {t('chat.subagentFinish', { value: run.finishReason })}
              </span>
            )}
            {typeof run.usageTotal?.totalTokens === 'number' && run.usageTotal.totalTokens > 0 && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {run.usageTotal.totalTokens.toLocaleString()} tokens
              </span>
            )}
            {run.sourceScopeApplied && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {t('chat.subagentSourceScopeInherited')}
              </span>
            )}
            {run.evidenceChunkIds && run.evidenceChunkIds.length > 0 && (
              <span className="inline-flex items-center gap-1 rounded-full border border-border/55 bg-surface-1/70 px-2 py-0.5 text-[11px] text-text-secondary">
                {t('chat.subagentEvidenceCount', { count: String(run.evidenceChunkIds.length) })}
              </span>
            )}
          </div>

          {(providerId || effectiveModel || run.modelPolicy) && (
            <div className="mt-3 rounded-lg border border-border/60 bg-surface-1/70 p-2.5" data-testid="subagent-runtime-route">
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                <span>{t('chat.subagentRuntimeRoute')}</span>
                {run.modelRouteFallback && (
                  <span className="rounded-full border border-warning/30 bg-warning/10 px-2 py-0.5 normal-case tracking-normal text-warning">
                    {t('chat.subagentRouteFallback')}
                  </span>
                )}
              </div>
              <div className="grid gap-2 text-[11px] text-text-secondary sm:grid-cols-2 lg:grid-cols-3">
                {providerId && <div className="min-w-0 break-all">{t('chat.subagentRuntimeProvider')}: {providerId}</div>}
                {effectiveModel && <div className="min-w-0 break-all">{t('chat.subagentEffectiveModel')}: {effectiveModel}</div>}
                {run.effectiveModelBudgets?.reasoningEffort && <div>{t('settings.reasoningEffort')}: {run.effectiveModelBudgets.reasoningEffort}</div>}
                {run.effectiveModelBudgets?.maxIterations != null && run.effectiveModelBudgets.maxIterations < 4_294_967_295 && <div>{t('settings.maxIterations')}: {run.effectiveModelBudgets.maxIterations}</div>}
                {run.modelPolicy && <div>{t('chat.subagentModelPolicy')}: {formatModelPolicy(run.modelPolicy)}</div>}
              </div>
            </div>
          )}

          {(run.effectiveModelBudgets || run.preflight) && (
            <div className="mt-3 rounded-lg border border-border/60 bg-surface-1/70 p-2.5" data-testid="subagent-model-budgets">
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                <span>{t('chat.subagentResolvedBudgets')}</span>
                {run.effectiveModelBudgets && <span>{contextAuthorityCopy(run.effectiveModelBudgets.contextAuthority, t)}</span>}
              </div>
              {run.effectiveModelBudgets && (
                <div className="grid gap-2 text-[11px] text-text-secondary sm:grid-cols-2 lg:grid-cols-4">
                  <div>{t('chat.subagentContextCapacity')}: {formatTokens(run.effectiveModelBudgets.contextCapacity, t('chat.subagentProviderManaged'))}</div>
                  <div>{t('chat.subagentParentHandoff')}: {formatTokens(run.effectiveModelBudgets.parentHistoryHandoff, '0')}</div>
                  <div>{t('chat.subagentStepOutput')}: {formatTokens(run.effectiveModelBudgets.maxOutputPerStep, t('chat.subagentProviderManaged'))}</div>
                  <div>{t('chat.subagentWorkerActual')}: {formatTokens(run.effectiveModelBudgets.maxActualTokensPerWorker, t('chat.subagentProviderManaged'))}</div>
                </div>
              )}
              {run.preflight && (
                <div className="mt-2 border-t border-border/50 pt-2" data-testid="subagent-preflight">
                  <div className="text-[11px] text-text-tertiary">
                    {t('chat.subagentPreflightPassed', {
                      stages: String(run.preflight.completedStages.length),
                      messages: String(run.preflight.contextMessageCount),
                    })}
                    {run.preflight.droppedInvalidContextMessages > 0
                      ? ` · ${t('chat.subagentDroppedContext', { count: String(run.preflight.droppedInvalidContextMessages) })}`
                      : ''}
                  </div>
                  <div className="mt-2 grid gap-2 text-[11px] text-text-secondary sm:grid-cols-2 lg:grid-cols-4" data-testid="subagent-preflight-budgets">
                    <div>{t('chat.subagentPreflightReserved')}: {run.preflight.reservedTokens.toLocaleString()}</div>
                    <div>{t('chat.subagentPreflightTokens')}: {run.preflight.remainingTokenBudget.toLocaleString()}</div>
                    <div>{t('chat.subagentPreflightCalls')}: {run.preflight.remainingCallBudget?.toLocaleString() ?? '∞'}</div>
                    <div>{t('chat.subagentRunDeadline')}: {run.preflight.runDeadlineMs == null ? '∞' : formatDurationMs(run.preflight.runDeadlineMs)}</div>
                  </div>
                </div>
              )}
            </div>
          )}

          {lifecycleTools.length > 0 && (
            <div className="mt-3" data-testid="subagent-parent-controls">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentParentControls')}
              </div>
              <p className="mb-2 text-[11px] leading-4 text-text-tertiary">{t('chat.subagentParentControlsHelp')}</p>
              <div className="flex flex-wrap gap-1.5">
                {lifecycleTools.map(toolName => (
                  <span
                    key={toolName}
                    className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                    title={toolName}
                  >
                    {toolLabel(toolName)}
                  </span>
                ))}
              </div>
            </div>
          )}

          {run.preflightFailure && (
            <div className="mt-3 rounded-lg border border-danger/30 bg-danger/10 px-3 py-2 text-xs text-danger" data-testid="subagent-preflight-failure">
              <div className="font-medium">{t('chat.subagentError')} · {run.preflightFailure.stage} / {run.preflightFailure.code}</div>
              <div className="mt-1 opacity-90">{run.preflightFailure.message}</div>
            </div>
          )}

          {run.acceptanceCriteria && run.acceptanceCriteria.length > 0 && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentAcceptanceCriteria')}
              </div>
              <ul className="space-y-1 text-xs text-text-secondary">
                {run.acceptanceCriteria.map((criterion, index) => (
                  <li key={`${run.id}-criterion-${index}`} className="rounded-md border border-border/60 bg-surface-1 px-2.5 py-1.5">
                    {criterion}
                  </li>
                ))}
              </ul>
            </div>
          )}

          {(run.requestedSourceScope || run.effectiveSourceScope) && (
            <div className="mt-3 grid gap-2 md:grid-cols-2">
              {run.requestedSourceScope && run.requestedSourceScope.length > 0 && (
                <div>
                  <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                    {t('chat.subagentRequestedSourceScope')}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {run.requestedSourceScope.map(sourceId => (
                      <span
                        key={`${run.id}-requested-source-${sourceId}`}
                        className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                      >
                        {sourceId}
                      </span>
                    ))}
                  </div>
                </div>
              )}
              {run.effectiveSourceScope && run.effectiveSourceScope.length > 0 && (
                <div>
                  <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                    {t('chat.subagentEffectiveSourceScope')}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {run.effectiveSourceScope.map(sourceId => (
                      <span
                        key={`${run.id}-effective-source-${sourceId}`}
                        className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                      >
                        {sourceId}
                      </span>
                    ))}
                  </div>
                </div>
              )}
            </div>
          )}

          {run.allowedTools && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentAllowedTools')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {run.allowedTools.length > 0 ? run.allowedTools.map(toolName => (
                  <span
                    key={toolName}
                    className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                    title={toolName}
                  >
                    {toolLabel(toolName)}
                  </span>
                )) : (
                  <span className="text-xs text-text-tertiary">{t('chat.subagentNoToolsDelegated')}</span>
                )}
              </div>
            </div>
          )}

          {run.allowedSkills && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentAllowedSkills')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {run.allowedSkills.length > 0 ? run.allowedSkills.map(skill => (
                  <span
                    key={`${run.id}-skill-${skill.id}`}
                    className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                    title={skill.id}
                  >
                    {skill.name}
                  </span>
                )) : (
                  <span className="text-xs text-text-tertiary">{t('chat.subagentNoSkillsDelegated')}</span>
                )}
              </div>
            </div>
          )}

          {run.requestedAllowedTools && run.requestedAllowedTools.length > 0 && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentRequestedToolScope')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {run.requestedAllowedTools.map(toolName => (
                  <span
                    key={`${run.id}-requested-tool-${toolName}`}
                    className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                    title={toolName}
                  >
                    {toolLabel(toolName)}
                  </span>
                ))}
              </div>
            </div>
          )}

          {run.returnSections && run.returnSections.length > 0 && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentRequestedSections')}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {run.returnSections.map((section, index) => (
                  <span
                    key={`${run.id}-section-${index}`}
                    className="inline-flex items-center rounded-md border border-border/60 bg-surface-1 px-2 py-1 text-[11px] text-text-secondary"
                  >
                    {section}
                  </span>
                ))}
              </div>
            </div>
          )}

          {run.evidenceHandoff && run.evidenceHandoff.length > 0 && (
            <div className="mt-3">
              <div className="mb-2 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentEvidenceHandoff')}
              </div>
              <div className="space-y-2">
                {run.evidenceHandoff.map((evidence) => (
                  <div
                    key={`${run.id}-evidence-${evidence.chunkId}`}
                    className="rounded-lg border border-border/60 bg-surface-1 px-3 py-2"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-xs font-medium text-text-primary">
                        {evidence.title || evidence.path}
                      </span>
                      <span className="rounded-full border border-border/60 bg-surface-0 px-1.5 py-0.5 text-[10px] uppercase tracking-[0.14em] text-text-tertiary">
                        {evidence.chunkId}
                      </span>
                    </div>
                    <div className="mt-1 text-[11px] text-text-tertiary">{evidence.path}</div>
                    <pre className="mt-2 max-h-28 overflow-y-auto whitespace-pre-wrap rounded-md bg-surface-0 px-2 py-1 text-[11px] text-text-tertiary">
                      {evidence.excerpt}
                    </pre>
                  </div>
                ))}
              </div>
            </div>
          )}

          {run.result && (
            <div className="mt-3">
              <div className="mb-1 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentResult')}
              </div>
              <pre className="max-h-64 overflow-y-auto whitespace-pre-wrap rounded-lg border border-border/60 bg-surface-1 p-3 text-xs text-text-secondary">
                {run.result}
              </pre>
            </div>
          )}

          {run.toolEvents.length > 0 && (
            <div className="mt-3">
              <div className="mb-2 text-[11px] uppercase tracking-[0.14em] text-text-tertiary">
                {t('chat.subagentInnerTrace')}
              </div>
              <div className="space-y-1.5">
                {run.toolEvents.map((event, index) => (
                  <div
                    key={`${run.id}-${event.callId}-${event.phase}-${index}`}
                    className={`border-l py-1 pl-2.5 pr-1 ${event.isError ? 'border-danger/35' : 'border-border/35'}`}
                  >
                    <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                      <span className="inline-flex max-w-full items-center gap-1 rounded-full border border-border/55 bg-surface-0/45 px-2 py-0.5 text-[11px] font-medium text-text-secondary">
                        <Wrench className="h-3 w-3 shrink-0 text-text-tertiary" />
                        <span className="truncate">{[toolLabel(event.toolName), requestedWorkerName(event.toolName, event.arguments)].filter(Boolean).join(' · ')}</span>
                      </span>
                      <span className="rounded-full border border-border/55 bg-surface-0/45 px-1.5 py-0.5 text-[10px] uppercase tracking-[0.12em] text-text-tertiary">
                        {event.phase}
                      </span>
                      {event.isError && (
                        <span className="rounded-full border border-danger/25 bg-danger/10 px-1.5 py-0.5 text-[10px] uppercase tracking-[0.12em] text-danger">
                          {t('chat.subagentError')}
                        </span>
                      )}
                    </div>
                    {(event.content || event.arguments) && (
                      <pre className="mt-1 max-h-32 overflow-y-auto whitespace-pre-wrap rounded-md bg-surface-0/35 px-2 py-1 text-[11px] text-text-tertiary">
                        {event.content || event.arguments}
                      </pre>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {run.thinking && run.thinking.length > 0 && (
            <details className="group mt-3 rounded-lg border border-border/60 bg-surface-1 px-3 py-2">
              <summary className="flex cursor-pointer list-none items-center gap-2 text-xs font-medium text-text-secondary [&::-webkit-details-marker]:hidden">
                <BrainCircuit className="h-3.5 w-3.5 text-accent" />
                {t('chat.subagentSupervisorNotes')}
                <ChevronDown className="ml-auto h-3.5 w-3.5 text-text-tertiary transition-transform group-open:rotate-180" />
              </summary>
              <div className="mt-2 space-y-2">
                {run.thinking.map((entry, index) => (
                  <pre
                    key={`${run.id}-thinking-${index}`}
                    className="max-h-24 overflow-y-auto whitespace-pre-wrap rounded-md bg-surface-0 px-2 py-1 text-[11px] text-text-tertiary"
                  >
                    {entry}
                  </pre>
                ))}
              </div>
            </details>
          )}
        </div>
      )}
    </div>
  );
}
