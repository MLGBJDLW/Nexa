//! A name lookup is local. Only the same single-use catalog token as
//! list_apps is ever handed to the approved desktop launcher.
use super::{platform_applications, remember_applications, BrowserIntent, InstalledApplication};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum LookupError {
    Missing,
    Ambiguous,
    Changed,
}

fn fold_width(c: char) -> char {
    if ('\u{ff01}'..='\u{ff5e}').contains(&c) {
        char::from_u32(c as u32 - 0xfee0).unwrap_or(c)
    } else {
        c
    }
}

pub(super) fn key(text: &str) -> String {
    let lowered: String = text
        .chars()
        .map(fold_width)
        .flat_map(char::to_lowercase)
        .collect();
    let lowered = lowered.trim();
    lowered
        .strip_suffix(".exe")
        .unwrap_or(lowered)
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(c, '-' | '_' | '·' | '®' | '™' | '“' | '”' | '「' | '」')
        })
        .collect()
}

#[cfg(all(windows, feature = "desktop-control"))]
pub(crate) fn matches_running_app(label: &str, executable: &str) -> bool {
    let name = key(label);
    let exe = executable.to_ascii_lowercase();
    !name.is_empty()
        && (name == key(&exe)
            || aliases(&exe).contains(&name.as_str())
            || (matches!(exe.as_str(), "chrome.exe" | "msedge.exe" | "firefox.exe")
                && matches!(name.as_str(), "浏览器" | "browser")))
}

fn aliases(exe: &str) -> &'static [&'static str] {
    match exe {
        "chrome.exe" => &[
            "googlechrome",
            "chromebrowser",
            "chrome浏览器",
            "谷歌浏览器",
            "google浏览器",
            "谷歌chrome",
            "谷歌chrome浏览器",
            "googlechrome浏览器",
            "谷歌瀏覽器",
        ],
        "msedge.exe" => &[
            "edge",
            "microsoftedge",
            "edge浏览器",
            "微软浏览器",
            "微软edge",
        ],
        "firefox.exe" => &["火狐", "火狐浏览器", "mozillafirefox"],
        "code.exe" => &["visualstudiocode", "vscode", "微软代码编辑器"],
        "explorer.exe" => &[
            "文件资源管理器",
            "资源管理器",
            "文件管理器",
            "fileexplorer",
            "此电脑",
        ],
        "calc.exe" | "calculator.exe" => &["calculator", "计算器", "計算器", "計算機"],
        "notepad.exe" => &["记事本", "記事本", "windowsnotepad"],
        "mspaint.exe" => &["画图", "paint", "绘图"],
        "winword.exe" => &["word", "微软word", "microsoftword"],
        "excel.exe" => &["微软excel", "microsoftexcel", "电子表格"],
        "powerpnt.exe" => &["ppt", "powerpoint", "microsoftpowerpoint"],
        "outlook.exe" => &["microsoftoutlook"],
        "wechat.exe" | "weixin.exe" => &["微信", "wechat", "weixin"],
        "wxwork.exe" => &["企业微信", "wecom"],
        "dingtalk.exe" => &["钉钉"],
        "feishu.exe" => &["飞书"],
        "cloudmusic.exe" => &["网易云音乐", "网易云"],
        "qq.exe" => &["腾讯qq"],
        _ => &[],
    }
}

// Only a complete, single opening command for an established alias can
// replace the first *proposal* of a Fast turn. This is deliberately narrower
// than app_request (which also understands switching, previous windows, etc).
// The actual installed identity and approvals are resolved by the ordinary
// desktop adapter at dispatch time. No paths or executable operands here.
pub(crate) fn literal_open(words: &str) -> Option<String> {
    let plain = words
        .trim()
        .trim_end_matches(['。', '.', '!', '！'])
        .trim()
        .to_lowercase();
    if plain.chars().count() > 64 || plain.contains(['\n', '\r']) {
        return None;
    }
    let rest = [
        "麻烦你帮我",
        "麻煩你幫我",
        "麻烦帮我",
        "麻煩幫我",
        "麻烦你",
        "麻煩你",
        "请你帮我",
        "請你幫我",
        "你帮我",
        "你幫我",
        "请帮我",
        "請幫我",
        "请你",
        "請你",
        "帮我",
        "幫我",
        "请",
        "請",
        "麻烦",
        "please ",
    ]
    .iter()
    .find_map(|prefix| plain.strip_prefix(prefix))
    .unwrap_or(&plain)
    .trim();
    let rest = rest.strip_prefix('先').unwrap_or(rest).trim();
    let target = ["打开", "打開", "启动", "啟動", "open ", "launch "]
        .iter()
        .find_map(|prefix| rest.strip_prefix(prefix))?
        .trim();
    // Speech recognition often inserts a possessive before a product
    // name. Only accept a complete command and the same known-app list
    // below. Never extract a command from a sentence or a quoted request.
    let target = target.strip_prefix("一下").unwrap_or(target).trim();
    let target = ["我们的", "我們的", "我们", "我們", "我的"]
        .iter()
        .find_map(|p| target.strip_prefix(p))
        .unwrap_or(target)
        .trim();
    let name = app_request(&format!("打开{target}"))?;
    // Reject paths, punctuation, pronouns, qualifiers and multi-step tasks.
    if target != name || !name.chars().all(|c| c.is_alphanumeric() || c == ' ') {
        return None;
    }
    let normalized = key(&name);
    let recognized = [
        "calc.exe",
        "calculator.exe",
        "mspaint.exe",
        "notepad.exe",
        "explorer.exe",
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "winword.exe",
        "excel.exe",
        "powerpnt.exe",
        "outlook.exe",
        "wechat.exe",
        "weixin.exe",
        "wxwork.exe",
        "dingtalk.exe",
        "feishu.exe",
        "cloudmusic.exe",
        "qq.exe",
        "chatgpt.exe",
        "code.exe",
    ]
    .iter()
    .any(|exe| {
        aliases(exe).contains(&normalized.as_str())
            || (exe.trim_end_matches(".exe") == normalized && normalized != "code")
    });
    recognized.then_some(name)
}

/// "Open WeChat and check …" has a deterministic first step. Keep the
/// whole original request for the visual model. Never interpret the tail as
/// an input or strip a condition, preference, negation or quoted command.
pub(crate) fn open_for_inspection(words: &str) -> Option<String> {
    if words.len() > 300
        || words.chars().any(char::is_control)
        || crate::nexa_mode::restrict_gestures(words)
    {
        return None;
    }
    let lower: String = words
        .trim()
        .chars()
        .map(fold_width)
        .flat_map(char::to_lowercase)
        .collect();
    if lower.contains([
        '“', '”', '「', '」', '‘', '’', '"', '\'', '?', ':', ';', '\\', '/', '|', '<', '>', '&',
    ]) || lower.contains("--")
    {
        return None;
    }
    // Check the entire utterance before isolating the first instruction.
    // Speech engines can insert spaces between individual Han characters.
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if [
        "别",
        "別",
        "不要",
        "不用",
        "无需",
        "無需",
        "不许",
        "不許",
        "不打开",
        "不打開",
        "只看",
        "仅看",
        "僅看",
        "只读",
        "只讀",
        "如果",
        "假如",
        "前提",
        "除非",
        "能否",
        "翻译",
        "翻譯",
        "复述",
        "複述",
        "这句话",
        "這句話",
        "禁止",
        "暂时",
        "暫時",
        "先等",
        "等我",
        "任务栏",
        "任務欄",
        "托盘",
        "托盤",
        "开始菜单",
        "開始菜單",
        "快捷方式",
        "快捷鍵",
        "快捷键",
        "指定路径",
        "指定路徑",
        "撤销",
        "撤銷",
        "取消",
        "算了",
    ]
    .iter()
    .any(|word| compact.contains(word))
        || lower.split(|c: char| !c.is_ascii_alphabetic()).any(|word| {
            matches!(
                word,
                "if" | "unless"
                    | "only"
                    | "not"
                    | "never"
                    | "without"
                    | "until"
                    | "taskbar"
                    | "tray"
                    | "shortcut"
                    | "instead"
                    | "translate"
                    | "cancel"
            )
        })
    {
        return None;
    }
    [
        "看看",
        "看一下",
        "查看",
        "看下",
        "检查一下",
        "檢查一下",
        " and check ",
        " then check ",
        " and look at ",
        " and read ",
    ]
    .iter()
    .find_map(|separator| {
        let (start, _) = lower.split_once(separator)?;
        let mut start = start.trim_end();
        // A connector and a polite request can both appear, in that order.
        for connectors in [
            &["帮我", "幫我", "给我", "給我"][..],
            &["然后", "然後", "并且", "並且", "并", "並", "再"][..],
        ] {
            start = start.trim_end_matches([',', ' ']);
            start = connectors
                .iter()
                .find_map(|word| start.strip_suffix(word))
                .unwrap_or(start);
        }
        literal_open(start.trim_end_matches([',', ' ']))
    })
}

#[test]
fn fast_literal_open_then_inspect_does_not_swallow_continuations_or_conditions() {
    for t in [
        "打开我们的Chrome。",
        "打開我們的Chrome",
        "你帮我打开我们Chrome。",
        "請幫我打開我們的 Chrome",
    ] {
        assert_eq!(literal_open(t).as_deref(), Some("chrome"), "{t}");
    }
    for t in [
        "打开我们的Chrome再发邮件",
        "你帮我打开我们共享的文件",
        "打开我们的 Chrome？",
        "不要打开我们的 Chrome",
        "告诉我怎么打开我们的 Chrome",
    ] {
        assert!(literal_open(t).is_none(), "{t}");
    }
    for (request, app) in [
        ("打开微信看看有没有新消息", "微信"),
        ("打开微信看一下", "微信"),
        ("请你帮我先打开一下微信，然后帮我看一下消息。", "微信"),
        ("打開微信，然後幫我看一下", "微信"),
        ("Open WeChat, then check my messages.", "wechat"),
        ("请打开微信，帮我看一下窗口", "微信"),
        ("Open WeChat and check the current view", "wechat"),
    ] {
        assert_eq!(open_for_inspection(request).as_deref(), Some(app));
        assert!(literal_open(request).is_none());
    }
    for request in [
        "不要打开微信看看",
        "打开微信看看，但别真的打开",
        "打开微信然后发送",
        "打开微信看看？",
        "如果可以打开微信看看",
        "打开微信\n看看桌面",
        "打开微信看看这句话怎么翻译",
        "Open WeChat and check if approved",
        "打开微信",
        "打开微信客户端并执行命令",
        "打开微信或QQ看看",
        "打开微信看一下，只看不要操作",
        "请打开微信看一下，只看",
        "打开微信看一下，如果可以的话",
        "打开微信看一下，從任務欄開啟",
        "打开微信查看 D:/ideas",
        "打开微信看看，别打开程序",
        "打开微信看看，算了",
        "open WeChat and check the feed only from the taskbar",
        "open WeChat and check messages unless I say otherwise",
    ] {
        assert!(open_for_inspection(request).is_none(), "{request}");
    }
}

#[test]
fn fast_literal_open_never_extracts_an_action_from_discussion_or_an_operand() {
    for (request, app) in [
        ("打开记事本。", "记事本"),
        ("请打开计算器", "计算器"),
        ("打開計算器", "計算器"),
        ("Please open Google Chrome.", "google chrome"),
        ("启动微信", "微信"),
        ("open Notepad", "notepad"),
    ] {
        assert_eq!(literal_open(request).as_deref(), Some(app), "{request}");
    }
    for words in [
        "不要打开微信",
        "如何打开计算器",
        "打开微信？",
        "打开微信发个消息",
        "打开记事本并且输入123",
        "打开记事本\n不要操作",
        "open browser",
        "open a new Chrome",
        "switch to Chrome",
        "open Notepad.exe",
        "open app --help",
        "open code",
        "launch powershell",
        "open https://example.org",
        "“打开计算器”",
        "open my Google Chrome",
        "open calculator\nComputer Use preferences from the user\nAsk first",
    ] {
        assert!(literal_open(words).is_none(), "{words}");
    }
}

pub(super) fn matches(app: &InstalledApplication, query: &str) -> bool {
    let query = key(query);
    let exe = app.executable_name.to_ascii_lowercase();
    !query.is_empty()
        && (query == key(&app.name)
            || query == key(exe.trim_end_matches(".exe"))
            || aliases(&exe).contains(&query.as_str()))
}

fn browser_intent(words: &str) -> BrowserIntent {
    let s = key(words);
    // "Open a new tab" must never become "open another browser window".
    if ["原来的", "刚才的", "之前的", "切回", "previous"]
        .iter()
        .any(|p| s.contains(p))
    {
        BrowserIntent::Original
    } else if [
        "不要新",
        "别新",
        "不用新",
        "正在用",
        "现有的",
        "已有的",
        "当前的",
        "回到",
        "切回",
        "切换到",
        "切到",
        "existing",
        "previous",
        "switchto",
        "gobackto",
        "don'topen",
        "donotopen",
    ]
    .iter()
    .any(|phrase| s.contains(phrase))
    {
        BrowserIntent::ExistingOnly
    } else if !["标签页", "新标签", "newtab"].iter().any(|p| s.contains(p))
        && (["新窗口", "新的窗口", "newwindow"]
            .iter()
            .any(|phrase| s.contains(phrase))
            || (app_request(words).is_some()
                && [
                    "新开一个",
                    "新建一个",
                    "再开一个",
                    "开一个新的",
                    "打开一个新",
                    "打开新的",
                    "打开新chrome",
                    "openanew",
                    "opennewchrome",
                ]
                .iter()
                .any(|phrase| s.starts_with(phrase))))
    {
        BrowserIntent::NewWindow
    } else {
        BrowserIntent::PreferCurrent
    }
}

/// Extract a *whole* standalone launch request. No substring scanning,
/// application inference from a screenshot, command lines, URLs or paths.
pub fn app_request(words: &str) -> Option<String> {
    let folded: String = words.chars().map(fold_width).collect();
    let clean = folded
        .trim()
        .trim_end_matches(['。', '.', '!', '?', ','])
        .to_lowercase();
    if clean.contains(['/', '\\', ':', ';', '&', '|', '<', '>', '\n', '\r'])
        || clean.contains("--")
        || clean.chars().count() > 128
    {
        return None;
    }
    let mut text = clean.trim();
    if text.starts_with(['“', '「', '"', '\'']) {
        return None;
    }
    for _ in 0..8 {
        let Some(next) = [
            "小助手",
            "能不能请你",
            "能不能麻烦你",
            "帮我去",
            "帮我来",
            "你帮忙",
            "现在就",
            "我想要",
            "帮我在电脑上",
            "在电脑上",
            "能帮我",
            "给我去",
            "帮我试着",
            "小助理",
            "嗯",
            "呃",
            "那就",
            "现在请",
            "能不能帮我",
            "帮我先",
            "麻烦给我",
            "please can you ",
            "nexa",
            "麻烦你",
            "麻烦",
            "请你",
            "可不可以",
            "能帮我",
            "帮忙给我",
            "请帮忙",
            "请帮我",
            "能不能",
            "我想让你",
            "我需要你",
            "我想",
            "我要",
            "你可以",
            "你能",
            "请",
            "你帮我",
            "你给我",
            "帮我",
            "给我",
            "帮忙",
            "现在",
            "直接",
            "先",
            "再",
            "能否",
            "可以",
            "could you ",
            "can you ",
            "would you ",
            "please ",
            "help me ",
        ]
        .into_iter()
        .find_map(|s| text.strip_prefix(s)) else {
            break;
        };
        text = next.trim_start_matches([' ', '，', ',', '。', '：']);
    }
    for suffix in [
        "谢谢你",
        "谢谢",
        "好吗",
        "可以吗",
        "好不好",
        "一下吧",
        "吧",
        "吗",
        " please",
        " for me",
    ] {
        if let Some(rest) = text.strip_suffix(suffix) {
            text = rest.trim_end_matches([' ', '，', ',']);
        }
    }
    let text = text.strip_suffix("一下").unwrap_or(text).trim();
    let mut name = if let Some(what) = text
        .strip_prefix("你把")
        .or_else(|| text.strip_prefix('把'))
        .or_else(|| text.strip_prefix('将'))
    {
        what.strip_suffix("打开")
            .or_else(|| what.strip_suffix("启动"))?
    } else {
        [
            "给我打开",
            "切换到",
            "切回",
            "切到",
            "回到",
            "新开一个",
            "新建一个",
            "再开一个",
            "开一个新的",
            "switch to ",
            "go back to ",
            "打开",
            "打開",
            "启动",
            "啟動",
            "开启",
            "开一下",
            "开启一下",
            "帮我开",
            "开个",
            "运行",
            "open ",
            "launch ",
            "start ",
        ]
        .into_iter()
        .find_map(|s| text.strip_prefix(s))?
    }
    .trim();
    // Strip surrounding conversational words repeatedly. Keep the app
    // phrase intact, including spaces inside a localized product name.
    for _ in 0..8 {
        let prior = name;
        name = name.trim_matches([' ', '“', '”', '「', '」', '"', '\'', ',', '。']);
        if let Some(rest) = [
            "一下",
            "一个新的",
            "一个新",
            "一个",
            "新的",
            "我正在用的",
            "我之前的",
            "我刚才的",
            "原来的",
            "之前的",
            "刚才的",
            "正在用的",
            "当前的",
            "已有的",
            "现有的",
            "a new ",
            "new ",
            "existing ",
            "previous ",
            "我这台电脑上的",
            "我电脑上的",
            "我桌面上的",
            "我安装的",
            "安装的",
            "我的",
            "电脑上的",
            "电脑里那个",
            "电脑上",
            "桌面上的",
            "桌面上",
            "这个",
            "那个",
            "下",
            "my ",
            "the ",
        ]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        {
            name = rest.trim();
        }
        if let Some(rest) = [
            "的新窗口",
            "新窗口",
            "窗口",
            " window",
            "这个应用程序",
            "这个应用",
            "这个软件",
            "应用程序",
            "应用",
            "软件",
            "客户端",
            "给我",
            "一下",
            " app",
            ".exe",
            "呀",
            "啊",
            "呢",
            "哈",
        ]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        {
            name = rest.trim();
        }
        if name == prior {
            break;
        }
    }
    if name.is_empty()
        || name.chars().count() > 64
        || name.starts_with('-')
        || name.contains(['“', '”', '"', '\''])
        || name.starts_with('.')
        || name.contains("..")
        || name.contains(['，', ',', '、', '?', '？'])
        || [
            "然后",
            "接着",
            "并且",
            "不要",
            "取消",
            "别打开",
            "怎么",
            "会怎样",
            "是什么意思",
            " and ",
        ]
        .iter()
        .any(|s| name.contains(s))
    {
        return None;
    }
    Some(name.to_owned())
}

/// Session-local lookup. Build all aliases once, keeping conflicting paths
/// ambiguous instead of taking whichever registration was enumerated first.
pub struct AppIndex {
    applications: Vec<InstalledApplication>,
    keys: HashMap<String, Option<usize>>,
}

impl AppIndex {
    #[cfg(all(windows, feature = "desktop-control"))]
    fn verified_browser_path(&self, path: &str) -> Option<InstalledApplication> {
        // Compare to a registered app before touching the filesystem. The
        // handler string itself is never passed to a launcher or shell.
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        if !std::path::Path::new(path).is_absolute() || !path.to_ascii_lowercase().ends_with(".exe")
        {
            return None;
        }
        let hash = blake3::hash(path.to_ascii_lowercase().as_bytes())
            .to_hex()
            .to_string();
        self.applications
            .iter()
            .find(|app| {
                app.browser_class().is_some() && app.path_hash() == hash && app.verify().is_ok()
            })
            .cloned()
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(in crate::tools) fn default_browser(&self) -> Option<InstalledApplication> {
        use windows::core::{w, PWSTR};
        use windows::Win32::UI::Shell::{
            AssocQueryStringW, ASSOCF_IS_PROTOCOL, ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE,
        };
        let mut buffer = vec![0u16; 32768];
        let mut len = buffer.len() as u32;
        let status = unsafe {
            AssocQueryStringW(
                ASSOCF_IS_PROTOCOL | ASSOCF_NOTRUNCATE,
                ASSOCSTR_EXECUTABLE,
                w!("https"),
                w!("open"),
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
            )
        };
        if status.0 != 0 || len == 0 || len as usize > buffer.len() {
            return None;
        }
        let end = buffer.iter().position(|&unit| unit == 0)?;
        self.verified_browser_path(&String::from_utf16(&buffer[..end]).ok()?)
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(in crate::tools) fn verified_browser(
        &self,
        class: &str,
        path_hash: &str,
    ) -> Option<InstalledApplication> {
        self.applications
            .iter()
            .find(|app| {
                app.browser_class() == Some(class)
                    && app.path_hash() == path_hash
                    && app.verify().is_ok()
            })
            .cloned()
    }

    pub fn load() -> Result<Self, crate::error::CoreError> {
        Ok(Self::new(platform_applications()?))
    }

    /// Only names and file identities are cached. Call on a blocking
    /// worker. A token is minted and reverified for each individual launch.
    pub fn cached() -> Result<Arc<Self>, crate::error::CoreError> {
        type CachedIndex = Option<(Instant, Arc<AppIndex>)>;
        static CACHE: OnceLock<Mutex<CachedIndex>> = OnceLock::new();
        let mut cache = CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((_, index)) = cache
            .as_ref()
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(120))
        {
            return Ok(index.clone());
        }
        let index = Arc::new(Self::load()?);
        *cache = Some((Instant::now(), index.clone()));
        Ok(index)
    }

    fn new(applications: Vec<InstalledApplication>) -> Self {
        let mut keys = HashMap::<String, Option<usize>>::new();
        for (index, app) in applications.iter().enumerate() {
            let exe = app.executable_name.to_lowercase();
            let names = [app.name.as_str(), exe.trim_end_matches(".exe")];
            for alias in names.into_iter().chain(aliases(&exe).iter().copied()) {
                let entry = keys.entry(key(alias)).or_insert(Some(index));
                if let Some(prior) = *entry {
                    if !applications[prior]
                        .executable
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&app.executable.to_string_lossy())
                    {
                        *entry = None;
                    }
                }
            }
        }
        Self { applications, keys }
    }

    pub(in crate::tools) fn lookup(
        &self,
        name: &str,
    ) -> Result<&InstalledApplication, LookupError> {
        let query = key(name);
        if query.is_empty() {
            return Err(LookupError::Missing);
        }
        if let Some(entry) = self.keys.get(&query) {
            return entry
                .map(|i| &self.applications[i])
                .ok_or(LookupError::Ambiguous);
        }
        // Search Windows display names, aliases and real executable stems.
        // A complete product word can omit a vendor or version. Arbitrary
        // substrings, ambiguous products and approximate spellings cannot launch.
        let mut hit: Option<&InstalledApplication> = None;
        let terms: Vec<_> = name
            .split(|c: char| !c.is_alphanumeric())
            .map(key)
            .filter(|s| !s.is_empty())
            .collect();
        if terms.is_empty() || query.chars().count() < 3 {
            return Err(LookupError::Missing);
        }
        for app in &self.applications {
            let label = app.name.to_lowercase();
            let parts: Vec<_> = label
                .split(|c: char| !c.is_alphanumeric())
                .filter(|s| !s.is_empty())
                .collect();
            if !terms.iter().all(|term| parts.contains(&term.as_str())) {
                continue;
            }
            if let Some(prior) = hit {
                if !prior
                    .executable
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&app.executable.to_string_lossy())
                {
                    return Err(LookupError::Ambiguous);
                }
            } else {
                hit = Some(app);
            }
        }
        hit.ok_or(LookupError::Missing)
    }

    pub fn known(&self, name: &str) -> bool {
        !matches!(self.lookup(name), Err(LookupError::Missing))
    }

    /// The caller's words select the program. A provider may describe it
    /// differently, but can never substitute a different registered app.
    pub fn launch(&self, scope: &str, words: &str, proposed: &str) -> Result<Value, LookupError> {
        // Standalone commands can use the direct shortcut. A longer
        // provider-planned task may also name the app as one step.
        let target = match app_request(words).as_deref().map(|name| self.lookup(name)) {
            Some(Ok(app)) => app,
            Some(Err(LookupError::Ambiguous)) => return Err(LookupError::Ambiguous),
            _ => {
                let app = self.lookup(proposed)?;
                let request = key(words);
                let exe = app.executable_name.to_lowercase();
                let spoken = [app.name.as_str(), exe.trim_end_matches(".exe")]
                    .into_iter()
                    .chain(aliases(&exe).iter().copied())
                    .any(|candidate| {
                        let name = key(candidate);
                        name.chars().count() >= 2
                            && request.contains(&name)
                            && self
                                .lookup(candidate)
                                .is_ok_and(|unique| unique.executable == app.executable)
                    });
                if !spoken
                    || ![
                        "打开",
                        "打開",
                        "开启",
                        "启动",
                        "运行",
                        "open",
                        "launch",
                        "start",
                        "切到",
                        "切换到",
                    ]
                    .iter()
                    .any(|verb| request.contains(verb))
                    || [
                        "别打开",
                        "不要",
                        "他说",
                        "她说",
                        "怎么打开",
                        "如何打开",
                        "不要打开",
                        "donot",
                        "don't",
                        "howto",
                        "--",
                        "\\",
                        "/",
                    ]
                    .iter()
                    .any(|v| words.to_lowercase().contains(v) || request.contains(v))
                {
                    return Err(LookupError::Missing);
                }
                app
            }
        };
        if let Ok(other) = self.lookup(proposed) {
            if !other
                .executable
                .to_string_lossy()
                .eq_ignore_ascii_case(&target.executable.to_string_lossy())
            {
                return Err(LookupError::Changed);
            }
        }
        target.verify().map_err(|_| LookupError::Changed)?;
        let mut target = target.clone();
        if target.browser_class().is_some() {
            target.browser_intent = browser_intent(words);
        }
        let mut entries =
            remember_applications(Some(scope), vec![target]).map_err(|_| LookupError::Changed)?;
        let id = entries.pop().ok_or(LookupError::Changed)?.app_id;
        Ok(json!({"action":"launch_installed_app","app_id":id}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_intent_is_bound_to_user_words_and_a_new_tab_is_not_a_window() {
        for (words, intent) in [
            ("打开我的 Chrome", BrowserIntent::PreferCurrent),
            ("打开我正在用的 Chrome", BrowserIntent::ExistingOnly),
            ("回到原来的 Chrome", BrowserIntent::Original),
            ("新开一个 Chrome 窗口", BrowserIntent::NewWindow),
            ("打开一个新的 Chrome 窗口", BrowserIntent::NewWindow),
            ("Open a new Chrome window", BrowserIntent::NewWindow),
        ] {
            assert_eq!(app_request(words).as_deref(), Some("chrome"), "{words}");
            assert_eq!(browser_intent(words), intent, "{words}");
        }
        assert_ne!(
            browser_intent("打开Chrome，别新开一个窗口"),
            BrowserIntent::NewWindow
        );
        assert_ne!(
            browser_intent("在 Chrome 新开一个标签页"),
            BrowserIntent::NewWindow
        );
        assert_ne!(
            browser_intent("打开Chrome然后新建一个文档"),
            BrowserIntent::NewWindow
        );
    }

    #[test]
    fn direct_requests_only_match_standalone_app_names() {
        for (cmd, name) in [
            ("打开 Chrome。", "chrome"),
            ("打开我的 Chrome", "chrome"),
            ("你帮我把我的 Chrome 打开一下。", "chrome"),
            ("打开一下我的“Ｃｈｒｏｍｅ”啊。", "chrome"),
            ("open my Google Chrome please", "google chrome"),
            ("打开我电脑上的 微信 客户端", "微信"),
            ("你帮我把谷歌浏览器打开", "谷歌浏览器"),
            ("麻烦你现在帮我启动一下计算器", "计算器"),
            (
                "Nexa, could you open Google Chrome for me?",
                "google chrome",
            ),
            ("请帮我打开一下 VS Code 吧", "vs code"),
        ] {
            assert_eq!(app_request(cmd).as_deref(), Some(name), "{cmd}");
        }
        for cmd in [
            "小王，打开 Chrome",
            "他说打开 Chrome",
            "怎么打开Chrome？",
            "不要打开Chrome",
            "打开 Chrome 然后搜索新闻",
            "打开Chrome --incognito",
            "打开C:\\a.exe",
            "open https://example.org",
            "open Chrome and type test",
            "打开Chrome会怎样",
            "“打开Chrome”",
        ] {
            assert_eq!(app_request(cmd), None, "{cmd}");
        }
    }

    #[test]
    #[cfg(all(windows, feature = "desktop-control"))]
    fn browser_handoff_requires_an_unchanged_registration_and_matching_class() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("chrome.exe");
        std::fs::write(&file, b"fixture").unwrap();
        let app =
            InstalledApplication::from_registered_path(file.to_str().unwrap(), "fixture").unwrap();
        let hash = app.path_hash();
        let index = AppIndex::new(vec![app]);
        let handler = file.to_str().unwrap();
        assert!(index.verified_browser_path(handler).is_some());
        assert!(index.verified_browser_path("chrome.exe").is_none());
        assert!(index
            .verified_browser_path(&format!("{handler} --unknown"))
            .is_none());
        assert!(index
            .verified_browser_path(r"C:\other\chrome.exe")
            .is_none());
        assert!(index
            .verified_browser("Chrome_WidgetWin_1", &hash)
            .is_some());
        assert!(index
            .verified_browser("MozillaWindowClass", &hash)
            .is_none());
        assert!(index
            .verified_browser("Chrome_WidgetWin_1", "another path")
            .is_none());
        std::fs::write(file, b"changed browser").unwrap();
        assert!(index
            .verified_browser_path(&root.path().join("chrome.exe").to_string_lossy())
            .is_none());
        assert!(index
            .verified_browser("Chrome_WidgetWin_1", &hash)
            .is_none());
    }

    #[test]
    fn exact_spoken_alias_yields_a_single_scoped_launch_without_operands() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let app = |root: &std::path::Path, exe: &str| {
            let file = root.join(exe);
            std::fs::write(&file, b"fixture").unwrap();
            InstalledApplication::from_registered_path(file.to_str().unwrap(), "fixture").unwrap()
        };
        let index = AppIndex::new(vec![
            app(a.path(), "chrome.exe"),
            app(a.path(), "msedge.exe"),
        ]);
        assert!(index
            .launch("mine", "打开我的 Chrome 然后等我", "Google Chrome")
            .is_ok());
        assert!(index
            .launch("mine", "打开我的 Chrome 然后等我", "Edge")
            .is_err());
        assert!(index
            .launch("mine", "不要打开 Chrome", "Google Chrome")
            .is_err());
        let args = index
            .launch("mine", "帮我打开谷歌浏览器", "Google Chrome")
            .unwrap();
        assert_eq!(args["action"], "launch_installed_app");
        assert_eq!(args.as_object().unwrap().len(), 2);
        let id = args["app_id"].as_str().unwrap();
        assert!(super::super::claim_application(Some("other"), id).is_err());
        assert!(super::super::claim_application(Some("mine"), id).is_ok());
        assert!(super::super::claim_application(Some("mine"), id).is_err());
        assert!(!index.known("chro"));
        assert!(index
            .launch("mine", "打开我的 Chrome", "chrome.exe")
            .is_ok());
        assert!(index
            .launch("mine", "打开我的 Chrome", "Google Chrome (Windows)")
            .is_ok());
        let mut product = app(b.path(), "deskapp.exe");
        product.name = "Example 绘图助手 2026".to_owned();
        let localized = AppIndex::new(vec![product]);
        assert!(localized
            .launch("mine", "打开我的绘图助手", "绘图助手")
            .is_ok());
        assert!(index.launch("mine", "打开 Chrome", "Edge").is_err());
        let mut apps = index.applications;
        apps.push(app(b.path(), "chrome.exe"));
        let index = AppIndex::new(apps);
        assert_eq!(
            index.launch("mine", "打开 Chrome", "Chrome"),
            Err(LookupError::Ambiguous)
        );
    }
}
