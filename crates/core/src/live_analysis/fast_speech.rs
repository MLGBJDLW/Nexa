//! Optional, session-scoped Mandarin recognition. The worker reads
//! PCM on stdin and returns hypotheses and explicit end-of-turn results.
//! It never blocks the websocket,
//! controls a window or sees a provider credential.

#[derive(Debug, PartialEq)]
pub(super) enum Intent {
    Ignore,
    Stop,
    Other,
}

pub(super) fn compact(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !"，。？！、,!?.".contains(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

// A name is optional punctuation for matching short commands. It never
// grants input and is never required by the voice session.
fn request(text: &str) -> &str {
    let text = text
        .strip_prefix("hey")
        .filter(|rest| rest.starts_with("nexa"))
        .unwrap_or(text);
    ["小助手", "小助理", "nexa"]
        .into_iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text)
}

// Use one vocabulary for incomplete and final captions. In particular the
// provider may deliver 键, 盘 and 声 separately or revise the whole hypothesis.
const SOUNDS: &[&str] = &[
    "叮",
    "叮咚",
    "叮当",
    "叮叮当当",
    "叮叮咚咚",
    "背景噪音",
    "噪音",
    "背景噪声",
    "噪声",
    "杂音",
    "ding",
    "dingdong",
    "backgroundnoise",
    "键盘声",
    "敲键盘声",
    "点击声",
    "呼吸声",
    "风扇声",
    "咳嗽声",
    "敲击声",
    "笑声",
    "背景杂音",
];
const MARKED_SOUNDS: &[&str] = &[
    "music",
    "chime",
    "noise",
    "bell",
    "applause",
    "laughter",
    "音乐",
    "掌声",
    "铃声",
    "提示音",
    "silence",
    "nospeech",
    "静音",
    "无语音",
    "静默",
    "backgroundmusic",
    "背景音乐",
    "typing",
    "keyboard",
    "keyboardnoise",
    "typingnoise",
    "keyboardtyping",
    "fansound",
    "fannoise",
    "throatclearing",
    "clearingthroat",
    "backgroundsound",
    "风声",
    "cough",
    "coughing",
    "breathing",
    "rustling",
    "clicking",
    "fan",
    "wind",
    "click",
    "beep",
    "ringing",
    "doorbell",
    "silent",
    "鍵盤聲",
    "敲鍵盤聲",
    "點擊聲",
    "咳嗽聲",
    "背景噪聲",
    "風扇聲",
];

fn sound_label(label: &str, marked: bool, partial: bool) -> bool {
    let joined;
    let label = if label.contains(['-', '_', '·']) {
        joined = label.replace(['-', '_', '·'], "");
        joined.as_str()
    } else {
        label
    };
    let matches = |sound: &&str| *sound == label || partial && sound.starts_with(label);
    SOUNDS.iter().any(matches) || (marked && MARKED_SOUNDS.iter().any(matches))
}

fn closing_marker(open: char) -> Option<char> {
    Some(match open {
        '[' => ']',
        '【' => '】',
        '(' => ')',
        '（' => '）',
        '<' => '>',
        '［' => '］',
        '*' => '*',
        _ => return None,
    })
}

// Scan a sequence of complete, recognized tags. The returned slice is
// exclusively for classification. Never rewrite an input or dictation.
fn after_captions(mut words: &str) -> &str {
    while let Some(open) = words.chars().next() {
        let Some(close) = closing_marker(open) else {
            break;
        };
        let Some((label, tail)) = words[open.len_utf8()..].split_once(close) else {
            break;
        };
        if !sound_label(label, true, false) {
            break;
        }
        words = tail.trim_start_matches([':', '：', ';', '；', '…']);
    }
    words
}

fn caption(words: &str, partial: bool) -> bool {
    if words.is_empty() {
        return false;
    }
    let rest = after_captions(words);
    if rest.is_empty() {
        return true;
    }
    if let Some(open) = rest.chars().next().filter(|c| closing_marker(*c).is_some()) {
        return partial && sound_label(&rest[open.len_utf8()..], true, true);
    }
    // Only a single unmarked caption is safe. A normal word following
    // one or more labels may be a new instruction in any language.
    rest == words && sound_label(words, false, partial)
}

fn spoken_command(words: &str) -> &str {
    let body = after_captions(words);
    let addressed = request(body);
    let body = if addressed == body {
        body
    } else {
        after_captions(addressed.trim_start_matches([':', '：']))
    };
    body.find(|c| closing_marker(c).is_some())
        .and_then(|i| after_captions(&body[i..]).is_empty().then_some(&body[..i]))
        .unwrap_or(body)
}

// An unrecognized caption is not safe background evidence. Do not give a
// caption-only transcript authority to act, or silently resume prior work.
fn annotations_only(mut words: &str) -> bool {
    while !words.is_empty() {
        let Some(open) = words.chars().next() else {
            return false;
        };
        let Some(close) = closing_marker(open) else {
            return false;
        };
        let Some((_, rest)) = words[open.len_utf8()..].split_once(close) else {
            return false;
        };
        words = rest.trim_start_matches([':', '：', ';', '；', '…']);
    }
    true
}

pub(super) fn ambient_sound(words: &str) -> bool {
    caption(words, false)
}

/// A provider's onset event is not a transcript. In particular, do not
/// promote a failed or unintelligible transcript to a safe noise caption.
/// This classification never grants input or supplies replacement text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Evidence {
    Empty,
    Ambient,
    Unclear,
    Words,
    Stop,
}

pub(super) fn evidence(text: &str, complete: bool) -> Evidence {
    let words = compact(text);
    if !words.chars().any(char::is_alphanumeric) {
        return Evidence::Empty;
    }
    let command = spoken_command(&words);
    if (stop(command) && (complete || !final_stop(command)))
        || command.ends_with("先别打开了")
        || command.ends_with("先別打開了")
        || command.ends_with("停止操作")
    {
        return Evidence::Stop;
    }
    // Do not irrevocably pause on a fragment of a noise label. A distinct
    // next word immediately releases the whole hypothesis, and final words
    // such as "点击" or "键盘" must never be mistaken for "点击声"/"键盘声".
    if !complete
        && (matches!(words.as_str(), "嗯" | "u" | "h" | "m" | "hm") || caption(&words, true))
    {
        return Evidence::Empty;
    }
    // Some transcribers omit the brackets around sound captions. Only a
    // whole caption or filler is inert, never a word inside a command.
    if ambient_sound(&words)
        || words
            .chars()
            .all(|ch| matches!(ch, '嗯' | '呃' | '唔' | '啊' | '哦'))
        || matches!(words.as_str(), "uh" | "um" | "umm" | "hmm")
    {
        return Evidence::Ambient;
    }
    let label = command.trim_matches(|c: char| !c.is_alphanumeric());
    if annotations_only(&words)
        || matches!(
            label,
            "inaudible"
                | "unintelligible"
                | "unclear"
                | "unrecognizedspeech"
                | "听不清"
                | "无法识别"
                | "无法辨认"
                | "nospeech"
        )
    {
        return Evidence::Unclear;
    }
    Evidence::Words
}

/// Only signal that the current operation should pause. These local words
/// are never used for editing, target selection, transcript or authorization.
pub(super) fn local_correction(text: &str) -> bool {
    let words = compact(text);
    let words = spoken_command(&words);
    [
        "不对",
        "不是这个",
        "不是那个",
        "不是这里",
        "点错",
        "选错",
        "弄错",
        "先别",
        "不要",
        "改成",
        "改为",
        "换成",
        "我说的是",
        "我說的是",
        "不對",
        "不是這個",
        "改為",
        "先別",
        "等下",
        "暂时别",
        "notthat",
        "notthis",
        "wrongone",
        "imeant",
        "dont",
        "don't",
        "donot",
    ]
    .iter()
    .any(|prefix| words.starts_with(prefix))
}

fn sound_only(words: &str) -> bool {
    let label = words.trim_matches(|c: char| !c.is_alphanumeric());
    ambient_sound(words)
        || matches!(label, "" | "inaudible" | "nospeech")
        || (label == "silence" && label != words)
}

// A newly recognized pause or a short word such as Spanish "para"
// can also start a longer request. Do not seal such a partial hypothesis.
fn final_stop(text: &str) -> bool {
    matches!(
        text,
        "暂停" | "暫停" | "pause" | "para" | "pare" | "stopp" | "halt" | "一時停止" | "일시정지"
    )
}

pub(super) fn stop(text: &str) -> bool {
    if final_stop(text) {
        return true;
    }
    matches!(
        text,
        "停止"
            | "请停止"
            | "請停止"
            | "先停止"
            | "请先停止"
            | "請先停止"
            | "停止一下"
            | "请先停一下"
            | "請先停一下"
            | "停"
            | "请停"
            | "請停"
            | "先停"
            | "停下来"
            | "停下來"
            | "别动"
            | "等等"
            | "停下"
            | "别点"
            | "別點"
            | "先別點"
            | "別動"
            | "不要點"
            | "先別操作"
            | "暂停操作"
            | "暫停操作"
            | "我自己来"
            | "我自己來"
            | "我来操作"
            | "我來操作"
            | "我自己操作"
            | "我来接管"
            | "我來接管"
            | "我接手"
            | "让我接手"
            | "讓我接手"
            | "letmetakeover"
            | "i'lltakeover"
            | "i’lltakeover"
            | "iwilltakeover"
            | "i'lldoitmyself"
            | "i’lldoitmyself"
            | "先别点"
            | "先别点那个"
            | "不要点那个"
            | "先别动"
            | "先暂停"
            | "先暫停"
            | "请暂停"
            | "請暫停"
            | "暂停一下"
            | "暫停一下"
            | "请先暂停"
            | "請先暫停"
            | "先別動"
            | "让我接管"
            | "讓我接管"
            | "我自己接管"
            | "我来接手"
            | "我來接手"
            | "letmedoitmyself"
            | "letmehandleit"
            | "pleasepause"
            | "pausenow"
            | "pauseplease"
            | "ストップ"
            | "停止して"
            | "止めて"
            | "止まって"
            | "멈춰"
            | "멈춰줘"
            | "정지"
            | "стоп"
            | "остановись"
            | "arrête"
            | "arrêtez"
            | "detente"
            | "detén"
            | "先别操作"
            | "停一下"
            | "等一等"
            | "stopnow"
            | "pleasestop"
            | "stopplease"
            | "pleaseholdon"
            | "stoprightnow"
            | "don'tclick"
            | "donotclick"
            | "dontclickthat"
            | "don'tclickthat"
            | "holdon"
            | "不要点"
            | "等一下"
            | "取消"
            | "先停一下"
            | "stop"
            | "cancel"
            | "wait"
    )
}

// Context and addressee are decided by the live model. Keep independent
// guards for clear reports, named bystanders and quoted instructions. A
// partial transcript only affects the local shortcut, never the whole turn.
fn peer(text: &str) -> bool {
    [
        "大家",
        "你们",
        "你們",
        "同事",
        "你俩",
        "他说",
        "她说",
        "他說",
        "她說",
        "刚才说",
        "剛才說",
        "你说",
        "他让我",
        "她让我",
        "他叫我",
        "她叫我",
        "我们刚才",
        "刚才我们",
        "咱们",
        "我跟你说",
        "视频里说",
        "影片裡說",
        "视频中说",
        "录音里说",
        "錄音裡說",
        "旁边的人说",
        "屏幕上写着",
        "螢幕上寫著",
        "语音助手说",
        "語音助手說",
        "播报内容是",
        "老师说",
        "老板说",
        "比如说",
        "举个例子",
        "wewere",
        "weare",
        "youcould",
        "didyou",
        "shesaid",
        "hesaid",
        "tellhim",
        "letstalk",
        "myfriend",
        "theysaid",
        "heasked",
        "sheasked",
        "therecordingsays",
        "thevideosays",
        "thescreensays",
        "theassistantsaid",
        "heysiri",
        "okgoogle",
        "heygoogle",
        "youguys",
    ]
    .iter()
    .any(|s| text.starts_with(s))
        || (text.starts_with(['小', '老', '阿'])
            && (text
                .chars()
                .nth(2)
                .is_some_and(|c| matches!(c, '你' | '请' | '帮' | '麻' | '给'))
                || (text
                    .chars()
                    .nth(1)
                    .is_some_and(|c| "王李张陈刘赵周吴林杨黄孙徐胡朱马何郭强明".contains(c))
                    && text
                        .chars()
                        .nth(2)
                        .is_some_and(|c| matches!(c, '点' | '选' | '打')))))
        || text.starts_with(['“', '「', '『', '"'])
}

/// The model decides what the user wants. These are negative guardrails,
/// never a vocabulary of applications, actions, or supported sentences.
pub(super) fn actionable(transcript: &str) -> bool {
    let text = compact(transcript);
    let words = request(&text);
    if words.chars().count() < 2
        || evidence(transcript, true) != Evidence::Words
        || peer(spoken_command(&text))
        || sound_only(words)
        || peer(words)
        || stop(words)
        || selector(words)
    {
        return false;
    }
    if words.starts_with("怎么") || words.starts_with("为什么") {
        // A frustrated preface alone is still a question. Require a separate
        // directive, and keep the same peer and stop filters for that clause.
        return transcript
            .rsplit_once(['，', ',', '。', '？', '?', '；', ';'])
            .is_some_and(|(_, tail)| {
                let tail = compact(tail);
                let tail = request(&tail);
                ["再", "请", "帮我", "麻烦", "你帮我", "重新", "试着"]
                    .iter()
                    .any(|p| tail.starts_with(p))
                    && !tail.contains("不要")
                    && !tail.contains("别点")
                    && !tail.ends_with('吗')
                    && actionable_clause(tail)
            });
    }
    // A condition or a constraint can precede the actual request. Keep
    // cancellations, quoted speech and speculative questions non-actionable.
    if words.starts_with("如果") {
        if question(transcript) || words.contains("会怎样") || words.contains("会怎么样") {
            return false;
        }
        return words
            .split_once('就')
            .is_some_and(|(_, tail)| actionable_clause(tail));
    }
    // A restriction can precede or follow a request. Only use a separate,
    // complete clause to decide addressability. Never remove constraints
    // from the transcript delivered to the agent or infer actions here.
    let restriction = |s: &str| {
        let s = s.strip_prefix('请').unwrap_or(s);
        ["不用", "先别", "不要", "不需要", "先不要"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
    };
    let clauses = transcript
        .split(['，', ',', '。', '；', ';'])
        .map(compact)
        .filter(|s| !s.is_empty());
    if clauses.clone().any(|s| restriction(request(&s))) {
        if words.contains("不要执行") || words.contains("不要執行") {
            return false;
        }
        let interrogative = question(transcript);
        let mut positive = false;
        for clause in clauses {
            let part = request(&clause);
            if restriction(part) {
                continue;
            }
            // A separate request can be phrased as a question without
            // weakening a restriction in the same utterance.
            if interrogative
                && ![
                    "帮我",
                    "幫我",
                    "请",
                    "請",
                    "你能",
                    "能否",
                    "可以帮我",
                    "可以幫我",
                    "能不能",
                    "麻烦",
                    "麻煩",
                    "canyou",
                    "couldyou",
                    "please",
                ]
                .iter()
                .any(|prefix| part.starts_with(prefix))
            {
                return false;
            }
            if !actionable_clause(part) {
                return false;
            }
            positive = true;
        }
        return positive;
    }
    ordinary_request(words)
}

fn actionable_clause(words: &str) -> bool {
    words.chars().count() >= 2
        && !words.starts_with(['不', '别', '也'])
        && !words.starts_with("如果")
        && !words.starts_with("先别")
        && !matches!(
            words,
            "谢谢" | "谢谢你" | "没事" | "算了" | "我自己来" | "我来" | "没关系"
        )
        && !peer(words)
        && !stop(words)
        && !selector(words)
        && ordinary_request(words)
}

fn ordinary_request(words: &str) -> bool {
    ![
        "别再",
        "我们等会儿",
        "我们刚才",
        "怎么",
        "如何",
        "为什么",
        "我刚才说",
        "howdo",
        "whatis",
        "whereis",
        "whatif",
        "don't",
        "dont",
        "donot",
        "nevermind",
        "hesaid",
        "shesaid",
    ]
    .iter()
    .any(|p| words.starts_with(p))
        && ![
            "会怎样",
            "会怎么样",
            "是什么意思",
            "说要",
            "先不要",
            "只是问",
            "不要执行",
        ]
        .iter()
        .any(|p| words.contains(p))
        && !matches!(
            words,
            "点击"
                | "打开"
                | "帮我打开"
                | "输入"
                | "点一下"
                | "点击一下"
                | "启动"
                | "click"
                | "press"
                | "open"
                | "launch"
                | "type"
        )
}

pub(super) fn selector(words: &str) -> bool {
    // A bare selector still needs a recent task when ASR returns traditional
    // characters. Never convert the original transcript sent to the agent.
    let clean = compact(words)
        .replace('個', "个")
        .replace('邊', "边")
        .replace('後', "后");
    let text = request(&clean);
    let position = text
        .strip_suffix("那个")
        .or_else(|| text.strip_suffix("的"))
        .unwrap_or(text);
    matches!(
        position,
        "好" | "对"
            | "是"
            | "行"
            | "嗯"
            | "左边"
            | "右边"
            | "左上角"
            | "右上角"
            | "中间"
            | "上面"
            | "下面"
            | "第一个"
            | "第二个"
            | "第三个"
            | "最后一个"
            | "thefirstone"
            | "thesecondone"
            | "theleftone"
            | "therightone"
    )
}

pub(super) fn confirmation(words: &str) -> bool {
    matches!(
        request(&compact(words)),
        "好" | "对" | "對" | "是" | "行" | "嗯"
    )
}

/// A question is allowed to produce screen text, never input authority.
pub(super) fn question(words: &str) -> bool {
    let text = compact(words);
    let query = request(&text);
    if sound_only(query) || peer(query) || stop(query) || evidence(words, true) != Evidence::Words {
        return false;
    }
    words.trim_end().ends_with(['?', '？'])
        || [
            "哪",
            "什么",
            "干嘛",
            "咋",
            "为啥",
            "行不行",
            "对不对",
            "有没有",
            "干啥",
            "用来干",
            "能做啥",
            "啥意思",
            "如何",
            "怎么",
            "为什么",
            "是否",
            "吗",
            "能不能",
            "怎样",
            "告诉我",
            "解释",
            "说一下",
            "帮我看看",
            "介绍一下",
            "几种",
            "多少",
            "看一下",
            "区别",
            "是什么意思",
        ]
        .iter()
        .any(|w| query.contains(w))
        || [
            "what", "why", "where", "when", "which", "how", "who", "tellme", "explain", "describe",
            "canyou", "showme", "isthis", "doyou",
        ]
        .iter()
        .any(|w| query.starts_with(w))
}

pub(super) fn classify(words: &str) -> Intent {
    let evidence = evidence(words, true);
    let text = compact(words);
    let text = request(&text);
    if evidence == Evidence::Stop {
        tracing::debug!(decision = "stop", "Nexa Mode speech guard");
        Intent::Stop
    } else if evidence != Evidence::Words
        || sound_only(text)
        || peer(text)
        || peer(spoken_command(text))
    {
        tracing::debug!(decision = "ignore", "Nexa Mode speech guard");
        Intent::Ignore
    } else {
        Intent::Other
    }
}

// At most one *unused* decoder may be ready for a bar. It receives no
// PCM, has no device/connection handle and is consumed once. A worker
// which has seen audio is always destroyed with its own capture.
#[cfg(windows)]
struct Standby {
    rate: u32,
    id: std::sync::Arc<()>,
    worker: Option<Worker>,
}
#[cfg(windows)]
static STANDBY: std::sync::Mutex<Option<Standby>> = std::sync::Mutex::new(None);

#[cfg(windows)]
pub(super) async fn warm(rate: u32) {
    use std::sync::Arc;
    let id = Arc::new(());
    {
        let mut slot = STANDBY.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return;
        }
        *slot = Some(Standby {
            rate,
            id: id.clone(),
            worker: None,
        });
    }
    let worker = tokio::task::spawn_blocking(move || Worker::open(rate))
        .await
        .ok()
        .flatten();
    {
        let mut slot = STANDBY.lock().unwrap_or_else(|e| e.into_inner());
        let Some(reserved) = slot.as_mut().filter(|s| Arc::ptr_eq(&s.id, &id)) else {
            return;
        };
        if worker.is_none() {
            *slot = None;
            return;
        }
        reserved.worker = worker;
    }
    tokio::time::sleep(std::time::Duration::from_secs(45)).await;
    let unused = STANDBY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take_if(|s| Arc::ptr_eq(&s.id, &id));
    if unused.is_some() {
        let _ = tokio::task::spawn_blocking(move || drop(unused)).await;
    }
}

fn fresh_worker(rate: u32) -> Option<Worker> {
    #[cfg(windows)]
    {
        let mut slot = STANDBY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(worker) = slot.take_if(|s| s.rate == rate).and_then(|s| s.worker) {
            return Some(worker);
        }
    }
    Worker::open(rate)
}

#[derive(Default)]
pub(super) struct Listener {
    worker: Option<Worker>,
    epoch: u32,
    stopped: bool,
    preview: Option<String>,
    sealed: bool,
    final_text: Option<String>,
}

impl Listener {
    pub fn new(rate: u32) -> Self {
        Self {
            worker: fresh_worker(rate),
            ..Self::default()
        }
    }
    pub fn reset(&mut self) {
        self.epoch = 0;
        self.stopped = false;
        self.preview = None;
        self.sealed = false;
        self.final_text = None;
    }
    // Preview text is transient inside the capture worker. Only a sanitized
    // category or exact small calculation may cross to the control bar.
    pub(super) fn take_preview(&mut self) -> Option<String> {
        self.preview.take()
    }
    pub(super) fn take_final(&mut self) -> Option<String> {
        self.final_text.take()
    }
    pub(super) fn finish(&mut self) {
        if self.epoch == 0 || self.sealed || self.stopped {
            return;
        }
        self.sealed = self.worker.as_ref().is_some_and(|worker| {
            worker.finals.load(std::sync::atomic::Ordering::Acquire)
                && worker.audio.try_send((self.epoch, vec![])).is_ok()
        });
    }
    // Stop is the only local hypothesis allowed to interrupt a task.
    // A hypothesis never authorizes input, observation or a new command.
    pub fn feed(&mut self, pcm: &[u8], start: bool) -> bool {
        self.preview = None;
        if self.worker.is_none() {
            return false;
        }
        let worker = self.worker.as_mut().unwrap();
        if start {
            worker.serial = worker.serial.wrapping_add(1).max(1);
            self.epoch = worker.serial;
            self.stopped = false;
            self.sealed = false;
            self.final_text = None;
        }
        // Floor supplies the same pre-roll as the remote recognizer. A
        // separate prefix could replay the previous request's last word.
        if self.epoch == 0 {
            return false;
        }
        for frame in pcm.chunks(super::MAX_AUDIO_BYTES) {
            if let Err(error) = worker.audio.try_send((self.epoch, frame.to_vec())) {
                // A cold decoder may briefly fall behind. Never seal an
                // incomplete utterance or kill/reap a busy child on capture.
                // The next epoch starts an independent stream in the worker.
                if matches!(error, std::sync::mpsc::TrySendError::Disconnected(_)) {
                    self.worker = None;
                }
                self.reset();
                return false;
            }
        }
        self.poll()
    }

    pub(super) fn poll(&mut self) -> bool {
        while let Some((epoch, words)) = self.worker.as_ref().and_then(|w| w.words.try_recv().ok())
        {
            if self.receive(epoch, words) {
                return true;
            }
        }
        false
    }

    fn receive(&mut self, epoch: u32, words: String) -> bool {
        if self.epoch == 0 || epoch != self.epoch || self.stopped {
            return false;
        }
        let complete = words.strip_prefix("final\t");
        if complete.is_some() && !self.sealed {
            return false;
        }
        if evidence(complete.unwrap_or(&words), complete.is_some()) == Evidence::Stop {
            self.stopped = true;
            self.preview = None;
            self.final_text = None;
            return true;
        }
        if let Some(text) = complete {
            // Never promote a preview, even when the terminal text is empty.
            self.epoch = 0;
            self.preview = None;
            self.final_text = Some(text.to_owned());
        } else {
            self.preview = Some(words);
        }
        false
    }
}

struct Worker {
    serial: u32,
    audio: std::sync::mpsc::SyncSender<(u32, Vec<u8>)>,
    words: std::sync::mpsc::Receiver<(u32, String)>,
    finals: std::sync::Arc<std::sync::atomic::AtomicBool>,
    child: std::process::Child,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    fn open(_: u32) -> Option<Self> {
        None
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn open(rate: u32) -> Option<Self> {
        use std::{
            io::{BufRead, BufReader, Write},
            process::{Command, Stdio},
            sync::mpsc,
        };
        let dir = std::env::current_exe()
            .ok()?
            .parent()?
            .join("fast-voice-zh");
        let exe = dir.join(if cfg!(windows) {
            "nexa-voice.exe"
        } else {
            "nexa-voice"
        });
        if !exe.is_file() {
            return None;
        }
        let mut cmd = Command::new(exe);
        cmd.arg(rate.to_string()).current_dir(&dir).env_clear();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000)
                .env("SystemRoot", std::env::var_os("SystemRoot")?);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let (audio, rx) = mpsc::sync_channel::<(u32, Vec<u8>)>(12);
        let (tx, words) = mpsc::sync_channel(12);
        let finals = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker = Self {
            serial: 0,
            audio,
            words,
            finals: finals.clone(),
            child,
        };
        std::thread::Builder::new()
            .name("fast-pcm".into())
            .spawn(move || {
                while let Ok((id, pcm)) = rx.recv() {
                    let len = pcm.len() / 2;
                    if len > 16384
                        || input.write_all(&id.to_le_bytes()).is_err()
                        || input.write_all(&(len as u32).to_le_bytes()).is_err()
                        || input.write_all(&pcm).is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        std::thread::Builder::new()
            .name("fast-hypotheses".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    // Old helpers only write "ready". Never send them a
                    // zero-length packet, which used to terminate the worker.
                    if line == "ready\tfinal-v1" {
                        finals.store(true, std::sync::atomic::Ordering::Release);
                        continue;
                    }
                    let Some((id, words)) = line.split_once('\t') else {
                        continue;
                    };
                    if let Ok(id) = id.parse::<u32>() {
                        if words.len() > 4096 || tx.send((id, words.to_owned())).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok()?;
        Some(worker)
    }
}

#[test]
fn local_final_must_match_a_sealed_epoch_exactly_once() {
    let mut listener = Listener {
        epoch: 7,
        ..Default::default()
    };
    listener.receive(7, "一加一".into());
    assert_eq!(listener.take_preview().as_deref(), Some("一加一"));
    listener.receive(7, "final\t一加一".into());
    assert!(listener.take_final().is_none());
    listener.sealed = true;
    assert!(!listener.receive(6, "final\t停止".into()));
    listener.receive(7, "final\t".into());
    assert_eq!(listener.take_final().as_deref(), Some(""));
    listener.receive(7, "final\t一加一".into());
    assert!(listener.take_final().is_none());
    listener.epoch = 8;
    assert!(listener.receive(8, "final\t停止".into()));
    assert!(listener.take_final().is_none());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_gate_caption_chains_are_exact_and_preserve_spoken_control() {
        for sound in [
            "[noise] [keyboard typing]",
            "【風扇聲】（咳嗽声）",
            "［background_noise］，[fan noise] (typing)",
            "*chime* [bell]【键盘声】",
        ] {
            for (end, _) in sound.char_indices().skip(1) {
                assert!(
                    matches!(
                        evidence(&sound[..end], false),
                        Evidence::Empty | Evidence::Ambient
                    ),
                    "partial {:?}",
                    &sound[..end]
                );
            }
            assert_eq!(evidence(sound, true), Evidence::Ambient);
            assert!(!actionable(sound));
        }
        for unknown in [
            "[unknown]",
            "[noise][unintelligible]",
            "[inaudible] [noise]",
            "[(noise)]",
        ] {
            assert_eq!(evidence(unknown, true), Evidence::Unclear, "{unknown}");
            assert!(!actionable(unknown));
        }
        for phrase in [
            "[noise] [keyboard] 不对，改成周五",
            "【咳嗽声】不對，換第二個",
            "[noise] (fan noise) I meant the second one",
        ] {
            assert!(local_correction(phrase), "{phrase}");
            assert_eq!(evidence(phrase, true), Evidence::Words);
        }
        for words in [
            "[noise][typing] Stop!",
            "【風扇聲】（咳嗽声）Nexa，停一下",
            "我自己来[noise]",
            "[noise]暂停",
            "暫停",
            "Pause",
            "Nexa: please pause",
            "[noise] Nexa, [typing] stop [chime]",
            "我來接手",
            "let me take over",
            "ストップ",
            "停止して",
            "멈춰",
            "정지",
            "стоп",
            "arrête",
            "para",
            "pare",
            "detente",
            "stopp",
        ] {
            assert_eq!(evidence(words, true), Evidence::Stop, "{words}");
            assert!(!actionable(words));
        }
        for words in [
            "暂停视频",
            "pause the music",
            "Para abrir el documento",
            "输入 [noise] Stop!",
            "先不要停",
            "[noise] 看第二页",
            "다음 페이지를 열어",
            "資料を開く",
            "Öffne die Datei",
            "Перейди на следующую страницу",
            "ouvrez le dossier",
        ] {
            assert_eq!(evidence(words, true), Evidence::Words, "{words}");
        }
        for part in ["para", "pause", "暂停"] {
            assert_eq!(evidence(part, false), Evidence::Words);
        }
        assert_eq!(evidence("", true), Evidence::Empty);
        assert_eq!(
            evidence("【风扇声】[keyboard] Stop!", false),
            Evidence::Stop
        );
    }
    #[test]
    fn speech_gate_caption_prefixes_are_not_final_words_or_controls() {
        for sound in SOUNDS
            .iter()
            .copied()
            .map(str::to_owned)
            .chain(MARKED_SOUNDS.iter().map(|s| format!("【{s}】")))
            .chain(
                [
                    "（键 盘 声）",
                    "背 景，噪 音。",
                    "【BACKGROUND_NOISE】",
                    "[keyboard-noise]",
                ]
                .map(str::to_owned),
            )
        {
            for (end, _) in sound.char_indices().skip(1) {
                let partial = &sound[..end];
                assert!(
                    matches!(
                        evidence(partial, false),
                        Evidence::Empty | Evidence::Ambient
                    ),
                    "{sound}: {partial}"
                );
            }
            assert_eq!(evidence(&sound, true), Evidence::Ambient, "{sound}");
        }
        for text in [
            "点", "点击", "键盘", "风扇", "打字", "keyboard", "背景", "click", "typing", "no",
        ] {
            assert_eq!(evidence(text, true), Evidence::Words, "{text}");
        }
        for text in [
            "点击设置",
            "点右边",
            "键盘设置",
            "打开风扇",
            "搜索背景噪音",
            "别打开键盘",
            "不对",
            "不是这里",
            "输入 [noise]",
            "turn off background noise",
        ] {
            assert_eq!(evidence(text, false), Evidence::Words, "{text}");
            assert_eq!(evidence(text, true), Evidence::Words, "{text}");
        }
        for text in [
            "停",
            "等等",
            "停止。",
            "不要点",
            "（敲键盘声）停",
            "[noise] Stop!",
            "【风扇声】先别动",
        ] {
            assert_eq!(evidence(text, false), Evidence::Stop, "{text}");
            assert_eq!(evidence(text, true), Evidence::Stop, "{text}");
        }
    }
    #[test]
    fn speech_gate_filters_complete_sound_captions_without_editing_real_instructions() {
        for text in [
            "…",
            "♪♫",
            "[background noise]",
            "[Music]",
            "(chime)",
            "叮叮当当。",
            "【铃声】",
            "[keyboard typing]",
            "(fan noise)",
        ] {
            assert_eq!(classify(text), Intent::Ignore);
            assert!(!actionable(text));
            assert!(!question(text));
        }
        for text in ["关闭叮叮当当的提示音", "play music", "输入 [music]"] {
            assert_eq!(classify(text), Intent::Other);
            assert!(actionable(text));
        }
    }

    #[test]
    fn natural_requests_need_no_name_and_clear_asides_never_authorize() {
        for question_text in ["这是干嘛的", "这样行不行", "为啥按钮是灰色的", "这咋用"]
        {
            assert!(question(question_text), "{question_text}");
        }
        for text in [
            "小窗口关闭",
            "小窗打开",
            "小图点一下",
            "小字选一下",
            "小店打开",
            "老表打开",
            "阿里打开",
            "阿里点一下",
            "怎么没反应，再点一下登录",
            "为什么没打开，帮我点一下",
            "小图标点一下",
            "小程序打开",
            "阿里云打开",
            "老版本切过去",
            "你帮我打开笔记",
            "你能帮我点一下右上角的设置吗？",
            "麻烦你帮我打开日历",
            "再往下滑一点",
            "这个窗口的右上角点一下",
            "请把这句话填进去",
            "小助手，帮我点设置",
            "Nexa, click Calendar",
            "Click the search field",
            "不用新开窗口，切到 Chrome",
            "把右边的内容改成明天见，先不要发送。",
            "先不要发送，把内容改成明天见",
            "先别关闭，切到微信",
            "如果微信开着就切过去",
        ] {
            assert!(actionable(text), "{text}");
        }
        for text in [
            "小王，你帮我打开笔记",
            "小王，点一下设置",
            "怎么没反应，为什么呢",
            "怎么打不开，再试一次会怎样",
            "同事说你帮我点击一下",
            "他说帮我打开日历",
            "刚才说打开设置",
            "你们打开设置了吗",
            "点击这个会怎么样？",
            "小助手，别点",
            "帮我打开",
            "请先不要点",
            "先不要发，先别点。",
            "先不要发，算了",
            "先不要发，小王帮我打开邮件",
            "点一下它，先不要执行。",
            "如果点击右边会怎样",
            "如果微信开着就别动",
            "如果微信开着就切过去吗？",
            "不用了，别点了",
            "不用了，谢谢",
            "不用新开窗口",
            "先别点，等一下",
            "He said click Calendar",
            "How do I click that?",
            "Never mind",
        ] {
            assert!(!actionable(text), "{text}");
        }
    }
    #[test]
    fn side_conversation_and_partial_verbs_do_not_unlock_user_input() {
        for words in [
            "咱们开完会就",
            "我们等会儿打开日历",
            "你说点击笔记吗",
            "小王请打开笔记",
            "打",
            "同事说按回车",
        ] {
            assert!(!actionable(words), "{words}");
        }
        assert!(actionable("打开日历然后我接着说"));
        assert!(actionable("小助手，打开日历"));
        assert!(actionable("打开日历"));
    }
    #[test]
    fn no_local_verb_dictionary_or_required_wake_word() {
        for correction in [
            "我说的是周四",
            "改成收到，后半句先空着",
            "我们也希望尽快推进",
        ] {
            assert!(actionable(correction), "{correction}");
        }
        for words in [
            "关掉它",
            "把当前这个关掉",
            "暂停正在播放的视频",
            "恢复刚才那个",
            "先让画面停一下",
            "帮我把声音小点",
            "close this tab",
            "mute the player",
        ] {
            assert!(actionable(words), "{words}");
            assert_ne!(classify(words), Intent::Stop);
        }
        for words in ["停止", "请先停止", "請停止", "Stop please.", "Do not click"] {
            assert_eq!(classify(words), Intent::Stop);
        }
        for words in [
            "屏幕上写着，点击允许",
            "录音里说打开日历",
            "语音助手说点击确认",
            "The video says click Send",
            "Hey Siri, open calendar",
        ] {
            assert_eq!(classify(words), Intent::Ignore);
            assert!(!actionable(words));
        }
        assert_eq!(classify("小王，帮我打开日历"), Intent::Ignore);
    }
}
