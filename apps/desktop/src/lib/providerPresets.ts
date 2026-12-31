import { bindExternalAgentPresets } from './externalAgentDirectory';
import providerPresets from "../../../../shared/provider-presets.json";
import { isChatModelId } from "../../../../shared/chat-model-ids.mjs";
export { isChatModelId };
import subscriptionPresets from "../../../../shared/subscription-runtime-presets.json";
import externalAgentPresets from "../../../../shared/external-agent-presets.json";
import retiredExternalAgents from "../../../../shared/retired-external-agents.json";
import { projectSnapshotModels, type ProviderModelCatalogSnapshot } from './providerModelCatalog';
import type { ProviderStreamingConfig } from '../types/conversation';
import type {
  ProviderCapabilities,
  ProviderModelPreset,
  ReasoningCapability,
} from './providerTypes';
import {
  alibabaWorkspaceRegion,
  attachModelDescriptors,
  canonicalModelProviderId,
  inferModelCatalogRegion,
  modelEndpointId,
  normalizeModelEndpointUrl,
  type LegacyCatalogModel,
  type NativeWebSearchCapability,
} from './modelCatalog';

export type {
  ModelCatalogSource,
  ModelLifecycleStatus,
  ProviderCapabilities,
  ProviderModelPreset,
  ReasoningCapability,
  ReasoningEffortLevel,
  ThinkingBudgetCapability,
} from './providerTypes';

export interface ProviderPreset {
  retired?: boolean;
  runtime?: 'copilot' | 'codex' | 'acp';
  command?: string;
  args?: string[];
  docsUrl?: string;
  registryId?: string;
  registryVersion?: string;
  distribution?: {
    npx?: { package: string; runnerArgs?: string[]; args?: string[]; env?: Record<string, string> };
    uvx?: { package: string; runnerArgs?: string[]; args?: string[]; env?: Record<string, string> };
    binary?: Record<string, { archive: string; cmd: string; args?: string[]; env?: Record<string, string>; sha256?: string }>;
  };
  id: string;
  name: string;
  provider: string;
  baseUrl: string;
  models: ProviderModelPreset[];
  requiresApiKey: boolean;
  apiStyle?: string;
  icon: string;
  description: string;
  capabilities?: ProviderCapabilities;
  nativeWebSearch?: NativeWebSearchCapability;
  streaming?: ProviderStreamingConfig;
}

type RawProviderPreset = Omit<ProviderPreset, 'models'> & { models: LegacyCatalogModel[] };

const apiPresets = providerPresets as RawProviderPreset[];
const apiById = new Map(apiPresets.map(preset => [preset.id, preset]));

/** Built-in provider search needs names and published flags, not a materialized
 * descriptor for every model on every other endpoint. */
export function presetModelMetadata(preset: ProviderPreset): readonly LegacyCatalogModel[] {
  const source = apiById.get(preset.id);
  if (!source || source.provider !== preset.provider) return preset.models;
  return source.models.filter(model => model.status !== 'removed');
}
export const retiredProviderTypes: ReadonlySet<string> = new Set(
  apiPresets
    .filter(preset => preset.retired && !apiPresets.some(active => active.provider === preset.provider && !active.retired))
    .map(preset => preset.provider),
);

const retiredModels = new Map<string, Map<string, LegacyCatalogModel>>();

export function removedProviderModel(presetId: string, modelId: string): LegacyCatalogModel | undefined {
  const normalized = normalizeModelId(modelId);
  const id = presetId === 'google' ? normalized.replace(/^models\//, '') : normalized;
  let index = retiredModels.get(presetId);
  if (!index) {
    const preset = apiById.get(presetId);
    if (!preset) return undefined;
    index = new Map();
    for (const model of preset.models) {
      if (model.status !== 'removed') continue;
      for (const name of [model.id, ...(model.aliases ?? [])]) index.set(normalizeModelId(name), model);
    }
    retiredModels.set(presetId, index);
  }
  return index.get(id);
}

export function isRemovedProviderModel(presetId: string, modelId: string): boolean {
  return Boolean(removedProviderModel(presetId, modelId));
}

// Navigation, icons and connection lists need only endpoint metadata. Keep
// the synchronous array contract and a stable identity on first access.
function projectPreset(preset: RawProviderPreset): ProviderPreset {
  let models: ProviderModelPreset[] | undefined;
  // Object spread would read every catalog getter before the picker opens.
  return Object.create(Object.prototype, {
    ...Object.getOwnPropertyDescriptors(preset),
    models: { enumerable: true, configurable: true, get: () => models ??= projectModels(preset) },
  });
}

function projectModels(preset: RawProviderPreset) {
  return attachModelDescriptors(preset.models.filter(model => model.status !== 'removed'), {
    surface: 'text',
    providerId: canonicalModelProviderId(preset.id, preset.provider),
    endpointId: modelEndpointId('text', preset.id),
    region: inferModelCatalogRegion(preset.baseUrl),
    apiStyle: preset.apiStyle ?? (preset.provider === 'anthropic'
      ? 'anthropic_messages'
      : preset.provider === 'google'
        ? 'gemini_generate_content'
        : preset.provider === 'ollama'
          ? 'ollama_chat'
          : 'openai_chat'),
  }) as ProviderModelPreset[];
}

export const PROVIDER_PRESETS = ([...apiPresets, ...subscriptionPresets, ...externalAgentPresets] as RawProviderPreset[]).map(projectPreset);
const apiByEndpoint = new Map<string, ProviderPreset>();
for (const preset of PROVIDER_PRESETS) {
  if (!preset.baseUrl) continue;
  const key = JSON.stringify([preset.provider, normalizePresetBaseUrl(preset.baseUrl)]);
  if (!apiByEndpoint.has(key)) apiByEndpoint.set(key, preset);
}

/** The backend owns ACP versions and new directory entries. Keep the shared
 * fallback for offline/browser startup, then replace that slice atomically. */
bindExternalAgentPresets(presets => {
  const retained = PROVIDER_PRESETS.filter(preset => preset.runtime !== 'acp');
  const supported = presets.filter(preset => !retiredExternalAgents.some(id => preset.registryId === id || preset.provider === `acp_${id.replace(/-/g, '_')}`));
  PROVIDER_PRESETS.splice(0, PROVIDER_PRESETS.length, ...retained, ...supported);
});

export function normalizePresetBaseUrl(baseUrl: string | null | undefined): string {
  const endpoint = normalizeModelEndpointUrl(baseUrl);
  // Share model metadata only. Transport and credential lookups keep the configured host.
  if (endpoint === 'https://api.grok.com/v1') return 'https://api.x.ai/v1';
  if (endpoint === 'https://api.moonshot.cn/v1') return 'https://api.moonshot.ai/v1';
  if (endpoint === 'https://api.deepseek.com/v1') return 'https://api.deepseek.com/';
  return endpoint;
}

function providerKeyForPresetLookup(provider: string, normalizedBaseUrl: string): string {
  const isLegacyQwenPayg = provider === "qwen"
    && (alibabaWorkspaceRegion(normalizedBaseUrl) !== null ||
      apiByEndpoint.has(JSON.stringify(['alibaba_model_studio', normalizedBaseUrl])));
  return isLegacyQwenPayg ? "alibaba_model_studio" : provider;
}

function cloudPresetId(provider: string, baseUrl: string): string | null {
  if (provider !== 'vertex' && provider !== 'bedrock') return null;
  try {
    const url = new URL(baseUrl);
    if (url.protocol !== 'https:' || url.port || url.username || url.password || url.search || url.hash) return null;
    const path = url.pathname.replace(/\/+$/, '');
    if (provider === 'bedrock') return /^bedrock-runtime\.[a-z0-9-]+\.amazonaws\.com(?:\.cn)?$/.test(url.hostname) && !path ? 'bedrock' : null;
    const multiRegion = /^aiplatform\.(us|eu)\.rep\.googleapis\.com$/.exec(url.hostname)?.[1];
    if (!multiRegion && url.hostname !== 'aiplatform.googleapis.com' && !url.hostname.endsWith('-aiplatform.googleapis.com')) return null;
    const match = path.match(/^\/v1\/projects\/[^/]+\/locations\/([^/]+)\/publishers\/(google|anthropic)$/);
    if (!match || (multiRegion && multiRegion !== match[1])) return null;
    return match[2] === 'google' ? 'vertex' : 'vertex-anthropic';
  } catch { return null; }
}

export function findProviderPreset(input: {
  provider: string;
  baseUrl?: string | null;
}): ProviderPreset | null {
  const provider = input.provider.trim();
  if (input.baseUrl?.trim()) {
    try {
      const url = new URL(input.baseUrl);
      if (url.username || url.password || url.href.includes('?') || url.href.includes('#')) return null;
    } catch { return null; }
  }
  const normalizedBaseUrl = normalizePresetBaseUrl(input.baseUrl);
  const lookupProvider = providerKeyForPresetLookup(provider, normalizedBaseUrl);

  if (normalizedBaseUrl) {
    const exactMatch = apiByEndpoint.get(JSON.stringify([lookupProvider, normalizedBaseUrl]));
    if (exactMatch) {
      return exactMatch;
    }
    // Alibaba recommends workspace-dedicated PAYG hosts in production. They
    // share their regional model contract while credentials and cache identities
    // remain bound to the exact workspace URL elsewhere.
    const region = lookupProvider === 'alibaba_model_studio' ? alibabaWorkspaceRegion(input.baseUrl ?? '') : null;
    const workspacePresetId = region === 'cn-beijing' ? 'alibaba-model-studio'
      : region === 'ap-southeast-1' ? 'qwen-cloud-intl' : null;
    if (workspacePresetId) {
      return PROVIDER_PRESETS.find((preset) => preset.id === workspacePresetId) ?? null;
    }
    const cloudId = cloudPresetId(lookupProvider, normalizedBaseUrl);
    if (cloudId) return PROVIDER_PRESETS.find(preset => preset.id === cloudId) ?? null;
    // A configured endpoint is part of the capability identity. Familiar
    // provider labels or hosts must not make an edited endpoint inherit an
    // official model/reasoning contract.
    return null;
  }

  const providerMatches = PROVIDER_PRESETS.filter(
    (preset) => preset.provider === lookupProvider,
  );
  const compact = (value: string) => value.toLowerCase().replace(/[^a-z0-9]/g, '');
  const defaultMatch = providerMatches.find((preset) => compact(preset.id) === compact(lookupProvider));
  if (defaultMatch) {
    return defaultMatch;
  }
  if (providerMatches.length === 1) {
    return providerMatches[0];
  }

  return null;
}

function normalizeModelId(model: string | null | undefined): string {
  return (model ?? "").trim().toLowerCase();
}

const modelIndexes = new WeakMap<ProviderModelPreset[], Map<string, ProviderModelPreset>>();

function lookupModel(preset: ProviderPreset, modelId?: string | null): ProviderModelPreset | null {
  const normalized = normalizeModelId(modelId);
  if (!normalized) return null;
  const models = preset.models;
  let index = modelIndexes.get(models);
  if (!index) {
    index = new Map();
    for (const model of models) {
      for (const name of [model.id, ...model.descriptor.aliases]) {
        const key = normalizeModelId(name);
        if (!index.has(key)) index.set(key, model);
      }
    }
    modelIndexes.set(models, index);
  }
  return index.get(normalized) ?? null;
}

export function findProviderModelPreset(input: {
  provider: string;
  baseUrl?: string | null;
  model?: string | null;
}): ProviderModelPreset | null {
  const preset = findProviderPreset(input);
  return preset ? lookupModel(preset, input.model) : null;
}

function hasCapabilities(capabilities: ProviderCapabilities): boolean {
  return Object.keys(capabilities).length > 0;
}

function mergeCapabilities(
  providerCapabilities: ProviderCapabilities | undefined,
  modelCapabilities: ProviderCapabilities | undefined,
): ProviderCapabilities | null {
  const merged: ProviderCapabilities = {};

  if (providerCapabilities) {
    Object.assign(merged, providerCapabilities);
  }
  if (modelCapabilities) {
    Object.assign(merged, modelCapabilities);
  }

  return hasCapabilities(merged) ? merged : null;
}

export function getProviderModelCapabilities(input: {
  provider: string;
  baseUrl?: string | null;
  model?: string | null;
}): ProviderCapabilities | null {
  const preset = findProviderPreset(input);
  if (!preset) {
    return null;
  }

  return mergeCapabilities(
    preset.capabilities,
    lookupModel(preset, input.model)?.capabilities,
  );
}

export function getReasoningCapability(input: {
  provider: string;
  baseUrl?: string | null;
  model?: string | null;
}): ReasoningCapability | null {
  return getProviderModelCapabilities(input)?.reasoning ?? null;
}

export function modelServiceTiers(model?: ProviderModelPreset, now = Date.now()) {
  const capabilities = model?.capabilities;
  if (model?.descriptor.availableToCredential === false
    || (capabilities?.serviceTiersUntil && !(now < Date.parse(capabilities.serviceTiersUntil)))) return undefined;
  return capabilities?.serviceTiers;
}

/** A persisted discovery may predate the installed bundle. Preserve its account
 * evidence while exposing new bundled models with their original access status. */
export function resolveProviderModelCatalog(snapshot: ProviderModelCatalogSnapshot) {
  const observed = projectSnapshotModels(snapshot);
  const preset = findProviderPreset(snapshot);
  const nativeOpenAi = preset?.id === 'openai';
  const bundled = new Map(preset?.models.map(model => [model.id.trim().toLowerCase(), model]));
  const tombstones = new Set<string>();
  const markRemoved = (id: string, aliases: readonly string[] = []) => {
    for (const name of [id, ...aliases]) tombstones.add(name.trim().toLowerCase());
  };
  for (const descriptor of [...(snapshot.tombstones ?? []), ...(snapshot.descriptors ?? []).filter(model => model.lifecycle === 'removed')]) {
    markRemoved(descriptor.id, descriptor.aliases);
  }
  for (const model of snapshot.models) {
    if (model.status === 'removed') markRemoved(model.id, model.aliases);
  }
  const isRemoved = (id: string) => tombstones.has(normalizeModelId(id))
    || Boolean(preset && isRemovedProviderModel(preset.id, id));
  // Keep the current release's picker order. An older account snapshot can
  // contribute access and additional IDs without burying newly shipped rows.
  const byId = new Map(bundled);
  for (const observation of observed) {
    const id = normalizeModelId(observation.id);
    const current = bundled.get(id);
    const bundledTiers = current?.capabilities?.serviceTiers;
    let model = bundledTiers
      ? { ...observation, capabilities: { ...observation.capabilities,
        serviceTiers: observation.capabilities?.serviceTiers ?? bundledTiers,
        serviceTiersUntil: current?.capabilities?.serviceTiersUntil ?? observation.capabilities?.serviceTiersUntil } }
      : observation;
    // A cached discovery result can predate the mutually exclusive controls.
    // Preserve account availability but do not let a stale flag re-enable
    // saving an effort level and the numeric editor default together.
    const observedReasoning = model.capabilities?.reasoning;
    if (current?.capabilities?.reasoning?.effortBudgetExclusive && observedReasoning
      && !observedReasoning.effortBudgetExclusive) {
      const reasoning = { ...observedReasoning, effortBudgetExclusive: true };
      model = { ...model, capabilities: { ...model.capabilities, reasoning },
        descriptor: { ...model.descriptor, capabilities: { ...model.descriptor.capabilities, reasoning } } };
    }
    // A previously persisted OpenRouter snapshot can still have the bare upstream name.
    if (preset?.id === 'openrouter' && id === 'upstage/solar-pro-4-contributor' && current) {
      model = {
        ...model,
        name: current.name,
        descriptor: { ...model.descriptor, displayName: current.descriptor.displayName },
      };
    }
    // Alibaba still accepts the legacy Token Plan ID, which the vendor routes at standard rates.
    // A live presence or stale catalog name is not evidence that its preview has been restored.
    if ((preset?.id === 'qwen-token-plan-cn' || preset?.id === 'qwen-token-plan-global')
      && id === 'qwen4-max-preview' && current?.descriptor.lifecycle === 'deprecated') {
      model = {
        ...model,
        name: current.name,
        status: current.status,
        descriptor: {
          ...model.descriptor,
          displayName: current.descriptor.displayName,
          lifecycle: current.descriptor.lifecycle,
          deprecationDate: current.descriptor.deprecationDate,
          replacementModelId: current.descriptor.replacementModelId,
        },
      };
    }
    const verified = Date.parse(model.descriptor.lastVerifiedAt ?? '');
    // A previous release may have cached the model before its contract changed.
    // Account availability and inference receipts are independent of that contract.
    if (current && Date.parse(current.descriptor.lastVerifiedAt ?? '') > (Number.isFinite(verified) ? verified : Date.parse(snapshot.refreshedAt))) {
      byId.set(id, { ...current, descriptor: { ...current.descriptor,
        availableToCredential: model.descriptor.availableToCredential,
        productReadiness: model.descriptor.productReadiness === 'callable' && current.descriptor.productReadiness !== 'product_ready'
          ? 'callable' : current.descriptor.productReadiness,
      } });
    } else if (current && model.descriptor.lifecycle !== 'deprecated'
        && (current.tagKey !== model.tagKey || current.recommended !== model.recommended)) {
      byId.set(id, {
        ...model,
        tagKey: current.tagKey,
        recommended: current.recommended,
        descriptor: { ...model.descriptor, recommended: current.descriptor.recommended },
      });
    } else byId.set(id, model);
  }
  if (nativeOpenAi) {
    const today = new Date().toISOString().slice(0, 10);
    for (const { descriptor } of byId.values()) {
      if (descriptor.lifecycle === 'deprecated' && descriptor.deprecationDate && descriptor.deprecationDate < today) {
        markRemoved(descriptor.id, descriptor.aliases);
      }
    }
  } else {
    for (const model of [...(preset?.models ?? []), ...observed]) {
      if ([model.id, ...model.descriptor.aliases].some(isRemoved)) {
        markRemoved(model.id, model.descriptor.aliases);
      }
    }
  }
  const isChat = (model: ProviderModelPreset) => isChatModelId(model.id, preset?.id)
    && model.descriptor.inputModalities.includes('text') && model.descriptor.outputModalities.includes('text');
  const canSuggest = (id: string) => {
    const model = byId.get(normalizeModelId(id));
    return !isRemoved(id) && (model ? isChat(model) : isChatModelId(id, preset?.id));
  };
  return { models: [...byId.values()].filter(model => !isRemoved(model.id) && isChat(model)), isRemoved, canSuggest };
}

export function catalogModelsForSnapshot(snapshot: ProviderModelCatalogSnapshot): ProviderModelPreset[] {
  return resolveProviderModelCatalog(snapshot).models;
}
