// Keep this filter specific to spoken commands. Typed text and ordinary
// dictation may intentionally contain punctuation, sound names or captions.
export function isControlStop(text: string, interim = false): boolean {
  if (text.length > 64) return false;
  const phrase = text.normalize('NFKC').trim().toLowerCase().replace(/[.?!。…]+$/u, '').trim();
  const addressed = /^(?:hey\s+)?nexa[\s,.!:、。]*(.+)$/u.exec(phrase)?.[1];
  // A provisional "stop" could still become "stop when ready".
  return (!interim || !!addressed) &&
    /^(?:停|先停一下|停止|停止操作|停一下|停下|先别动|不要点|取消|暂停|暂停操作|stop(?: now)?|please stop|cancel|ストップ|停止して|멈춰|정지|стоп|arrête|para|pare|detente|stopp)$/u.test(addressed ?? phrase);
}

function compact(text: string) {
  return text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
}

export function isControlNoise(text: string): boolean {
  const words = compact(text);
  if (!words) return true;
  // Match entire non-speech captions, never a word inside a real request.
  return /^(?:[嗯呃唔啊哦]+|[叮咚当铛铃咔哒啪嘀滴]+|(?:背景)?(?:噪音|噪声|杂音|铃声|提示音|掌声)|背景音乐)$/u.test(words)
    || /^(?:(?:ding|dong|beep|clang|chime)+|(?:background)?noise|backgroundmusic|inaudible|unintelligible|applause|laughter|u+h+|u+m+|h+m+)$/u.test(words)
    || (/^[\[【（(]/u.test(text.trim()) && /^(?:music|silence|click|ringing|bell|sound|cough|breathing|doorbell|音乐|静音|敲击声|咳嗽声)$/u.test(words));
}

export function isPlaybackTail(text: string, answer: string): boolean {
  const words = compact(text);
  return words.length >= 4 && compact(answer).endsWith(words);
}
