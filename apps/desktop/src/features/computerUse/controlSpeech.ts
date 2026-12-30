// Keep this filter specific to spoken commands. Typed text and ordinary
// dictation may intentionally contain punctuation, sound names or captions.
function plainStop(text: string, interim = false): boolean {
  if (text.length > 64) return false;
  const phrase = text.normalize('NFKC').trim().toLowerCase().replace(/[.?!。…]+$/u, '').trim();
  const addressed = /^(?:hey\s+)?nexa[\s,.!:、。]*(.+)$/u.exec(phrase)?.[1];
  // A provisional "stop" could still become "stop when ready".
  return (!interim || !!addressed) &&
    /^(?:停|先停一下|停止|停止操作|停一下|停下|先别动|不要点|取消|暂停|暂停操作|stop(?: now)?|please stop|cancel|ストップ|停止して|멈춰|정지|стоп|arrête|para|pare|detente|stopp)$/u.test(addressed ?? phrase);
}

// Consume only complete, non-nested sound tags. No arbitrary text or
// uncertain ASR result can disappear between two trusted captions.
const sounds = new Set([
  'noise','backgroundnoise','backgroundsound','ding','dingdong','beep','chime','ringing','bell','doorbell',
  'music','backgroundmusic','applause','laughter','silence','silent','nospeech','click','clicking',
  'keyboard','typing','keyboardnoise','typingnoise','keyboardtyping','wind','fan','fansound','fannoise',
  'cough','coughing','breathing','rustling','throatclearing','clearingthroat','sound',
  '叮','叮咚','叮当','叮叮当当','叮叮咚咚','噪音','背景噪音','噪声','噪聲','背景噪声','背景噪聲','背景杂音','杂音',
  '音乐','背景音乐','掌声','铃声','提示音','静默','静音','无语音','键盘声','鍵盤聲','敲键盘声','敲鍵盤聲',
  '点击声','點擊聲','呼吸声','敲击声','风扇声','風扇聲','笑声','咳嗽声','咳嗽聲','风声',
]);
function afterCaptions(text: string): string {
  const delimiters: Record<string,string> = { '[':']', '【':'】', '(':')', '<':'>', '*':'*' };
  let rest = text;
  while (delimiters[rest[0]]) {
    const end = rest.indexOf(delimiters[rest[0]], 1);
    if (end < 0 || !sounds.has(rest.slice(1,end).replace(/[\s_·-]/gu, ''))) break;
    rest = rest.slice(end+1).replace(/^[\s,.!:;、。…]+/u,'');
  }
  return rest;
}

function spokenStopPhrase(text: string) {
  const body = afterCaptions(text.normalize('NFKC').trim().toLowerCase());
  const marker = body.search(/[\[【(<*]/u);
  const phrase = marker >= 0 && !afterCaptions(body.slice(marker)) ? body.slice(0,marker) : body;
  return phrase.trim().replace(/[.?!。…]+$/u, '').trim();
}

const spokenStops = new Set([
  '等一下', '等等', '等一等', '我自己接管', '我自己操作', '我接手',
  'pause', 'please pause', 'pause please', 'pause now', 'stop please', 'stop right now',
  'hold on', 'wait', 'please hold on', 'do not click', 'let me take over', 'let me handle it',
  'let me do it myself', 'halt', 'arrêtez', 'detén', '止めて', '止まって', '一時停止',
  '멈춰줘', '일시정지', 'остановись',
]);

export function isControlStop(text: string, interim = false, spoken = true): boolean {
  if (!spoken) return plainStop(text, interim);
  const phrase = spokenStopPhrase(text);
  if (phrase.length > 64) return false;
  if (plainStop(phrase, interim)) return true;
  const addressed = /^(?:(?:hey\s+)?nexa|小助手|小助理)[\s,.!:、。]*(.+)$/u.exec(phrase)?.[1];
  if (interim && !addressed) return false;
  const words = addressed ? spokenStopPhrase(addressed) : phrase;
  if (addressed && plainStop(words)) return true;
  return spokenStops.has(words)
    || /^[请請]?(?:先)?(?:停止|停一下|停下|停止一下|别点|別點|别动|別動|别操作|別操作|[暂暫]停(?:一下|操作)?)$/u.test(words)
    || /^(?:我[来來](?:接管|接手|操作)|[让讓]我接[手管]|我自己[来來])$/u.test(words)
    || /^(?:don['’]?t click(?: that)?|i(?:['’]ll| will) (?:take over|do it myself))$/u.test(words);
}

function compact(text: string) {
  return text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
}

export function isControlNoise(text: string): boolean {
  const phrase = text.normalize('NFKC').toLowerCase().trim();
  if (/^[\[【(<*]/u.test(phrase)) {
    return !afterCaptions(phrase) || /^(?:\[(?:inaudible|unintelligible)\]|\((?:inaudible|unintelligible)\))$/u.test(phrase);
  }
  const words = compact(text);
  if (!words) return true;
  // Match entire non-speech captions, never a word inside a real request.
  return /^(?:[嗯呃唔啊哦]+|[叮咚当铛铃咔哒啪嘀滴]+|(?:背景)?(?:噪音|噪声|杂音|铃声|提示音|掌声)|背景音乐)$/u.test(words)
    || /^(?:(?:ding|dong|beep|clang|chime)+|(?:background)?noise|backgroundmusic|inaudible|unintelligible|applause|laughter|u+h+|u+m+|h+m+)$/u.test(words);
}

// Only the desktop microphone uses these extensions. A complete caption
// describing a sound is distinct from a request to change that sound.
export function isPanelNoise(text: string): boolean {
  if (isControlNoise(text)) return true;
  const label = text.normalize('NFKC').trim().toLowerCase().replace(/[.?!。…]+$/u, '').trim();
  if (/^[\[【(<*]/u.test(label)) return false;
  return /^(?:键盘声|敲键盘声|点击声|呼吸声|风扇声|咳嗽声|敲击声|笑声|无语音|背景杂音)$/u.test(compact(label));
}

export function isPanelStop(text: string, interim = false): boolean {
  return isControlStop(text, interim);
}

export function isPlaybackTail(text: string, answer: string): boolean {
  const words = compact(text);
  return words.length >= 4 && compact(answer).endsWith(words);
}
