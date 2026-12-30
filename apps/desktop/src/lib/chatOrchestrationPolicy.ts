import { readMoaRoles, readTurnArchitecture, type AgentCollaborationMode, type AgentPowerMode, type CustomOrchestrationOptions, type MoaPresetId, type MoaRoleModels, type OrchestrationProfile } from './agentChatRequest.ts';
import type { ArtifactPayload, ConversationMessage } from '../types/conversation';
import { isTurnPrompt } from './chatMessageGuards.ts';
import { readWorkerRoutes, type WorkerRoutes } from './agentChatRequest.ts';

const POWER = 'chat-agent-power-mode-v1:';
const POLICY = 'chat-orchestration-policy-v1:';

export function conversationDraftKey(conversationId?: string | null, projectId?: string | null) {
  return conversationId ?? (projectId ? '__new__:' + projectId : '__new__');
}

// Preserve next-turn preferences in this renderer if localStorage is blocked.
const volatile = new Map<string, string | null>();
function read(key: string) {
  if (volatile.has(key)) return volatile.get(key) ?? null;
  try { return localStorage.getItem(key); } catch { return null; }
}

function write(key: string, value: string | null) {
  try {
    if (value == null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
    volatile.delete(key);
  } catch {
    volatile.set(key, value);
  }
}

export interface StoredOrchestrationPolicy {
  powerMode: AgentPowerMode;
  collaborationMode: AgentCollaborationMode;
  moaPreset: MoaPresetId;
  moaRoles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  // Older versions kept inactive custom picks even when a preset was selected.
  pinnedRoles?: boolean;
  orchestrationProfile: OrchestrationProfile;
  customOrchestration: CustomOrchestrationOptions;
}

// The menu, dock and /moa shortcuts select one policy. Keep the two wire
// fields for replay and for explicit overrides in advanced settings.
export const presetProfiles = {
  fastReview: 'balanced',
  milestone: 'deep',
  crossModelCodeReview: 'codeUltra',
  deepResearch: 'researchUltra',
} as const satisfies Record<Exclude<MoaPresetId, 'custom'>, OrchestrationProfile>;

export type OrchestrationSelection = {
  preset: MoaPresetId | 'direct';
  roles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  profile?: OrchestrationProfile;
  custom?: CustomOrchestrationOptions;
};

export function selectOrchestration(policy: StoredOrchestrationPolicy, selection: OrchestrationSelection): StoredOrchestrationPolicy {
  const { preset, roles, profile, custom } = selection;
  // A saved team replaces both assignments. A quick preset changes review
  // cadence and quality only, including when the user switches reviews off.
  const next = 'workerRoutes' in selection ? {...policy,workerRoutes:selection.workerRoutes} : policy;
  if (preset === 'direct') {
    // Drop a preset's automatic budget together with its reviewers. Preserve
    // independently chosen host settings (including older saved policies).
    const paired = policy.collaborationMode === 'mixtureOfAgents' && policy.moaPreset !== 'custom'
      && policy.orchestrationProfile === presetProfiles[policy.moaPreset];
    return { ...next, collaborationMode: 'direct', moaRoles: undefined,
      orchestrationProfile: profile ?? (paired ? 'balanced' : policy.orchestrationProfile),
      customOrchestration: custom ?? policy.customOrchestration };
  }
  const pinned = readMoaRoles(roles);
  if (!pinned && (roles || preset === 'custom')) return policy;
  return {
    ...next, collaborationMode: 'mixtureOfAgents', moaPreset: preset, moaRoles: pinned,
    orchestrationProfile: profile ?? (preset === 'custom' ? policy.orchestrationProfile : presetProfiles[preset]),
    customOrchestration: custom ?? policy.customOrchestration,
  };
}

const DEFAULT_CUSTOM_ORCHESTRATION: CustomOrchestrationOptions = {
  maxIterations: null,
  maxParallel: 3,
  maxCallsPerTurn: null,
  delegatedTokenBudget: null,
  verificationReservePercent: 25,
  retryLimit: 2,
  minEvidenceSources: 2,
};

// A historical page, steering input or optimistic placeholder cannot own the
// preferences for the next message in a different or newer conversation.
export function latestArchitectureArtifacts(id: string | null, messages: readonly ConversationMessage[], hasMoreAfter: boolean) {
  if (!id || hasMoreAfter) return null;
  for (let i = messages.length - 1; i >= 0; i--) {
    const row = messages[i];
    if (row.conversationId === id && !row.id.startsWith('temp-') && !row.id.startsWith('duplex:') && isTurnPrompt(row)) {
      return row.artifacts;
    }
  }
  return null;
}

// A saved next-turn choice wins even if it explicitly switches a mode off.
// Older first turns could commit before their composer copied local settings.
export function readChatArchitecture(key: string, previous?: ArtifactPayload | null, continuing = false): StoredOrchestrationPolicy {
  const mode = continuing ? null : read(POWER + key);
  const stored = continuing ? null : read(POLICY + key);
  const recovered = !mode || !stored ? readTurnArchitecture(previous) : {};
  let parsed: Partial<StoredOrchestrationPolicy> | null = null;
  if (stored) {
    try { parsed = JSON.parse(stored); } catch { /* An invalid selection stays off. */ }
  } else if (Object.keys(recovered).length) {
    parsed = { ...recovered, pinnedRoles: !!recovered.moaRoles, customOrchestration: recovered.customOrchestration ?? undefined };
  }
  const powerMode = mode === 'nexus' || (mode == null && recovered.powerMode === 'nexus') ? 'nexus' : 'standard';
  const moaPreset = ['fastReview', 'milestone', 'deepResearch', 'crossModelCodeReview', 'custom'].includes(parsed?.moaPreset ?? '')
    ? parsed!.moaPreset as MoaPresetId : 'fastReview';
  const orchestrationProfile = ['balanced', 'deep', 'codeUltra', 'researchUltra', 'custom'].includes(parsed?.orchestrationProfile ?? '')
    ? parsed!.orchestrationProfile as OrchestrationProfile : 'balanced';
  const pinned = moaPreset === 'custom' || parsed?.pinnedRoles === true;
  const moaRoles = parsed?.collaborationMode === 'mixtureOfAgents' && pinned ? readMoaRoles(parsed.moaRoles) : undefined;
  const workers = readWorkerRoutes(parsed?.workerRoutes);
  return {
    powerMode, moaPreset, moaRoles, orchestrationProfile,
    ...(workers && {workerRoutes:workers}),
    collaborationMode: parsed?.collaborationMode === 'mixtureOfAgents' && (!pinned || moaRoles) ? 'mixtureOfAgents' : 'direct',
    customOrchestration: { ...DEFAULT_CUSTOM_ORCHESTRATION, ...parsed?.customOrchestration },
  };
}

export function saveChatArchitecture(key: string, policy: StoredOrchestrationPolicy) {
  const {powerMode, moaRoles, workerRoutes, ...orchestration} = policy;
  write(POWER + key, powerMode);
  write(POLICY + key, JSON.stringify({...orchestration, moaRoles: readMoaRoles(moaRoles), pinnedRoles: !!moaRoles,
    workerRoutes:readWorkerRoutes(workerRoutes)}));
}

export function discardChatArchitecture(key: string) {
  write(POWER + key, null);
  write(POLICY + key, null);
}

// Called only once the host has accepted this particular draft. Navigation
// and component remounts cannot decide which chat owns the saved settings.
export function promoteChatArchitecture(projectId: string | null, id: string) {
  const draft = conversationDraftKey(null, projectId);
  const policy = readChatArchitecture(draft);
  saveChatArchitecture(id, policy);
  discardChatArchitecture(draft);
}

export function supportsReview(runtime: 'api' | 'subscription' | 'acp', policy: StoredOrchestrationPolicy) {
  return policy.collaborationMode === 'mixtureOfAgents' && (runtime === 'api'
    || (runtime === 'acp' && !!policy.moaRoles && (policy.moaPreset === 'custom' || policy.moaPreset === 'fastReview')));
}

export function architectureForSend(runtime: 'api' | 'subscription' | 'acp', policy: StoredOrchestrationPolicy) {
  const enabled = supportsReview(runtime, policy);
  return {
    powerMode: policy.powerMode,
    collaborationMode: enabled ? 'mixtureOfAgents' as const : 'direct' as const,
    moaPreset: policy.moaPreset,
    moaRoles: enabled ? policy.moaRoles : undefined,
    ...(policy.workerRoutes && {workerRoutes:policy.workerRoutes}),
    orchestrationProfile: policy.orchestrationProfile,
    customOrchestration: policy.orchestrationProfile === 'custom' ? policy.customOrchestration : null,
  };
}

// A template contains only explicit advisor connections, cadence and host
// limits. It cannot change the actor, workspace, Nexus or approval settings.
export interface AdvisorTeam {
  name: string;
  preset: MoaPresetId | 'direct';
  profile: OrchestrationProfile;
  roles?: MoaRoleModels;
  workerRoutes?: WorkerRoutes;
  custom?: CustomOrchestrationOptions;
}

const TEAMS = 'chat-advisor-teams-v1';
function projectTeam(value: unknown): AdvisorTeam | undefined {
  const team = value as AdvisorTeam;
  if (typeof team?.name !== 'string' || !team.name.trim() || team.name.length > 60
    || !['direct','fastReview','milestone','deepResearch','crossModelCodeReview','custom'].includes(team.preset)
    || !['balanced','deep','codeUltra','researchUltra','custom'].includes(team.profile)) return;
  const roles = readMoaRoles(team.roles);
  const workerRoutes = readWorkerRoutes(team.workerRoutes);
  if ((team.roles && !roles) || (team.workerRoutes && !workerRoutes) || (!roles && !workerRoutes)
    || (team.preset === 'direct' && roles) || (team.preset === 'custom' && !roles)) return;
  const result: AdvisorTeam = {name:team.name.trim(), preset:team.preset, profile:team.profile, roles, workerRoutes};
  if (team.profile === 'custom') {
    const parsed = readTurnArchitecture({
      orchestrationProfile: {kind:'orchestrationProfile',version:1,profile:'custom'},
      customOrchestration: team.custom,
    });
    result.custom = parsed.customOrchestration ?? {};
  }
  return result;
}

export function advisorTeams(): AdvisorTeam[] {
  try {
    const parsed = JSON.parse(read(TEAMS) ?? '[]');
    return Array.isArray(parsed) ? parsed.flatMap(item => projectTeam(item) ?? []) : [];
  } catch { return []; }
}

export function saveAdvisorTeam(team: AdvisorTeam) {
  const entry = projectTeam(team);
  const current = advisorTeams();
  if (!entry || current.some(previous=>previous.name===entry.name)) return current;
  const next = [entry,...current];
  write(TEAMS, JSON.stringify(next));
  return next;
}

export function removeAdvisorTeam(name: string) {
  const next = advisorTeams().filter(team=>team.name!==name);
  write(TEAMS, next.length ? JSON.stringify(next) : null);
  return next;
}
