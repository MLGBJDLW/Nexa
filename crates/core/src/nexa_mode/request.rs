//! Conservative routing from the caller's own words only. A classification
//! can restrict permissions or propose a read through the normal tool gate.
//! Nothing here reads a window or authorizes input.

pub(super) fn plain_question(s: &str) -> bool {
    let s = s
        .split("\n\ncomputer use preferences from the user\n")
        .next()
        .unwrap_or(s)
        .trim()
        .trim_end_matches(['？', '?', '。', '!', '！', '.']);
    if s.is_empty()
        || s.len() > 255
        || s.contains([
            '\n', '。', '；', ';', '，', ',', '?', '？', '!', '！', ':', '：',
        ])
    {
        return false;
    }
    if s.contains("://")
        || [
            "这个",
            "這個",
            "这里",
            "這裡",
            "上面",
            "前面",
            "旁边",
            "文件",
            "图片",
            "照片",
            "屏幕",
            "螢幕",
            "窗口",
            "弹窗",
            "按钮",
            "按鈕",
            "画面",
            "当前",
            "现在",
            "今天",
            "最新",
            "实时",
            "搜索",
            "查一下",
            "网上",
            "请帮我",
            "打开",
            "点击",
            "輸入",
            "输入",
            "发送",
            "保存",
            "操作",
            "this ",
            "that ",
            "current ",
            "latest ",
            "today",
            "screen",
            "image",
            "picture",
            "window",
            "button",
            " on my ",
            " in my ",
            "search ",
            "click ",
            "open ",
            "then ",
            "and ",
        ]
        .iter()
        .any(|x| s.contains(x))
    {
        return false;
    }
    [
        "什么是",
        "什麼是",
        "为什么",
        "為什麼",
        "请解释一下",
        "一句话解释",
        "简单解释",
        "简述",
        "what is ",
        "what does ",
        "who was ",
        "why is ",
        "why do ",
        "explain ",
    ]
    .iter()
    .any(|x| s.starts_with(x) && s.len() > x.len())
        || [
            "是什么意思",
            "是什麼意思",
            "的定义是什么",
            "的区别是什么",
            "的首都是哪里",
            "的英文怎么说",
            "用英语怎么说",
        ]
        .iter()
        .any(|x| s.ends_with(x) && s.len() > x.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DesktopIntent {
    Normal,
    /// The caller explicitly asks about the visible surface or targets a
    /// visible control. Propose exactly one authorized read, never input.
    Visible,
    /// Keep the entire turn in observation and non-input pointing mode.
    Guide,
}

impl DesktopIntent {
    pub(crate) fn requests_view(self) -> bool {
        matches!(self, Self::Guide | Self::Visible)
    }
}

/// An explicit arrow color belongs to the caller's request. Neither UI
/// text nor a description of a colored object may change the guide ink.
pub(crate) fn arrow_color(words: &str) -> Option<[u8; 3]> {
    let text = words.trim().to_lowercase();
    let s = text
        .strip_prefix("请")
        .or_else(|| text.strip_prefix("please "))
        .unwrap_or(&text);
    let name = if let Some(label) = s.strip_prefix("用") {
        let (color, rest) = label.split_once("箭头")?;
        if !rest.starts_with("指向") && !rest.starts_with("标出") && !rest.starts_with("指出")
        {
            return None;
        }
        color.trim_end_matches('色')
    } else {
        s.strip_prefix("draw a ")?.split_once(" arrow to ")?.0
    };
    match name {
        "红" | "red" => Some([211, 34, 65]),
        "蓝" | "blue" => Some([22, 94, 221]),
        "绿" | "green" => Some([0, 143, 78]),
        "紫" | "purple" => Some([128, 57, 199]),
        "黄" | "yellow" => Some([239, 176, 4]),
        _ => None,
    }
}

pub(crate) fn desktop_intent(text: &str) -> DesktopIntent {
    let words = text.trim().to_lowercase();
    // A preference suffix may only restrict the action surface. It must
    // never cause an early view. Strip polite forms for guide recognition,
    // retaining negations and conditions in the full sentence.
    let s = words
        .trim_start_matches("nexa，")
        .trim_start_matches("nexa, ")
        .trim();
    let has = |parts: &[&str]| parts.iter().any(|p| s.contains(p));
    // No opening, background capture, launch, editing quotations, URL or
    // hidden preference block can be turned into an automatic screen read.
    if s.is_empty()
        || s.len() > 620
        || s.contains(['\r', '\n', '`'])
        || has(&[
            "://",
            "不要看",
            "不要截",
            "别截",
            "别看",
            "不用看",
            "不看屏幕",
            "不许",
            "不准",
            "不需要看",
            "禁止",
            "不要观察",
            "不要读屏",
            "不用截",
            "禁止截",
            "别读屏",
            "不要读我的屏幕",
            "不看画面",
            "不要共享",
            "不共享屏幕",
            "无需查看",
            "不看我的屏幕",
            "先别",
            "等一下",
            "等我",
            "假如",
            "如果",
            "翻译",
            "引用",
            "复述",
            "怎么说",
            "只回答",
            "只解释",
            "do not look",
            "don't look",
            "do not observe",
            "don't observe",
            "no screen",
            "without a screen",
            "without seeing",
            "without sharing",
            "do not access",
            "don't access",
            "do not capture",
            "don't capture",
            "without looking",
            "don't take",
            "do not take",
            "without taking",
            "capture nothing",
            "just answer",
            "answer only",
            "translate ",
            "quote ",
            "if ",
            "unless ",
            "when i ",
            "how do you say",
        ])
    {
        return DesktopIntent::Normal;
    }
    let starts = |parts: &[&str]| parts.iter().any(|x| s.starts_with(x));
    if has(&[
        "输入“",
        "输入'",
        "输入\"",
        "写入",
        "打出",
        "type the words",
        "write the text",
        "type \"",
    ]) {
        return DesktopIntent::Normal;
    }
    let widget = has(&[
        "按钮",
        "按鈕",
        "按键",
        "图标",
        "圖示",
        "菜单",
        "選單",
        "选项卡",
        "工具栏",
        "工具列",
        "输入框",
        "搜索框",
        "复选框",
        "开关",
        "滑块",
        "弹窗",
        "标签页",
        "选项",
        "控件",
        "窗口",
        "button",
        "menu",
        "icon",
        "toolbar",
        "checkbox",
        "slider",
        "text box",
        "tab key",
    ]);
    let surface = has(&[
        "屏幕上",
        "螢幕上",
        "这个页面",
        "当前页面",
        "画布上",
        "当前画面",
        "这个窗口",
        "这里",
        "左上角",
        "右上角",
        "左下角",
        "右下角",
        "on screen",
        "on my screen",
        "on the screen",
        "on this page",
        "on the canvas",
        "in this window",
    ]);
    let location = has(&[
        "在哪",
        "要点哪里",
        "该点哪",
        "该按哪",
        "如何找到",
        "怎么找到",
        "怎么找",
        "哪个是",
        "哪一个是",
        "点哪个",
        "点哪一个",
        "按哪个",
        "从哪里点",
        "从哪点",
        "where is ",
        "where's ",
        "where do i click",
        "which button",
        "how do i find",
        "how can i find",
        "where can i find",
    ]);
    // An editing instruction or a question about writing, history or
    // geography must not acquire a screen from a generic "point out".
    let guide = arrow_color(s).is_some()
        || (starts(&[
            "指出",
            "帮我指出",
            "请指出",
            "指一下",
            "给我指",
            "请指一下",
            "请用箭头",
            "帮我画箭头",
            "给我画个箭头",
            "可以给我指",
            "請用箭頭",
            "用箭頭",
            "指給我看",
            "用箭头",
            "画个箭头",
            "画箭头",
            "帮我标出",
            "标出",
            "圈出",
            "帮我圈",
            "请圈",
            "请标出",
            "高亮显示",
            "高亮一下",
            "指给我看",
            "帮我用箭头",
            "请在屏幕上标",
            "show me where",
            "please show me where",
            "point to ",
            "please point to ",
            "point out ",
            "highlight ",
            "circle the ",
            "draw an arrow to ",
            "mark the ",
            "帮我找一下",
            "请帮我找到",
            "带我找到",
        ]) && (widget
            || surface
            || has(&[
                "箭头",
                "箭頭",
                "五角星",
                "图形",
                "圆形",
                "菱形",
                "矩形",
                "三角形",
                "画布",
                "截图",
                "屏幕",
                "arrow",
                " star",
                " circle",
                " square",
                " diamond",
                " screenshot",
                " canvas",
            ])
            || starts(&["show me where to ", "please show me where to "])))
        || (location && (widget || surface))
        || starts(&[
            "我应该点哪里",
            "我该点哪里",
            "我该点击哪里",
            "下一步点哪里",
            "接下来点哪里",
            "这里点哪",
            "where do i click",
            "where should i click",
            "which button do i press",
        ]);
    if guide
        && !s.replace("分别", "").contains("别标")
        && !has(&[
            "不要标",
            "不要画",
            "别画",
            "不要圈",
            "别圈",
            "不要指",
            "别指",
            "无需标",
            "不用标",
            "不用画",
            "无需画",
            "不用圈",
            "只说",
            "don't draw",
            "do not draw",
            "without drawing",
            "don't highlight",
            "do not highlight",
            "without marking",
        ])
    {
        return DesktopIntent::Guide;
    }
    if starts(&[
        "看看屏幕",
        "看一下屏幕",
        "请看屏幕",
        "看下屏幕",
        "帮我看一下屏幕",
        "看看当前窗口",
        "看一下当前窗口",
        "请看当前窗口",
        "屏幕上",
        "这个窗口里",
        "look at my screen",
        "look at the screen",
        "look at this window",
        "what's on my screen",
        "what is on my screen",
    ]) {
        return DesktopIntent::Visible;
    }
    // Physical action instructions must name a visible region or widget.
    // Plain chat, typing text, or naming an application is insufficient.
    let visual_object = has(&[
        "按钮",
        "按鈕",
        "菜单",
        "图标",
        "選單",
        "工具栏",
        "输入框",
        "搜索框",
        "文本框",
        "备注框",
        "登记框",
        "画布",
        "标签页",
        "标签栏",
        "左边",
        "右边",
        "左侧",
        "右侧",
        "上方",
        "下方",
        "这个标签",
        "右上角",
        "左上角",
        "屏幕上",
        "窗口里",
        " button",
        " menu",
        " icon",
        " toolbar",
        " on screen",
        " on my screen",
        " on the canvas",
        " field",
        " text box",
        " input box",
        " on the left",
        " on the right",
        " upper right",
        " lower right",
    ]);
    let direct = starts(&[
        "请点击",
        "请点",
        "点击",
        "单击",
        "双击",
        "点一下",
        "帮我点击",
        "用鼠标",
        "鼠标",
        "在",
        "选择",
        "选中",
        "拖动",
        "拖拽",
        "把",
        "将",
        "滚动",
        "click ",
        "double-click ",
        "please click ",
        "select ",
        "drag ",
        "scroll ",
        "on the canvas",
        "on my screen",
    ]) || (starts(&["用", "请用"]) && has(&["搜索", "检索", "筛选"]));
    if visual_object
        && direct
        && has(&[
            "点击",
            "单击",
            "点一下",
            "双击",
            "请点",
            "用鼠标",
            "选中",
            "选择",
            "填入",
            "填进",
            "滚动",
            "拖到",
            "拖动",
            "拖拽",
            "搜索",
            "勾选",
            "click ",
            "select ",
            "drag ",
            "scroll ",
        ])
        && !has(&[
            "打开",
            "切换到",
            "怎么",
            "如何",
            "为什么",
            "能否",
            "能不能",
            "取消",
            "别点",
            "不要点",
            "不要操作",
            "what if",
            "open ",
            "switch to",
            "how to",
            "how do",
            "don't click",
            "do not click",
            "cancel ",
        ])
    {
        return DesktopIntent::Visible;
    }
    DesktopIntent::Normal
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_arrow_color_is_not_the_target_color() {
        assert_eq!(arrow_color("请用红色箭头指向蓝色图标"), Some([211, 34, 65]));
        assert_eq!(
            arrow_color("Draw a blue arrow to the red star"),
            Some([22, 94, 221])
        );
        for s in [
            "用箭头指向红色图标",
            "输入用红色箭头指向保存按钮",
            "use #fff",
            "用红色箭头写出答案",
        ] {
            assert_eq!(arrow_color(s), None);
        }
    }
    #[test]
    fn fast_screen_requests_are_never_unconditional_reads() {
        for s in [
            "只回答，屏幕上的内容是什么",
            "什么是按钮？",
            "今天的天气？",
            "打开记事本",
            "关闭这个窗口",
            "移动到其他屏幕",
            "粘贴‘请点击按钮’",
            "请帮我翻译：点击那个按钮",
            "不要看屏幕，告诉我快捷键",
            "点一下",
            "如果看见红色按钮就点",
            "do not look at my screen",
            "click the button if I say so",
            "用鼠标点击按钮\n\nComputer Use preferences from the user\nAsk before sharing",
            "输入框里写入'点击按钮'",
            "do not take a screenshot",
            "translate point to the button",
            "指出文中有哪些语法错误",
            "指出两个论点的区别",
            "Point out a spelling error",
            "Show me where London is",
            "不用截屏，上传按钮在哪？",
            "不用画箭头，告诉我上传按钮在哪？",
            "不要读屏，哪个是保存按钮",
            "Without sharing my screen, where is the button?",
        ] {
            assert_eq!(desktop_intent(s), DesktopIntent::Normal, "{s}");
        }
        for s in [
            "看一下当前窗口的内容",
            "点击右上角的按钮",
            "在画布上选中绿色圆圈",
            "Click the export button",
            "双击工具栏中的图标",
        ] {
            assert_eq!(desktop_intent(s), DesktopIntent::Visible, "{s}");
        }
        for s in [
            "用箭头指向右侧按钮，别点击",
            "请用箭头分别标出橙色五角星、蓝色圆形、绿色菱形，按顺序标记三个目标，不要点击。",
            "上传按钮在哪？",
            "请圈出左上角的工具栏",
            "Show me where to open the calendar",
            "Where is the share icon?",
            "我应该点哪里？",
            "这个页面哪个是下载按钮？",
            "怎么找到导出按钮？",
            "这里该按哪个？",
            "请帮我找到保存图标。",
            "How do I find the toolbar?",
            "Where's the export button?",
            "请用紫色箭头指向左侧下载按钮。",
            "Draw a blue arrow to the save button.",
        ] {
            assert_eq!(desktop_intent(s), DesktopIntent::Guide, "{s}");
        }
        for s in [
            "什么是光合作用？",
            "UTC 是什么意思",
            "What is DNS?",
            "Why is ice slippery?",
        ] {
            assert!(plain_question(&s.to_lowercase()), "{s}");
        }
        for s in [
            "什么是这个窗口里的状态？",
            "Why is this icon gray?",
            "What is my current account?",
            "帮我点击设置按钮",
        ] {
            assert!(!plain_question(&s.to_lowercase()), "{s}");
        }
    }
}
