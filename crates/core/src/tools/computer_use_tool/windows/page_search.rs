//! Frame-local proof for an approved browser search. Never copy the
//! contents of an arbitrary form control to a receipt or the model.
use super::*;
use windows::Win32::System::{
    Com::SAFEARRAY,
    Ole::{
        SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
        SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayGetVartype,
    },
    Variant::VT_I4,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Search {
    digest: blake3::Hash,
    units: usize,
    reused: bool,
    submit: bool,
}

fn digest(units: impl IntoIterator<Item = u16>) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    for unit in units {
        hasher.update(&unit.to_le_bytes());
    }
    hasher.finalize()
}

impl Search {
    fn new(text: &str, submit: bool) -> Option<Self> {
        if text.trim().is_empty() || text.len() > 512 || text.chars().any(char::is_control) {
            return None;
        }
        Some(Self {
            digest: digest(text.encode_utf16()),
            units: text.encode_utf16().count(),
            reused: false,
            submit,
        })
    }

    // None means the field was unreadable or contained a different value.
    // A selected completion suffix is still a different submitted query.
    fn classify(self, value: Option<&[u16]>) -> Option<bool> {
        match value? {
            [] => Some(false),
            units if units.len() == self.units && digest(units.iter().copied()) == self.digest => {
                Some(true)
            }
            _ => None,
        }
    }
}

/// UIA runtime IDs also distinguish otherwise identical, unlabelled HTML
/// editors. Hash only this transient identifier and release the COM array.
pub(super) fn runtime_id(field: &IUIAutomationElement) -> Option<blake3::Hash> {
    struct Id(*mut SAFEARRAY);
    impl Drop for Id {
        fn drop(&mut self) {
            unsafe {
                let _ = SafeArrayDestroy(self.0);
            }
        }
    }
    unsafe {
        let raw = field.GetRuntimeId().ok()?;
        if raw.is_null() {
            return None;
        }
        let id = Id(raw);
        if SafeArrayGetDim(id.0) != 1
            || SafeArrayGetVartype(id.0).ok()? != VT_I4
            || SafeArrayGetElemsize(id.0) as usize != std::mem::size_of::<i32>()
        {
            return None;
        }
        let lo = SafeArrayGetLBound(id.0, 1).ok()?;
        let hi = SafeArrayGetUBound(id.0, 1).ok()?;
        if !(0..64).contains(&hi.checked_sub(lo)?) {
            return None;
        }
        let mut hash = blake3::Hasher::new();
        for i in lo..=hi {
            let mut value = 0i32;
            SafeArrayGetElement(id.0, &i, (&mut value as *mut i32).cast()).ok()?;
            hash.update(&value.to_le_bytes());
        }
        Some(hash.finalize())
    }
}

fn document(client: &IUIAutomation, field: &IUIAutomationElement) -> Option<blake3::Hash> {
    let started = Instant::now();
    unsafe {
        let walker = client.RawViewWalker().ok()?;
        let mut node = field.clone();
        for _ in 0..40 {
            if started.elapsed() > Duration::from_millis(160) {
                break;
            }
            node = walker.GetParentElement(&node).ok()?;
            if node.CurrentControlType().ok()? == UIA_DocumentControlTypeId {
                if node.CurrentIsOffscreen().ok()?.as_bool() {
                    return None;
                }
                return runtime_id(&node);
            }
        }
    }
    None
}

fn exact_value(field: &IUIAutomationElement, units: usize) -> Option<BSTR> {
    unsafe {
        if field.CurrentIsPassword().ok()?.as_bool()
            || !field.CurrentHasKeyboardFocus().ok()?.as_bool()
        {
            return None;
        }
        if let Ok(value) =
            field.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        {
            if value.CurrentIsReadOnly().ok()?.as_bool() {
                return None;
            }
            return value.CurrentValue().ok();
        }
        if field.CachedControlType().ok()? != UIA_EditControlTypeId {
            return None;
        }
        let range = field
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|text| text.DocumentRange())
            .ok()?;
        verified_range(&range, units)
    }
}

impl FormField {
    /// Before Enter, accepts_text proved that this exact editor was enabled.
    /// A disabled HTML input usually loses focus. Hit-test its original
    /// centre and recheck its UIA and document identities without reading
    /// a label, value, selection, or the newly focused element.
    pub(in crate::tools::computer_use_tool) fn submitted_search_busy(
        self,
        client: &FastProbe,
        window: &WindowSnapshot,
        valid: impl Fn() -> bool,
    ) -> Option<bool> {
        let _dpi = PhysicalPixels::enter().ok()?;
        if !self.search?.submit
            || !valid()
            || !is_browser(window)
            || self.receiver != (window.id, window.pid, window.process_started_at_100ns)
            || foreground_receiver() != Some(self.receiver)
            || screen_protection(window) != Some(false)
            || !valid()
        {
            return None;
        }
        let [left, top, right, bottom] = self.bounds;
        let x = left.checked_add(right.checked_sub(left)? / 2)?;
        let y = top.checked_add(bottom.checked_sub(top)? / 2)?;
        // Unlike an input guard, a passive probe must never move an overlay.
        if unsafe { GetAncestor(window_at((x, y)), GA_ROOT) } != hwnd(window.id) {
            return None;
        }
        let client = &client.automation;
        unsafe {
            let field = client
                .ElementFromPoint(windows::Win32::Foundation::POINT { x, y })
                .ok()?;
            if !valid()
                || runtime_id(&field)? != self.id
                || field.CurrentControlType().ok()? != UIA_EditControlTypeId
                || field.CurrentIsPassword().ok()?.as_bool()
                || field.CurrentIsOffscreen().ok()?.as_bool()
                || document(client, &field)? != self.name
                || !valid()
            {
                return None;
            }
            let r = field.CurrentBoundingRectangle().ok()?;
            if self.bounds != [r.left, r.top, r.right, r.bottom] {
                return None;
            }
            let busy = !field.CurrentIsEnabled().ok()?.as_bool();
            (valid() && foreground_receiver() == Some(self.receiver)).then_some(busy)
        }
    }

    /// Only the outer visible browser document can delimit a search stage.
    /// An iframe replacement or a popup must not look like a site change.
    /// Never inspect a title, address, field value or document text here.
    pub(in crate::tools::computer_use_tool) fn search_document_id(
        client: &FastProbe,
        window: &WindowSnapshot,
        point: (i32, i32),
        valid: impl Fn() -> bool,
    ) -> Option<blake3::Hash> {
        let _dpi = PhysicalPixels::enter().ok()?;
        if !is_browser(window) || !valid() {
            return None;
        }
        let page = client.document_at(window, point, &valid)?;
        let id = runtime_id(&page)?;
        unsafe {
            let walker = client.automation.RawViewWalker().ok()?;
            let mut node = page;
            for _ in 0..40 {
                if !valid() {
                    return None;
                }
                if node.CurrentNativeWindowHandle().ok()? == hwnd(window.id) {
                    return valid().then_some(id);
                }
                node = walker.GetParentElement(&node).ok()?;
                if node.CurrentControlType().ok()? == UIA_DocumentControlTypeId {
                    return None;
                }
            }
        }
        None
    }

    pub(in crate::tools) fn belongs_to_document(self, document: blake3::Hash) -> bool {
        self.search.is_some() && self.name == document
    }

    /// A recovery can never wait for a replacement field, focus another
    /// editor, or populate a blank one. Recheck this exact proof at Enter.
    pub(in crate::tools) fn prefilled_search(
        receiver: Receiver,
        point: (i32, i32),
        text: &str,
    ) -> Option<Self> {
        Self::read_search(receiver, Some(point), Search::new(text, true)?, false)
            .ok()
            .flatten()
            .filter(|field| field.reuses_query())
    }

    /// No native editor may silently opt into browser Enter. A non-browser
    /// plain search continues through the existing app-specific focus gate.
    pub(in crate::tools) fn page_search(
        receiver: Receiver,
        point: Option<(i32, i32)>,
        text: &str,
        submit: bool,
    ) -> Result<Option<Self>, String> {
        let search = Search::new(text, submit).ok_or_else(|| NOT_SEARCH.to_owned())?;
        Self::read_search(receiver, point, search, true)
    }

    fn read_search(
        receiver: Receiver,
        point: Option<(i32, i32)>,
        search: Search,
        wait: bool,
    ) -> Result<Option<Self>, String> {
        let _dpi = PhysicalPixels::enter().map_err(|_| MOVED)?;
        if foreground_receiver() != Some(receiver) {
            return Err(MOVED.into());
        }
        let window = snapshot(&Window::from_raw_hwnd(hwnd(receiver.0).0)).map_err(|_| MOVED)?;
        if !window.focused
            || window.minimized
            || window.observation_only
            || (window.id, window.pid, window.process_started_at_100ns) != receiver
        {
            return Err(MOVED.into());
        }
        if !is_browser(&window) {
            return if search.submit {
                Err(NOT_SEARCH.into())
            } else {
                Ok(None)
            };
        }
        if screen_protection(&window) != Some(false) {
            return Err(PROTECTED.into());
        }
        let started = Instant::now();
        for ms in [0, 20, 45, 75] {
            if ms > 0 {
                if !wait || started.elapsed() >= Duration::from_millis(240) {
                    break;
                }
                thread::sleep(Duration::from_millis(ms));
            }
            if foreground_receiver() != Some(receiver) {
                return Err(MOVED.into());
            }
            let observed = PROTECTION_CLIENT.with(|slot| {
                let (client, _) = slot.as_ref()?;
                let cache = focus_cache(client).ok()?;
                unsafe {
                    let field = client.GetFocusedElementBuildCache(&cache).ok()?;
                    if !accepts_text(&field, &window, point) || !is_search_field(&field, true) {
                        return None;
                    }
                    let rect = field.CachedBoundingRectangle().ok()?;
                    if point.is_some_and(|(x, y)| {
                        x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom
                    }) {
                        return None;
                    }
                    // A nonwaiting point probe is the one-shot reuse check.
                    // A suggestion or a submit icon can be drawn inside
                    // the editor bounds. Require the actual edit hit.
                    if let Some((x, y)) = point.filter(|_| !wait) {
                        let hit = client
                            .ElementFromPoint(windows::Win32::Foundation::POINT { x, y })
                            .ok()?;
                        if !client.CompareElements(&field, &hit).ok()?.as_bool() {
                            return None;
                        }
                    }
                    let id = runtime_id(&field)?;
                    let owner = document(client, &field).or_else(|| {
                        (!search.submit
                            && field
                                .CurrentName()
                                .ok()
                                .is_some_and(|n| page_find_label(&n.to_string())))
                        .then_some(id)
                    })?;
                    // Waiting for a click to focus its target is allowed.
                    // Never wait for a different value to disappear or
                    // switch to another field after finding this one.
                    let value = exact_value(&field, search.units);
                    let Some(reused) = search.classify(value.as_deref()) else {
                        return Some(Err(NOT_SEARCH));
                    };
                    if !client
                        .CompareElements(&field, &client.GetFocusedElement().ok()?)
                        .ok()?
                        .as_bool()
                        || field.CurrentIsPassword().ok()?.as_bool()
                        || foreground_receiver() != Some(receiver)
                    {
                        return Some(Err(MOVED));
                    }
                    Some(Ok(Self {
                        receiver,
                        name: owner,
                        id,
                        bounds: [rect.left, rect.top, rect.right, rect.bottom],
                        selection: None,
                        search: Some(Search { reused, ..search }),
                    }))
                }
            });
            if let Some(field) = observed {
                return field.map(Some).map_err(str::to_owned);
            }
        }
        Err(NOT_SEARCH.into())
    }

    pub(in crate::tools) fn reuses_query(self) -> bool {
        self.search.is_some_and(|s| s.reused)
    }

    fn same_search(self, current: Self, enter: bool) -> bool {
        let (Some(prior), Some(now)) = (self.search, current.search) else {
            return false;
        };
        self.receiver == current.receiver
            && self.id == current.id
            && self.name == current.name
            && self.bounds == current.bounds
            && prior.digest == now.digest
            && prior.units == now.units
            && prior.submit == now.submit
            && if enter {
                prior.submit && now.reused
            } else {
                !prior.reused && !now.reused
            }
    }

    pub(in crate::tools) fn search_matches(self, enter: bool) -> bool {
        let Some(search) = self.search else {
            return false;
        };
        Self::read_search(self.receiver, None, search, false)
            .ok()
            .flatten()
            .is_some_and(|field| self.same_search(field, enter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_search_requires_a_readable_empty_or_identical_query() {
        let query = Search::new("百炼", true).unwrap();
        assert_eq!(query.classify(None), None);
        assert_eq!(query.classify(Some(&[])), Some(false));
        for word in [
            "百炼",
            "百炼官网",
            "百",
            "百炼 ",
            " 百炼",
            "百炼百炼",
            "其他",
            " ",
        ] {
            let units: Vec<_> = word.encode_utf16().collect();
            assert_eq!(
                query.classify(Some(&units)),
                (word == "百炼").then_some(true),
                "{word}"
            );
        }
        assert!(Search::new("", true).is_none());
        assert!(Search::new("x\ny", true).is_none());
    }

    #[test]
    fn page_search_binds_the_editor_document_and_value_at_dispatch() {
        let build = |text, reused, submit| FormField {
            receiver: (1, 2, 3),
            id: blake3::hash(b"field"),
            name: blake3::hash(b"page"),
            bounds: [20, 50, 350, 90],
            selection: None,
            search: Some(Search {
                reused,
                ..Search::new(text, submit).unwrap()
            }),
        };
        let blank = build("query", false, true);
        let full = build("query", true, true);
        assert!(blank.belongs_to_document(blake3::hash(b"page")));
        assert!(!full.belongs_to_document(blake3::hash(b"another site")));
        assert!(blank.same_search(blank, false));
        assert!(!blank.same_search(full, false));
        assert!(blank.same_search(full, true));
        assert!(full.same_search(full, true));
        assert!(!full.same_search(full, false));
        assert!(!full.same_search(blank, true));
        for different in [
            build("other", true, true),
            build("query", true, false),
            FormField {
                receiver: (1, 2, 4),
                ..full
            },
            FormField {
                name: blake3::hash(b"other page"),
                ..full
            },
            FormField {
                id: blake3::hash(b"other box"),
                ..full
            },
            FormField {
                bounds: [21, 50, 350, 90],
                ..full
            },
        ] {
            assert!(!full.same_search(different, true));
        }
    }
}
