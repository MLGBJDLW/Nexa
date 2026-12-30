//! Literal shortcuts take precedence over open-ended navigation.
//! Share the exact parser between the classifier and the gesture handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LiteralNavigation {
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

impl LiteralNavigation {
    pub(crate) fn parse(words: &str) -> Option<Self> {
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
}
