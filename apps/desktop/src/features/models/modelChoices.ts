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
export type ModelChoicesLoader = (connectionId: string, refresh?: boolean, probe?: ModelProbe) => Promise<ModelChoices>;

/** Each transport owns its account/endpoint-scoped cache. Never share across paired hosts. */
export function cachedModelChoices(load: (id: string, probe?: ModelProbe) => Promise<ModelChoices>): ModelChoicesLoader & { invalidate: () => void } {
  const entries = new Map<string, { probe?: ModelProbe; at: number; value?: ModelChoices; pending?: Promise<ModelChoices> }>();
  const loader: ModelChoicesLoader = (id, refresh = false, probe) => {
    const previous = entries.get(id);
    const current = previous?.probe?.model === probe?.model && previous?.probe?.externalAgent === probe?.externalAgent ? previous : undefined;
    if (current?.pending) return current.pending;
    if (!refresh && current?.value && Date.now() - current.at < 120_000) return Promise.resolve(current.value);
    const entry = { probe, at: Date.now(), value: current?.value, pending: undefined as Promise<ModelChoices> | undefined };
    entry.pending = load(id, probe).then(value => {
      if (!value || !Array.isArray(value.models) || value.connectionId !== id) throw new Error('Invalid model catalog');
      entry.value = value;
      entry.at = Date.now();
      return value;
    }).finally(() => { entry.pending = undefined; });
    entries.set(id, entry);
    return entry.pending;
  };
  return Object.assign(loader, { invalidate: () => entries.clear() });
}
