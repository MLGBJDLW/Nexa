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
export type MoaRoleModels = Partial<Record<MoaRole, MoaRoleModel>>;

// Project only model identities, never a complete connection or its key.
export function readMoaRoles(raw: unknown): MoaRoleModels | undefined {
  if (!raw || typeof raw !== 'object') return undefined;
  const result: MoaRoleModels = {};
  for (const role of ['architect', 'analyst', 'reviewer'] as const) {
    const entry = (raw as MoaRoleModels)[role];
    if (entry && typeof entry.connectionId === 'string' && typeof entry.provider === 'string'
      && typeof entry.model === 'string' && entry.model.trim()
      && (entry.providerEndpointId == null || typeof entry.providerEndpointId === 'string')) {
      result[role] = {connectionId:entry.connectionId, provider:entry.provider,
        providerEndpointId:entry.providerEndpointId ?? null, model:entry.model};
    }
  }
  return Object.keys(result).length ? result : undefined;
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
    ...(input.collaborationMode === 'mixtureOfAgents' && input.moaPreset === 'custom' && input.moaRoles
      ? {moaRoles: readMoaRoles(input.moaRoles)} : {}),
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
