export type ServiceTier = 'fast' | 'ultrafast';

export interface TurnModelSelection {
  model: string;
  reasoningEnabled: boolean | null;
  reasoningEffort: string | null;
  thinkingBudget: number | null;
  serviceTier?: ServiceTier | null;
}
export interface ModelChoice {
  id: string;
  name: string;
  available?: boolean;
  replacementModelId?: string | null;
  vision: boolean | null;
  serviceTiers?: ServiceTier[];
  reasoning: {
    mode?: string | null;
    disabledMode?: 'between_tools' | 'effort';
    effortLevels: string[];
    defaultEffort?: string | null;
    effortBudgetExclusive?: boolean;
    thinkingBudget?: { enabled?: boolean; minTokens?: number; maxTokens?: number; defaultTokens?: number } | null;
  } | null;
}
export interface ModelChoices {
  connectionId: string;
  modelScopedOptions?: boolean;
  models: ModelChoice[];
  discoverySucceeded: boolean;
  error: string | null;
}
interface ModelProbe { model?: string; externalAgent?: true }
export interface ModelChoicesLoader {
  (connectionId: string, refresh?: boolean, probe?: ModelProbe): Promise<ModelChoices>;
  peek?: (connectionId: string, probe?: ModelProbe) => ModelChoices | undefined;
  subscribe?: (listener: () => void) => () => void;
  generation?: () => number;
}

/** Each transport owns its account/endpoint-scoped cache. Never share across paired hosts. */
export function cachedModelChoices(load: (id: string, probe?: ModelProbe) => Promise<ModelChoices>) {
  type Entry = { id: string; order: number; until: number; value?: ModelChoices; pending?: Promise<ModelChoices> };
  const entries = new Map<string, Entry>();
  const listeners = new Set<() => void>();
  let generation = 0;
  let order = 0;
  // An ACP probe selects a model inside a session. A second model must
  // neither evict its pending request nor inherit its reasoning controls.
  const keyFor = (id: string, probe?: ModelProbe) => JSON.stringify([id, probe?.model, !!probe?.externalAgent]);
  const peek = (id: string, probe?: ModelProbe) => {
    const entry = entries.get(keyFor(id, probe));
    return entry && entry.until > Date.now() ? entry.value : undefined;
  };
  const loader: ModelChoicesLoader = (id, refresh = false, probe) => {
    const key = keyFor(id, probe);
    const current = entries.get(key);
    if (current?.pending) return current.pending;
    if (!refresh && current?.value && current.until > Date.now()) return Promise.resolve(current.value);
    const entry: Entry = { id, order: ++order, until: current?.until ?? 0, value: current?.value };
    entry.pending = load(id, probe).then(value => {
      if (entries.get(key) !== entry) throw new Error('Connection changed during model discovery');
      if (!value || !Array.isArray(value.models) || value.connectionId !== id) throw new Error('Invalid model catalog');
      if (refresh && value.discoverySucceeded) {
        // An authoritative refresh can revoke a model probed under another
        // selection. Do not revive the old inventory when switching back.
        for (const [candidate, record] of entries) {
          if (record.id === id && record.order < entry.order) entries.delete(candidate);
        }
      }
      entry.value = value;
      entry.until = Date.now() + (value.discoverySucceeded ? 120_000 : 15_000);
      return value;
    }).finally(() => {
      entry.pending = undefined;
      // Drop only completed reads. A large catalog must not strand an open picker.
      for (const [candidate, record] of entries) {
        if (!record.pending && (record.until <= Date.now() || entries.size > 32)) entries.delete(candidate);
      }
    });
    entries.delete(key);
    entries.set(key, entry);
    return entry.pending;
  };
  return Object.assign(loader, {
    peek,
    generation: () => generation,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    invalidate() {
      entries.clear();
      generation++;
      listeners.forEach(listener => listener());
    },
  });
}
