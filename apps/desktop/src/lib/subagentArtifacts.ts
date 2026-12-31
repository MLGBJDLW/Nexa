import type { ActivityEvent, ArtifactPayload, ConversationMessage } from '../types/conversation';
import type { ToolCallEvent } from './streaming/protocol';
import { workerText } from './workerLabels';

export interface SubagentUsage {
  promptTokens?: number;
  completionTokens?: number;
  totalTokens?: number;
  thinkingTokens?: number;
  toolPromptTokens?: number;
}

export interface SubagentToolEvent {
  phase: 'start' | 'result';
  callId: string;
  toolName: string;
  arguments?: string;
  content?: string;
  isError?: boolean;
  artifacts?: ArtifactPayload;
}

export interface SubagentEvidenceHandoff {
  chunkId: string;
  path: string;
  title: string;
  excerpt: string;
}

export interface SubagentAppliedSkill {
  id: string;
  name: string;
}

export interface SubagentBudgetSnapshot {
  maxParallel: number;
  maxCallsPerTurn: number | null;
  callsStarted: number;
  remainingCalls: number | null;
  tokenBudget: number;
  tokensSpent: number;
  remainingTokens: number | null;
}

export interface SubagentContextSnapshot {
  id?: string;
  selectedMessageIds?: string[];
  tokenEstimate: number;
  contextCapacity: number | null;
  contextAuthority: 'user_override' | 'catalog' | 'model_profile' | 'provider_managed';
  handoffTokenBudget: number;
  droppedInvalidMessages: number;
}

export interface SubagentRuntimeIdentity { provider: string; model: string }

export function parseRuntimeIdentity(value: unknown): SubagentRuntimeIdentity | null {
  const record = asRecord(value);
  return typeof record?.provider === 'string' && record.provider.trim() && typeof record.model === 'string' && record.model.trim()
    ? { provider: record.provider, model: record.model } : null;
}

/** Prefer a runtime receipt as one pair; never combine two different routes. */
export function subagentRouteIdentity(value: unknown): SubagentRuntimeIdentity | null {
  const record = asRecord(value);
  if (!record) return null;
  const preflight = asRecord(record.preflight);
  return parseRuntimeIdentity(record.runtimeIdentity)
    ?? parseRuntimeIdentity(record.effectiveModelBudgets)
    ?? parseRuntimeIdentity({ provider: preflight?.providerId, model: preflight?.effectiveModel });
}

export interface SubagentEffectiveModelBudgets {
  provider?: string | null;
  model?: string | null;
  assignment?: 'research' | 'review' | 'general';
  runtime?: 'api' | 'acp' | 'subscription';
  reasoningEffort?: string | null;
  maxIterations?: number | null;
  runDeadlineMs?: number | null;
  contextCapacity: number | null;
  parentHistoryHandoff: number;
  maxOutputPerStep: number | null;
  maxActualTokensPerWorker: number | null;
  contextAuthority: SubagentContextSnapshot['contextAuthority'];
  outputAuthority: 'user_override' | 'catalog_ceiling' | 'safe_default' | 'provider_managed';
}

export interface SubagentPreflightReport {
  schemaVersion: number;
  completedStages: string[];
  providerId: string;
  effectiveModel: string;
  contextMessageCount: number;
  droppedInvalidContextMessages: number;
  reservedTokens: number;
  remainingTokenBudget: number;
  remainingCallBudget: number | null;
  runDeadlineMs: number | null;
  pendingParentVerification?: string[];
}

export interface SubagentPreflightFailure {
  schemaVersion: number;
  stage: string;
  code: string;
  retryable: boolean;
  message: string;
}

export interface SubagentLifecycleTools {
  observe?: 'observe_subagent';
  wait?: 'wait_subagent';
  sendInput?: 'send_subagent_input';
  cancel?: 'cancel_subagent';
  close?: 'close_subagent';
}

export interface SubagentArtifact {
  kind: 'subagent_result';
  id?: string | null;
  status?: string | null;
  task: string;
  name?: string | null;
  roleId?: string | null;
  roleName?: string | null;
  role?: string | null;
  modelPolicy?: string | null;
  effectiveModel?: string | null;
  runtimeIdentity?: SubagentRuntimeIdentity | null;
  modelRouteFallback?: boolean;
  expectedOutput?: string | null;
  acceptanceCriteria?: string[] | null;
  evidenceChunkIds?: string[] | null;
  evidenceHandoff?: SubagentEvidenceHandoff[] | null;
  requestedSourceScope?: string[] | null;
  effectiveSourceScope?: string[] | null;
  requestedAllowedTools?: string[] | null;
  allowedSkills?: SubagentAppliedSkill[] | null;
  parallelGroup?: string | null;
  deliverableStyle?: string | null;
  returnSections?: string[] | null;
  result: string;
  finishReason?: string | null;
  usageTotal?: SubagentUsage | null;
  toolEvents: SubagentToolEvent[];
  thinking?: string[] | null;
  sourceScopeApplied?: boolean;
  allowedTools?: string[] | null;
  preflight?: SubagentPreflightReport | null;
  preflightFailure?: SubagentPreflightFailure | null;
  contextSnapshot?: SubagentContextSnapshot | null;
  effectiveModelBudgets?: SubagentEffectiveModelBudgets | null;
  lifecycleTools?: SubagentLifecycleTools | null;
}

export interface SubagentBatchArtifact {
  kind: 'subagent_batch_result';
  lifecycleWorkers?: Array<{
    agentId: string;
    workerId?: string | null;
    task: string;
    name?: string | null;
  roleId?: string | null;
    role?: string | null;
  }>;
  batchGoal?: string | null;
  workflowTemplate?: string | null;
  workflowTemplateLabel?: string | null;
  workflowTemplateDescription?: string | null;
  parallelGroup?: string | null;
  requestedMaxParallel?: number | null;
  effectiveMaxParallel?: number | null;
  completedRuns?: number;
  failedRuns?: number;
  budgetBefore?: SubagentBudgetSnapshot | null;
  budgetAfter?: SubagentBudgetSnapshot | null;
  runs: SubagentRun[];
}

export interface SubagentJudgementArtifact {
  kind: 'subagent_judgement';
  task?: string | null;
  rubric?: string[] | null;
  decisionMode: string;
  expectedOutput?: string | null;
  parallelGroup?: string | null;
  winnerIds: string[];
  confidence?: string | null;
  summary: string;
  rationale?: string | null;
  rawResponse: string;
  candidates: Array<{
    id: string;
    label?: string | null;
    result: string;
    evidenceSummary?: string | null;
    concerns?: string[] | null;
  }>;
  usageTotal?: SubagentUsage | null;
  budget?: SubagentBudgetSnapshot | null;
}

export interface PendingSubagentArgs {
  task: string;
  name?: string | null;
  roleId?: string | null;
  role?: string | null;
  modelPolicy?: string | null;
  context?: string | null;
  expectedOutput?: string | null;
  maxIterations?: number | null;
  acceptanceCriteria?: string[] | null;
  evidenceChunkIds?: string[] | null;
  sourceIds?: string[] | null;
  allowedTools?: string[] | null;
  parallelGroup?: string | null;
  deliverableStyle?: string | null;
  returnSections?: string[] | null;
}

export interface SubagentRun {
  id: string;
  status: 'running' | 'done' | 'error' | 'cancelled';
  /** Whether the parent currently owns an in-memory lifecycle handle. */
  runtimeState?: 'live' | 'terminal' | 'interrupted' | 'unverified';
  lifecyclePhase?: 'queued' | 'running' | 'cancelling' | null;
  task: string;
  name?: string | null;
  roleId?: string | null;
  roleName?: string | null;
  role?: string | null;
  modelPolicy?: string | null;
  effectiveModel?: string | null;
  runtimeIdentity?: SubagentRuntimeIdentity | null;
  modelRouteFallback?: boolean;
  expectedOutput?: string | null;
  acceptanceCriteria?: string[] | null;
  evidenceChunkIds?: string[] | null;
  evidenceHandoff?: SubagentEvidenceHandoff[] | null;
  requestedSourceScope?: string[] | null;
  effectiveSourceScope?: string[] | null;
  requestedAllowedTools?: string[] | null;
  allowedSkills?: SubagentAppliedSkill[] | null;
  parallelGroup?: string | null;
  deliverableStyle?: string | null;
  returnSections?: string[] | null;
  result?: string;
  finishReason?: string | null;
  usageTotal?: SubagentUsage | null;
  toolEvents: SubagentToolEvent[];
  thinking?: string[] | null;
  sourceScopeApplied?: boolean;
  allowedTools?: string[] | null;
  argumentsText?: string;
  isError?: boolean;
  content?: string;
  preflight?: SubagentPreflightReport | null;
  preflightFailure?: SubagentPreflightFailure | null;
  contextSnapshot?: SubagentContextSnapshot | null;
  effectiveModelBudgets?: SubagentEffectiveModelBudgets | null;
  lifecycleTools?: SubagentLifecycleTools | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  return value as Record<string, unknown>;
}

export interface SubagentLifecycleProjection {
  name?: string | null;
  effectiveModel: string | null;
  runtimeIdentity: SubagentRuntimeIdentity | null;
  preflight: SubagentPreflightReport | null;
  effectiveModelBudgets: SubagentEffectiveModelBudgets | null;
  status: 'running' | 'done' | 'error' | 'cancelled' | null;
  artifact: SubagentArtifact | null;
  streamedResult: string;
  thinking: string[];
  errorMessage: string | null;
  lifecyclePhase: SubagentRun['lifecyclePhase'];
}

function lifecycleEnvelope(event: ActivityEvent): Record<string, unknown> | null {
  const payload = asRecord(event.payload);
  if (!payload) return null;
  if (typeof payload.subagentEvent === 'string') return payload;
  const detail = asRecord(payload.detail);
  return detail && typeof detail.subagentEvent === 'string' ? detail : null;
}

export function projectSubagentLifecycle(
  events: ActivityEvent[] | undefined,
): SubagentLifecycleProjection {
  let status: SubagentLifecycleProjection['status'] = null;
  let artifact: SubagentArtifact | null = null;
  let streamedResult = '';
  const thinking: string[] = [];
  let errorMessage: string | null = null;
  let lifecyclePhase: SubagentRun['lifecyclePhase'] = null;
  let effectiveModel: string | null = null;
  let runtimeIdentity: SubagentRuntimeIdentity | null = null;
  let preflight: SubagentPreflightReport | null = null;
  let effectiveModelBudgets: SubagentEffectiveModelBudgets | null = null;
  let name: string | null = null;
  const seen = new Set<string>();

  for (const event of [...(events ?? [])].sort((a, b) => a.seq - b.seq)) {
    const envelope = lifecycleEnvelope(event);
    if (!envelope) continue;
    const eventKey = `${event.activityId}:${event.seq}`;
    if (seen.has(eventKey)) continue;
    seen.add(eventKey);
    // Hydrated/pushed event overlap and delayed connection callbacks cannot
    // duplicate output or revive a terminal worker.
    if (status === 'done' || status === 'error' || status === 'cancelled') continue;
    const kind = typeof envelope.subagentEvent === 'string' ? envelope.subagentEvent : '';
    const detail = asRecord(envelope.detail);
    if (kind === 'spawned') name = workerText(detail?.name);
    if (kind === 'progress' && detail) {
      runtimeIdentity = parseRuntimeIdentity(detail.runtimeIdentity) ?? runtimeIdentity;
      effectiveModel = typeof detail.effectiveModel === 'string' ? detail.effectiveModel : effectiveModel;
      preflight = parsePreflightReport(detail.preflight) ?? preflight;
      effectiveModelBudgets = parseEffectiveModelBudgets(detail.effectiveModelBudgets) ?? effectiveModelBudgets;
    }
    if (kind === 'spawned' || kind === 'queued' || kind === 'connected') {
      status = 'running';
      if (lifecyclePhase !== 'cancelling') {
        lifecyclePhase = kind === 'connected' ? 'running' : 'queued';
      }
    }
    if (kind === 'progress' && (detail?.status === 'running' || detail?.status === 'cancelling')) {
      status = 'running';
      if (lifecyclePhase !== 'cancelling') lifecyclePhase = detail.status;
    }
    if (kind === 'outputDelta') {
      const delta = typeof event.payload.data === 'string'
        ? event.payload.data
        : typeof detail?.delta === 'string' ? detail.delta : '';
      streamedResult += delta;
    }
    if (kind === 'thinkingDelta' && typeof detail?.delta === 'string') {
      thinking.push(detail.delta);
    }
    if (kind === 'completed' || kind === 'failed' || kind === 'cancelled') {
      // Terminal receipts are self-contained. Earlier progress pages may no
      // longer be loaded, including the worker's effective routing identity.
      const run = asRecord(detail?.result);
      artifact = run ? extractSubagentArtifact({ kind: 'subagent_result', ...run }) ?? artifact : artifact;
    }
    if (kind === 'completed') {
      status = 'done';
    }
    if (kind === 'failed') {
      status = 'error';
      errorMessage = typeof detail?.errorMessage === 'string' ? detail.errorMessage : errorMessage;
    }
    if (kind === 'cancelled') {
      status = 'cancelled';
      errorMessage = null;
    }
  }
  if (status !== 'running') lifecyclePhase = null;
  return { status, name, artifact, streamedResult, thinking, errorMessage, lifecyclePhase, effectiveModel, runtimeIdentity, preflight, effectiveModelBudgets };
}

/** Project each worker independently when a batch shares one parent tool call. */
export function projectSubagentLifecycleRuns(
  events: ActivityEvent[] | undefined,
): SubagentRun[] {
  const grouped = new Map<string, ActivityEvent[]>();
  for (const event of events ?? []) {
    const envelope = lifecycleEnvelope(event);
    const agentId = typeof envelope?.agentId === 'string' ? envelope.agentId : '';
    if (!agentId) continue;
    const group = grouped.get(agentId) ?? [];
    group.push(event);
    grouped.set(agentId, group);
  }

  const runs: SubagentRun[] = [];
  for (const [agentId, workerEvents] of grouped) {
    const projection = projectSubagentLifecycle(workerEvents);
    let task = '';
    let name: string | null = null;
    let roleId: string | null = null;
    let role: string | null = null;
    for (const event of workerEvents) {
      const envelope = lifecycleEnvelope(event);
      if (envelope?.subagentEvent !== 'spawned') continue;
      const detail = asRecord(envelope.detail);
      task = typeof detail?.task === 'string' ? detail.task : task;
      name = typeof detail?.name === 'string' ? detail.name : name;
      roleId = typeof detail?.roleId === 'string' ? detail.roleId : roleId;
      role = typeof detail?.role === 'string' ? detail.role : role;
    }

    if (projection.artifact) {
      runs.push({
        ...buildRunFromArtifact(projection.artifact, agentId),
        runtimeIdentity: projection.artifact.runtimeIdentity ?? projection.runtimeIdentity,
        name: workerText(projection.artifact.name, name),
        status: projection.status ?? 'done',
        runtimeState: projection.status === 'running' ? 'live' : 'terminal',
        lifecyclePhase: projection.lifecyclePhase,
        result: projection.artifact.result || projection.streamedResult || undefined,
        thinking: projection.artifact.thinking
          ?? (projection.thinking.length > 0 ? projection.thinking : null),
        isError: projection.status === 'error',
        content: projection.errorMessage ?? undefined,
      });
      continue;
    }
    if (!task) continue;
    runs.push({
      id: agentId,
      status: projection.status ?? 'running',
      runtimeState: projection.status === 'running' ? 'live' : 'terminal',
      lifecyclePhase: projection.lifecyclePhase,
      effectiveModel: projection.effectiveModel,
      runtimeIdentity: projection.runtimeIdentity,
      preflight: projection.preflight,
      effectiveModelBudgets: projection.effectiveModelBudgets,
      task,
      name,
      roleId,
      role,
      result: projection.streamedResult || undefined,
      thinking: projection.thinking.length > 0 ? projection.thinking : null,
      toolEvents: [],
      sourceScopeApplied: false,
      isError: projection.status === 'error',
      content: projection.errorMessage ?? undefined,
    });
  }
  return runs;
}

function asStringArray(value: unknown): string[] | null {
  if (!Array.isArray(value)) return null;
  const items = value
    .map(item => (typeof item === 'string' ? item.trim() : ''))
    .filter(Boolean);
  return items.length > 0 ? items : [];
}

function parseLifecycleTools(value: unknown): SubagentLifecycleTools | null {
  const record = asRecord(value);
  if (!record) return null;
  const tools: SubagentLifecycleTools = {};
  if (record.observe === 'observe_subagent') tools.observe = 'observe_subagent';
  if (record.wait === 'wait_subagent') tools.wait = 'wait_subagent';
  if (record.sendInput === 'send_subagent_input') tools.sendInput = 'send_subagent_input';
  if (record.cancel === 'cancel_subagent') tools.cancel = 'cancel_subagent';
  if (record.close === 'close_subagent') tools.close = 'close_subagent';
  return Object.keys(tools).length > 0 ? tools : null;
}

function asNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function parseAppliedSkills(value: unknown): SubagentAppliedSkill[] | null {
  if (!Array.isArray(value)) return null;
  const skills = value
    .map(item => {
      const row = asRecord(item);
      if (!row) return null;
      const id = typeof row.id === 'string' ? row.id : '';
      const name = typeof row.name === 'string' ? row.name : '';
      if (!id || !name) return null;
      return { id, name };
    })
    .filter((item): item is SubagentAppliedSkill => Boolean(item));
  return skills.length > 0 ? skills : [];
}

function parseBudgetSnapshot(value: unknown): SubagentBudgetSnapshot | null {
  const record = asRecord(value);
  if (!record) return null;
  const maxParallel = asNumber(record.maxParallel);
  const maxCallsPerTurn = asNumber(record.maxCallsPerTurn);
  const callsStarted = asNumber(record.callsStarted);
  const remainingCalls = asNumber(record.remainingCalls);
  const tokenBudget = asNumber(record.tokenBudget);
  const tokensSpent = asNumber(record.tokensSpent);
  const remainingTokens = asNumber(record.remainingTokens);
  if (
    maxParallel == null
    || (maxCallsPerTurn == null && record.maxCallsPerTurn !== null)
    || callsStarted == null
    || (remainingCalls == null && record.remainingCalls !== null)
    || tokenBudget == null
    || tokensSpent == null
    || remainingTokens == null
  ) {
    return null;
  }
  return {
    maxParallel,
    maxCallsPerTurn,
    callsStarted,
    remainingCalls,
    tokenBudget,
    tokensSpent,
    remainingTokens: record.totalActualTokensSoftLimit === null ? null : remainingTokens,
  };
}

function parseContextAuthority(
  value: unknown,
): SubagentContextSnapshot['contextAuthority'] | null {
  return value === 'user_override'
    || value === 'catalog'
    || value === 'model_profile'
    || value === 'provider_managed'
    ? value
    : null;
}

function parseContextSnapshot(value: unknown): SubagentContextSnapshot | null {
  const record = asRecord(value);
  if (!record) return null;
  const tokenEstimate = asNumber(record.tokenEstimate);
  const handoffTokenBudget = asNumber(record.handoffTokenBudget);
  const droppedInvalidMessages = asNumber(record.droppedInvalidMessages);
  const contextAuthority = parseContextAuthority(record.contextAuthority);
  if (
    tokenEstimate == null
    || handoffTokenBudget == null
    || droppedInvalidMessages == null
    || !contextAuthority
  ) return null;
  return {
    id: typeof record.id === 'string' ? record.id : undefined,
    selectedMessageIds: asStringArray(record.selectedMessageIds) ?? undefined,
    tokenEstimate,
    contextCapacity: asNumber(record.contextCapacity),
    contextAuthority,
    handoffTokenBudget,
    droppedInvalidMessages,
  };
}

function parseEffectiveModelBudgets(value: unknown): SubagentEffectiveModelBudgets | null {
  const record = asRecord(value);
  if (!record) return null;
  const contextAuthority = parseContextAuthority(record.contextAuthority);
  const parentHistoryHandoff = asNumber(record.parentHistoryHandoff);
  const outputAuthority = record.outputAuthority;
  if (
    !contextAuthority
    || parentHistoryHandoff == null
    || (outputAuthority !== 'user_override'
      && outputAuthority !== 'catalog_ceiling'
      && outputAuthority !== 'safe_default' && outputAuthority !== 'provider_managed')
  ) return null;
  return {
    provider: typeof record.provider === 'string' ? record.provider : null,
    model: typeof record.model === 'string' ? record.model : null,
    ...(record.assignment === 'research' || record.assignment === 'review' || record.assignment === 'general'
      ? {assignment:record.assignment} : {}),
    ...(record.runtime === 'api' || record.runtime === 'acp' || record.runtime === 'subscription'
      ? {runtime:record.runtime} : {}),
    reasoningEffort: typeof record.reasoningEffort === 'string' ? record.reasoningEffort : null,
    maxIterations: asNumber(record.maxIterations),
    runDeadlineMs: asNumber(record.runDeadlineMs),
    contextCapacity: asNumber(record.contextCapacity),
    parentHistoryHandoff,
    maxOutputPerStep: asNumber(record.maxOutputPerStep),
    maxActualTokensPerWorker: asNumber(record.maxActualTokensPerWorker),
    contextAuthority,
    outputAuthority,
  };
}

function parsePreflightReport(value: unknown): SubagentPreflightReport | null {
  const record = asRecord(value);
  if (!record) return null;
  const schemaVersion = asNumber(record.schemaVersion);
  const contextMessageCount = asNumber(record.contextMessageCount);
  const droppedInvalidContextMessages = asNumber(record.droppedInvalidContextMessages);
  const reservedTokens = asNumber(record.reservedTokens);
  const remainingTokenBudget = asNumber(record.remainingTokenBudget);
  const remainingCallBudget = asNumber(record.remainingCallBudget);
  const runDeadlineMs = asNumber(record.runDeadlineMs);
  const providerId = typeof record.providerId === 'string' ? record.providerId : '';
  const effectiveModel = typeof record.effectiveModel === 'string' ? record.effectiveModel : '';
  if (
    schemaVersion == null
    || contextMessageCount == null
    || droppedInvalidContextMessages == null
    || reservedTokens == null
    || remainingTokenBudget == null
    || (remainingCallBudget == null && record.remainingCallBudget !== null)
    || (runDeadlineMs == null && record.runDeadlineMs !== null)
    || !providerId
    || !effectiveModel
  ) return null;
  return {
    schemaVersion,
    completedStages: asStringArray(record.completedStages) ?? [],
    providerId,
    effectiveModel,
    contextMessageCount,
    droppedInvalidContextMessages,
    reservedTokens,
    remainingTokenBudget,
    remainingCallBudget,
    runDeadlineMs,
    pendingParentVerification: asStringArray(record.pendingParentVerification) ?? [],
  };
}

function parsePreflightFailure(value: unknown): SubagentPreflightFailure | null {
  const record = asRecord(value);
  if (!record) return null;
  const schemaVersion = asNumber(record.schemaVersion);
  const stage = typeof record.stage === 'string' ? record.stage : '';
  const code = typeof record.code === 'string' ? record.code : '';
  const message = typeof record.message === 'string' ? record.message : '';
  if (schemaVersion == null || !stage || !code || !message) return null;
  return {
    schemaVersion,
    stage,
    code,
    retryable: record.retryable === true,
    message,
  };
}

export function parseSubagentArguments(raw?: string): PendingSubagentArgs | null {
  if (!raw) return null;
  try {
    const record = JSON.parse(raw) as Record<string, unknown>;
    const task = typeof record.task === 'string' ? record.task.trim() : '';
    if (!task) return null;
    return {
      task,
      name: typeof record.name === 'string' ? record.name.trim() : null,
      roleId: typeof record.role_id === 'string' ? record.role_id.trim() : null,
      role: typeof record.role === 'string' ? record.role.trim() : null,
      modelPolicy: typeof record.model_policy === 'string' ? record.model_policy.trim() : null,
      context: typeof record.context === 'string' ? record.context.trim() : null,
      expectedOutput: typeof record.expected_output === 'string'
        ? record.expected_output.trim()
        : null,
      maxIterations: typeof record.max_iterations === 'number' ? record.max_iterations : null,
      acceptanceCriteria: asStringArray(record.acceptance_criteria),
      evidenceChunkIds: asStringArray(record.evidence_chunk_ids),
      sourceIds: asStringArray(record.source_ids),
      allowedTools: asStringArray(record.allowed_tools),
      parallelGroup: typeof record.parallel_group === 'string' ? record.parallel_group.trim() : null,
      deliverableStyle: typeof record.deliverable_style === 'string' ? record.deliverable_style.trim() : null,
      returnSections: asStringArray(record.return_sections),
    };
  } catch {
    return null;
  }
}

export function extractSubagentArtifact(value: unknown): SubagentArtifact | null {
  const record = asRecord(value);
  if (!record || record.kind !== 'subagent_result' || typeof record.task !== 'string') return null;

  const toolEventsRaw = Array.isArray(record.toolEvents) ? record.toolEvents : [];
  const toolEvents: SubagentToolEvent[] = toolEventsRaw
    .map((event): SubagentToolEvent | null => {
      const item = asRecord(event);
      if (!item) return null;
      const phase = item.phase === 'runStarted' ? 'start' : item.phase === 'runCompleted' ? 'result' : item.phase;
      const receipt = item.phase === 'runStarted' || item.phase === 'runCompleted' ? asRecord(item.run) : item;
      if (!receipt) return null;
      const callId = typeof receipt.callId === 'string' ? receipt.callId : '';
      const toolName = typeof receipt.toolName === 'string' ? receipt.toolName : '';
      if ((phase !== 'start' && phase !== 'result') || !callId || !toolName) return null;
      return {
        phase,
        callId,
        toolName,
        arguments: typeof receipt.arguments === 'string' ? receipt.arguments : undefined,
        content: typeof receipt.content === 'string' ? receipt.content : undefined,
        isError: typeof receipt.isError === 'boolean' ? receipt.isError : undefined,
        artifacts: receipt.artifacts as ArtifactPayload | undefined,
      };
    })
    .filter((event): event is SubagentToolEvent => Boolean(event));

  const usageRecord = asRecord(record.usageTotal);
  const thinking = asStringArray(record.thinking);
  const allowedTools = asStringArray(record.allowedTools);
  const allowedSkills = parseAppliedSkills(record.allowedSkills);
  const requestedAllowedTools = asStringArray(record.requestedAllowedTools);
  const acceptanceCriteria = asStringArray(record.acceptanceCriteria);
  const evidenceChunkIds = asStringArray(record.evidenceChunkIds);
  const requestedSourceScope = asStringArray(record.requestedSourceScope);
  const effectiveSourceScope = asStringArray(record.effectiveSourceScope);
  const returnSections = asStringArray(record.returnSections);
  const evidenceHandoffRaw = Array.isArray(record.evidenceHandoff) ? record.evidenceHandoff : [];
  const evidenceHandoff: SubagentEvidenceHandoff[] = evidenceHandoffRaw
    .map(item => {
      const row = asRecord(item);
      if (!row) return null;
      const chunkId = typeof row.chunkId === 'string' ? row.chunkId : '';
      const path = typeof row.path === 'string' ? row.path : '';
      const title = typeof row.title === 'string' ? row.title : '';
      const excerpt = typeof row.excerpt === 'string' ? row.excerpt : '';
      if (!chunkId || !path || !excerpt) return null;
      return { chunkId, path, title, excerpt };
    })
    .filter((item): item is SubagentEvidenceHandoff => Boolean(item));
  const preflight = parsePreflightReport(record.preflight);
  const preflightFailure = parsePreflightFailure(record.preflightFailure);
  const contextSnapshot = parseContextSnapshot(record.contextSnapshot);
  const effectiveModelBudgets = parseEffectiveModelBudgets(record.effectiveModelBudgets);
  const lifecycleTools = parseLifecycleTools(record.lifecycleTools);

  return {
    kind: 'subagent_result',
    id: typeof record.id === 'string' ? record.id : null,
    status: typeof record.status === 'string' ? record.status : null,
    task: record.task.trim(),
    name: typeof record.name === 'string' ? record.name.trim() : null,
    roleId: typeof record.roleId === 'string' ? record.roleId : null,
    roleName: typeof record.roleName === 'string' ? record.roleName : null,
    role: typeof record.role === 'string' ? record.role : null,
    modelPolicy: typeof record.modelPolicy === 'string' ? record.modelPolicy : null,
    effectiveModel: typeof record.effectiveModel === 'string' ? record.effectiveModel : null,
    runtimeIdentity: parseRuntimeIdentity(record.runtimeIdentity),
    modelRouteFallback: record.modelRouteFallback === true,
    expectedOutput: typeof record.expectedOutput === 'string' ? record.expectedOutput : null,
    acceptanceCriteria,
    evidenceChunkIds,
    evidenceHandoff,
    requestedSourceScope,
    effectiveSourceScope,
    requestedAllowedTools,
    allowedSkills,
    parallelGroup: typeof record.parallelGroup === 'string' ? record.parallelGroup : null,
    deliverableStyle: typeof record.deliverableStyle === 'string' ? record.deliverableStyle : null,
    returnSections,
    result: typeof record.result === 'string' ? record.result : '',
    finishReason: typeof record.finishReason === 'string' ? record.finishReason : null,
    usageTotal: usageRecord
      ? {
          promptTokens: typeof usageRecord.promptTokens === 'number' ? usageRecord.promptTokens : undefined,
          completionTokens: typeof usageRecord.completionTokens === 'number' ? usageRecord.completionTokens : undefined,
          totalTokens: typeof usageRecord.totalTokens === 'number' ? usageRecord.totalTokens : undefined,
          thinkingTokens: typeof usageRecord.thinkingTokens === 'number' ? usageRecord.thinkingTokens : undefined,
          toolPromptTokens: typeof usageRecord.toolPromptTokens === 'number' ? usageRecord.toolPromptTokens : undefined,
        }
      : null,
    toolEvents,
    thinking,
    sourceScopeApplied: record.sourceScopeApplied === true,
    allowedTools,
    preflight,
    preflightFailure,
    contextSnapshot,
    effectiveModelBudgets,
    lifecycleTools,
  };
}

function subagentRunStatus(status: string | null | undefined): SubagentRun['status'] | null {
  if (status === 'running' || status === 'queued' || status === 'cancelling') return 'running';
  if (status === 'done' || status === 'completed') return 'done';
  if (status === 'error' || status === 'failed' || status === 'timed_out') return 'error';
  if (status === 'cancelled' || status === 'orphaned' || status === 'interrupted') return 'cancelled';
  return null;
}

function buildRunFromArtifact(artifact: SubagentArtifact, id: string, content?: string): SubagentRun {
  const status = subagentRunStatus(artifact.status) ?? 'done';
  const persistedRunning = status === 'running';
  const interrupted = artifact.status === 'orphaned' || artifact.status === 'interrupted';
  return {
    id,
    status,
    runtimeState: persistedRunning ? 'unverified' : interrupted ? 'interrupted' : 'terminal',
    task: artifact.task,
    name: artifact.name ?? null,
    roleId: artifact.roleId ?? null,
    roleName: artifact.roleName ?? null,
    role: artifact.role ?? null,
    modelPolicy: artifact.modelPolicy ?? null,
    effectiveModel: artifact.effectiveModel ?? artifact.preflight?.effectiveModel ?? null,
    runtimeIdentity: artifact.runtimeIdentity ?? null,
    modelRouteFallback: artifact.modelRouteFallback ?? false,
    expectedOutput: artifact.expectedOutput ?? null,
    acceptanceCriteria: artifact.acceptanceCriteria ?? null,
    evidenceChunkIds: artifact.evidenceChunkIds ?? null,
    evidenceHandoff: artifact.evidenceHandoff ?? null,
    requestedSourceScope: artifact.requestedSourceScope ?? null,
    effectiveSourceScope: artifact.effectiveSourceScope ?? null,
    requestedAllowedTools: artifact.requestedAllowedTools ?? null,
    allowedSkills: artifact.allowedSkills ?? null,
    parallelGroup: artifact.parallelGroup ?? null,
    deliverableStyle: artifact.deliverableStyle ?? null,
    returnSections: artifact.returnSections ?? null,
    result: artifact.result,
    finishReason: artifact.finishReason ?? null,
    usageTotal: artifact.usageTotal ?? null,
    toolEvents: artifact.toolEvents,
    thinking: artifact.thinking ?? null,
    sourceScopeApplied: artifact.sourceScopeApplied ?? false,
    allowedTools: artifact.allowedTools ?? null,
    preflight: artifact.preflight ?? null,
    preflightFailure: artifact.preflightFailure ?? null,
    contextSnapshot: artifact.contextSnapshot ?? null,
    effectiveModelBudgets: artifact.effectiveModelBudgets ?? null,
    lifecycleTools: artifact.lifecycleTools ?? null,
    content,
  };
}

export function extractSubagentBatchArtifact(value: unknown): SubagentBatchArtifact | null {
  const record = asRecord(value);
  if (!record || record.kind !== 'subagent_batch_result') return null;
  const runsRaw = Array.isArray(record.runs) ? record.runs : [];
  const runs: SubagentRun[] = [];
  runsRaw.forEach((item, index) => {
      const row = asRecord(item);
      if (!row) return;
      const artifact = extractSubagentArtifact({ kind: 'subagent_result', ...row });
      if (!artifact) return;
      const run = buildRunFromArtifact(
        artifact,
        typeof row.id === 'string' ? row.id : `batch-run-${index}`,
        typeof row.result === 'string' ? row.result : undefined,
      );
      runs.push({
        ...run,
        isError: row.isError === true,
        content: typeof row.errorMessage === 'string' ? row.errorMessage : run.content,
      });
    });
  const lifecycleWorkers = Array.isArray(record.lifecycleWorkers)
    ? record.lifecycleWorkers.flatMap(item => {
        const row = asRecord(item);
        const agentId = typeof row?.agentId === 'string' ? row.agentId : '';
        const task = typeof row?.task === 'string' ? row.task : '';
        if (!agentId || !task) return [];
        return [{
          agentId,
          workerId: typeof row?.workerId === 'string' ? row.workerId : null,
          task,
          name: typeof row?.name === 'string' ? row.name.trim() : null,
          roleId: typeof row?.roleId === 'string' ? row.roleId : null,
          role: typeof row?.role === 'string' ? row.role : null,
        }];
      })
    : undefined;

  return {
    kind: 'subagent_batch_result',
    lifecycleWorkers,
    batchGoal: typeof record.batchGoal === 'string' ? record.batchGoal : null,
    workflowTemplate: typeof record.workflowTemplate === 'string' ? record.workflowTemplate : null,
    workflowTemplateLabel: typeof record.workflowTemplateLabel === 'string' ? record.workflowTemplateLabel : null,
    workflowTemplateDescription: typeof record.workflowTemplateDescription === 'string' ? record.workflowTemplateDescription : null,
    parallelGroup: typeof record.parallelGroup === 'string' ? record.parallelGroup : null,
    requestedMaxParallel: asNumber(record.requestedMaxParallel),
    effectiveMaxParallel: asNumber(record.effectiveMaxParallel),
    completedRuns: asNumber(record.completedRuns) ?? undefined,
    failedRuns: asNumber(record.failedRuns) ?? undefined,
    budgetBefore: parseBudgetSnapshot(record.budgetBefore),
    budgetAfter: parseBudgetSnapshot(record.budgetAfter),
    runs: runs.map(run => {
      const worker = lifecycleWorkers?.find(worker => worker.workerId === run.id || worker.agentId === run.id);
      return { ...run, name: workerText(run.name, worker?.name) };
    }),
  };
}

export function extractSubagentJudgementArtifact(value: unknown): SubagentJudgementArtifact | null {
  const record = asRecord(value);
  if (!record || record.kind !== 'subagent_judgement') return null;
  const candidatesRaw = Array.isArray(record.candidates) ? record.candidates : [];
  const candidates = candidatesRaw
    .map(item => {
      const row = asRecord(item);
      if (!row || typeof row.id !== 'string' || typeof row.result !== 'string') return null;
      return {
        id: row.id,
        label: typeof row.label === 'string' ? row.label : null,
        result: row.result,
        evidenceSummary: typeof row.evidenceSummary === 'string' ? row.evidenceSummary : null,
        concerns: asStringArray(row.concerns),
      };
    })
    .filter((item): item is NonNullable<typeof item> => Boolean(item));

  const decisionMode = typeof record.decisionMode === 'string' ? record.decisionMode : '';
  const summary = typeof record.summary === 'string' ? record.summary : '';
  if (!decisionMode || !summary) return null;

  return {
    kind: 'subagent_judgement',
    task: typeof record.task === 'string' ? record.task : null,
    rubric: asStringArray(record.rubric),
    decisionMode,
    expectedOutput: typeof record.expectedOutput === 'string' ? record.expectedOutput : null,
    parallelGroup: typeof record.parallelGroup === 'string' ? record.parallelGroup : null,
    winnerIds: asStringArray(record.winnerIds) ?? [],
    confidence: typeof record.confidence === 'string' ? record.confidence : null,
    summary,
    rationale: typeof record.rationale === 'string' ? record.rationale : null,
    rawResponse: typeof record.rawResponse === 'string' ? record.rawResponse : summary,
    candidates,
    usageTotal: asRecord(record.usageTotal)
      ? {
          promptTokens: typeof (record.usageTotal as Record<string, unknown>).promptTokens === 'number' ? (record.usageTotal as Record<string, unknown>).promptTokens as number : undefined,
          completionTokens: typeof (record.usageTotal as Record<string, unknown>).completionTokens === 'number' ? (record.usageTotal as Record<string, unknown>).completionTokens as number : undefined,
          totalTokens: typeof (record.usageTotal as Record<string, unknown>).totalTokens === 'number' ? (record.usageTotal as Record<string, unknown>).totalTokens as number : undefined,
          thinkingTokens: typeof (record.usageTotal as Record<string, unknown>).thinkingTokens === 'number' ? (record.usageTotal as Record<string, unknown>).thinkingTokens as number : undefined,
          toolPromptTokens: typeof (record.usageTotal as Record<string, unknown>).toolPromptTokens === 'number' ? (record.usageTotal as Record<string, unknown>).toolPromptTokens as number : undefined,
        }
      : null,
    budget: parseBudgetSnapshot(record.budget),
  };
}

export function buildSubagentRun(
  toolCall: Pick<ToolCallEvent, 'toolName' | 'arguments' | 'status' | 'content' | 'isError' | 'artifacts' | 'activityEvents'> & { callId?: string },
  parentRunActive?: boolean,
): SubagentRun | null {
  if (toolCall.toolName !== 'spawn_subagent') return null;
  const initialArtifact = extractSubagentArtifact(toolCall.artifacts);
  const lifecycle = projectSubagentLifecycle(toolCall.activityEvents);
  const artifact = lifecycle.artifact ?? initialArtifact;
  const parsedArgs = parseSubagentArguments(toolCall.arguments);
  const task = artifact?.task ?? parsedArgs?.task ?? 'Delegated task';
  const parentActive = parentRunActive ?? (toolCall.status === 'starting'
    || toolCall.status === 'preparing'
    || toolCall.status === 'approvalPending'
    || toolCall.status === 'running');
  const provenInterrupted = artifact?.status === 'orphaned' || artifact?.status === 'interrupted';
  const projectedStatus = lifecycle.status ?? subagentRunStatus(artifact?.status) ?? (parentActive
      ? 'running'
      : toolCall.status === 'cancelled'
        ? 'cancelled'
        : toolCall.status === 'done'
          ? 'done'
          : 'error');
  const unverified = projectedStatus === 'running' && !parentActive;
  return {
    id: artifact?.id ?? toolCall.callId ?? `subagent-${task}`,
    status: projectedStatus,
    runtimeState: provenInterrupted ? 'interrupted' : unverified ? 'unverified' : projectedStatus === 'running' ? 'live' : 'terminal',
    lifecyclePhase: lifecycle.lifecyclePhase
      ?? (artifact?.status === 'queued' ? 'queued' : null),
    task,
    name: workerText(artifact?.name, lifecycle.name, initialArtifact?.name, parsedArgs?.name),
    roleId: artifact?.roleId ?? parsedArgs?.roleId ?? null,
    roleName: artifact?.roleName ?? null,
    role: artifact?.role ?? parsedArgs?.role ?? null,
    modelPolicy: artifact?.modelPolicy ?? parsedArgs?.modelPolicy ?? null,
    effectiveModel: artifact?.effectiveModel ?? lifecycle.effectiveModel ?? artifact?.preflight?.effectiveModel ?? null,
    runtimeIdentity: artifact?.runtimeIdentity ?? lifecycle.runtimeIdentity ?? null,
    modelRouteFallback: artifact?.modelRouteFallback ?? false,
    expectedOutput: artifact?.expectedOutput ?? parsedArgs?.expectedOutput ?? null,
    acceptanceCriteria: artifact?.acceptanceCriteria ?? parsedArgs?.acceptanceCriteria ?? null,
    evidenceChunkIds: artifact?.evidenceChunkIds ?? parsedArgs?.evidenceChunkIds ?? null,
    evidenceHandoff: artifact?.evidenceHandoff ?? null,
    requestedSourceScope: artifact?.requestedSourceScope ?? parsedArgs?.sourceIds ?? null,
    effectiveSourceScope: artifact?.effectiveSourceScope ?? null,
    requestedAllowedTools: artifact?.requestedAllowedTools ?? parsedArgs?.allowedTools ?? null,
    allowedSkills: artifact?.allowedSkills ?? null,
    parallelGroup: artifact?.parallelGroup ?? parsedArgs?.parallelGroup ?? null,
    deliverableStyle: artifact?.deliverableStyle ?? parsedArgs?.deliverableStyle ?? null,
    returnSections: artifact?.returnSections ?? parsedArgs?.returnSections ?? null,
    result: artifact?.result || lifecycle.streamedResult || undefined,
    finishReason: artifact?.finishReason ?? null,
    usageTotal: artifact?.usageTotal ?? null,
    toolEvents: artifact?.toolEvents ?? [],
    thinking: artifact?.thinking ?? (lifecycle.thinking.length > 0 ? lifecycle.thinking : null),
    sourceScopeApplied: artifact?.sourceScopeApplied ?? false,
    allowedTools: artifact?.allowedTools ?? null,
    preflight: artifact?.preflight ?? lifecycle.preflight ?? null,
    preflightFailure: artifact?.preflightFailure ?? null,
    contextSnapshot: artifact?.contextSnapshot ?? null,
    effectiveModelBudgets: artifact?.effectiveModelBudgets ?? lifecycle.effectiveModelBudgets ?? null,
    lifecycleTools: artifact?.lifecycleTools ?? null,
    argumentsText: toolCall.arguments,
    isError: lifecycle.status === 'error' ? true : toolCall.isError,
    content: lifecycle.errorMessage ?? toolCall.content,
  };
}

function buildRunFromMessage(message: ConversationMessage): SubagentRun | null {
  const artifact = extractSubagentArtifact(message.artifacts);
  if (!artifact) return null;
  return buildRunFromArtifact(artifact, message.toolCallId ?? message.id, message.content);
}

export function findVisibleSubagentRuns(
  messages: ConversationMessage[],
  toolCalls: ToolCallEvent[],
  limit = 4,
  parentRunActive = false,
): SubagentRun[] {
  const liveRuns = toolCalls.flatMap(toolCall => {
    const direct = buildSubagentRun(toolCall, parentRunActive);
    if (direct) return [direct];
    const lifecycleRuns = projectSubagentLifecycleRuns(toolCall.activityEvents);
    if (lifecycleRuns.length > 0) return lifecycleRuns.map(run => ({
      ...run,
      runtimeState: run.status === 'running' ? parentRunActive ? 'live' as const : 'unverified' as const : 'terminal' as const,
    }));
    const batch = extractSubagentBatchArtifact(toolCall.artifacts);
    return batch?.runs ?? [];
  });

  if (liveRuns.length > 0) {
    return liveRuns.slice(-limit);
  }

  const historicalRuns: SubagentRun[] = [];
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const run = buildRunFromMessage(messages[i]);
    if (run) historicalRuns.push(run);
    const batch = extractSubagentBatchArtifact(messages[i].artifacts);
    if (batch) historicalRuns.push(...batch.runs.slice().reverse());
    if (historicalRuns.length >= limit) break;
  }

  return historicalRuns;
}
