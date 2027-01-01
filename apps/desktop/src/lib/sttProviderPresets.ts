import sttProviderPresets from '../../../../shared/stt-provider-presets.json';
import {
  attachModelDescriptors,
  alibabaWorkspaceRegion,
  canonicalModelProviderId,
  inferModelCatalogRegion,
  modelEndpointId,
  normalizeModelEndpointUrl,
  selectImplicitDefault,
  type LegacyCatalogModel,
  type ModelDescriptor,
} from './modelCatalog';

export interface SttCatalogItem {
  id: string;
  name: string;
  recommended?: boolean;
  /** This realtime adapter can request speaker labels from this model. */
  nativeDiarization?: boolean;
  /** A restricted list, with the provider's default code first. */
  languageOptions?: string[];
  descriptor: ModelDescriptor;
}

export function sttLanguageForModel(model: SttCatalogItem | undefined, current?: string | null) {
  const options = model?.languageOptions;
  if (!options?.length) return current;
  return options.find(code => code.toLowerCase() === current?.trim().toLowerCase()) ?? options[0];
}

export type SttAudioInput = 'completeFile' | 'chunkStream';
export type SttTranscriptDelivery = 'finalOnly' | 'interimAndFinal';
export type SttInterimSemantics = 'none' | 'appendDelta' | 'replaceSnapshot';
export type SttFinalization = 'endOfFile' | 'clientCommit' | 'sessionFinish' | 'taskFinish';
export type SttTransport = 'httpMultipart' | 'httpJson' | 'websocket' | 'localOffline';

export interface SttRuntimeCapabilities {
  audioInput: SttAudioInput;
  transcriptDelivery: SttTranscriptDelivery;
  interimSemantics: SttInterimSemantics;
  finalization: SttFinalization;
  transport: SttTransport;
  sampleRateHz: number;
  /** Upstream engine fact; not a claim that Nexa's selected adapter is live. */
  engineStreamingCapable: boolean;
}

export const FINAL_ONLY_STT_CAPABILITIES: SttRuntimeCapabilities = {
  audioInput: 'completeFile',
  transcriptDelivery: 'finalOnly',
  interimSemantics: 'none',
  finalization: 'endOfFile',
  transport: 'httpMultipart',
  sampleRateHz: 16_000,
  engineStreamingCapable: false,
};

export interface SttProviderPreset {
  id: string;
  name: string;
  provider: string;
  apiStyle: string;
  requiresApiKey: boolean;
  local?: boolean;
  baseUrl: string;
  sherpaModelFamily?: string;
  description: string;
  transcription: SttRuntimeCapabilities;
  models: SttCatalogItem[];
  lastVerifiedAt: string;
  documentationUrls: string[];
}

type RawSttProviderPreset = Omit<SttProviderPreset, 'models'> & { models: LegacyCatalogModel[] };

export const STT_PROVIDER_PRESETS: SttProviderPreset[] =
  (sttProviderPresets as RawSttProviderPreset[]).map((preset) => ({
    ...preset,
    models: attachModelDescriptors(preset.models, {
      surface: 'speech_to_text',
      providerId: canonicalModelProviderId(preset.id, preset.provider),
      endpointId: modelEndpointId('speech_to_text', preset.id),
      region: inferModelCatalogRegion(preset.baseUrl),
      apiStyle: preset.apiStyle,
    }) as SttCatalogItem[],
  }));

export function validTencentAsrCredentials(value: string) {
  return /^\d+:[a-zA-Z0-9]+:[^:\s]+$/.test(value.trim());
}

function dashScopeRegion(baseUrl: string): string | null {
  try {
    const url = new URL(baseUrl);
    if (url.protocol === 'wss:') url.protocol = 'https:';
    const base = new URL('/compatible-mode/v1', url);
    return alibabaWorkspaceRegion(base.href)
      ?? (base.origin === 'https://dashscope.aliyuncs.com' ? 'cn-beijing'
        : base.origin === 'https://dashscope-intl.aliyuncs.com' ? 'ap-southeast-1'
          : base.origin === 'https://dashscope-us.aliyuncs.com' ? 'us-east-1' : null);
  } catch {
    return null;
  }
}

export const QWEN_ASR_WORKSPACE_EXAMPLE = 'https://<WorkspaceId>.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference';
export const QWEN_FILE_ASR_WORKSPACE_EXAMPLE = 'https://<WorkspaceId>.cn-beijing.maas.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation';

/** The phone accepts dedicated keys only for an official workspace. Desktop
 * also permits separately configured, compatible gateways. */
export function isAsrWorkspaceEndpoint(baseUrl: string): boolean {
  try {
    const url = new URL(baseUrl);
    if (url.protocol === 'wss:') url.protocol = 'https:';
    if (!['', '/api-ws/v1', '/api-ws/v1/inference'].includes(url.pathname.replace(/\/+$/, ''))) return false;
    url.pathname = '/compatible-mode/v1';
    return ['cn-beijing', 'ap-southeast-1', 'eu-central-1'].includes(alibabaWorkspaceRegion(url.href) ?? '');
  } catch {
    return false;
  }
}

function qwen4Endpoint(baseUrl?: string | null): boolean {
  if (!baseUrl) return false;
  try {
    const url = new URL(baseUrl);
    const host = url.hostname.replace(/\.+$/, '');
    if (host === 'maas.aliyuncs.com' || host.endsWith('.maas.aliyuncs.com') || host.endsWith('.dashscope.aliyuncs.com')
      || (host.startsWith('dashscope') && host.endsWith('.aliyuncs.com'))) return isAsrWorkspaceEndpoint(baseUrl);
    return ['https:', 'wss:', 'http:', 'ws:'].includes(url.protocol);
  } catch {
    return false;
  }
}

/** Model-specific recording route; do not confuse it with streaming ASR. */
export function qwen4FileAsrEndpoint(baseUrl?: string | null): boolean {
  if (!baseUrl) return false;
  try {
    const url = new URL(baseUrl);
    if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) return false;
    const host = url.hostname.replace(/\.+$/, '');
    if (!(host === 'maas.aliyuncs.com' || host.endsWith('.maas.aliyuncs.com') || host.endsWith('.dashscope.aliyuncs.com')
      || (host.startsWith('dashscope') && host.endsWith('.aliyuncs.com')))) return true;
    if (!['/api/v1/services/aigc/multimodal-generation', '/api/v1/services/aigc/multimodal-generation/generation'].includes(url.pathname.replace(/\/+$/, ''))) return false;
    url.pathname = '/compatible-mode/v1';
    return ['cn-beijing', 'ap-southeast-1', 'eu-central-1'].includes(alibabaWorkspaceRegion(url.href) ?? '');
  } catch { return false; }
}

/** Match the official desktop / phone meeting routes, leaving custom gateways alone. */
export function sttModelsForEndpoint(preset: SttProviderPreset, baseUrl?: string | null): SttCatalogItem[] {
  if (preset.apiStyle === 'dashscope_audio_asr') {
    return preset.models.filter(item => item.id !== 'qwen-audio-4-asr' || qwen4FileAsrEndpoint(baseUrl));
  }
  if (preset.apiStyle !== 'dashscope_streaming_asr') return preset.models;
  const region = baseUrl && dashScopeRegion(baseUrl);
  const available = preset.models.filter(item =>
    (item.id !== 'qwen-audio-4-asr-streaming' || qwen4Endpoint(baseUrl))
    && (!region || item.descriptor.regions.includes(region)));
  // Frankfurt has one compatible streaming model. Bind its own default on
  // explicit selection without changing the shared Beijing preset.
  return available.length === 1 ? [{ ...available[0], recommended: true }] : available;
}

/** A dated deployment can still be served by a user's private gateway. */
export function retiredSttModel(config: { provider: string; apiStyle: string; model?: string; baseUrl?: string | null }): boolean {
  const id = config.model?.trim();
  if (!id) return false;
  const dashScope = config.apiStyle === 'dashscope_asr' || config.apiStyle === 'dashscope_realtime_asr';
  if (!dashScope && config.apiStyle !== 'openai_transcription') return false;
  return STT_PROVIDER_PRESETS.some(preset => {
    if (preset.apiStyle !== config.apiStyle || (!dashScope && preset.provider !== config.provider)) return false;
    if (!preset.models.some(model => model.descriptor.lifecycle === 'removed'
      && (model.id === id || model.descriptor.aliases.includes(id)))) return false;
    if (dashScope) return !config.baseUrl || Boolean(dashScopeRegion(config.baseUrl));
    if (!config.baseUrl || !preset.baseUrl) return false;
    try {
      const endpoint = new URL(config.baseUrl).href.replace(/\/+$/, '');
      return endpoint === preset.baseUrl || endpoint === preset.baseUrl + '/audio/transcriptions';
    } catch { return false; }
  });
}

export function sttHasNativeDiarization(config: {
  provider: string;
  apiStyle: string;
  model?: string;
} | null | undefined): boolean {
  const id = config?.model?.trim();
  return !!id && !!findSttProviderPreset(config)?.models.some(model =>
    model.nativeDiarization && model.descriptor.lifecycle !== 'removed'
    && (model.id === id || model.descriptor.aliases.includes(id)));
}

export function defaultSttItem(items: SttCatalogItem[]): SttCatalogItem | null {
  // Selecting a provider is an explicit settings action, just like TTS. A
  // documented public preview can be chosen without claiming account access.
  const eligible = items.filter(({ descriptor }) => (descriptor.lifecycle === 'active' || descriptor.lifecycle === 'preview')
    && descriptor.access === 'public' && descriptor.availableToCredential !== false);
  return selectImplicitDefault(items)
    ?? eligible.find((item) => item.recommended) ?? null;
}

/** Resolve the catalog entry that backs a saved speech-to-text configuration. */
export function findSttProviderPreset(config: {
  provider: string;
  apiStyle: string;
  baseUrl?: string | null;
  sherpaModelFamily?: string | null;
} | null | undefined): SttProviderPreset | null {
  if (!config) return null;
  const sherpaFamily = config.apiStyle === 'sherpa_onnx'
    ? config.sherpaModelFamily ?? 'sense_voice'
    : null;
  const matches = STT_PROVIDER_PRESETS.filter((preset) =>
    preset.provider === config.provider
    && preset.apiStyle === config.apiStyle
    && (preset.sherpaModelFamily ?? null) === sherpaFamily,
  );
  // An explicit proxy still uses this provider's protocol. The connection
  // binding independently verifies its destination before supplying a key.
  const endpoint = normalizeModelEndpointUrl(config.baseUrl);
  return matches.find(preset => normalizeModelEndpointUrl(preset.baseUrl) === endpoint) ?? matches[0] ?? null;
}

/** Product/runtime capability for a concrete saved configuration. Unknown and
 * custom endpoints are final-only until an explicit dialect proves otherwise. */
export function sttRuntimeCapabilities(config: {
  provider: string;
  apiStyle: string;
  model?: string;
  baseUrl?: string | null;
  sherpaModelFamily?: string | null;
} | null | undefined): SttRuntimeCapabilities {
  const preset = findSttProviderPreset(config);
  if (!preset || !config || retiredSttModel(config)) return FINAL_ONLY_STT_CAPABILITIES;
  const modelId = config.model?.trim() ?? '';
  if (
    preset.transcription.transcriptDelivery === 'interimAndFinal'
    && !sttModelsForEndpoint(preset, config.baseUrl).some((model) => model.id === modelId || model.descriptor.aliases.includes(modelId))
  ) {
    return FINAL_ONLY_STT_CAPABILITIES;
  }
  return preset.transcription;
}
