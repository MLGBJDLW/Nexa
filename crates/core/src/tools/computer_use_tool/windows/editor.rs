//! Visual selection remains authoritative. Inspect only accessibility
//! metadata for protection. Text comparisons require a user-supplied query
//! or an exact, individually named form assignment.
use super::*;
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_None, IUIAutomationTextRange, TextPatternRangeEndpoint_End,
    UIA_AriaRolePropertyId,
};

type Receiver = (u64, u32, u64);

#[path = "form.rs"]
mod form;
pub(in crate::tools) use form::FormField;

/// Inspect password flags only. Never request the focused control's
/// contents, accessible name, value pattern or descendants for a frame.
pub(super) fn private_focus(window: &WindowSnapshot) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetGUIThreadInfo, GetWindowLongPtrW, GUITHREADINFO, GWL_STYLE,
    };
    let target = hwnd(window.id);
    if foreground_surface() != target {
        return None;
    }
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let native_edit = unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok()
        && !info.hwndFocus.0.is_null()
        && unsafe { GetAncestor(info.hwndFocus, GA_ROOT) } == target
        && window_class(info.hwndFocus).is_ok_and(|name| {
            let name = name.to_ascii_lowercase();
            name == "edit" || name.starts_with("richedit") || name.contains(".edit.")
        });
    // ES_PASSWORD is definitive even if the accessibility provider fails.
    if native_edit && unsafe { GetWindowLongPtrW(info.hwndFocus, GWL_STYLE) } & 0x20 != 0 {
        return Some(true);
    }
    // Reuse a per-thread client, never a prior focus result. Bound the
    // provider calls separately from the ordinary accessibility reader.
    type Probe = (IUIAutomation, IUIAutomationCacheRequest, ComApartment);
    fn create_probe() -> Option<Probe> {
        let apartment = ComApartment::initialize().ok()?;
        // The legacy UI Automation class may not expose IUIAutomation2.
        // This probe requires transaction timeouts, including on cold start.
        let automation: IUIAutomation = unsafe {
            CoCreateInstance(
                &windows::Win32::UI::Accessibility::CUIAutomation8,
                None,
                CLSCTX_INPROC_SERVER,
            )
        }
        .ok()?;
        let limits = automation.cast::<IUIAutomation2>().ok()?;
        unsafe {
            limits.SetConnectionTimeout(200).ok()?;
            limits.SetTransactionTimeout(200).ok()?;
            let query = automation.CreateCacheRequest().ok()?;
            query.SetTreeScope(TreeScope_Element).ok()?;
            query
                .SetAutomationElementMode(AutomationElementMode_None)
                .ok()?;
            query.AddProperty(UIA_IsPasswordPropertyId).ok()?;
            query.AddProperty(UIA_ControlTypePropertyId).ok()?;
            Some((automation, query, apartment))
        }
    }
    thread_local! {
        static PROBE: Option<Probe> = create_probe();
    }
    let sensitive = PROBE.with(|probe| {
        let (client, query, _) = probe.as_ref()?;
        let field = unsafe { client.GetFocusedElementBuildCache(query) }.ok()?;
        unsafe { field.CachedIsPassword() }
            .ok()
            .map(|value| value.as_bool())
    });
    if foreground_surface() != target {
        return None;
    }
    sensitive
}

// Do not request the Value pattern, document text or selection here.
// UIA's property filter runs in the provider. Limit the returned metadata
// and fail closed on a broken browser provider or ambiguous form.
pub(in crate::tools::computer_use_tool) fn sensitive_field_hint(value: &str) -> bool {
    let compact: String = value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    [
        "password",
        "passcode",
        "passphrase",
        "currentpassword",
        "onetimecode",
        "creditcard",
        "cardnumber",
        "securitycode",
        "cvv",
        "cvc",
        "ccnumber",
        "cccsc",
        "ccexp",
        "cardholder",
        "银行卡",
        "信用卡",
        "持卡人",
        "卡号",
        "安全码",
        "验证码",
        "密码",
        "口令",
        "有效期",
        "パスワード",
        "暗証番号",
        "비밀번호",
        "contraseña",
        "passwort",
        "motdepasse",
        "пароль",
    ]
    .iter()
    .any(|s| compact.contains(s))
}

fn protection_client() -> Option<(IUIAutomation, ComApartment)> {
    let apartment = ComApartment::initialize().ok()?;
    let client: IUIAutomation = unsafe {
        CoCreateInstance(
            &windows::Win32::UI::Accessibility::CUIAutomation8,
            None,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok()?;
    let limits = client.cast::<IUIAutomation2>().ok()?;
    unsafe {
        limits.SetConnectionTimeout(125).ok()?;
        limits.SetTransactionTimeout(125).ok()?;
    }
    Some((client, apartment))
}

thread_local! {
    static PROTECTION_CLIENT: Option<(IUIAutomation,ComApartment)>=protection_client();
}

pub(super) fn protected_form(window: &WindowSnapshot) -> Option<bool> {
    if window.minimized || window.width == 0 || window.height == 0 {
        return Some(false);
    }
    let browser = is_browser(window)
        || window.window_class.starts_with("Chrome_WidgetWin")
        || window.window_class == "MozillaWindowClass";
    PROTECTION_CLIENT.with(|probe| {
        let (client, _) = probe.as_ref()?;
        scan_fields(client, window, browser)
    })
}

fn scan_fields(client: &IUIAutomation, window: &WindowSnapshot, browser: bool) -> Option<bool> {
    use windows::Win32::UI::Accessibility::{
        TreeScope_Descendants, UIA_AriaPropertiesPropertyId, UIA_HelpTextPropertyId,
    };
    unsafe {
        let root = client.ElementFromHandle(hwnd(window.id)).ok()?;
        let password = client
            .CreatePropertyCondition(UIA_IsPasswordPropertyId, &true.into())
            .ok()?;
        let mut filter = password;
        for role in [
            UIA_EditControlTypeId,
            UIA_ComboBoxControlTypeId,
            UIA_DocumentControlTypeId,
        ] {
            let cond = client
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &role.0.into())
                .ok()?;
            filter = client.CreateOrCondition(&filter, &cond).ok()?;
        }
        let request = client.CreateCacheRequest().ok()?;
        request.SetTreeScope(TreeScope_Element).ok()?;
        // We only read Cached* properties. Avoid keeping a live proxy to
        // every Office ribbon field for the lifetime of the result set.
        request
            .SetAutomationElementMode(AutomationElementMode_None)
            .ok()?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_IsPasswordPropertyId,
            UIA_NamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_AriaPropertiesPropertyId,
            UIA_HelpTextPropertyId,
        ] {
            request.AddProperty(property).ok()?;
        }
        let fields = root
            .FindAllBuildCache(TreeScope_Descendants, &filter, &request)
            .ok()?;
        let len = fields.Length().ok()?;
        if !(0..=128).contains(&len) {
            return None;
        }
        // UIA's connection and transaction limits are per call. A complete
        // response may have taken longer than the local parsing budget.
        // Never skip the first field or trust a partially inspected set.
        let parse_started = Instant::now();
        let mut document = false;
        for i in 0..len {
            if parse_started.elapsed() > Duration::from_millis(170) {
                return None;
            }
            let field = fields.GetElement(i).ok()?;
            if field.CachedIsPassword().ok()?.as_bool() {
                return Some(true);
            }
            if field.CachedControlType().ok()? == UIA_DocumentControlTypeId {
                document = true;
                continue;
            }
            for hint in [
                field.CachedName(),
                field.CachedAutomationId(),
                field.CachedAriaProperties(),
                field.CachedHelpText(),
            ]
            .into_iter()
            .flatten()
            {
                if sensitive_field_hint(&hint.to_string()) {
                    return Some(true);
                }
            }
        }
        // A browser frame without an accessible document may be a
        // protected page. Never use a prior successful scan as consent.
        Some(browser && !document)
    }
}

// Only a local field identity survives this query and only in RAM. An
// absent, unnamed or protected field keeps the conservative replay fence.
pub(in crate::tools) fn editor_identity(
    receiver: Receiver,
    point: Option<(i32, i32)>,
) -> Option<blake3::Hash> {
    let _dpi = PhysicalPixels::enter().ok()?;
    PROTECTION_CLIENT.with(|probe| {
        let (client, _) = probe.as_ref()?;
        let field = unsafe {
            if let Some((x, y)) = point {
                if GetAncestor(
                    WindowFromPoint(windows::Win32::Foundation::POINT { x, y }),
                    GA_ROOT,
                ) != hwnd(receiver.0)
                {
                    return None;
                }
                client
                    .ElementFromPoint(windows::Win32::Foundation::POINT { x, y })
                    .ok()?
            } else {
                if foreground_receiver() != Some(receiver) {
                    return None;
                }
                client.GetFocusedElement().ok()?
            }
        };
        unsafe {
            if field.CurrentIsPassword().ok()?.as_bool()
                || field.CurrentControlType().ok()? != UIA_EditControlTypeId
            {
                return None;
            }
            let id = field.CurrentAutomationId().ok()?.to_string();
            if id.trim().is_empty() {
                return None;
            }
            Some(blake3::hash(format!("{receiver:?}/{id}").as_bytes()))
        }
    })
}

pub(in crate::tools) fn button_intent(point: (i32, i32)) -> Option<&'static str> {
    let _dpi = PhysicalPixels::enter().ok()?;
    PROTECTION_CLIENT.with(|probe| {
        let (client, _) = probe.as_ref()?;
        let element = unsafe {
            client.ElementFromPoint(windows::Win32::Foundation::POINT {
                x: point.0,
                y: point.1,
            })
        }
        .ok()?;
        if unsafe { element.CurrentControlType() }.ok()? != UIA_ButtonControlTypeId {
            return None;
        }
        let label = unsafe { element.CurrentName() }
            .ok()?
            .to_string()
            .to_lowercase();
        if crate::live_analysis::control_session::submission_label(&label) {
            return Some("submit");
        }
        crate::live_analysis::control_session::close_label(&label).then_some("close")
    })
}

#[cfg(test)]
#[test]
fn fast_sensitive_form_hints_cover_nonfocused_credentials_and_card_fields() {
    for input in [
        "Card number",
        "CC-CSC",
        "one-time-code",
        "current-password",
        "银行卡号",
        "密码",
        "验证码",
        "CVV2",
    ] {
        assert!(sensitive_field_hint(input), "{input}");
    }
    assert!(!sensitive_field_hint("Search term"));
}

const MOVED: &str =
    "The browser changed while verifying input. Observe again without repeating the click.";
const PROTECTED: &str = "Password fields are protected. No further input was sent.";
const UNCONFIRMED: &str =
    "focus_not_confirmed. No text was typed. Inspect the current image and caret before correcting the point.";
const MISMATCH: &str = "The focused editor did not confirm the requested query. Enter was not sent. Inspect the field without repeating the text.";
const NOT_SEARCH: &str =
    "focus_not_confirmed. No text was typed. Check the field before submitting a query.";

/// False means a non-browser receiver. A failed browser check is an error,
/// never a reason to use an alternate control or a different application.
pub(in crate::tools) fn verify_browser_edit_focus(
    expected: Receiver,
    point: Option<(i32, i32)>,
) -> Result<bool, String> {
    verify(expected, point, None, FieldCheck::Edit)
}

/// A compound search must not populate a chat box, comment or other generic
/// editor even when the surrounding application is a browser.
pub(in crate::tools) fn verify_browser_search_focus(
    expected: Receiver,
    point: Option<(i32, i32)>,
) -> Result<bool, String> {
    verify(expected, point, None, FieldCheck::Search)
}

/// Compare a single approved query in memory. Do not return field contents
/// to the caller, logs, action receipts or the remote model.
pub(in crate::tools) fn verify_browser_query(
    expected: Receiver,
    query: &str,
) -> Result<bool, String> {
    if query.is_empty() || query.len() > 4096 || query.contains(['\r', '\n']) {
        return Err(MISMATCH.into());
    }
    verify(expected, None, Some(query), FieldCheck::Search)
}

#[derive(Clone, Copy)]
enum FieldCheck {
    Edit,
    Search,
    Lookup { local: bool, submit: bool },
}

impl FieldCheck {
    fn inspect(self, browser: bool) -> Result<bool, String> {
        match self {
            // Preserve the standard editor path for an explicitly requested
            // draft. A lookup never inherits its non-browser exemption.
            Self::Edit | Self::Search => Ok(browser),
            Self::Lookup { submit: true, .. } if !browser => Err(NOT_SEARCH.into()),
            Self::Lookup { .. } => Ok(true),
        }
    }

    fn local(self) -> bool {
        matches!(self, Self::Lookup { local: true, .. })
    }
}

/// A lookup may type in a named foreground search field. Only the browser
/// adapter can independently confirm a combined query before Enter.
pub(in crate::tools) fn verify_lookup_field(
    expected: Receiver,
    point: Option<(i32, i32)>,
    local: bool,
    submit: bool,
    query: Option<&str>,
) -> Result<bool, String> {
    if query.is_some_and(|s| s.is_empty() || s.len() > 4096 || s.contains(['\r', '\n'])) {
        return Err(MISMATCH.into());
    }
    verify(expected, point, query, FieldCheck::Lookup { local, submit })
}

fn verify(
    expected: Receiver,
    point: Option<(i32, i32)>,
    query: Option<&str>,
    check: FieldCheck,
) -> Result<bool, String> {
    let _dpi = PhysicalPixels::enter().map_err(|_| MOVED)?;
    if foreground_receiver() != Some(expected) {
        return Err(MOVED.into());
    }
    let window = snapshot(&Window::from_raw_hwnd(hwnd(expected.0).0)).map_err(|_| MOVED)?;
    if !window.focused
        || window.minimized
        || window.observation_only
        || (window.id, window.pid, window.process_started_at_100ns) != expected
    {
        return Err(MOVED.into());
    }
    let browser = is_browser(&window);
    if !check.inspect(browser)? {
        return Ok(false);
    }
    let search = !matches!(check, FieldCheck::Edit);
    if matches!(check, FieldCheck::Lookup { .. }) && screen_protection(&window) != Some(false) {
        return Err(PROTECTED.into());
    }
    let reason = if query.is_some() {
        MISMATCH
    } else if search {
        NOT_SEARCH
    } else {
        UNCONFIRMED
    };
    let _apartment = ComApartment::initialize().map_err(|_| reason)?;
    let automation = create_automation().map_err(|_| reason)?;
    let request = focus_cache(&automation).map_err(|_| reason)?;
    let started = Instant::now();
    for delay in [0u64, 20, 40, 70, 100] {
        if started.elapsed() + Duration::from_millis(delay) >= Duration::from_millis(320) {
            break;
        }
        if delay != 0 {
            thread::sleep(Duration::from_millis(delay));
        }
        if foreground_receiver() != Some(expected) {
            return Err(MOVED.into());
        }
        let Ok(field) = (unsafe { automation.GetFocusedElementBuildCache(&request) }) else {
            continue;
        };
        if unsafe { field.CachedIsPassword() }.is_ok_and(|b| b.as_bool()) {
            return Err(PROTECTED.into());
        }
        if !accepts_text(&field, &window, point) {
            continue;
        }
        if !browser
            && unsafe { field.CurrentProcessId() }
                .ok()
                .map(|pid| pid as u32)
                != Some(expected.1)
        {
            return Err(MOVED.into());
        }
        if search && !is_search_field(&field, check.local()) {
            continue;
        }
        if query.is_some_and(|query| !matches_query(&field, query)) {
            continue;
        }
        if foreground_receiver() != Some(expected) {
            return Err(MOVED.into());
        }
        if unsafe { field.CurrentHasKeyboardFocus() }.is_ok_and(|b| b.as_bool())
            && unsafe { field.CurrentIsPassword() }.is_ok_and(|b| !b.as_bool())
        {
            return Ok(true);
        }
    }
    Err(reason.into())
}

fn is_browser(window: &WindowSnapshot) -> bool {
    match window.window_class.as_str() {
        "Chrome_WidgetWin_1" => matches!(
            window.app_name.to_ascii_lowercase().as_str(),
            "chrome.exe" | "msedge.exe" | "brave.exe" | "vivaldi.exe"
        ),
        "MozillaWindowClass" => window.app_name.eq_ignore_ascii_case("firefox.exe"),
        _ => false,
    }
}

fn focus_cache(automation: &IUIAutomation) -> windows::core::Result<IUIAutomationCacheRequest> {
    unsafe {
        let request = automation.CreateCacheRequest()?;
        request.SetTreeScope(TreeScope_Element)?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_HasKeyboardFocusPropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_IsPasswordPropertyId,
            UIA_AriaRolePropertyId,
            UIA_ValueIsReadOnlyPropertyId,
        ] {
            request.AddProperty(property)?;
        }
        request.AddPattern(UIA_ValuePatternId)?;
        Ok(request)
    }
}

fn accepts_text(
    field: &IUIAutomationElement,
    window: &WindowSnapshot,
    point: Option<(i32, i32)>,
) -> bool {
    unsafe {
        if !field.CachedHasKeyboardFocus().is_ok_and(|b| b.as_bool())
            || !field.CachedIsEnabled().is_ok_and(|b| b.as_bool())
            || !field.CachedIsOffscreen().is_ok_and(|b| !b.as_bool())
            || !field.CachedIsPassword().is_ok_and(|b| !b.as_bool())
        {
            return false;
        }
        let Ok(role) = field.CachedControlType() else {
            return false;
        };
        let read_only = field
            .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|p| p.CachedIsReadOnly())
            .ok()
            .map(|b| b.as_bool());
        let aria = field
            .CachedAriaRole()
            .map(|v| v.to_string())
            .unwrap_or_default();
        if !editable(role, &aria, read_only) {
            return false;
        }
        let Ok(rect) = field.CachedBoundingRectangle() else {
            return false;
        };
        let Some(center) = editor_center(rect, point, window.y, window.dpi) else {
            return false;
        };
        ensure_point_targets_window(center, window).is_ok()
    }
}

fn editable(role: UIA_CONTROLTYPE_ID, aria: &str, read_only: Option<bool>) -> bool {
    read_only != Some(true)
        && (role == UIA_EditControlTypeId
            || matches!(aria, "searchbox" | "textbox")
            || (role == UIA_ComboBoxControlTypeId || role == UIA_DocumentControlTypeId)
                && read_only == Some(false))
}

fn location_bar(label: &str) -> bool {
    let label = label.to_lowercase();
    [
        "address bar",
        "address and search",
        "location bar",
        "omnibox",
        "地址栏",
        "地址和搜索",
        "網址列",
        "网址栏",
    ]
    .iter()
    .any(|part| label.contains(part))
}

fn page_find_label(label: &str) -> bool {
    matches!(
        label.trim().to_lowercase().as_str(),
        "查找"
            | "在页面中查找"
            | "在网页中查找"
            | "在此页中查找"
            | "在頁面中尋找"
            | "find"
            | "find in page"
            | "find on page"
            | "find on this page"
    )
}

// Some assistants expose a single “Search or chat” editor. A search
// label or ARIA role alone cannot establish where Enter sends its text.
fn ambiguous_search(label: &str) -> bool {
    let label = label.to_lowercase();
    [
        "聊天", "对话", "消息", "发送", "评论", "留言", "發送", "評論", "訊息",
    ]
    .iter()
    .any(|part| label.contains(part))
        || label.split(|c: char| !c.is_alphanumeric()).any(|word| {
            matches!(
                word,
                "chat" | "message" | "send" | "reply" | "comment" | "compose"
            )
        })
}

fn is_search_field(field: &IUIAutomationElement, local: bool) -> bool {
    unsafe {
        if field.CachedControlType().ok() == Some(UIA_DocumentControlTypeId) {
            return false;
        }
        // Read the current field's label only after the password check.
        // Never fetch a tree, page title, document text or address.
        if !field.CurrentIsPassword().is_ok_and(|b| !b.as_bool())
            || !field.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool())
        {
            return false;
        }
        let name = field
            .CurrentName()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let address = field
            .CurrentAcceleratorKey()
            .is_ok_and(|key| key.to_string().eq_ignore_ascii_case("ctrl+l"));
        let help = field
            .CurrentHelpText()
            .map(|value| value.to_string())
            .unwrap_or_default();
        if sensitive_field_hint(&name)
            || sensitive_field_hint(&help)
            || local
                && (address
                    || location_bar(&name)
                    || location_bar(&help)
                    || ambiguous_search(&name)
                    || ambiguous_search(&help))
        {
            return false;
        }
        field.CachedAriaRole().is_ok_and(|a| a == "searchbox")
            || search_label(&name)
            || search_label(&help)
            || local && (page_find_label(&name) || page_find_label(&help))
            || address
    }
}

fn search_label(label: &str) -> bool {
    if label.len() > 384 {
        return false;
    }
    let label = label.trim().to_lowercase();
    ["搜索", "搜尋", "検索", "검색"]
        .iter()
        .any(|s| label.contains(s))
        || label.split(|c: char| !c.is_alphanumeric()).any(|part| {
            matches!(
                part,
                "search"
                    | "searchbox"
                    | "suche"
                    | "suchen"
                    | "recherche"
                    | "rechercher"
                    | "buscar"
                    | "pesquisar"
                    | "поиск"
            )
        })
}

fn editor_center(
    rect: RECT,
    point: Option<(i32, i32)>,
    window_top: i32,
    dpi: u32,
) -> Option<(i32, i32)> {
    let width = rect.right.checked_sub(rect.left)?;
    let height = rect.bottom.checked_sub(rect.top)?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let center = (rect.left + width / 2, rect.top + height / 2);
    if let Some((x, y)) = point {
        let scale = f64::from(dpi.max(96)) / 96.0;
        let slop = (8.0 * scale).ceil() as i32;
        let inside = x >= rect.left.saturating_sub(slop)
            && x < rect.right.saturating_add(slop)
            && y >= rect.top.saturating_sub(slop)
            && y < rect.bottom.saturating_add(slop);
        // Chromium's new-tab search box can redirect real keyboard focus
        // into the address bar, without moving the physical pointer.
        let toolbar = rect.top >= window_top
            && f64::from(center.1.abs_diff(window_top)) <= 110.0 * scale
            && f64::from(width) >= 150.0 * scale
            && f64::from(height) <= 60.0 * scale;
        if !inside && !toolbar {
            return None;
        }
    }
    Some(center)
}

fn verified_range(range: &IUIAutomationTextRange, limit: usize) -> Option<BSTR> {
    unsafe {
        if range.GetChildren().ok()?.Length().ok()? != 0
            || range
                .GetEnclosingElement()
                .ok()?
                .CurrentIsPassword()
                .ok()?
                .as_bool()
        {
            return None;
        }
        // A bounded extra character prevents a matching prefix being
        // mistaken for a complete field when the document is longer.
        range.GetText(i32::try_from(limit + 1).ok()?).ok()
    }
}

fn matches_query(field: &IUIAutomationElement, query: &str) -> bool {
    let requested: Vec<u16> = query.encode_utf16().collect();
    unsafe {
        if !field.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool())
            || !field.CurrentIsPassword().is_ok_and(|b| !b.as_bool())
        {
            return false;
        }
        let value = match field
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|pattern| pattern.CurrentValue())
        {
            Ok(value) => value,
            Err(_) => {
                // A multiline HTML editor may expose just TextPattern.
                // Never read a page or a subtree to find the query.
                if field.CachedControlType().ok() != Some(UIA_EditControlTypeId) {
                    return false;
                }
                let Ok(document) = field
                    .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                    .and_then(|text| text.DocumentRange())
                else {
                    return false;
                };
                let Some(value) = verified_range(&document, requested.len()) else {
                    return false;
                };
                return &*value == requested.as_slice();
            }
        };
        if &*value == requested.as_slice() {
            return true;
        }
        let Some(suffix) = value.strip_prefix(requested.as_slice()) else {
            return false;
        };
        if suffix.is_empty() || suffix.len() > 4096 {
            return false;
        }
        let Ok(text) = field.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        else {
            return false;
        };
        let Ok(selected) = text.GetSelection() else {
            return false;
        };
        if selected.Length().ok() != Some(1) {
            return false;
        }
        let (Ok(range), Ok(document)) = (selected.GetElement(0), text.DocumentRange()) else {
            return false;
        };
        if range
            .CompareEndpoints(
                TextPatternRangeEndpoint_End,
                &document,
                TextPatternRangeEndpoint_End,
            )
            .ok()
            != Some(0)
        {
            return false;
        }
        verified_range(&range, suffix.len()).is_some_and(|s| &*s == suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_edit_focus_distinguishes_input_from_blank_page_and_read_only_fields() {
        assert!(editable(UIA_EditControlTypeId, "", None));
        assert!(editable(UIA_ComboBoxControlTypeId, "combobox", Some(false)));
        assert!(editable(UIA_DocumentControlTypeId, "textbox", None));
        assert!(editable(UIA_PaneControlTypeId, "searchbox", None));
        assert!(!editable(UIA_DocumentControlTypeId, "document", None));
        assert!(!editable(UIA_ButtonControlTypeId, "button", None));
        assert!(!editable(UIA_EditControlTypeId, "textbox", Some(true)));
        assert!(!editable(UIA_ComboBoxControlTypeId, "combobox", None));
    }

    #[test]
    fn page_search_excludes_dual_use_chat_and_search_editors() {
        for text in [
            "Search or chat",
            "Search, send a message",
            "搜索或发送消息",
            "聊天与搜索",
            "發送訊息",
        ] {
            assert!(ambiguous_search(text), "{text}");
        }
        for text in [
            "Search",
            "Search this site",
            "Bing 搜索",
            "查找",
            "Search messages",
        ] {
            assert!(!ambiguous_search(text), "{text}");
        }
    }

    #[test]
    fn screen_goal_editor_rejects_unverified_submit_and_avoids_the_address_bar() {
        let navigation = FieldCheck::Lookup {
            local: false,
            submit: true,
        };
        let page = FieldCheck::Lookup {
            local: true,
            submit: true,
        };
        for check in [navigation, page] {
            assert!(check.inspect(false).is_err());
            assert!(check.inspect(true).unwrap());
        }
        assert!(FieldCheck::Lookup {
            local: true,
            submit: false
        }
        .inspect(false)
        .unwrap());
        assert!(!FieldCheck::Edit.inspect(false).unwrap());
        assert!(page.local() && !navigation.local());
        for name in [
            "地址和搜索栏",
            "Address and search bar",
            "Omnibox",
            "地址栏",
        ] {
            assert!(location_bar(name));
        }
        for name in ["Search", "搜索订单", "Search in this page"] {
            assert!(!location_bar(name) && search_label(name));
        }
        assert!(page_find_label("在页面中查找") && page_find_label("Find on this page"));
        for name in [
            "聊天",
            "Password",
            "Message",
            "验证码",
            "What's on your mind?",
        ] {
            assert!(!page_find_label(name));
        }
    }

    #[test]
    fn browser_edit_focus_requires_search_evidence_before_a_query() {
        for label in [
            "Search",
            "Address and search bar",
            "搜索",
            "地址和搜尋列",
            "Google 検索",
            "Buscar",
        ] {
            assert!(search_label(label), "{label}");
        }
        for label in [
            "",
            "Message",
            "Research notes",
            "发表评论",
            "聊天",
            "Email address",
            "Password",
        ] {
            assert!(!search_label(label), "{label}");
        }
    }

    #[test]
    fn browser_edit_focus_matches_physical_point_or_toolbar_redirect() {
        let field = RECT {
            left: -1000,
            top: 230,
            right: -600,
            bottom: 280,
        };
        let toolbar = RECT {
            left: -1200,
            top: -10,
            right: -500,
            bottom: 32,
        };
        assert_eq!(
            editor_center(field, Some((-795, 260)), -100, 144),
            Some((-800, 255))
        );
        assert!(editor_center(field, Some((-795, 180)), -100, 144).is_none());
        assert!(editor_center(toolbar, Some((-795, 260)), -100, 144).is_some());
        assert!(editor_center(RECT::default(), None, 0, 96).is_none());
    }
}
