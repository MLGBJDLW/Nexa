import ttsProviderPresets from "../../../../shared/tts-provider-presets.json";
import type { TextToSpeechConfig } from '../types/conversation';
import {
  alibabaWorkspaceRegion,
  projectModelDescriptor,
  canonicalModelProviderId,
  inferModelCatalogRegion,
  modelEndpointId,
  normalizeModelEndpointUrl,
  selectImplicitDefault,
  type LegacyCatalogModel,
  type ModelDescriptor,
} from './modelCatalog';

export interface TtsCatalogItem {
  id: string;
  name: string;
  recommended?: boolean;
  modelIds?: string[];
  languages?: string[];
  gender?: string | null;
  description?: string | null;
  previewUrl?: string | null;
  maxInputCharacters?: number;
  speedRange?: [number, number];
  outputFormats?: string[];
  voiceOptional?: boolean;
  removedVoiceIds?: string[];
  descriptor?: ModelDescriptor;
}

export interface TtsProviderPreset {
  id: string;
  name: string;
  provider: string;
  apiStyle: string;
  requiresApiKey: boolean;
  local?: boolean;
  baseUrl: string;
  description: string;
  models: TtsCatalogItem[];
  voices: TtsCatalogItem[];
  outputFormats: string[];
  speedRange?: [number, number];
  lastVerifiedAt: string;
  documentationUrls: string[];
}

type RawTtsProviderPreset = Omit<TtsProviderPreset, 'models'> & {
  models: (LegacyCatalogModel & { outputFormats?: string[] })[];
  voiceGroups?: { modelIds: string[]; voices: string[] }[];
};

export const TTS_PROVIDER_PRESETS: TtsProviderPreset[] =
  (ttsProviderPresets as RawTtsProviderPreset[]).map(({ voiceGroups = [], ...preset }) => {
    let models: TtsCatalogItem[] | undefined;
    return {
      ...preset,
      voices: [...preset.voices, ...voiceGroups.flatMap(group =>
        group.voices.map(id => ({ id, name: id, modelIds: group.modelIds })))],
      get models() {
        if (models) return models;
        const context = {
          surface: 'text_to_speech' as const,
          providerId: canonicalModelProviderId(preset.id, preset.provider),
          endpointId: modelEndpointId('text_to_speech', preset.id),
          region: inferModelCatalogRegion(preset.baseUrl),
          apiStyle: preset.apiStyle,
        };
        return models = preset.models.map(model => ({
          ...model,
          descriptor: model.descriptor ?? projectModelDescriptor(model, {
            ...context, outputFormats: model.outputFormats ?? preset.outputFormats,
          }),
        }));
      },
    };
  });

export function defaultTtsItem(items: TtsCatalogItem[]): TtsCatalogItem | null {
  const models = items.filter(
    (item): item is TtsCatalogItem & { descriptor: ModelDescriptor } => Boolean(item.descriptor),
  );
  if (models.length === items.length) {
    // Choosing a provider preset is an explicit settings action. Its documented
    // default can be selected before the account is probed; this must not label
    // the model callable or broaden the agent's implicit model policy.
    const eligible = models.filter(({ descriptor }) => (descriptor.lifecycle === 'active' || descriptor.lifecycle === 'preview')
      && descriptor.access === 'public' && descriptor.availableToCredential !== false);
    return selectImplicitDefault(models)
      ?? eligible.find((item) => item.recommended) ?? eligible[0] ?? null;
  }
  // Voice rows are not model descriptors and keep their existing preference order.
  return items.find((item) => item.recommended) ?? items[0] ?? null;
}

/** A removed system voice is scoped to one exact service and model. */
export function removedTtsVoiceIds(config: Pick<TextToSpeechConfig, 'provider' | 'apiStyle' | 'baseUrl' | 'model'>) {
  const preset = findTtsProviderPreset(config);
  const removed = preset?.models.find(model => model.id === config.model.trim())?.removedVoiceIds;
  return preset && removed && ttsPresetEndpointMatches(preset, config.baseUrl) ? removed : undefined;
}

export function ttsVoiceSupportsModel(voice: TtsCatalogItem, model: string, removed?: readonly string[]): boolean {
  return !removed?.includes(voice.id.trim()) && (!voice.modelIds?.length || voice.modelIds.includes(model.trim()));
}

/** The voice and language are encoded in the model on both Deepgram versions. */
export function ttsModelSelectsVoice(apiStyle: string): boolean {
  return apiStyle === 'deepgram_flux_speech' || apiStyle === 'deepgram_aura_speech';
}

/** Change a known incompatible preset voice with the model, but retain private
 * voice IDs. A custom-only model deliberately has no automatic system voice. */
export function ttsVoiceForModel(preset: TtsProviderPreset, model: string, currentVoice = '', baseUrl: string | null = preset.baseUrl): string {
  if (ttsModelSelectsVoice(preset.apiStyle)) return '';
  if (currentVoice.trim() && !ttsPresetEndpointMatches(preset, baseUrl)) return currentVoice;
  const current = preset.voices.find((voice) => voice.id === currentVoice.trim());
  if (currentVoice.trim() && (!current || ttsVoiceSupportsModel(current, model))) return currentVoice;
  return defaultTtsItem(preset.voices.filter((voice) => ttsVoiceSupportsModel(voice, model)))?.id ?? '';
}

export function ttsSpeedRange(preset: TtsProviderPreset, baseUrl: string | null = preset.baseUrl, model?: string): [number, number] {
  return ttsPresetEndpointMatches(preset, baseUrl) ? preset.models.find(item => item.id === model)?.speedRange ?? preset.speedRange ?? [0.5, 2] : [0.5, 2];
}

export function ttsOutputFormats(preset: TtsProviderPreset, model: string, baseUrl: string | null = preset.baseUrl): string[] {
  return ttsPresetEndpointMatches(preset, baseUrl)
    ? preset.models.find(item => item.id === model)?.outputFormats ?? preset.outputFormats : preset.outputFormats;
}

export function ttsOutputFormatForModel(preset: TtsProviderPreset, model: string, current = '', baseUrl: string | null = preset.baseUrl): string {
  const formats = ttsOutputFormats(preset, model, baseUrl);
  return formats.includes(current) ? current : formats[0] ?? 'mp3';
}

export function ttsPresetEndpointMatches(preset: TtsProviderPreset, baseUrl: string | null): boolean {
  if (preset.local) return true;
  const effectiveBase = baseUrl?.trim() || (preset.id === 'openrouter' ? preset.baseUrl : TTS_PROVIDER_PRESETS.find(candidate => candidate.apiStyle === preset.apiStyle)?.baseUrl) || 'https://api.openai.com/v1';
  try {
    const url = new URL(effectiveBase);
    if (url.username || url.password || url.href.includes('?') || url.href.includes('#')) return false;
    if (preset.baseUrl && normalizeModelEndpointUrl(url.href) === normalizeModelEndpointUrl(preset.baseUrl)) return true;
    if (preset.apiStyle !== 'dashscope_speech') return false;
    if (url.protocol === 'wss:') url.protocol = 'https:';
    if (url.protocol !== 'https:' || url.port) return false;
    const region = alibabaWorkspaceRegion(new URL('/compatible-mode/v1', url).href);
    const official = ['dashscope.aliyuncs.com', 'dashscope-intl.aliyuncs.com'].includes(url.hostname)
      || region === 'cn-beijing' || region === 'ap-southeast-1';
    return official && ['', '/api-ws/v1', '/api-ws/v1/inference', '/api/v1/services/audio/tts', '/api/v1/services/audio/tts/SpeechSynthesizer'].includes(url.pathname.replace(/\/+$/, ''));
  } catch { return false; }
}

/** Resolve the catalog entry that backs a saved text-to-speech configuration. */
export function findTtsProviderPreset(config: {
  provider: string;
  apiStyle: string;
  baseUrl?: string | null;
} | null | undefined): TtsProviderPreset | null {
  if (!config) return null;
  const matches = TTS_PROVIDER_PRESETS.filter(
    (preset) => preset.provider === config.provider && preset.apiStyle === config.apiStyle,
  );
  // An explicit proxy still uses this provider's protocol. The connection
  // binding independently verifies its destination before supplying a key.
  const endpoint = normalizeModelEndpointUrl(config.baseUrl);
  return matches.find(preset => normalizeModelEndpointUrl(preset.baseUrl) === endpoint) ?? matches[0] ?? null;
}
