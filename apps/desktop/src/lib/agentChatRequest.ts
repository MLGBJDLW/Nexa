import type {
  ArtifactPayload,
  ImageAttachment,
  VisionTurnOverride,
} from '../types/conversation';

export type AgentExecutionMode = 'normal' | 'plan';
export type AgentPowerMode = 'standard' | 'nexus';
export type AgentCollaborationMode = 'direct' | 'mixtureOfAgents';
export type MoaPresetId = 'fastReview' | 'milestone' | 'deepResearch' | 'crossModelCodeReview' | 'custom';
export type OrchestrationProfile = 'balanced' | 'deep' | 'codeUltra' | 'researchUltra' | 'custom';

export type MoaRole = 'architect' | 'analyst' | 'reviewer';
export interface MoaRoleModel {
  connectionId: string;
  model: string;
  provider: string;
  providerEndpointId: string | null;
}
export interface CustomAdvisor {
  name: string;
  brief: string;
  route: MoaRoleModel;
}
export type MoaRoleModels = Partial<Record<MoaRole, MoaRoleModel>> & { advisors?: CustomAdvisor[] };
export const workerJobs = ['general', 'research', 'review'] as const;
export type WorkerJob = typeof workerJobs[number];
export type WorkerRoute = MoaRoleModel & {binding: string};
export type WorkerRoutes = Partial<Record<WorkerJob, WorkerRoute>>;
export const MAX_ADVISORS = 8;
const fixedRoles = ['architect', 'analyst', 'reviewer'] as const;

export function advisorRoutes(roles: MoaRoleModels) {
  return [
    ...fixedRoles.flatMap(id => roles[id] ? [roles[id]] : []),
    ...(roles.advisors ?? []).map(advisor => advisor.route),
  ];
}

function readRoute(raw: unknown): MoaRoleModel | undefined {
  const entry = raw as MoaRoleModel;
  if (!entry || typeof entry.connectionId !== 'string' || !entry.connectionId.trim()
    || typeof entry.provider !== 'string' || !entry.provider.trim()
    || typeof entry.model !== 'string' || !entry.model.trim()
    || (entry.providerEndpointId != null && typeof entry.providerEndpointId !== 'string')) return;
  return {connectionId:entry.connectionId, provider:entry.provider,
    providerEndpointId:entry.providerEndpointId ?? null, model:entry.model};
}

/** An incomplete route must never move a worker to an arbitrary account. */
export function readWorkerRoutes(raw: unknown): WorkerRoutes | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return;
  const routes = raw as WorkerRoutes;
  if (Object.keys(routes).some(key => !workerJobs.includes(key as WorkerJob))) return;
  const result: WorkerRoutes = {};
  for (const job of workerJobs) {
    const value = routes[job];
    if (value == null) continue;
    const route = readRoute(value);
    if (!route || typeof value.binding !== 'string' || !/^[0-9a-f]{64}$/.test(value.binding)) return;
    if ([route.connectionId, route.provider, route.providerEndpointId, route.model].some(field =>
      field != null && (!field || field.trim() !== field || /\p{Cc}/u.test(field) || new TextEncoder().encode(field).length > 4096))) return;
    result[job] = { ...route, binding: value.binding };
  }
  return Object.keys(result).length ? result : undefined;
}

export function invalidWorkerHistory(artifacts?: ArtifactPayload | null): boolean {
  return !!artifacts && !Array.isArray(artifacts) && artifacts.workerRoutes != null
    && !readWorkerRoutes(artifacts.workerRoutes);
}

// Never recover a partial lineup or project credentials from a saved connection.
export function readMoaRoles(raw: unknown): MoaRoleModels | undefined {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return;
  const roles = raw as MoaRoleModels;
  const result: MoaRoleModels = {};
  for (const role of fixedRoles) {
    if (roles[role] == null) continue;
    const route = readRoute(roles[role]);
    if (!route) return;
    result[role] = route;
  }
  if (roles.advisors !== undefined) {
    if (!Array.isArray(roles.advisors) || roles.advisors.length + advisorRoutes(result).length > MAX_ADVISORS) return;
    const names = new Set<string>();
    for (const entry of roles.advisors) {
      const route = readRoute(entry?.route);
      if (!route || typeof entry.name !== 'string' || typeof entry.brief !== 'string'
        || [...entry.name].length > 48 || [...entry.brief].length > 1200
        || /\p{Cc}/u.test(entry.name) || /\p{Cc}/u.test(entry.brief.replace(/[\r\n\t]/g, ''))) return;
      const name = entry.name.trim(), brief = entry.brief.trim();
      if (!name || !brief || names.has(name.toLowerCase())) return;
      names.add(name.toLowerCase());
      (result.advisors ??= []).push({name, brief, route});
    }
  }
  return advisorRoutes(result).length ? result : undefined;
}

export interface CustomOrchestrationOptions {
  maxIterations?: number | null;
  maxParallel?: number | null;
  maxCallsPerTurn?: number | null;
  delegatedTokenBudget?: number | null;
  verificationReservePercent?: number | null;
  retryLimit?: number | null;
  minEvidenceSources?: number | null;
}

/** Restore the submitted architecture on Retry, even if the user has
 * selected a different configuration for the next task in the meantime. */
export function readTurnArchitecture(artifacts: ArtifactPayload | null | undefined) {
  if (!artifacts || Array.isArray(artifacts)) return {};
  const marker = (key: string, kind: string) => {
    const value = artifacts[key] as Record<string,unknown> | undefined;
    return value?.kind === kind && value.version === 1 ? value : undefined;
  };
  const saved = marker('collaborationMode','agentCollaborationMode');
  const roles = readMoaRoles(artifacts.moaRoles);
  const preset = saved?.preset as MoaPresetId;
  const quality = marker('orchestrationProfile','orchestrationProfile')?.profile as OrchestrationProfile;
  const policy: Partial<Pick<AgentChatRequest,'powerMode'|'collaborationMode'|'moaPreset'|'moaRoles'|'workerRoutes'|'orchestrationProfile'|'customOrchestration'>> = {};
  const workers = readWorkerRoutes(artifacts.workerRoutes);
  if (workers) policy.workerRoutes = workers;
  if (marker('powerMode','agentPowerMode')?.mode === 'nexus') policy.powerMode = 'nexus';
  if (roles || (saved?.mode === 'mixtureOfAgents' && !artifacts.moaRoles && preset !== 'custom')) {
    policy.collaborationMode = 'mixtureOfAgents';
    policy.moaPreset = ['fastReview','milestone','deepResearch','crossModelCodeReview','custom'].includes(preset)
      ? preset : 'custom';
    policy.moaRoles = roles;
  }
  if (['deep','codeUltra','researchUltra','custom'].includes(quality)) {
    policy.orchestrationProfile = quality;
    if (quality === 'custom') {
      const fields = artifacts.customOrchestration as Record<string,unknown> | undefined;
      const restored: CustomOrchestrationOptions = {};
      for (const key of ['maxIterations','maxParallel','maxCallsPerTurn','delegatedTokenBudget',
        'verificationReservePercent','retryLimit','minEvidenceSources'] as const) {
        const value = fields?.[key];
        if (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0) restored[key] = value;
      }
      policy.customOrchestration = restored;
    }
  }
  return policy;
}

export interface AgentChatRequestInput {
  conversationId: string;
  message: string;
  attachments?: ImageAttachment[];
  agentConfigId?: string | null;
  modelSelection?: import('../features/models/modelChoices').TurnModelSelection | null;
  personaId?: string | null;
  skillIds?: string[];
  executionMode?: AgentExecutionMode | null;
  powerMode?: AgentPowerMode | null;
  collaborationMode?: AgentCollaborationMode | null;
  moaPreset?: MoaPresetId | null;
  moaRoles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  orchestrationProfile?: OrchestrationProfile | null;
  customOrchestration?: CustomOrchestrationOptions | null;
  visionTurnOverride?: VisionTurnOverride | null;
  userArtifacts?: ArtifactPayload | null;
  taskOrchestratorRunId?: string | null;
  resumeCheckpointId?: string | null;
  retryFromMessageId?: string | null;
  retryExpectedTail?: { userMessageId: string; turnId: string | null; detailRevision?: string };
}

export interface AgentChatRequest {
  version: 1;
  idempotencyKey: string;
  conversationId: string;
  message: string;
  attachments: ImageAttachment[];
  agentConfigId: string | null;
  modelSelection?: import('../features/models/modelChoices').TurnModelSelection | null;
  personaId: string | null;
  skillIds: string[];
  executionMode: AgentExecutionMode;
  powerMode: AgentPowerMode;
  collaborationMode: AgentCollaborationMode;
  moaPreset: MoaPresetId;
  moaRoles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  orchestrationProfile: OrchestrationProfile;
  customOrchestration: CustomOrchestrationOptions | null;
  visionTurnOverride: VisionTurnOverride | null;
  userArtifacts: ArtifactPayload | null;
  taskOrchestratorRunId: string | null;
  resumeCheckpointId: string | null;
  retryFromMessageId: string | null;
  retryExpectedTail?: AgentChatRequestInput['retryExpectedTail'];
}

function interactionIdFromArtifacts(userArtifacts?: ArtifactPayload | null): string {
  return userArtifacts
    && !Array.isArray(userArtifacts)
    && userArtifacts.kind === 'questionResponse'
    && userArtifacts.version === 2
    && typeof userArtifacts.interactionId === 'string'
    ? userArtifacts.interactionId.trim()
    : '';
}

export function buildAgentChatRequest(
  input: AgentChatRequestInput,
  createId: () => string = () => crypto.randomUUID(),
): AgentChatRequest {
  const roles = input.collaborationMode === 'mixtureOfAgents' ? readMoaRoles(input.moaRoles) : undefined;
  const workers = readWorkerRoutes(input.workerRoutes);
  if (input.workerRoutes && !workers) throw new Error('Worker assignments are incomplete. Re-select the worker connection.');
  if (input.collaborationMode === 'mixtureOfAgents' && (input.moaRoles || input.moaPreset === 'custom') && !roles) {
    throw new Error('Invalid advisor assignments. Select the models again in Architecture.');
  }
  const interactionId = interactionIdFromArtifacts(input.userArtifacts);
  const resumeCheckpointId = input.resumeCheckpointId?.trim() || '';
  const retryFromMessageId = input.retryFromMessageId?.trim() || '';
  if ([interactionId, resumeCheckpointId, retryFromMessageId].filter(Boolean).length > 1) {
    throw new Error('Interaction, checkpoint resume, and reply retry are mutually exclusive');
  }

  return {
    version: 1,
    idempotencyKey: resumeCheckpointId
      ? `task-resume:${resumeCheckpointId}`
      : interactionId
        ? `interaction-response:${interactionId}`
        : createId(),
    conversationId: input.conversationId,
    message: input.message,
    attachments: input.attachments ?? [],
    agentConfigId: input.agentConfigId ?? null,
    ...(input.modelSelection ? { modelSelection: input.modelSelection } : {}),
    personaId: input.personaId ?? null,
    skillIds: input.skillIds ?? [],
    executionMode: input.executionMode ?? 'normal',
    powerMode: input.powerMode ?? 'standard',
    collaborationMode: input.collaborationMode ?? 'direct',
    moaPreset: input.moaPreset ?? 'fastReview',
    ...(roles ? {moaRoles: roles} : {}),
    ...(workers && input.executionMode !== 'plan' ? {workerRoutes: workers} : {}),
    orchestrationProfile: input.orchestrationProfile ?? 'balanced',
    customOrchestration: input.customOrchestration ?? null,
    visionTurnOverride: input.visionTurnOverride ?? null,
    userArtifacts: input.userArtifacts ?? null,
    taskOrchestratorRunId: input.taskOrchestratorRunId ?? null,
    resumeCheckpointId: resumeCheckpointId || null,
    retryFromMessageId: retryFromMessageId || null,
    ...(retryFromMessageId && input.retryExpectedTail ? {retryExpectedTail: input.retryExpectedTail} : {}),
  };
}
