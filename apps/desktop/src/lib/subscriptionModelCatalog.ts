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
let snapshots: Record<string, SubscriptionCatalogState> = {};
const pending = new Map<string, Promise<CopilotModelSummary[]>>();
interface ModelCheck { at: number; error?: string; efforts?: string[] }
interface ProfileDiscovery { latest: string; checks: Map<string, ModelCheck> }
const profiles = new Map<string, ProfileDiscovery>();
const generations = new Map<string, number>();
const accountIdentities = new Map<string, string | null>();

export function reconcileSubscriptionAccount(provider: string, identity: string | null): void {
  const previous = accountIdentities.get(provider);
  accountIdentities.set(provider, identity);
  if (previous !== undefined && previous !== identity) invalidateSubscriptionModels(provider);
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

/** Native subscription credentials are owned by one account per runtime.
 * Keep this cache in memory and invalidate it across account transitions.
 * A late result from the previous account must never repopulate the cache.
 */
export function invalidateSubscriptionModels(provider: string): void {
  generations.set(provider, (generations.get(provider) ?? 0) + 1);
  profiles.delete(provider);
  for (const key of pending.keys()) {
    if (key === provider || key.startsWith(provider + '\0')) pending.delete(key);
  }
  const next = { ...snapshots };
  delete next[provider];
  snapshots = next;
  listeners.forEach(listener => listener());
}

export function runtimeCatalogKey(provider: string, agentConfigId?: string): string {
  return agentConfigId ? JSON.stringify([provider, agentConfigId]) : provider;
}

export function loadSubscriptionModels(provider: string, force = false, agentConfigId?: string, model?: string): Promise<CopilotModelSummary[]> {
  const key = runtimeCatalogKey(provider, agentConfigId);
  const target = agentConfigId ? model : undefined;
  const requestKey = target ? key + '\0' + target : key;
  const profile = profiles.get(key) ?? { latest: requestKey, checks: new Map<string, ModelCheck>() };
  profile.latest = requestKey;
  profiles.set(key, profile);
  const cached = snapshots[key];
  const running = pending.get(requestKey);
  if (running) {
    if (cached && !cached.loading) publish(key, { ...cached, loading: true, error: null });
    return running;
  }
  const checked = profile.checks.get(target ?? '');
  if (!force && checked && Date.now() - checked.at < (checked.error ? RETRY_DELAY_MS : TTL_MS)) {
    if (cached && (cached.loading || cached.error !== (checked.error ?? null))) {
      publish(key, { ...cached, loading: false, error: checked.error ?? null });
    }
    return checked.error ? Promise.reject(new Error(checked.error)) : Promise.resolve(cached?.models ?? []);
  }
  const generation = generations.get(key) ?? 0;
  // Native runtimes bound each protocol stage, including cold ACP installation.
  // Keep the original request shared until it settles.
  const request = invoke<CopilotModelSummary[]>('list_subscription_models_cmd', {
    provider, ...(agentConfigId ? { agentConfigId, model: target } : {}),
  }).then(models => {
    if ((generations.get(key) ?? 0) !== generation) throw new Error('Subscription account changed. Refresh models.');
    const now = Date.now();
    for (const [id, check] of profile.checks) if (now - check.at >= TTL_MS) profile.checks.delete(id);
    const efforts = target ? models.find(item => item.id === target)?.reasoningEfforts : undefined;
    profile.checks.set(target ?? '', { at: now, efforts });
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
    return latest ? merged : models;
  }).catch(error => {
    if ((generations.get(key) ?? 0) === generation) {
      profile.checks.set(target ?? '', { at: Date.now(), error: String(error) });
      if (profile.latest === requestKey) publish(key, { provider, models: snapshots[key]?.models ?? null, loading: false, error: String(error), updatedAt: Date.now() });
    }
    throw error;
  }).finally(() => {
    if (pending.get(requestKey) === request) pending.delete(requestKey);
  });
  pending.set(requestKey, request);
  publish(key, { provider, models: cached?.models ?? null, loading: true, error: null, updatedAt: cached?.updatedAt ?? 0 });
  return request;
}
