//! Only a complete, literal navigation request can replace the first model
//! decision. Resolve no labels, URLs or user text from the observed surface.
use super::{tool_dispatch::ToolDispatchSummary, ToolCallRequest};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Navigation {
    PreviousWindow,
    Taskbar,
    PreviousTab,
    NextTab,
    PageUp,
    PageDown,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    TogglePlayback,
}

impl Navigation {
    pub(super) fn parse(words: &str) -> Option<Self> {
        if words.len() > 100 || words.contains(['\n', '\r']) {
            return None;
        }
        let lower = words
            .trim()
            .trim_end_matches(['。', '.', '！', '!'])
            .to_ascii_lowercase();
        let literal = [
            "please ",
            "请帮我",
            "請幫我",
            "麻烦帮我",
            "帮我",
            "请你",
            "请",
        ]
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))
        .unwrap_or(&lower)
        .trim();
        let taskbar = literal
            .trim_end_matches(['?', '？'])
            .trim_end()
            .trim_end_matches('吗')
            .trim_end_matches('嗎')
            .replace(' ', "");
        if matches!(
            taskbar.as_str(),
            "按win+t"
                | "presswin+t"
                | "showthetaskbar"
                | "openthetaskbar"
                | "opentaskbar"
                | "canyouopenthetaskbar"
        ) || ["能不能", "能", "可以", "能否", ""].iter().any(|prefix| {
            let Some(rest) = taskbar.strip_prefix(prefix) else {
                return false;
            };
            let rest = rest.trim_start_matches("帮我").trim_start_matches("幫我");
            ["打开", "打開", "显示", "顯示", "呼出", "调出", "聚焦"]
                .iter()
                .any(|verb| {
                    rest.strip_prefix(verb).is_some_and(|name| {
                        matches!(
                            name.trim_start_matches("我们的")
                                .trim_start_matches("我們的"),
                            "任务栏" | "任務欄" | "taskbar"
                        )
                    })
                })
        }) {
            return Some(Self::Taskbar);
        }
        match literal {
            // One literal key only. A toggle cannot guarantee the resulting
            // state, so never map “mute”, “pause” or a numeric target to it.
            "向上翻一页" | "向上翻一頁" | "向上滚动一页" | "按 page up" | "scroll up one page"
            | "press page up" => Some(Self::PageUp),
            "向下翻一页"
            | "向下翻一頁"
            | "向下滚动一页"
            | "按 page down"
            | "scroll down one page"
            | "press page down" => Some(Self::PageDown),
            "音量调高一点" | "音量調高一點" | "调高音量" | "按音量加" | "volume up"
            | "raise the volume" | "press volume up" => Some(Self::VolumeUp),
            "音量调低一点" | "音量調低一點" | "调低音量" | "按音量减" | "volume down"
            | "lower the volume" | "press volume down" => Some(Self::VolumeDown),
            "按静音键" | "按靜音鍵" | "切换静音" | "切換靜音" | "toggle mute"
            | "press the mute key" => Some(Self::ToggleMute),
            "按播放暂停键" | "按播放暫停鍵" | "切换播放暂停" | "toggle playback"
            | "press play pause" => Some(Self::TogglePlayback),
            "切回上一个窗口"
            | "切回去"
            | "切回刚才那个"
            | "切回刚才那个窗口"
            | "切回刚才的窗口"
            | "回到刚才的窗口"
            | "回到刚才那个窗口"
            | "返回上一个窗口"
            | "切回上一个应用"
            | "切回刚才的应用"
            | "切到上一个应用"
            | "切换到上一个应用"
            | "切回刚才那个软件"
            | "切回上个窗口"
            | "切回上个应用"
            | "切换到上一个窗口"
            | "切到上一个窗口"
            | "按alt+tab"
            | "按 alt+tab"
            | "按 alt tab"
            | "按alt tab"
            | "按一下 alt tab"
            | "按一下 alt+tab"
            | "go back to the previous window"
            | "switch back to the previous app"
            | "switch back to the last window"
            | "switch to the last app"
            | "press alt tab"
            | "switch to the previous window"
            | "press alt+tab" => Some(Self::PreviousWindow),
            "切换到上一个标签页"
            | "切到上一个标签页"
            | "上一个标签页"
            | "按 ctrl+shift+tab"
            | "switch to the previous tab"
            | "previous tab"
            | "press ctrl+shift+tab" => Some(Self::PreviousTab),
            "切换到下一个标签页"
            | "切到下一个标签页"
            | "下一个标签页"
            | "按 ctrl+tab"
            | "switch to the next tab"
            | "next tab"
            | "press ctrl+tab" => Some(Self::NextTab),
            _ => None,
        }
    }

    /// An explicit return followed by inspection has one deterministic
    /// gesture. Everything after it is left intact for the visual model.
    pub(super) fn return_then_inspect(words: &str) -> Option<Self> {
        if words.len() > 300 || words.contains(['\n', '\r', '“', '”', '"', '？', '?']) {
            return None;
        }
        let lower = words.trim().to_ascii_lowercase();
        if [
            "别",
            "不要",
            "不用",
            "等我",
            "禁止",
            "如果",
            "假如",
            "翻译",
            "改成",
            " do not ",
            "don't",
            " if ",
            " unless ",
            " without ",
        ]
        .iter()
        .any(|s| lower.contains(s))
        {
            return None;
        }
        [
            "看看",
            "看下",
            "看一下",
            "查看",
            " and check ",
            " and read ",
            " and look at ",
        ]
        .iter()
        .find_map(|separator| {
            let (prefix, tail) = lower.split_once(separator)?;
            if tail.trim().is_empty() {
                return None;
            }
            let prefix = prefix.trim_end_matches(['，', ',', ' ']);
            let plain = ["然后", "再", "帮我"]
                .iter()
                .find_map(|s| prefix.strip_suffix(s))
                .unwrap_or(prefix);
            Self::parse(plain.trim_end_matches(['，', ',', ' ']))
                .filter(|nav| *nav == Self::PreviousWindow)
        })
    }

    pub(super) fn confirmed(
        self,
        action: &Value,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> bool {
        let ([call], [result]) = (calls, results) else {
            return false;
        };
        let Some(meta) = &result.artifacts else {
            return false;
        };
        let d = &meta["data"];
        self == Self::PreviousWindow
            && call.id == result.call_id
            && !result.is_error
            && call.name == "computer_use"
            && action["key_sequence"] == self.chord()
            && d["status"] == "window_switched"
            && d["foregroundVerified"] == true
            && d["inputEpochMatched"] == true
            && d["evidence"]["effectVerified"] == true
            && d["evidence"]["effectObserved"] == true
            && d["evidence"]["delivery"] == "delivered"
            && d["evidence"]["uncertain"] == false
            && d["frame"]
                .as_u64()
                .zip(action["frame"].as_u64())
                .is_some_and(|(n, old)| old > 0 && n > old)
    }

    fn chord(self) -> &'static str {
        match self {
            Self::PreviousWindow => "alt+tab",
            Self::Taskbar => "win+t",
            Self::PreviousTab => "ctrl+shift+tab",
            Self::NextTab => "ctrl+tab",
            Self::PageUp => "pageup",
            Self::PageDown => "pagedown",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
            Self::ToggleMute => "volume_mute",
            Self::TogglePlayback => "media_play_pause",
        }
    }

    pub(super) fn propose(
        self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> Option<Value> {
        let ([call], [receipt]) = (calls, results) else {
            return None;
        };
        let data = &receipt.artifacts.as_ref()?["data"];
        if call.name != "computer_use"
            || call.id != receipt.call_id
            || receipt.is_error
            || serde_json::from_str::<Value>(&call.arguments).ok()? != json!({"action":"observe"})
            || data["status"] != "inspection"
            || data["evidence"]["uncertain"] != false
            || data["evidence"]["delivery"] != "not_sent"
        {
            return None;
        }
        let frame = data["frame"].as_u64().filter(|n| *n > 0)?;
        Some(json!({"action":"press","frame":frame,"key_sequence":self.chord()}))
    }

    pub(super) fn reply(
        self,
        words: &str,
        action: &Value,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> String {
        let chinese = words.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}'));
        let receipt = match (calls, results) {
            ([call], [result])
                if call.id == result.call_id
                    && call.name == "computer_use"
                    && serde_json::from_str::<Value>(&call.arguments).ok().as_ref()
                        == Some(action)
                    && action["action"] == "press" =>
            {
                Some(result)
            }
            _ => None,
        };
        let meta = receipt
            .and_then(|r| r.artifacts.as_ref())
            .unwrap_or(&Value::Null);
        let data = &meta["data"];
        let evidence = &data["evidence"];
        let delivered = receipt.is_some_and(|r| !r.is_error)
            && action["key_sequence"] == self.chord()
            && evidence["uncertain"] == false
            && evidence["delivery"] == "delivered"
            && evidence["effectObserved"] == true
            && data["inputEpochMatched"] == true
            && data["frame"]
                .as_u64()
                .zip(action["frame"].as_u64())
                .is_some_and(|(new, old)| new > old);
        let (zh, en) = if self == Self::Taskbar
            && receipt.is_some_and(|r| !r.is_error)
            && action["key_sequence"] == self.chord()
            && evidence["delivery"] == "delivered"
            && data["taskbarFocused"] == true
            && data["inputEpochMatched"] == true
            && data["baselineFrame"] == action["frame"]
            && data["frame"]
                .as_u64()
                .zip(action["frame"].as_u64())
                .is_some_and(|(n, old)| old > 0 && n > old)
        {
            ("已聚焦任务栏。", "Taskbar focused.")
        } else if delivered
            && self == Self::PreviousWindow
            && data["status"] == "window_switched"
            && data["foregroundVerified"] == true
            && evidence["effectVerified"] == true
        {
            ("已切换窗口。", "Window switched.")
        } else if delivered
            && matches!(self, Self::PreviousTab | Self::NextTab)
            && data["status"] == "tab_shortcut_delivered"
        {
            ("已按下切换标签页的快捷键。", "Tab shortcut sent.")
        } else if delivered
            && data["status"] == "input_delivered"
            && data["baselineFrame"] == action["frame"]
            && data["sameReceiver"] == true
            && matches!(
                self,
                Self::PageUp
                    | Self::PageDown
                    | Self::VolumeUp
                    | Self::VolumeDown
                    | Self::ToggleMute
                    | Self::TogglePlayback
            )
        {
            match self {
                Self::PageUp | Self::PageDown => ("已发送翻页键。", "Page key sent."),
                Self::VolumeUp | Self::VolumeDown => ("已发送音量键。", "Volume key sent."),
                Self::ToggleMute => ("已发送静音切换键。", "Mute toggle sent."),
                _ => ("已发送播放/暂停键。", "Play/pause key sent."),
            }
        } else if meta["sideEffect"] == "not_started" || evidence["delivery"] == "not_sent" {
            (
                "目标已变化或操作受限，未发送快捷键。",
                "The target changed or control was blocked. No shortcut was sent.",
            )
        } else {
            (
                "无法核实操作结果，请先查看当前画面。",
                "Check the current view before trying again.",
            )
        };
        if chinese { zh } else { en }.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_navigation_is_one_exact_request_only() {
        for (words, key) in [
            ("请切回上一个窗口。", "alt+tab"),
            ("能打开我们的taskbar吗?", "win+t"),
            ("請幫我打開任務欄。", "win+t"),
            ("Open the taskbar", "win+t"),
            ("切回刚才那个", "alt+tab"),
            ("请帮我切回上个应用", "alt+tab"),
            ("按一下 Alt Tab", "alt+tab"),
            ("切到下一个标签页", "ctrl+tab"),
            ("Please press Ctrl+Shift+Tab.", "ctrl+shift+tab"),
            ("向下滚动一页", "pagedown"),
            ("请向上翻一页", "pageup"),
            ("调高音量", "volume_up"),
            ("Please lower the volume.", "volume_down"),
            ("按静音键", "volume_mute"),
            ("Toggle playback", "media_play_pause"),
        ] {
            assert_eq!(Navigation::parse(words).unwrap().chord(), key);
        }
        for words in [
            "Alt+Tab",
            "切回微信",
            "切回刚才那个，再发送",
            "下一个标签页？",
            "不要切到下一个标签页",
            "怎么打开任务栏？",
            "能打开我们的taskbar吗？然后发送",
            "不要打开taskbar",
            "按 Alt+Tab，然后发送",
            "翻译“切到上一个窗口”",
            "切换到上一个窗口\n点击",
            "Next tab if ready",
            "close tab",
            "press ctrl+w",
            "press enter",
            "静音",
            "暂停",
            "音量调高到最大",
            "调低音量，然后发送",
            "scroll down one page if safe",
            "pause playback",
            "toggle mute twice",
        ] {
            assert!(Navigation::parse(words).is_none(), "{words}");
        }
    }
    #[test]
    fn fast_navigation_keys_require_a_matching_readback_and_report_only_delivery() {
        let nav = Navigation::TogglePlayback;
        let args = json!({"action":"press","frame":42,"key_sequence":nav.chord()});
        let calls = [ToolCallRequest {
            id: "one".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        }];
        let mut receipts = [ToolDispatchSummary {
            call_id: "one".into(),
            content: String::new(),
            is_error: false,
            artifacts: Some(
                json!({"data":{"status":"input_delivered","baselineFrame":42,
                "frame":43,"sameReceiver":true,"inputEpochMatched":true,
                "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}}),
            ),
        }];
        assert_eq!(
            nav.reply("toggle playback", &args, &calls, &receipts),
            "Play/pause key sent."
        );
        receipts[0].artifacts.as_mut().unwrap()["data"]["baselineFrame"] = json!(41);
        assert!(nav
            .reply("toggle playback", &args, &calls, &receipts)
            .starts_with("Check"));
    }
    #[test]
    fn fast_navigation_returns_once_only_for_an_explicit_previous_window() {
        for words in [
            "切回刚才那个，看看时间",
            "回到刚才的窗口，然后看一下标题",
            "Switch back to the previous app and check the date",
        ] {
            assert_eq!(
                Navigation::return_then_inspect(words),
                Some(Navigation::PreviousWindow)
            );
        }
        for words in [
            "切回微信看看时间",
            "不要切回去看看时间",
            "如果切回刚才那个，看看时间",
            "切回去发送",
            "按 alt+tab 看看如果可以就继续",
            "翻译切回上一个窗口看看时间",
        ] {
            assert!(Navigation::return_then_inspect(words).is_none());
        }
    }
}
