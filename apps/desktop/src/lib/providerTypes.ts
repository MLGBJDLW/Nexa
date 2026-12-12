import type { ModelDescriptor, ModelModality } from './modelCatalog';
import type { ServiceTier } from '../features/models/modelChoices';

export type ReasoningEffortLevel =
  | 'none'
  | 'minimal'
  | 'low'
  | 'medium'
  | 'high'
  | 'max'
  | 'xhigh'
  | 'ultra'
  | 'persistent';

export interface ThinkingBudgetCapability {
  enabled: boolean;
  defaultTokens?: number;
  minTokens?: number;
  maxTokens?: number;
  step?: number;
  allowZero?: boolean;
}

export interface ReasoningCapability {
  mode?: 'always' | 'optional';
  disabledMode?: 'between_tools' | 'effort';
  effortLevels?: string[];
  /** ACP choices are opaque runtime IDs, not API-provider effort enums. */
  nativeEffortLevels?: string[];
  defaultEffort?: string;
  defaultEnabled?: boolean;
  effortBudgetExclusive?: boolean;
  thinkingBudget?: ThinkingBudgetCapability;
}

export interface ProviderCapabilities {
  reasoning?: ReasoningCapability | null;
  vision?: boolean | null;
  serviceTiers?: ServiceTier[];
  serviceTiersUntil?: string;
}

export type ModelCatalogSource = 'official' | 'discovered' | 'curated';
export type ModelLifecycleStatus =
  | 'active'
  | 'preview'
  | 'gated'
  | 'legacy'
  | 'deprecated'
  | 'removed';

export interface ProviderModelPreset {
  id: string;
  name: string;
  tagKey?: string;
  recommended?: boolean;
  capabilities?: ProviderCapabilities;
  source?: ModelCatalogSource;
  status?: ModelLifecycleStatus;
  regions?: string[];
  lastVerifiedAt?: string | null;
  modalities?: ModelModality[];
  supportsTools?: boolean | null;
  supportsStructuredOutput?: boolean | null;
  reasoningEfforts?: string[];
  descriptor: ModelDescriptor;
}
