import type { Nodes } from 'mdast';
import { fromMarkdown } from 'mdast-util-from-markdown';
import { gfmFromMarkdown } from 'mdast-util-gfm';
import { gfm } from 'micromark-extension-gfm';
import type { TextToSpeechConfig } from '../types/conversation';
import { isFollowupFence } from './followupSuggestions';
import { findTtsProviderPreset, removedTtsVoiceIds, ttsModelSelectsVoice, ttsPresetEndpointMatches } from './ttsProviderPresets';

/** Same readiness rules as TextToSpeechConfig::is_configured in the runtime. */
export function isTextToSpeechConfigured(config: TextToSpeechConfig | null | undefined): boolean {
  if (!config) return false;
  if (config.apiStyle === 'sherpa_onnx') {
    return Boolean(config.executablePath?.trim() && config.modelPath?.trim() && config.tokensPath?.trim()
      && (!['kokoro', 'kitten'].includes(config.model.trim()) || config.voicesPath?.trim()));
  }
  if (!config.apiKey.trim() || !config.model.trim()) return false;
  if (config.apiStyle === 'dashscope_audio_generation') return Boolean(config.baseUrl?.trim());
  if (ttsModelSelectsVoice(config.apiStyle) && (config.voice.trim() || config.outputFormat !== 'mp3')) return false;
  const preset = findTtsProviderPreset(config);
  const model = preset && ttsPresetEndpointMatches(preset, config.baseUrl)
    ? preset.models.find(item => item.id === config.model.trim()) : undefined;
  if (model?.descriptor?.lifecycle === 'removed') return false;
  if (config.voice.trim()) return !removedTtsVoiceIds(config)?.includes(config.voice.trim());
  return Boolean(model?.voiceOptional);
}

const markdownOptions = { extensions: [gfm()], mdastExtensions: [gfmFromMarkdown()] };

// An autolink can include adjacent CJK prose in its Markdown label. Remove the
// address up to the punctuation in the spoken language, keeping the next sentence.
function omitAddresses(value: string): string {
  return value.replace(/\b(?:https?:\/\/|ftp:\/\/|www\.)[^\s<>"“”‘’\[\]。，、；：！？（）【】《》]+/gi,
    address => address.match(/[.,;:!?]+$/)?.[0] ?? '');
}

function onlySourceLinks(node: Nodes): boolean {
  if (['link','linkReference','definition','footnoteReference','footnoteDefinition'].includes(node.type)) return true;
  if (node.type === 'text') return !/[\p{L}\p{N}]/u.test(omitAddresses(node.value));
  return 'children' in node && node.children.every(onlySourceLinks);
}

function spokenNode(node: Nodes): string {
  switch (node.type) {
    case 'text':
      return omitAddresses(node.value)
        .replace(/(^|[^\w\[])(?:\[\d+\])+/g, '$1')
        .replace(/【\d+(?:\s*[-–,，、]\s*\d+)*】/g, '');
    case 'inlineCode':
      return omitAddresses(node.value);
    case 'code':
      return isFollowupFence(node.lang, node.meta) ? '' : ' Code block omitted. ';
    case 'break':
      return ' ';
    case 'link':
    case 'linkReference': {
      if (node.type === 'link' && /^(?:cite|doc|file|url|source):/i.test(node.url)) return '';
      const label = node.children.map(spokenNode).join('');
      return /^\s*\[?\d+(?:\s*[-,–]\s*\d+)*\]?\s*$/.test(label) ? '' : label;
    }
    case 'emphasis':
    case 'strong':
    case 'delete':
    case 'paragraph':
    case 'heading':
    case 'tableCell':
      return node.children.map(spokenNode).join('');
    case 'root': {
      let referencesDepth = 0;
      const parts: string[] = [];
      for (const block of node.children) {
        if (block.type === 'heading' && (!referencesDepth || block.depth <= referencesDepth)) {
          const title = spokenNode(block).trim();
          referencesDepth = /^(?:sources|references|citations|来源|参考资料|参考文献|來源|參考資料|參考文獻|出典|参考文献一覧|출처|참고 문헌|quellen|fuentes|références|referências|источники)[:：]?$/i.test(title) ? block.depth : 0;
          if (!referencesDepth) parts.push(title);
        } else if (!referencesDepth || !onlySourceLinks(block)) parts.push(spokenNode(block));
      }
      return parts.join(' ');
    }
    case 'blockquote':
    case 'list':
    case 'listItem':
    case 'table':
    case 'tableRow':
      return node.children.map(spokenNode).join(' ');
    default:
      return '';
  }
}

export function finalAnswerToSpeechText(markdown: string): string {
  const prose = markdown
    .replace(/\[(?:cite|doc|file|url|source):[^\[\]\r\n]*\]/gi, '')
    .replace(/(?:filecite|cite)[^\r\n]*|【[^【】\r\n]*†[^【】\r\n]*】/g, '');
  // Plain replies can go straight to the voice, including long dictation.
  const hasMarkdown = /[\[【<`*_~|>#\\&\r\n]|^\s*(?:[-+] |\d+[.)] )|^(?: {4}|\t)|(?:https?:\/\/|ftp:\/\/|www\.)/i.test(prose);
  const projected = hasMarkdown ? spokenNode(fromMarkdown(prose, markdownOptions)) : omitAddresses(prose);
  const text = projected
    .replace(/\s+/g, ' ').replace(/ +(?=[,.!?;:。，、；：！？])/g, '').trim();
  return /[\p{L}\p{N}\p{S}]/u.test(text) ? text : '';
}
