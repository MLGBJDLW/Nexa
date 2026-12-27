//! A small set of non-submitting actions. Select one accelerator for an
//! explicitly requested operation, after the OS confirms which app is in
//! front. The model still receives the result and decides the next step.
use super::{start_menu::StartMenu, tool_dispatch::ToolDispatchSummary, ToolCallRequest};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    Find,
    WebSearch,
    Address,
    NewTab,
    FirstTab,
    LastTab,
    Back,
    Forward,
    ParentFolder,
    DocumentStart,
    DocumentEnd,
    NextSheet,
    PreviousSheet,
    CommandPalette,
    FindFile,
    TabSearch,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    ShowMenu,
}

#[derive(Debug)]
pub(super) struct Shortcut {
    task: Task,
    app: Option<String>,
}
fn literal(s: &str) -> &str {
    let s = s.trim().trim_end_matches(['。', '！', '!', '.']).trim();
    ["请帮我", "请你", "幫我", "帮我", "请", "請", "please "]
        .iter()
        .find_map(|p| s.strip_prefix(p))
        .unwrap_or(s)
        .trim()
}
impl Shortcut {
    pub(super) fn parse(words: &str) -> Option<Self> {
        if words.len() > 320 || words.contains(['\n', '\r', '?', '？', ';', '；']) {
            return None;
        }
        let line = words.trim().to_ascii_lowercase();
        let text = literal(&line);
        let (app, action) = if let Some((head, tail)) = [
            "，然后",
            ",然后",
            "然后",
            "，再",
            ",再",
            " and then ",
            " then ",
            "，",
            ",",
        ]
        .iter()
        .find_map(|sep| text.split_once(sep))
        {
            let command = head.trim_end_matches(['，', ',', ' ']);
            if !StartMenu::is_single_request(command) {
                return None;
            }
            (Some(command.to_owned()), literal(tail))
        } else {
            (None, text)
        };
        // A query is still interpreted from the original request. This
        // local stage can only focus Find or the browser address bar.
        let has_term = |prefixes: &[&str]| {
            prefixes.iter().any(|prefix| {
                action.strip_prefix(prefix).is_some_and(|v| {
                    !v.trim().is_empty()
                        && ![
                            "不要", "别", "如果", "怎么", "如何", "然后", "并且", " don't ",
                            " unless ", " if ",
                        ]
                        .iter()
                        .any(|n| v.contains(n))
                })
            })
        };
        let task = match action {
            "打开查找框" | "打开查找" | "查找文本" | "查找内容" | "在页面中查找"
            | "打开页内查找" | "在文档中查找" | "打开搜索框" | "顯示搜尋框" | "打開搜尋框"
            | "open find" | "find in page" | "open the find bar" | "open search" => Task::Find,
            "选中地址栏"
            | "聚焦地址栏"
            | "定位到地址栏"
            | "打开地址栏"
            | "選取網址列"
            | "focus the address bar"
            | "select the address bar" => Task::Address,
            "新建标签页"
            | "新建一个标签页"
            | "打开新标签页"
            | "新开一个标签页"
            | "新增分頁"
            | "open a new tab"
            | "new tab" => Task::NewTab,
            "切到第一个标签页" | "切到第一个标签" | "first tab" | "switch to the first tab" => {
                Task::FirstTab
            }
            "切到最后一个标签页" | "切到最后一个标签" | "last tab" | "switch to the last tab" => {
                Task::LastTab
            }
            "返回上一页" | "回到上一页" | "后退一页" | "返回上一頁" | "go back one page"
            | "go back" => Task::Back,
            "前进一页" | "前進一頁" | "go forward" => Task::Forward,
            "回到上一级文件夹" | "打开上级文件夹" | "返回上级目录" | "go to the parent folder" => {
                Task::ParentFolder
            }
            "回到文档开头" | "跳到文档开头" | "回到页首" | "go to the start of the document" => {
                Task::DocumentStart
            }
            "跳到文档末尾" | "到文档末尾" | "跳到页尾" | "go to the end of the document" => {
                Task::DocumentEnd
            }
            "下一个工作表" | "切到下一张工作表" | "next worksheet" => Task::NextSheet,
            "上一个工作表" | "切到上一张工作表" | "previous worksheet" => {
                Task::PreviousSheet
            }
            "打开命令面板" | "open command palette" | "open the command palette" => {
                Task::CommandPalette
            }
            "打开快速打开" | "打开文件搜索" | "open quick open" => Task::FindFile,
            "搜索标签页" | "打开标签页搜索" | "open tab search" => Task::TabSearch,
            "放大一级" | "放大一档" | "zoom in" => Task::ZoomIn,
            "缩小一级" | "缩小一档" | "zoom out" => Task::ZoomOut,
            "恢复默认缩放" | "重置缩放" | "reset zoom" => Task::ResetZoom,
            "打开浏览器菜单" | "open the browser menu" => Task::ShowMenu,
            _ if has_term(&[
                "在当前页查找",
                "在当前页面查找",
                "在文档中查找",
                "查找文本：",
                "页内查找",
                "find on page ",
                "find in document ",
            ]) =>
            {
                Task::Find
            }
            _ if has_term(&[
                "在网上搜索",
                "网页搜索",
                "用浏览器搜索",
                "search the web for ",
            ]) || (app.is_some() && has_term(&["搜索", "搜尋", "search for "])) =>
            {
                Task::WebSearch
            }
            _ => return None,
        };
        Some(Self { task, app })
    }

    pub(super) fn switch(&self) -> Option<StartMenu> {
        StartMenu::for_followup(self.app.as_deref()?)
    }

    fn chord(&self, context: &str) -> Option<&'static str> {
        use Task::*;
        let family = if context == "chrome" && !matches!(self.task, TabSearch | ShowMenu) {
            "browser"
        } else {
            context
        };
        Some(match (self.task, family) {
            (
                Find,
                "browser" | "word" | "excel" | "powerpoint" | "notepad" | "pdf" | "editor"
                | "explorer",
            ) => "ctrl+f",
            (Address, "browser" | "explorer") | (WebSearch, "browser") => "ctrl+l",
            (NewTab, "browser") => "ctrl+t",
            (FirstTab, "browser") => "ctrl+1",
            (LastTab, "browser") => "ctrl+9",
            (Back, "browser" | "explorer") => "alt+left",
            (Forward, "browser" | "explorer") => "alt+right",
            (ParentFolder, "explorer") => "alt+up",
            (DocumentStart, "word" | "excel" | "editor" | "notepad" | "pdf" | "browser") => {
                "ctrl+home"
            }
            (DocumentEnd, "word" | "excel" | "editor" | "notepad" | "pdf" | "browser") => {
                "ctrl+end"
            }
            (NextSheet, "excel") => "ctrl+pagedown",
            (PreviousSheet, "excel") => "ctrl+pageup",
            (CommandPalette, "editor") => "ctrl+shift+p",
            (FindFile, "editor") => "ctrl+p",
            (TabSearch, "chrome") => "ctrl+shift+a",
            (ZoomIn, "browser" | "pdf") => "ctrl+=",
            (ZoomOut, "browser" | "pdf") => "ctrl+-",
            (ResetZoom, "browser") => "ctrl+0",
            (ShowMenu, "chrome") => "alt+f",
            _ => return None,
        })
    }

    pub(super) fn propose(
        &self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> Option<Value> {
        let ([call], [receipt]) = (calls, results) else {
            return None;
        };
        if call.name != "computer_use" || call.id != receipt.call_id || receipt.is_error {
            return None;
        }
        let args: Value = serde_json::from_str(&call.arguments).ok()?;
        let d = &receipt.artifacts.as_ref()?["data"];
        let frame = d["frame"].as_u64().filter(|n| *n > 0)?;
        if d["fullDesktop"] != true
            || d["cropped"] != false
            || d["evidence"]["uncertain"] != false
            || !d["startSurface"].is_null()
        {
            return None;
        }
        let observed = args == json!({"action":"observe"})
            && d["status"] == "inspection"
            && d["evidence"]["delivery"] == "not_sent"
            && (self.app.is_none() || d["requestedAppVisible"] == true);
        let switched = self.app.is_some()
            && args["action"] == "switch_app"
            && d["status"] == "window_activated"
            && d["foregroundVerified"] == true
            && d["appForegroundVerified"] == true
            && d["inputEpochMatched"] == true
            && args["frame"].as_u64().is_some_and(|n| {
                n > 0 && n < frame && d["baselineFrame"] == n && d["sourceFrame"] == n
            })
            && d["evidence"]["effectVerified"] == true
            && d["evidence"]["delivery"] == "delivered";
        if !observed && !switched {
            return None;
        }
        let context = d["shortcutContext"].as_str()?;
        let key = self.chord(context)?;
        if !crate::live_analysis::fast_control::desktop_shortcut_allowed(key) {
            return None;
        }
        Some(json!({"action":"press","frame":frame,"key_sequence":key}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_navigation_chooses_per_app_and_never_turns_print_into_find() {
        for (request, app, key) in [
            ("打开查找框", "word", "ctrl+f"),
            ("在文档中查找预算", "word", "ctrl+f"),
            ("打开Chrome，然后搜索天气", "chrome", "ctrl+l"),
            ("打开标签页搜索", "chrome", "ctrl+shift+a"),
            ("查找文本", "pdf", "ctrl+f"),
            ("打开地址栏", "explorer", "ctrl+l"),
            ("新建标签页", "browser", "ctrl+t"),
            ("上一个工作表", "excel", "ctrl+pageup"),
            ("打开文件搜索", "editor", "ctrl+p"),
            ("请跳到文档末尾", "notepad", "ctrl+end"),
            ("Open command palette", "editor", "ctrl+shift+p"),
        ] {
            let route = Shortcut::parse(request).unwrap();
            assert_eq!(route.chord(app), Some(key));
            assert!(route.chord("generic").is_none());
        }
        assert_eq!(
            Shortcut::parse("打开文件搜索").unwrap().chord("browser"),
            None
        );
        for words in [
            "别打开查找框",
            "教我打开查找框",
            "把‘打开地址栏’写进去",
            "打开查找框，然后发送",
            "如果可以就新建标签页",
            "打开查找框？",
            "切到Word，删除全文",
        ] {
            assert!(Shortcut::parse(words).is_none(), "{words}");
        }
    }
    #[test]
    fn fast_navigation_chain_waits_for_verified_foreground() {
        let route = Shortcut::parse("打开Chrome，然后新建标签页").unwrap();
        assert!(route.switch().is_some());
        let call = ToolCallRequest {
            id: "nav".into(),
            name: "computer_use".into(),
            arguments: r#"{"action":"switch_app","frame":717}"#.into(),
            thought_signature: None,
        };
        let data = json!({"status":"window_activated","frame":718,"sourceFrame":717,"baselineFrame":717,
            "shortcutContext":"browser","foregroundVerified":true,"appForegroundVerified":true,"fullDesktop":true,
            "inputEpochMatched":true,"cropped":false,"evidence":{"uncertain":false,"effectVerified":true,"delivery":"delivered"}});
        let propose = |d: Value| {
            route.propose(
                std::slice::from_ref(&call),
                &[ToolDispatchSummary {
                    call_id: "nav".into(),
                    content: String::new(),
                    is_error: false,
                    artifacts: Some(json!({"data":d})),
                }],
            )
        };
        assert_eq!(
            propose(data.clone()),
            Some(json!({"action":"press","frame":718,"key_sequence":"ctrl+t"}))
        );
        for key in [
            "appForegroundVerified",
            "foregroundVerified",
            "inputEpochMatched",
            "shortcutContext",
            "fullDesktop",
            "sourceFrame",
            "baselineFrame",
        ] {
            let mut bad = data.clone();
            bad[key] = Value::Null;
            assert!(propose(bad).is_none(), "{key}");
        }
    }
}
