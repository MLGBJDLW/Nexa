import { fromMarkdown } from 'mdast-util-from-markdown';
import type { ConversationMessage } from '../types/conversation';

export interface FollowupSuggestion { label: string; prompt: string }

// Some providers use the singular name, underscores or a JSON language hint.
// Require the explicit Nexa marker so ordinary JSON examples remain code.
export function isFollowupFence(language: string | null | undefined, meta?: string | null): boolean {
  return /^(?:json\s+)?nexa[-_]followups?(?:\s+json)?$/i.test([language, meta].filter(Boolean).join(' ').trim());
}

/** Local choices keep completed conversations usable when a model omits metadata. */
export function defaultFollowupSuggestions(t: (key: 'chat.followupExplainLabel' | 'chat.followupExplainPrompt' | 'chat.followupNextLabel' | 'chat.followupNextPrompt') => string): FollowupSuggestion[] {
  return [{ label: t('chat.followupExplainLabel'), prompt: t('chat.followupExplainPrompt') },
    { label: t('chat.followupNextLabel'), prompt: t('chat.followupNextPrompt') }];
}

/** Suggestions are inert message data. Only an explicit click or send executes one. */
export function parseFollowupSuggestions(source: string): FollowupSuggestion[] {
  if (source.length > 4096) return [];
  try {
    // Older prompts asked for multiple JSON objects. Accept that exact JSONL
    // shape as well as the canonical array, without repairing arbitrary JSON.
    const trimmed = source.trim();
    let items: unknown;
    try {
      const value = JSON.parse(trimmed);
      items = Array.isArray(value) ? value : value?.suggestions ?? value?.followups ?? [value];
    } catch {
      items = trimmed.split(/\r?\n/).filter(line => line.trim()).map(line => JSON.parse(line));
    }
    if (!Array.isArray(items) || items.length < 1 || items.length > 3) return [];
    const result: FollowupSuggestion[] = [];
    for (const item of items) {
      if (!item || typeof item !== 'object' || typeof item.label !== 'string' || typeof item.prompt !== 'string') return [];
      const label = item.label.trim();
      const prompt = item.prompt.trim();
      if (!label || label.length > 80 || !prompt || prompt.length > 600 || prompt.startsWith('/') || /[\u0000-\u001f]/.test(label + prompt)) return [];
      if (result.some(previous => previous.prompt === prompt)) return [];
      result.push({ label, prompt });
    }
    return result;
  } catch { return []; }
}

/** Speech is a projection: metadata never mutates the stored message or draft. */
export function stripFollowupBlocks(content: string): string {
  if (!/nexa[-_]followup/i.test(content)) return content;
  const blocks = fromMarkdown(content).children.filter(node => node.type === 'code' && isFollowupFence(node.lang, node.meta));
  for (const block of blocks.reverse()) {
    content = content.slice(0, block.position!.start.offset) + content.slice(block.position!.end.offset);
  }
  return content;
}

type FollowupMessage = Pick<ConversationMessage, 'id' | 'content'> & { role: string; toolCalls?: readonly unknown[]; artifacts?: ConversationMessage['artifacts'] };
export function latestTurnIsFastControl(messages: FollowupMessage[]) {
  // A steering message belongs to the same launch. Keep this decision on
  // reload and after the bar closes, including the local fallback chips.
  for (let index = messages.length - 1; index >= 0; index--) {
    const { role, artifacts } = messages[index];
    if (role !== 'user') continue;
    if (!artifacts || Array.isArray(artifacts)) break;
    if (artifacts.computerUseFast === true) return true;
    if (!['steering', 'questionResponse', 'checkpointContinuation'].includes(String(artifacts.kind))) break;
  }
  return false;
}

export function latestFollowupSuggestions(messages: FollowupMessage[], fallback: FollowupSuggestion[] = []): { key: string; items: FollowupSuggestion[] } | null {
  const message = [...messages].reverse().find(item => item.role === 'user' || item.role === 'assistant');
  if (!message || message.role !== 'assistant' || message.toolCalls?.length) return null;
  if (message.artifacts && !Array.isArray(message.artifacts) && message.artifacts.phase === 'commentary') return null;
  if (!message.content.trim()) return null;
  if (latestTurnIsFastControl(messages)) return null;
  // Parse Markdown structure so examples inside longer fences cannot become actions.
  const children = fromMarkdown(message.content).children;
  const last = children[children.length - 1];
  if (last?.type !== 'code' || !isFollowupFence(last.lang, last.meta)) return fallback.length ? { key: message.id, items: fallback } : null;
  const raw = message.content.slice(last.position?.start.offset, last.position?.end.offset);
  const lines = raw.trimEnd().split(/\r?\n/);
  const opening = /^ {0,3}(`{3,}|~{3,})/.exec(lines[0]);
  const closing = lines[lines.length - 1]?.trim();
  if (!opening || !closing || closing.length < opening[1].length || [...closing].some(char => char !== opening[1][0])) return fallback.length ? { key: message.id, items: fallback } : null;
  const items = parseFollowupSuggestions(last.value);
  return items.length ? { key: message.id, items } : fallback.length ? { key: message.id, items: fallback } : null;
}
