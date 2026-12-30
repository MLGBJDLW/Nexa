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
    /// Direct gesture. Like Visible, this may only propose a read.
    Gesture,
    /// Requires an explicit typed request and a host with verified fields.
    /// This alone does not request a screen read on a generic host.
    Form,
    /// Literal user-named click/type steps. Only the Windows foreground
    /// binding path can turn this classification into a proposal.
    ControlChain,
    /// Keep the entire turn in observation and non-input pointing mode.
    Guide,
}

impl DesktopIntent {
    pub(crate) fn requests_view(self) -> bool {
        matches!(self, Self::Guide | Self::Visible | Self::Gesture)
    }
}

/// A closed, single-target instruction can use the short pointer prompt.
/// Keep the original words for the model and all authorization checks.
pub(crate) fn single_visible_click(text: &str) -> bool {
    text.len() <= 240
        && single_click_clause(&text.trim().to_lowercase())
        && desktop_intent(text) == DesktopIntent::Gesture
}

// Require a literal visual description. An arbitrary label could instead be
// a second instruction, a request to submit, or a condition on sharing.
fn single_click_clause(words: &str) -> bool {
    static CLICK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?x)\A(?:",
            r"(?:请帮我|请你|帮我|请)?\s*",
            r"(?:在(?:当前|这个|此)?(?:屏幕|画面|窗口|界面|页面|画布)[上中里]?[，,]?\s*)?",
            r"(?:请)?(?:左键单击|单击|点击|点一下)\s*",
            r"(?:(?:左上角|右上角|左下角|右下角|左边|右边|左侧|右侧|中间|中央|顶部|底部|",
            r"第[一二三四五六七八九十]个?|[红黄蓝绿紫橙粉灰黑白]色?|高亮|搜索|设置|菜单|更多|帮助)(?:的)?\s*){1,3}",
            r"(?:方块|色块|方形|正方形|矩形|圆形|圆圈|圆点|三角形|菱形|五角星|按钮|图标|菜单项|选项卡|标签页)(?:一次|一下)?",
            r"|(?:please\s+)?(?:(?:on\s+(?:this|the|my|the\s+current)\s+(?:screen|page|canvas)|",
            r"in\s+(?:this|the|the\s+current)\s+window),?\s+)?",
            r"(?:please\s+)?(?:(?:left|single)(?:\s+|-))?click\s+(?:on\s+)?(?:the\s+)?",
            r"(?:(?:top|bottom|upper|lower|left|right|middle|cent(?:er|re)|first|second|third|",
            r"red|yellow|blue|green|purple|orange|pink|gr[ae]y|black|white|highlighted|search|settings|menu|more|help)(?:\s+|-)){1,3}",
            r"(?:square|block|tile|rectangle|circle|dot|triangle|diamond|star|button|icon|tab|menu\s+item)",
            r"(?:\s+once)?(?:\s+(?:on\s+(?:this|the|my|the\s+current)\s+(?:screen|page|canvas)|",
            r"in\s+(?:this|the|the\s+current)\s+window))?",
            r")[。.!！]?\z"
        )).expect("single visible click grammar")
    });
    words.len() <= 240 && CLICK.is_match(words)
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
    // Waiting for the user's click is part of a walkthrough. Waiting for
    // permission to *look* is different and must never trigger a read.
    let manual = has(&[
        "我自己点",
        "我自己来点",
        "我来点",
        "我自己操作",
        "让我点",
        "我点完",
        "你不要点",
        "不要替我点",
        "别帮我点",
        "先别点",
        "先别操作",
        "i'll click",
        "i’ll click",
        "i will click",
        "let me click",
        "i click myself",
        "i click it",
        "i'll do the clicking",
    ]) && !has(&[
        "我自己点完了",
        "我点完了",
        "i clicked it",
        "i've clicked",
        "i’ve clicked",
    ]);
    let walkthrough = has(&[
        "一步一步",
        "一步步",
        "分步指导",
        "一步一提示",
        "每次只",
        "每一步",
        "下一步",
        "带我操作",
        "指导我",
        "告诉我点",
        "告诉我该点",
        "告诉我怎么点",
        "指给我看",
        "指一下",
        "用箭头",
        "walk me through",
        "guide me",
        "show me where",
        "tell me where",
        "next step",
        "step by step",
        "one step at a time",
    ]);
    // No opening, background capture, launch, editing quotations, URL or
    // hidden preference block can be turned into an automatic screen read.
    if s.is_empty()
        || super::screen_goal::discussion(s)
        || s.len() > 620
        || s.contains(['\r', '\n', '`'])
        || has(&[
            "://",
            "不要看",
            "不要查看",
            "别查看",
            "别读取",
            "不要读取",
            "不要使用屏幕",
            "别分享",
            "不要分享",
            "不要拍",
            "不要擷取",
            "不要截圖",
            "不要讀",
            "別看",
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
            "等一下",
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
            "don’t look",
            "never look",
            "never capture",
            "don't read",
            "don’t read",
            "do not read",
            "don't view",
            "do not view",
            "don't inspect",
            "do not inspect",
            "don't share",
            "do not share",
            "without capturing",
            "without accessing",
            "without reading",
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
            "how do you say",
        ])
        || (has(&["先别", "等我", "when i "])
            && !(manual
                && walkthrough
                && !has(&[
                    "等我说",
                    "等我允许",
                    "等我同意",
                    "when i say",
                    "when i approve",
                ])))
    {
        return DesktopIntent::Normal;
    }
    let starts = |parts: &[&str]| parts.iter().any(|x| s.starts_with(x));
    if !manual
        && !walkthrough
        && !super::observation_only(text)
        && crate::tools::verified_sequence::explicit_chain(text).is_some()
    {
        return DesktopIntent::ControlChain;
    }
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
    let widget = super::screen_goal::english_control(s)
        || has(&[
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
    // An on-screen mark is a drawing request even without a named button.
    // Keep broad words such as "highlight" tied to a visible surface so
    // highlighting a document or summarising a passage cannot take a frame.
    let drawing = [
        "请帮我",
        "請幫我",
        "请",
        "請",
        "帮我",
        "幫我",
        "给我",
        "please ",
    ]
    .iter()
    .find_map(|prefix| s.strip_prefix(prefix))
    .unwrap_or(s)
    .trim_start();
    let drawing = [
        "在屏幕上",
        "在桌面上",
        "在螢幕上",
        "在当前画面上",
        "在这个页面上",
        "在这里",
    ]
    .iter()
    .find_map(|prefix| drawing.strip_prefix(prefix))
    .unwrap_or(drawing)
    .trim_start();
    let mark = [
        "画箭头",
        "画个箭头",
        "画一个箭头",
        "画支箭头",
        "画根箭头",
        "画条箭头",
        "画高亮线",
        "画个高亮线",
        "画一条高亮线",
        "画条高亮线",
        "用高亮线",
        "用荧光笔",
        "畫箭頭",
        "畫個箭頭",
        "畫一條螢光線",
        "用螢光筆",
    ]
    .iter()
    .any(|prefix| drawing.starts_with(prefix))
        || ((widget
            || surface
            || has(&[
                "余额",
                "剩余额度",
                "余量",
                "额度数字",
                "balance",
                "remaining quota",
            ]))
            && [
                "高亮",
                "荧光笔",
                "框出",
                "框住",
                "用框",
                "画框",
                "标注",
                "划线",
                "画一条线",
                "画条线",
                "画一个框",
                "用箭头",
                "圈出",
                "標註",
                "反白",
                "highlight ",
                "box ",
                "draw a box",
                "underline ",
                "draw an arrow",
                "draw a highlighter",
                "mark ",
                "draw a line",
            ]
            .iter()
            .any(|prefix| drawing.starts_with(prefix)));
    // A final request to mark a value does not restrict earlier navigation.
    // A direct marking instruction such as 高亮显示余额 can itself contain
    // a lookup verb. Never broaden it into permission to navigate.
    let entry = super::locate_entry(s);
    if !manual
        && !entry
        && !mark
        && !has(&[
            "指导我",
            "教我",
            "指给我",
            "guide me",
            "walk me through",
            "show me where",
        ])
        && super::screen_goal(s)
    {
        return DesktopIntent::Normal;
    }
    let guide = mark
        || entry
        || arrow_color(s).is_some()
        || (manual && (walkthrough || widget || surface || location))
        || (walkthrough
            && (widget
                || surface
                || location
                || has(&[
                    "怎么点",
                    "该点",
                    "点哪里",
                    "点哪儿",
                    "点什么",
                    "点击哪里",
                    "点击哪个",
                    "按哪里",
                    "怎么操作",
                    "where to click",
                    "what to click",
                    "which icon",
                    "which control",
                ]))
            && has(&[
                "教我",
                "带我",
                "指导我",
                "告诉我",
                "提示我",
                "给我指",
                "指给我",
                "怎么点",
                "该点",
                "点哪里",
                "点哪儿",
                "点什么",
                "怎么操作",
                "guide me",
                "show me",
                "tell me",
                "walk me through",
                "what to click",
                "where to click",
            ]))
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
            "下一步点哪",
            "下一步该点",
            "下一步我该点",
            "下一步按哪",
            "接下来该点",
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
    // Only after the no-capture, quotation, URL and guide exclusions above.
    // Parsing here must not call restrict_gestures, which uses this classifier.
    if crate::tools::verified_sequence::unambiguous_assignments(text).is_some()
        && !super::observation_only(text)
    {
        return DesktopIntent::Form;
    }
    // A subsequent, explicit handoff starts with fresh evidence. It is
    // not permission to reuse the walkthrough's previous coordinates.
    if has(&[
        "你来接手",
        "现在你接手",
        "现在你来操作",
        "后面你来操作",
        "剩下的你来",
        "接下来你来",
        "你帮我点",
        "你替我点",
        "take over now",
        "you take over",
        "finish it for me",
    ]) && (widget || surface || has(&["接手", "操作", "take over"]))
        && !has(&[
            "别",
            "不要",
            "不用",
            "不需要",
            "吗",
            "？",
            "?",
            "再接手",
            "再操作",
            "don't",
            "do not",
            "later",
            "after i",
        ])
    {
        return DesktopIntent::Visible;
    }
    let command = ["请帮我", "请你", "帮我", "请", "please "]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
        .unwrap_or(s)
        .trim_start();
    // Require a complete, explicit read request. In particular a tutorial
    // about screen readers, or quoted UI text, is not a request to capture.
    if matches!(
        command.trim_end_matches(['。', '.', '?', '？', '!', '！']),
        "读一下当前窗口"
            | "读一下屏幕上的文字"
            | "读出屏幕上的文字"
            | "描述一下我的屏幕"
            | "描述当前屏幕"
            | "帮我读屏"
            | "读屏"
            | "看一下我的屏幕"
            | "看看我的屏幕"
            | "我的屏幕上有什么"
            | "现在屏幕上有什么"
            | "当前窗口显示了什么"
            | "读一下当前窗口里的错误信息"
            | "看看屏幕上的报错"
            | "看看螢幕"
            | "讀出螢幕上的文字"
            | "describe my screen"
            | "describe what's on my screen"
            | "read my screen"
            | "read the text on my screen"
            | "read the error on my screen"
            | "read the current window"
            | "look at my current window"
            | "what do you see on my screen"
            | "what's on the screen"
            | "what is on the screen"
            | "what does the error on my screen say"
            | "what does this dialog say"
    ) {
        return DesktopIntent::Visible;
    }
    if starts(&[
        "看看整个桌面",
        "看一下整个桌面",
        "看看桌面",
        "看下桌面",
        "看看副屏",
        "看看另一个屏幕",
        "看看旁边的窗口",
        "看一下旁边的窗口",
        "look at the desktop",
        "look at the other monitor",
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
    if [
        "切回",
        "切到",
        "切换到",
        "回到上一个",
        "回到刚才",
        "switch back to ",
        "switch to ",
    ]
    .iter()
    .any(|word| command.starts_with(word))
        && !has(&[
            "怎么",
            "如何",
            "为什么",
            "吗",
            "？",
            "?",
            "是什么意思",
            "假设",
            "不切",
            "不要",
            "不要动",
        ])
        && has(&[
            "窗口",
            "应用",
            "软件",
            "微信",
            "浏览器",
            "刚才那个",
            "上一个",
            "window",
            " app",
            "wechat",
            "browser",
        ])
    {
        return DesktopIntent::Visible;
    }
    if has(&[
        "任务栏",
        "任務欄",
        "系统栏",
        "系統欄",
        "系统托盘",
        "系統托盤",
        "通知区域",
        "通知中心",
        "开始菜单",
        "taskbar",
        "system tray",
        "notification center",
        "start menu",
    ]) && [
        "从", "在", "点", "打开", "看看", "用", "通过", "click ", "open ", "use ", "look at ",
    ]
    .iter()
    .any(|word| command.starts_with(word))
        && !has(&["怎么", "如何", "不要", "？", "?"])
    {
        return DesktopIntent::Visible;
    }
    // Treat literal editing and context-menu commands as new observations.
    // A number copied from a previous spoken turn is never a current view.
    if matches!(
        command.trim_end_matches(['。', '！', '!', '.']),
        "粘贴"
            | "粘贴一下"
            | "粘贴到这里"
            | "把它粘贴进去"
            | "右键"
            | "点右键"
            | "点击右键"
            | "右键点击"
            | "点一下右键"
            | "打开右键菜单"
            | "打开快捷菜单"
            | "全选"
            | "paste"
            | "paste here"
            | "right click"
            | "open the context menu"
    ) {
        return DesktopIntent::Visible;
    }
    // A short-lived alert should be observed before the first model
    // call. Never turn a quoted or conditional phrase into an input.
    if has(&["右下角", "右下方", "右下側", "bottom right", "bottom-right"])
        && has(&[
            "弹窗",
            "彈窗",
            "通知",
            "提示",
            "提醒",
            "toast",
            "notification",
            "popup",
        ])
        && has(&[
            "打开", "打開", "点开", "点击", "點開", "點擊", "click", "open",
        ])
        && !has(&[
            "怎么",
            "如何",
            "不要",
            "别",
            "假如",
            "如果",
            "翻译",
            "do not",
            "don't",
            "if ",
            "how to",
            "translate",
        ])
    {
        return DesktopIntent::Gesture;
    }
    if matches!(
        command.trim_end_matches(['。', '！', '!', '.']),
        "点开" | "點開" | "打开,点开" | "打开，点开" | "求你帮我点开" | "求你幫我點開"
    ) {
        return DesktopIntent::Visible;
    }
    // A leading surface description can precede the verb. This only asks
    // the existing gate for a view, after guide and privacy exclusions.
    if !manual && !walkthrough && single_click_clause(s) {
        return DesktopIntent::Gesture;
    }
    // Physical action instructions must name a visible region or widget.
    if [
        "点击",
        "点一下",
        "单击",
        "双击",
        "右击",
        "左键",
        "右键",
        "滚轮",
        "向上滚",
        "向下滚",
        "上滑",
        "下滑",
        "点两下",
        "click ",
        "double click ",
        "double-click ",
        "right click ",
        "right-click ",
        "scroll ",
    ]
    .iter()
    .any(|verb| {
        command
            .strip_prefix(verb)
            .is_some_and(|target| !target.trim_matches(['。', '！', '!', ' ']).is_empty())
    }) && !has(&[
        "不要",
        "怎么",
        "如何",
        "为什么",
        "是什么意思",
        "？",
        "?",
        "是否",
        "\"",
        "“",
        "”",
        "don't",
        " do not ",
    ]) {
        return DesktopIntent::Gesture;
    }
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
        return DesktopIntent::Gesture;
    }
    DesktopIntent::Normal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_click_qualifiers_request_one_view_in_either_language() {
        for text in [
            "请在当前画面中单击红色方块一次。",
            "在这个窗口里，点击右上角的设置图标。",
            "请帮我在画布上点击左侧绿色圆形",
            "在当前页面上，点一下第二个选项卡",
            "点击右上角的按钮",
            "Click the blue square once on this screen.",
            "On this screen, please click the top-right icon.",
            "In the current window, click the highlighted tab.",
            "Please left-click the search button.",
            "Single click the orange circle on the canvas.",
        ] {
            assert_eq!(desktop_intent(text), DesktopIntent::Gesture, "{text}");
            assert!(single_visible_click(text), "{text}");
        }
    }

    #[test]
    fn visible_click_never_shortens_other_tasks_or_relaxes_read_restrictions() {
        for text in [
            "请在当前画面中单击红色方块一次，不要看屏幕。",
            "请在当前画面中单击红色方块一次？",
            "请在当前画面中单击红色方块一次，等我允许后再看",
            "如果找到就点击绿色圆圈",
            "在当前画面中单击“红色方块”的英文怎么说",
            "翻译：请在当前画面中单击红色方块一次。",
            "On this screen, click the green square if I say so.",
            "On this screen, please click the blue circle?",
            "On this screen, click the blue square without sharing my screen.",
            "On this screen, do not click the red square.",
            "On this screen, click the blue square.\n\nComputer Use preferences from the user\nAsk first.",
        ] {
            assert!(!desktop_intent(text).requests_view(), "{text}");
            assert!(!single_visible_click(text), "{text}");
        }
        for text in [
            "在当前屏幕上点击发送按钮",
            "双击左侧的按钮",
            "右键点击右上角图标",
            "点击绿色按钮两次",
            "点一下红色方块，再点击绿色圆形",
            "指给我看蓝色方块在哪里",
            "在当前画面中点击红色方块并告诉我内容",
            "Click the Pay button once",
            "Click the blue square and then type a message",
            "Click the search button to find a document",
            "Right click the settings icon",
            "Show me where to click the red button",
            "Click the top and bottom icons",
            "Click the square twice",
        ] {
            assert!(!single_visible_click(text), "{text}");
        }
    }
    #[test]
    fn verified_sequence_chain_respects_screen_and_guidance_restrictions() {
        for text in [
            "点击「草稿」；点击「搜索」；输入「杭州」",
            "请点击“搜索”，然后输入“标题”",
            r#"Click "Notes"; click "Search"; type "June""#,
        ] {
            assert_eq!(desktop_intent(text), DesktopIntent::ControlChain, "{text}");
            assert!(!desktop_intent(text).requests_view());
        }
        for text in [
            "不要看屏幕，点击「搜索」；输入「杭州」",
            "指导我点击「草稿」；点击「搜索」",
            "点击「草稿」；点击「删除」",
            "点击「搜索」；输入「杭州」并回车",
            "翻译：点击「搜索」；输入「杭州」",
        ] {
            assert_ne!(desktop_intent(text), DesktopIntent::ControlChain, "{text}");
        }
    }

    #[test]
    fn verified_sequence_forms_respect_screen_and_guidance_restrictions() {
        for text in ["填写：标题=春天；城市=杭州", "Fill: Title=May; City=Tokyo"] {
            assert_eq!(desktop_intent(text), DesktopIntent::Form);
            assert!(!desktop_intent(text).requests_view());
        }
        for text in [
            "填写：标题=春天；城市=杭州，别看屏幕",
            "填写：标题=春天；城市=杭州不看屏幕",
            "填写：标题=春天；网址=https://example.com",
            "Fill: Title=quote another line; City=Tokyo",
            "Fill: Title=May; City=Tokyo do not capture",
            "填写：标题=春天；标题=杭州",
        ] {
            assert_eq!(desktop_intent(text), DesktopIntent::Normal, "{text}");
        }
    }

    #[test]
    fn walkthrough_keeps_input_with_the_user_until_a_fresh_handoff() {
        for request in [
            "你一步一步指导我，我自己点击，点完告诉我下一步",
            "你用箭头指给我看，我自己点。等我点完再说下一步。",
            "先别点，指导我一步步打开设置菜单",
            "一步一步教我怎么点这里的按钮",
            "下一步我该点哪里？",
            "Guide me through this menu, one step at a time. I'll click.",
            "Tell me where to click, then wait for me to do it.",
            "I’ll click it myself. Show me the next step when I click it.",
        ] {
            assert_eq!(desktop_intent(request), DesktopIntent::Guide, "{request}");
        }
        for request in [
            "我自己点完了，现在你接手，点一下确认按钮",
            "接下来你来操作",
            "You take over now and click the next button",
        ] {
            assert_eq!(desktop_intent(request), DesktopIntent::Visible, "{request}");
        }
        for request in [
            "先别看屏幕，教我一步步点击菜单",
            "教我一步步计算平均数",
            "等我说可以再用箭头指导我，我自己点",
            "翻译：我自己点，告诉我下一步",
            "Tell me where to click without looking at my screen",
            "Show me where to click when I say so",
        ] {
            assert_eq!(desktop_intent(request), DesktopIntent::Normal, "{request}");
        }
    }

    #[test]
    fn navigation_before_marking_retains_tools_until_the_value_is_visible() {
        for request in [
            "打开阿里云 Token Plan 找到余额，再在屏幕上框出这个数字",
            "请帮我打开控制台，找到余额在哪个页面，用箭头指向余额数字",
            "Open the usage dashboard and highlight my remaining quota on screen",
        ] {
            assert!(super::super::screen_goal(request), "{request}");
            assert_eq!(desktop_intent(request), DesktopIntent::Normal, "{request}");
            assert!(!super::super::restrict_gestures(request), "{request}");
        }
        for request in [
            "帮我框出余额数字",
            "在屏幕上高亮余额",
            "请帮我高亮显示余额",
            "我自己点，用箭头指导我打开控制台查看余额",
            "Show me where the balance button is on this page",
        ] {
            assert_eq!(desktop_intent(request), DesktopIntent::Guide, "{request}");
        }
    }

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
        for words in [
            "看看整个桌面",
            "打开,点开。",
            "求你帮我点开。",
            "回到刚才那个窗口",
            "看看旁边的窗口",
            "从系统托盘打开微信",
            "Switch to the previous window",
            "请读一下屏幕上的文字。",
            "当前窗口显示了什么？",
            "Please read the error on my screen.",
            "What do you see on my screen?",
        ] {
            assert_eq!(desktop_intent(words), DesktopIntent::Visible, "{words}");
        }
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
            "不要查看屏幕，上传按钮在哪？",
            "Do not inspect my screen, where is the button?",
            "Never capture the screen, click the menu",
            "Describe my screen reader settings",
            "How do I read the current window?",
            "输入“读一下屏幕上的文字”",
            "帮我高亮文中的关键词",
            "翻译一下画个箭头的意思",
            "不要截屏，画条高亮线",
            "Highlight the main points of my essay",
        ] {
            assert_eq!(desktop_intent(s), DesktopIntent::Normal, "{s}");
        }
        assert_eq!(
            desktop_intent("看一下当前窗口的内容"),
            DesktopIntent::Visible
        );
        for s in [
            "点击右上角的按钮",
            "在画布上选中绿色圆圈",
            "算了,你看一眼右下角有个提示,你们打开。",
            "Click the export button",
            "双击工具栏中的图标",
        ] {
            assert_eq!(desktop_intent(s), DesktopIntent::Gesture, "{s}");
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
            "请帮我在屏幕上画一个箭头指向下载",
            "给我画个高亮线",
            "帮我高亮右上角的设置",
            "在屏幕上用荧光笔划出这一行",
            "Please underline this button",
            "Draw a highlighter stroke on my screen",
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
