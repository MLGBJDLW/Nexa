import catalog from '../../../../shared/system-one-provider-presets.json';
import type { SystemOneConfig } from '../types/conversation';
import { normalizeModelEndpointUrl } from './modelCatalog';
import { credentialFeatureEndpoint, featureCredential, type ProviderCredentialConfig } from './providerCredentials';

export const SYSTEM_ONE_PROVIDERS = catalog;
export const DEFAULT_SYSTEM_ONE_CONFIG: SystemOneConfig = {
  enabled: false, provider: 'typesafe', apiKey: '', model: '', baseUrl: null,
};

export function systemOneModelRemoved(provider: string, model: string): boolean {
  const id = model.trim();
  return (provider === 'siliconflow-cn' && id === 'diffusiongemma')
    || (catalog.find(preset => preset.id === provider)?.models.some(row => row.id === id && row.status === 'removed') ?? false);
}

export function systemOneBaseUrl(config: SystemOneConfig): string | null {
  const preset = SYSTEM_ONE_PROVIDERS.find(item => item.id === config.provider);
  if (!preset) return null;
  const base = config.baseUrl?.trim() || preset.baseUrl;
  if (!preset.baseUrl) return credentialFeatureEndpoint(config, 'systemOne', preset);
  try {
    const url = new URL(base);
    return !url.username && !url.password && normalizeModelEndpointUrl(base) === preset.baseUrl ? preset.baseUrl : null;
  } catch { return null; }
}

export function changeSystemOneProvider(config: SystemOneConfig, provider: string, connections: ProviderCredentialConfig[] = []): SystemOneConfig {
  const preset = SYSTEM_ONE_PROVIDERS.find(item => item.id === provider);
  if (!preset || preset.id === config.provider) return config;
  const publicModels = preset.models.filter(model => model.access === 'public'
    && (model.status === 'active' || model.status === 'preview'));
  // Route order is arbitrary. Without a recommendation, let the user choose
  // between models with different prices, capabilities and access conditions.
  const model = publicModels.find(model => model.status === 'active' && 'recommended' in model && model.recommended)
    ?? (publicModels.length === 1 ? publicModels[0] : undefined);
  const workspaces = !preset.baseUrl
    ? connections.filter(source => source.apiKey.trim() && credentialFeatureEndpoint(source, 'systemOne', preset)) : [];
  const workspace = workspaces.find(source => source.isDefault)
    ?? (new Set(workspaces.map(source => normalizeModelEndpointUrl(source.baseUrl))).size === 1 ? workspaces[0] : null);
  return { ...config, provider: preset.id, connectionId: null, model: model?.id ?? '', baseUrl: preset.baseUrl || workspace?.baseUrl || null, apiKey: '' };
}

export function systemOneCredential(config: SystemOneConfig, connections: ProviderCredentialConfig[]) {
  const endpoint = systemOneBaseUrl(config);
  return endpoint ? featureCredential(connections, 'systemOne', catalog.filter(p => p.id === config.provider), config.provider, endpoint, config.connectionId) : null;
}

export function systemOneConfigured(config: SystemOneConfig, inheritedKey: boolean): boolean {
  const preset = SYSTEM_ONE_PROVIDERS.find(item => item.id === config.provider);
  const model = config.model.trim();
  return Boolean(systemOneBaseUrl(config) && (config.apiKey.trim() || inheritedKey)
    && model && !systemOneModelRemoved(config.provider, model)
    && (!preset?.requiresListedModel || preset.models.some(row => row.id === model)));
}
