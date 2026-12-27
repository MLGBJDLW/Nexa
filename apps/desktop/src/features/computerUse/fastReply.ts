import type { AgentRunEvent } from '../../types/conversation';

// This may only be called for a turn the native host marked as free of tools.
// Project the first complete sentence, or a short readable prefix while
// that sentence is still streaming. Hold back numbers, URLs, markup and
// unfinished tokens. No unbounded resegmentation on a long answer.
export function firstControlSentence(text: string) {
  const start = text.trimStart().slice(0, 220);
  if (!start || /^(?:[{[<#]|```|%%%|~~~)/u.test(start)) return;
  const complete = start.match(/^.{1,200}?[。？！!?]|^.{1,200}?\.(?=\s)/u)?.[0];
  if (complete) return complete;
  const safe = start.match(/^[\p{L}\p{M} ，、,（）()-]{1,76}/u)?.[0];
  if (!safe || safe.length < 5) return;
  // Limit native overlay relayouts to one every few graphemes. A partial
  // clause is visual feedback only. Speech output still uses the final text.
  const chars = Array.from(safe);
  if (/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(safe)) {
    const end=Math.min(40,Math.floor(chars.length/5)*5);
    const piece = chars.slice(0,end).join('').trim();
    if(piece.length >= 5 && !/[a-z-]$/i.test(piece))return piece+'…';
  }
  const boundary=safe.slice(0,60).lastIndexOf(' ');
  if(boundary>=12)return safe.slice(0,boundary).trimEnd()+'…';
}

// An IPC filter only. Both hosts must parse the entire request with
// nexa_mode::quick_reply and can return only a deterministic local answer.
export function canPreviewLocalAnswer(text: string) {
  return text.length <= 160 && !/[\r\n\0]/.test(text) &&
    /[\d０-９零〇一二三四五六七八九十百千万兩两]|(?:今天|现在|現在|time is it|today's date)/iu.test(text);
}

// The mobile transport can replay a page of events after reconnect. Only
// project an uninterrupted byte prefix belonging to a single answer block.
export class MobileControlReply {
  private seq = 0;
  private enabled = false;
  private block?: string;
  private prefix = '';
  private offset = 0;
  private blocked = false;

  get acceptsLocalAnswer() {
    return !this.blocked && !this.block;
  }

  push(event: AgentRunEvent): string | undefined {
    if (this.blocked || event.eventSeq <= this.seq) return;
    this.seq = event.eventSeq;
    const payload = event.payload as Record<string, unknown> | undefined;
    if (
      event.kind.startsWith('tool') ||
      ['approvalRequested', 'streamReset', 'error', 'done'].includes(event.kind) ||
      event.displayKind === 'steering'
    ) {
      this.blocked = true;
      this.prefix = '';
      return '';
    }
    if (event.kind === 'status' && payload?.code === 'fast_answer_only') {
      this.enabled = true;
      return;
    }
    if (
      !this.enabled ||
      !payload ||
      payload.channel !== 'answer' ||
      (event.kind !== 'outputDelta' && event.kind !== 'outputSnapshot')
    )
      return;
    const id = payload.blockId;
    if (typeof id !== 'string' || !id || (this.block && this.block !== id)) return;
    this.block = id;
    if (event.kind === 'outputSnapshot' && typeof payload.text === 'string') {
      this.prefix = payload.text.slice(0, 220);
    } else if (
      event.kind === 'outputDelta' &&
      payload.offset === this.offset &&
      typeof payload.delta === 'string'
    ) {
      if (this.prefix.length >= 220) return;
      this.prefix += payload.delta.slice(0, 220 - this.prefix.length);
    } else return;
    this.offset = new TextEncoder().encode(this.prefix).length;
    return firstControlSentence(this.prefix) ?? '';
  }
}
