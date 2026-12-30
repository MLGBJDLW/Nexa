import type { AgentRunEvent } from '../../types/conversation';

// A display projection only. Never rewrite the stored answer, tool events,
// or the plan that the normal chat's review UI needs.
const privateBlock = /<(proposed_plan|think(?:ing)?|analysis|reasoning|tool(?:[_-]?(?:use|calls?|result|response))?|function[_-]?call|invoke)\b[^>]*>[\s\S]*?(?:<\/\1\s*>|$)/giu;
const toolLine = /^(?:\[?tool[ _-]?(?:use|calls?|result|response|output)\]?(?:\s*[:：]|\s*$|\s+computer_use\b)|(?:assistant\s+)?to=(?:functions|computer_use)\b|(?:computer_use|nexa_desktop)\s*\(|(?:Native input receipt|Tool arguments|工具调用|工具结果)\s*[:：{]|\{\s*"(?:tool_calls?|tool_use|arguments|action|pointerDispatch)"\s*:)/iu;

// A tool object may span lines, contain quoted braces, or end mid-stream.
// Skip the whole record without treating adjacent natural language as JSON.
function withoutToolObjects(text: string) {
  const header = /\{\s*(?:"(?:tool_calls?|tool_use|arguments|action|pointerDispatch)"\s*:|"(?:name|type)"\s*:\s*"(?:computer_use|nexa_desktop|tool_use|tool_call|tool_result)")/giu;
  let start = 0;
  let answer = '';
  for (let match = header.exec(text); match; match = header.exec(text)) {
    answer += text.slice(start,match.index);
    let depth = 1;
    let quoted = false;
    let end = match.index+1;
    for (; end<text.length && depth; end++) {
      const c = text[end];
      if (quoted && c === '\\') end++;
      else if (c === '"') quoted = !quoted;
      else if (!quoted && c === '{') depth++;
      else if (!quoted && c === '}') depth--;
    }
    start = header.lastIndex = end;
  }
  return answer+text.slice(start);
}

export function visibleControlReply(raw: string) {
  const payload = raw.trimStart();
  if (payload.startsWith('[WAIT]') || '[WAIT]'.startsWith(payload) || '[REPLY]'.startsWith(payload)) return '';
  const body = payload.replace(/^\[REPLY\]\s*/u, '').split('%%%')[0]
    .replace(privateBlock, ' ')
    .replace(/<(?:proposed_plan|think(?:ing)?|analysis|reasoning|tool[\w-]*|function_call|invoke)\b[^>]*$/iu, '')
    .replace(/<\/?(?:proposed[\w-]*|too(?:l[\w-]*)?|thin\w*|analy\w*|reason\w*|function[\w-]*)$/iu, '')
    .replace(/(?:```|~~~)tool[_-]?(?:use|call)\b[\s\S]*?(?:```|~~~|$)/giu, ' ');
  return withoutToolObjects(body)
    .replace(/(```|~~~)(?:json|xml)?\s*\1/giu,'')
    .split(/\r?\n/)
    .map(line => {
      const plain = line.trim().replace(/^[*#\s`-]+/u, '');
      if (toolLine.test(plain) || (plain.length >= 3 && plain.length <= 14 &&
          ['tool use:', 'tool call:', 'tool result:', 'assistant to=', 'computer_use(']
            .some(prefix => prefix.startsWith(plain.toLowerCase())))) return '';
      // Some providers append a tool marker to the answer in the same delta.
      const marker = line.search(/(?:^|[\s。！？])(?:\[?tool[ _-]?(?:use|calls?|result|response|output)\]?\s*[:：]|(?:assistant\s+)?to=(?:functions|computer_use)\b|(?:工具调用|工具结果)\s*[:：{])/iu);
      return marker < 0 ? line : line.slice(0,marker + (/[。！？]/u.test(line[marker]) ? 1 : 0));
    })
    .filter(line => !/^(?:正在(?:核查|核对|检查|验证|观察)结果|checking (?:the )?results?)[。.！!…\s]*$/iu.test(line.trim()))
    .join('\n').trim();
}

// The click-through caption has no scrolling. Prefer whole sentences and
// keep a late error or clarifying question ahead of incidental detail.
export function compactControlReply(raw: string) {
  const text = visibleControlReply(raw)
    .replace(/(?:```|~~~)[\s\S]*?(?:```|~~~|$)/gu, ' ')
    .replace(/!\[[^\]]*]\([^)]*\)/g,'').replace(/\[([^\]]+)]\([^)]*\)/g,'$1')
    .replace(/(^|\n)\s*#{1,6}\s+/g,' ').replace(/\*\*|__|`/g,'')
    .replace(/[\s\u0000-\u001f\u202a-\u202e\u2066-\u2069]+/gu,' ').trim();
  if (!text || /^[{[]/.test(text)) return '';
  const limit = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(text) ? 80 : 160;
  const sentences = text.split(/(?<=[。！？])|(?<=[.!?])(?=\s)/u).map(s=>s.trim()).filter(Boolean);
  if (sentences.length <= 2 && Array.from(text).length <= limit) return text;
  // Keep the final delivery outcome ahead of an earlier follow-up question.
  const blocker = /无法|無法|不能|失败|失敗|未能|未确认|未確認|没有权限|沒有權限|需要登录|需要登入|(?:未|没(?:有)?|沒(?:有)?)(?:发送|發送|提交|送出|傳送)|\b(?:can['’]t|couldn['’]t|could not|cannot|failed|unable|unconfirmed|denied|sign in|unsent|(?:not|\w+n['’]t) (?:been )?(?:send|sent|submit|submitted))\b/iu;
  const latest = sentences.slice().reverse();
  const failure = latest.find(s=>blocker.test(s) && !/[?？]$/u.test(s)) ?? latest.find(s=>blocker.test(s));
  // Keep the actual readout ahead of interim navigation receipts. Copy a
  // whole sentence so a decimal point, unit or qualification stays attached.
  const result = latest.find(s => /[0-9０-９]/u.test(s) && !/[?？]$/u.test(s)
    && /余额|餘額|余量|餘量|剩余|剩餘|还剩|還剩|配额|配額|额度|額度|\b(?:balance|quota|credits?|remaining|left)\b/iu.test(s));
  const important = failure ?? sentences.find(s=>/[?？]$|请确认|請確認/u.test(s));
  const first = result ?? sentences[0];
  const second = important && important !== first ? important : sentences[sentences.indexOf(first) + 1];
  const pair = second ? first + (/[。！？]$/u.test(first) ? '' : ' ') + second : first;
  if (Array.from(pair).length <= limit) return pair;
  const selected = failure ?? result ?? important ?? first;
  const chars = Array.from(selected);
  if (chars.length <= limit) return selected;
  if (failure && !blocker.test(chars.slice(0,limit-1).join(''))) {
    const clause = selected.split(/[，,；;]/u).reverse().find(part=>blocker.test(part));
    if (clause && Array.from(clause).length <= limit) return clause.trim();
    return '…'+chars.slice(1-limit).join('').trimStart();
  }
  return chars.slice(0,limit-1).join('').replace(/\s+\S{1,12}$/u,'').trimEnd()+'…';
}

// This may only be called for a turn the native host marked as free of tools.
// Project the first complete sentence, or a short readable prefix while
// that sentence is still streaming. Hold back numbers, URLs, markup and
// unfinished tokens. No unbounded resegmentation on a long answer.
export function firstControlSentence(text: string) {
  const start = visibleControlReply(text.trimStart().slice(0, 220));
  if (!start || /^(?:[{[<#]|```|%%%|~~~)/u.test(start)) return;
  const complete = start.match(/^.{1,200}?[。？！!?]|^.{1,200}?\.(?=\s|$)/u)?.[0];
  if (complete) return compactControlReply(complete);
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

interface MobileFinalMessage {
  id?: string;
  role?: string;
  content?: string;
  intermediate?: boolean;
  toolCalls?: unknown[];
  totalChars?: number;
}

/** The mobile panel uses this one projection for both display and TTS.
 * A terminal event may omit the role on older hosts. History must supply it.
 * Two missing IDs are never a binding, including on a replayed event page. */
export async function finalMobileControlReply(
  run: { id: string; status: string; finalMessageId?: string | null },
  events: readonly AgentRunEvent[],
  readHistory: () => Promise<{ messages: MobileFinalMessage[] }>,
  readPage?: (messageId: string, offset: number) => Promise<{
    offset: number; content: string; totalChars: number;
  } | undefined>,
): Promise<string> {
  const id = run.finalMessageId;
  if (run.status !== 'completed' || !run.id?.trim() || typeof id !== 'string' || !id.trim()) return '';
  const confirmed = (message: MobileFinalMessage | undefined, terminal: boolean) =>
    message?.id === id && (message.role === 'assistant' || (terminal && message.role === undefined))
    && !message.intermediate && !message.toolCalls?.length && typeof message.content === 'string'
      ? message.content : undefined;
  const done = events.find(event => event.runId === run.id && event.kind === 'done'
    && (event.status == null || event.status === 'completed')
    && (event.visibility == null || event.visibility === 'user'));
  const payload = done?.payload as { message?: MobileFinalMessage; messageTruncated?: boolean } | undefined;
  const direct = payload?.messageTruncated === true ? undefined : confirmed(payload?.message, true);
  // A deliberately silent final answer must not revive an earlier draft.
  if (direct !== undefined && (payload?.message?.totalChars === undefined
      || payload.message.totalChars === Array.from(direct).length)) return visibleControlReply(direct);
  const { messages } = await readHistory();
  const message = messages.find(item => item.id === id);
  const first = confirmed(message, false);
  if (first === undefined) return '';
  const total = message?.totalChars;
  if (total === undefined) return visibleControlReply(first);
  // chat.read returns at most 8,000 Unicode code points. Validate each
  // continuation and filter only the complete reply, including split markup.
  let offset = Array.from(first).length;
  if (!Number.isSafeInteger(total) || total < offset) return '';
  const parts = [first];
  while (offset < total) {
    const page = await readPage?.(id, offset);
    if (!page || page.offset !== offset || page.totalChars !== total || typeof page.content !== 'string') return '';
    const count = Array.from(page.content).length;
    if (!count || count > total - offset) return '';
    parts.push(page.content);
    offset += count;
  }
  return visibleControlReply(parts.join(''));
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
