import type { TranslationKey } from '../i18n';
import type {
  ReasoningCapability,
  ReasoningEffortLevel,
} from './providerPresets';

const REASONING_EFFORT_LABEL_KEYS: Record<ReasoningEffortLevel, TranslationKey> = {
  none: 'settings.reasoningNone',
  minimal: 'settings.reasoningMinimal',
  low: 'settings.reasoningLow',
  medium: 'settings.reasoningMedium',
  high: 'settings.reasoningHigh',
  max: 'settings.reasoningMax',
  xhigh: 'settings.reasoningXHigh',
  ultra: 'settings.reasoningUltra',
  persistent: 'settings.reasoningPersistent',
};

export function isReasoningEffort(effort: string): effort is ReasoningEffortLevel {
  return Object.prototype.hasOwnProperty.call(REASONING_EFFORT_LABEL_KEYS, effort);
}

export function reasoningEffortLabel(t: (key: TranslationKey) => string, effort: string): string {
  if (effort === 'on') return t('chat.reasoningOn');
  return isReasoningEffort(effort) ? t(REASONING_EFFORT_LABEL_KEYS[effort]) : effort;
}

export function usesDiscoveredReasoning(provider?: string) {
  return provider === 'strata' || provider === 'ollama' || provider === 'lm_studio' || provider === 'custom';
}

export function defaultReasoningEffort(
  capability: ReasoningCapability | null,
): string | null {
  const levels = capability?.effortLevels?.filter(level => level !== 'none' || capability.disabledMode === 'effort') ?? [];
  if (levels.length === 0) return null;
  return capability?.defaultEffort && levels.includes(capability.defaultEffort)
    ? capability.defaultEffort
    : levels.includes('medium') ? 'medium' : levels.find(level => level !== 'none') ?? null;
}

export function normalizeReasoningEffort(
  value: string | null,
  capability: ReasoningCapability | null,
): string | null {
  if (value == null && capability?.disabledMode === 'effort') return null;
  const levels = capability?.effortLevels?.filter(level => level !== 'none' || capability.disabledMode === 'effort') ?? [];
  if (levels.length === 0) return null;
  return value !== null && levels.includes(value)
    ? value
    : defaultReasoningEffort(capability);
}

export function defaultThinkingBudget(
  capability: ReasoningCapability | null,
): number | null {
  const budget = capability?.thinkingBudget;
  return budget?.enabled ? budget.defaultTokens ?? null : null;
}

/** A saved numeric draft must not override a named level on exclusive routes.
 * A budget-only choice is explicit, even if it matches the editor suggestion. */
export function selectedThinkingBudget(
  capability: Pick<ReasoningCapability, 'effortBudgetExclusive' | 'effortLevels'> | null | undefined,
  effort: string | null | undefined,
  budget: number | null | undefined,
): number | null {
  if (effort && capability?.effortBudgetExclusive && capability.effortLevels?.includes(effort)) {
    return null;
  }
  return budget ?? null;
}

export function normalizeThinkingBudget(
  value: number | null,
  capability: ReasoningCapability | null,
): number | null {
  const budget = capability?.thinkingBudget;
  if (!budget?.enabled) return null;
  const fallback = defaultThinkingBudget(capability);
  if ((!Number.isFinite(value) || value === null) && fallback === null) return null;
  let next = Number.isFinite(value) && value !== null ? value : fallback!;
  next = Math.max(next, budget.minTokens ?? 1, 1);
  if (budget.maxTokens != null) next = Math.min(next, budget.maxTokens);
  return Math.round(next);
}

export function thinkingBudgetOptions(capability: ReasoningCapability | null): number[] {
  const budget = capability?.thinkingBudget;
  if (!budget?.enabled) return [];
  const fallback = defaultThinkingBudget(capability);
  const candidates = [
    budget.minTokens,
    fallback == null ? undefined : Math.round(fallback / 2),
    fallback,
    budget.maxTokens,
  ];
  return Array.from(new Set(candidates
    .map((candidate) => normalizeThinkingBudget(candidate ?? null, capability))
    .filter((candidate): candidate is number => candidate !== null)))
    .sort((left, right) => left - right);
}
