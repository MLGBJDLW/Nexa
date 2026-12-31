import { invoke } from '@tauri-apps/api/core';
import type { CopilotModelSummary } from './api';

export interface SubscriptionCatalogState {
  provider: string;
  models: CopilotModelSummary[] | null;
  loading: boolean;
  error: string | null;
  updatedAt: number;
}

const TTL_MS = 5 * 60_000;
const RETRY_DELAY_MS = 30_000;

const listeners = new Set<() => void>();
const invalidations = new Set<() => void>();

/** Model choices and worker bindings are derived from the same native accounts. */
export function onRuntimeCatalogInvalidated(listener: () => void) {
  invalidations.add(listener);
  return () => { invalidations.delete(listener); };
}
let snapshots: Record<string, SubscriptionCatalogState> = {};
interface ModelCheck { at: number; error?: string; efforts?: string[] }
interface ProfileDiscovery {
  provider: string;
  agentConfigId?: string;
  latest: string;
  checks: Map<string, ModelCheck>;
  pending: Map<string, Promise<CopilotModelSummary[]>>;
}
const profiles = new Map<string, ProfileDiscovery>();
const accountIdentities = new Map<string, string | null>();

function discovery(key: string, provider: string, agentConfigId?: string): ProfileDiscovery {
  let profile = profiles.get(key);
  if (!profile) {
    profile = { provider, agentConfigId, latest: '', checks: new Map(), pending: new Map() };
    profiles.set(key, profile);
  }
  return profile;
}

export function reconcileSubscriptionAccount(provider: string, identity: string | null, models?: CopilotModelSummary[]): void {
  const previous = accountIdentities.get(provider);
  accountIdentities.set(provider, identity);
  // Chat can discover models before anyone opens the account panel. That
  // first catalog has no verified owner, even if its TTL has not expired.
  // A successful empty inventory revokes stale choices, including those
  // being resolved by an older refresh for the same account.
  if (identity === null || previous !== identity || models?.length === 0) invalidateSubscriptionModels(provider);
  // A verified Copilot account read already contains the editor model list.
  // Reuse it without racing a separate, explicit model refresh.
  if (identity && models && !profiles.get(provider)?.pending.size) {
    const now = Date.now();
    discovery(provider, provider).checks.set('', { at: now });
    publish(provider, { provider, models, loading: false, error: null, updatedAt: now });
  }
}

export const getSubscriptionCatalogs = () => snapshots;
export function subscribeSubscriptionCatalogs(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function publish(provider: string, state: SubscriptionCatalogState): void {
  snapshots = { ...snapshots, [provider]: state };
  listeners.forEach(listener => listener());
}

function invalidate(matches: (profile: ProfileDiscovery, key: string) => boolean): void {
  let next: typeof snapshots | undefined;
  for (const [key, profile] of profiles) {
    if (!matches(profile, key)) continue;
    profiles.delete(key);
    next ??= { ...snapshots };
    delete next[key];
  }
  if (!next) return;
  snapshots = next;
  listeners.forEach(listener => listener());
}

export function invalidateSubscriptionModels(key: string): void {
  invalidate((_, candidate) => candidate === key);
  invalidations.forEach(listener => listener());
}

// Native accounts are shared, while every ACP launch owns a separate model list.
export function invalidateExternalAgentCatalogs(scope: { provider: string } | { agentConfigId: string }): void {
  invalidate(profile => !!profile.agentConfigId && ('provider' in scope
    ? profile.provider === scope.provider : profile.agentConfigId === scope.agentConfigId));
  invalidations.forEach(listener => listener());
}

export function runtimeCatalogKey(provider: string, agentConfigId?: string): string {
  return agentConfigId ? JSON.stringify([provider, agentConfigId]) : provider;
}

export function loadSubscriptionModels(provider: string, force = false, agentConfigId?: string, model?: string): Promise<CopilotModelSummary[]> {
  const key = runtimeCatalogKey(provider, agentConfigId);
  const target = agentConfigId ? model : undefined;
  const requestKey = target ?? '';
  const profile = discovery(key, provider, agentConfigId);
  profile.latest = requestKey;
  const cached = snapshots[key];
  const running = profile.pending.get(requestKey);
  if (running) {
    if (cached && !cached.loading) publish(key, { ...cached, loading: true, error: null });
    return running;
  }
  const checked = profile.checks.get(requestKey);
  if (!force && checked && Date.now() - checked.at < (checked.error ? RETRY_DELAY_MS : TTL_MS)) {
    if (cached && (cached.loading || cached.error !== (checked.error ?? null))) {
      publish(key, { ...cached, loading: false, error: checked.error ?? null });
    }
    return checked.error ? Promise.reject(new Error(checked.error)) : Promise.resolve(cached?.models ?? []);
  }
  // Native runtimes bound each protocol stage, including cold ACP installation.
  // The profile object also identifies the request generation. Dropping it
  // retires late results without storing tombstones for every deleted profile.
  const request = invoke<CopilotModelSummary[]>('list_subscription_models_cmd', {
    provider, ...(agentConfigId ? { agentConfigId, model: target } : {}),
  }).then(models => {
    if (profiles.get(key) !== profile) throw new Error('Subscription account changed. Refresh models.');
    const now = Date.now();
    for (const [id, check] of profile.checks) if (now - check.at >= TTL_MS) profile.checks.delete(id);
    const efforts = target ? models.find(item => item.id === target)?.reasoningEfforts : undefined;
    profile.checks.set(requestKey, { at: now, efforts });
    const current = snapshots[key];
    const latest = profile.latest === requestKey;
    // A late response can confirm its own model's controls, while the newest
    // request owns the available model list and the visible loading/error state.
    const catalog = latest || !current?.models ? models : current.models;
    const merged = agentConfigId ? catalog.map(item => {
      const observed = profile.checks.get(item.id)?.efforts;
      return observed && observed !== item.reasoningEfforts ? { ...item, reasoningEfforts: observed } : item;
    }) : catalog;
    publish(key, latest ? { provider, models: merged, loading: false, error: null, updatedAt: now }
      : { ...current, models: merged });
    if (force && latest) invalidations.forEach(listener => listener());
    return latest ? merged : models;
  }).catch(error => {
    if (profiles.get(key) === profile) {
      profile.checks.set(requestKey, { at: Date.now(), error: String(error) });
      if (profile.latest === requestKey) publish(key, { provider, models: snapshots[key]?.models ?? null, loading: false, error: String(error), updatedAt: Date.now() });
    }
    throw error;
  }).finally(() => {
    profile.pending.delete(requestKey);
  });
  profile.pending.set(requestKey, request);
  publish(key, { provider, models: cached?.models ?? null, loading: true, error: null, updatedAt: cached?.updatedAt ?? 0 });
  return request;
}
