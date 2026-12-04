import type { TextToSpeechConfig } from '../types/conversation';
import { stripFollowupBlocks } from './followupSuggestions';
import { findTtsProviderPreset, ttsPresetEndpointMatches } from './ttsProviderPresets';

/** Same readiness rules as TextToSpeechConfig::is_configured in the runtime. */
export function isTextToSpeechConfigured(config: TextToSpeechConfig | null | undefined): boolean {
  if (!config) return false;
  if (config.apiStyle === 'sherpa_onnx') {
    return Boolean(config.executablePath?.trim() && config.modelPath?.trim() && config.tokensPath?.trim()
      && (!['kokoro', 'kitten'].includes(config.model.trim()) || config.voicesPath?.trim()));
  }
  if (!config.apiKey.trim() || !config.model.trim()) return false;
  if (config.apiStyle === 'dashscope_audio_generation') return Boolean(config.baseUrl?.trim());
  if (config.voice.trim()) return true;
  const preset = findTtsProviderPreset(config);
  return Boolean(preset && ttsPresetEndpointMatches(preset, config.baseUrl)
    && preset.models.find(model => model.id === config.model.trim())?.voiceOptional);
}

export function finalAnswerToSpeechText(markdown: string): string {
  return stripFollowupBlocks(markdown)
    .replace(/```[\s\S]*?```/g, ' Code block omitted. ')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/!\[[^\]]*\]\([^)]*\)/g, '')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/^\s{0,3}#{1,6}\s+/gm, '')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/^\s*\d+[.)]\s+/gm, '')
    .replace(/^\s*>\s?/gm, '')
    .replace(/[*_~|]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}
