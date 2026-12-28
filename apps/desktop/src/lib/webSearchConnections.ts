import { credentialFeatureEndpoint } from './providerCredentials';
import type { WebSearchCustomProviderConfig } from '../types/conversation';

export const deepSeekSearchProvider: WebSearchCustomProviderConfig = {
  id: 'deepseek', preset: 'deepseek', name: 'DeepSeek Search & Fetch', enabled: false, apiKey: '',
  baseUrl: 'https://api.deepseek.com/v1/tools/search', priority: 15,
};

export const bailianSearchProvider: WebSearchCustomProviderConfig = {
  id: 'bailian', preset: 'bailian', name: 'Alibaba Cloud Model Studio Search', enabled: false, apiKey: '',
  baseUrl: 'https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation', priority: 50,
};

export const accountSearchProviders = [deepSeekSearchProvider, bailianSearchProvider];

export interface SearchAccount {
  id: string;
  name: string;
  model: string;
  provider: string;
  baseUrl: string | null;
  hasApiKey?: boolean;
  supportsBailianSearch?: boolean;
}

export function searchAccountOptions(provider: WebSearchCustomProviderConfig, accounts: SearchAccount[]) {
  const preset = accountSearchProviders.find(row => row.preset === provider.preset);
  if (!preset) return [];
  return accounts.flatMap(account => {
    // Phone accounts carry capability flags only. Never copy a saved key into the search form.
    if (!account.hasApiKey && !(preset.preset === 'bailian' && account.supportsBailianSearch)) return [];
    const endpoint = credentialFeatureEndpoint(account, 'webSearch', preset);
    return endpoint ? [{ id: account.id, label: [account.name, account.model, account.id.slice(-6)].join(' · '), endpoint }] : [];
  });
}

export function searchActivation(provider: WebSearchCustomProviderConfig, accounts: SearchAccount[], enabled: boolean) {
  if (!enabled || provider.apiKey.trim() || provider.connectionId) return { enabled };
  const options = searchAccountOptions(provider, accounts);
  const preset = accountSearchProviders.find(row => row.preset === provider.preset);
  if (options.length !== 1 || !preset || (provider.baseUrl?.trim() && provider.baseUrl !== preset.baseUrl
    && provider.baseUrl !== options[0].endpoint)) return { enabled };
  return { enabled, connectionId: options[0].id, baseUrl: options[0].endpoint, apiKey: '' };
}
