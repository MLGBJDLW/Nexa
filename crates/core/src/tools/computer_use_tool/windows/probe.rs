//! A worker-local UIA client for hints and bounded, read-only hit tests.
use super::*;
use crate::privacy::ChatPrivacyPolicy;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomationTreeWalker, UIA_ImageControlTypeId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId, UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_IsValuePatternAvailablePropertyId,
    UIA_NativeWindowHandlePropertyId, UIA_ProcessIdPropertyId, UIA_PROPERTY_ID,
};

const ROLES: [UIA_CONTROLTYPE_ID; 6] = [
    UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId,
    UIA_HyperlinkControlTypeId,
    UIA_MenuItemControlTypeId,
    UIA_RadioButtonControlTypeId,
    UIA_TabItemControlTypeId,
];

pub(in crate::tools::computer_use_tool) struct Hint {
    pub role: &'static str,
    pub name: String,
    pub center: (i32, i32),
}

pub(in crate::tools::computer_use_tool) struct FastProbe {
    pub(super) automation: IUIAutomation,
    pub(super) request: IUIAutomationCacheRequest,
    geometry: IUIAutomationCacheRequest,
    walker: IUIAutomationTreeWalker,
    tab_walker: Option<IUIAutomationTreeWalker>,
    search_walker: Option<IUIAutomationTreeWalker>,
    // Release the client and all interfaces before leaving the apartment.
    _apartment: ComApartment,
}

impl FastProbe {
    #[cfg(test)]
    pub(in crate::tools::computer_use_tool) fn private_fixture_controls(
        &self,
        handle: u64,
        pid: u32,
        policy: &ChatPrivacyPolicy,
        valid: &dyn Fn() -> bool,
    ) -> Option<(usize, Vec<Hint>)> {
        let _dpi = PhysicalPixels::enter().ok()?;
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(hwnd(handle), Some(&mut owner)) };
        if owner != pid || pid == 0 || !valid() {
            return None;
        }
        let window = snapshot(&Window::from_raw_hwnd(hwnd(handle).0)).ok()?;
        if window.pid != pid || window.x >= -20000 || window.y >= -20000 || window.focused {
            return None;
        }
        let root = unsafe { self.automation.ElementFromHandle(hwnd(handle)) }.ok()?;
        let mut visited = 0;
        let mut hits = Vec::new();
        walk_controls(
            &self.automation,
            &self.walker,
            &root,
            &self.geometry,
            48,
            valid,
            |node| {
                if unsafe { node.CachedProcessId() }.ok().map(|v| v as u32) != Some(pid) {
                    return Err(invalid("Unexpected synthetic control owner."));
                }
                visited += 1;
                if let Some(row) = candidate(
                    &self.automation,
                    node,
                    &window,
                    policy,
                    false,
                    false,
                    &|_| true,
                ) {
                    hits.push(row);
                }
                Ok(())
            },
        )
        .ok()?;
        Some((visited, hits))
    }

    pub fn open() -> Option<Self> {
        // The existing private-focus and protected-form guards also use MTA
        // on this thread. Switching apartment models would fail those guards.
        let apartment = ComApartment::initialize().ok()?;
        unsafe {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let limits = automation.cast::<IUIAutomation2>().ok()?;
            limits.SetConnectionTimeout(125).ok()?;
            limits.SetTransactionTimeout(125).ok()?;
            let request = automation.CreateCacheRequest().ok()?;
            request.SetTreeScope(TreeScope_Element).ok()?;
            for property in [
                UIA_ControlTypePropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_IsPasswordPropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsValuePatternAvailablePropertyId,
                UIA_ProcessIdPropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                request.AddProperty(property).ok()?;
            }
            // A discovery walk caches no names, titles, values or text.
            // The original name cache is for already scoped form lookups.
            let geometry = request.Clone().ok()?;
            request.AddProperty(UIA_NamePropertyId).ok()?;
            // Filter in UIA, then walk one candidate at a time. No full
            // subtree, value pattern, document text, selection or edit names.
            let role = |id: UIA_CONTROLTYPE_ID| {
                automation
                    .CreatePropertyCondition(UIA_ControlTypePropertyId, &id.0.into())
                    .ok()
            };
            let mut condition = role(ROLES[0])?;
            for id in &ROLES[1..] {
                condition = automation.CreateOrCondition(&condition, &role(*id)?).ok()?;
            }
            for property in [
                UIA_IsPasswordPropertyId,
                UIA_IsValuePatternAvailablePropertyId,
            ] {
                let safe = automation
                    .CreatePropertyCondition(property, &false.into())
                    .ok()?;
                condition = automation.CreateAndCondition(&condition, &safe).ok()?;
            }
            // Preserve all native anchors and document boundaries in the
            // filtered tree. An anchor is never itself an eligible label.
            let no_handle = automation
                .CreatePropertyCondition(UIA_NativeWindowHandlePropertyId, &0i32.into())
                .ok()?;
            let native = automation.CreateNotCondition(&no_handle).ok()?;
            let anchors = automation
                .CreateOrCondition(&native, &role(UIA_DocumentControlTypeId)?)
                .ok()?;
            let scoped = automation.CreateOrCondition(&condition, &anchors).ok()?;
            let walker = automation.CreateTreeWalker(&scoped).ok()?;
            // Keep native/document anchors even in specialized walks. Never
            // use a flattened root that can enumerate a sibling window.
            let tab_walker = (|| {
                let tabs = automation
                    .CreateAndCondition(&condition, &role(UIA_TabItemControlTypeId)?)
                    .ok()?;
                let scoped = automation.CreateOrCondition(&tabs, &anchors).ok()?;
                automation.CreateTreeWalker(&scoped).ok()
            })();
            let search_walker = (|| {
                let safe = automation
                    .CreatePropertyCondition(UIA_IsPasswordPropertyId, &false.into())
                    .ok()?;
                let edit = automation
                    .CreateAndCondition(&role(UIA_EditControlTypeId)?, &safe)
                    .ok()?;
                let scoped = automation.CreateOrCondition(&scoped, &edit).ok()?;
                automation.CreateTreeWalker(&scoped).ok()
            })();
            Some(Self {
                automation,
                request,
                geometry,
                walker,
                tab_walker,
                search_walker,
                _apartment: apartment,
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hints(
        &self,
        window: &WindowSnapshot,
        policy: &ChatPrivacyPolicy,
        document_at: Option<(i32, i32)>,
        targeted: bool,
        search_fields: bool,
        prefer_tabs: bool,
        visible: impl Fn([i32; 4]) -> bool,
        valid: impl Fn() -> bool,
    ) -> Option<Vec<Hint>> {
        let _dpi = PhysicalPixels::enter().ok()?;
        if !valid() || !window.focused || window.observation_only || window.minimized {
            return None;
        }
        check_fast_surface(window, &[], false).ok()?;
        if !valid() {
            return None;
        }
        let root = unsafe { self.automation.ElementFromHandle(hwnd(window.id)) }.ok()?;
        let mut hints = Vec::new();
        // Finish early enough to re-check the active window and its masks.
        let stop = Instant::now() + Duration::from_millis(48);
        // Browser toolbars and tabs can fill the whole result before the
        // first page control. Spend only part of the existing budget inside
        // the visible document, then retain a chance to find a named tab.
        let visible_candidate = |node: &IUIAutomationElement| {
            // Looking up a control in the current page never requires
            // reading other open tab titles. Geometry has no Name or Value.
            if targeted
                && !prefer_tabs
                && unsafe { node.CachedControlType() }.ok()? == UIA_TabItemControlTypeId
            {
                return None;
            }
            candidate(
                &self.automation,
                node,
                window,
                policy,
                targeted,
                search_fields,
                &visible,
            )
        };
        let deadline = Instant::now() + Duration::from_millis(if prefer_tabs { 32 } else { 24 });
        let walker = self
            .search_walker
            .as_ref()
            .filter(|_| search_fields)
            .unwrap_or(&self.walker);
        let mut tabs_complete = false;
        if let Some(tabs) = self.tab_walker.as_ref().filter(|_| prefer_tabs) {
            tabs_complete = walk_controls(
                &self.automation,
                tabs,
                &root,
                &self.geometry,
                48,
                || valid() && Instant::now() < deadline,
                |node| {
                    if unsafe { node.CachedControlType() }.ok() == Some(UIA_TabItemControlTypeId) {
                        if let Some(hint) = visible_candidate(node) {
                            hints.push(hint);
                        }
                    }
                    Ok(())
                },
            )
            .unwrap_or(false);
        } else if let Some(page) = document_at.filter(|_| valid()).and_then(|point| {
            self.document_at(window, point, || valid() && Instant::now() < deadline)
        }) {
            let _ = walk_controls(
                &self.automation,
                walker,
                &page,
                &self.geometry,
                32,
                || valid() && Instant::now() < deadline,
                |node| {
                    if let Some(hint) = visible_candidate(node) {
                        hints.push(hint);
                    }
                    Ok(())
                },
            );
        }
        let all_complete = walk_controls(
            &self.automation,
            walker,
            &root,
            &self.geometry,
            if document_at.is_some() { 48 } else { 28 },
            || valid() && Instant::now() < stop,
            |node| {
                if let Some(hint) = visible_candidate(node) {
                    hints.push(hint);
                }
                Ok(())
            },
        )
        .ok()?;
        if prefer_tabs && !tabs_complete && !all_complete {
            // The deadline or visit cap may have hidden a duplicate. Keep
            // the role as a weak clue, without claiming a unique selection.
            for hint in &mut hints {
                if matches!(hint.role, "tab_item" | "tab_item_selected") {
                    hint.role = "tab_item_partial";
                }
            }
        }
        if !valid() {
            return None;
        }
        check_fast_surface(window, &[], false).ok()?;
        // WindowFromPoint is read-only. Do not move even the status overlay.
        hints.retain(|h| unsafe { GetAncestor(window_at(h.center), GA_ROOT) } == hwnd(window.id));
        valid().then_some(hints)
    }

    pub(in crate::tools::computer_use_tool) fn document_at(
        &self,
        window: &WindowSnapshot,
        point: (i32, i32),
        valid: impl Fn() -> bool,
    ) -> Option<IUIAutomationElement> {
        unsafe {
            if !valid() || GetAncestor(window_at(point), GA_ROOT) != hwnd(window.id) {
                return None;
            }
            let element = self
                .automation
                .ElementFromPoint(windows::Win32::Foundation::POINT {
                    x: point.0,
                    y: point.1,
                })
                .ok()?;
            let condition = self
                .automation
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &UIA_DocumentControlTypeId.0.into(),
                )
                .ok()?;
            let walker = self.automation.CreateTreeWalker(&condition).ok()?;
            // NormalizeElement can return the desktop root. Never walk it.
            if !valid() {
                return None;
            }
            let doc = walker.NormalizeElement(&element).ok()?;
            (valid()
                && doc.CurrentControlType().ok()? == UIA_DocumentControlTypeId
                && !doc.CurrentIsOffscreen().ok()?.as_bool()
                && !doc.CurrentIsPassword().ok()?.as_bool()
                && valid()
                && inside(doc.CurrentBoundingRectangle().ok()?, point)
                && click::on_surface(&self.automation, &doc, window)
                && GetAncestor(window_at(point), GA_ROOT) == hwnd(window.id))
            .then_some(doc)
        }
    }
}

// Keep list contents out of the hint scan. A numbered-frame hit can still
// select an exact row, subject to its owner's selection contract.
const INTERACTIVE_PATTERNS: [UIA_PROPERTY_ID; 6] = [
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
];

fn inside(rect: RECT, (x, y): (i32, i32)) -> bool {
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

fn contained(child: RECT, parent: RECT) -> bool {
    child.left >= parent.left
        && child.right <= parent.right
        && child.top >= parent.top
        && child.bottom <= parent.bottom
}

fn decoration(role: UIA_CONTROLTYPE_ID, interactive: bool, focusable: bool, native: bool) -> bool {
    (role == UIA_TextControlTypeId || role == UIA_ImageControlTypeId)
        && !interactive
        && !focusable
        && !native
}

/// UIA reports the inert text or icon inside a tab as the hit. A named
/// sequence may promote that hit to its direct parent only. The caller
/// separately rebinds the complete selected-item and owner identity.
pub(super) fn selection_hit(
    client: &IUIAutomation,
    leaf: IUIAutomationElement,
    point: (i32, i32),
    pid: u32,
) -> Option<IUIAutomationElement> {
    unsafe {
        let role = leaf.CurrentControlType().ok()?;
        if role == UIA_TabItemControlTypeId || role == UIA_ListItemControlTypeId {
            return Some(leaf);
        }
        let bounds = leaf.CurrentBoundingRectangle().ok()?;
        if !inside(bounds, point)
            || leaf.CurrentProcessId().ok()? as u32 != pid
            || leaf.CurrentIsPassword().ok()?.as_bool()
            || !leaf.CurrentIsEnabled().ok()?.as_bool()
            || leaf.CurrentIsOffscreen().ok()?.as_bool()
            || !decoration(
                role,
                INTERACTIVE_PATTERNS.iter().any(|property| {
                    leaf.GetCurrentPropertyValue(*property)
                        .ok()
                        .and_then(|value| bool::try_from(&value).ok())
                        .unwrap_or(true)
                }),
                leaf.CurrentIsKeyboardFocusable().ok()?.as_bool(),
                !leaf.CurrentNativeWindowHandle().ok()?.0.is_null(),
            )
        {
            return None;
        }
        let parent = client.RawViewWalker().ok()?.GetParentElement(&leaf).ok()?;
        contained(bounds, parent.CurrentBoundingRectangle().ok()?).then_some(parent)
    }
}

/// The only permitted promotion is a non-interactive, non-native caption or
/// icon to its immediate raw parent. No sibling search or text matching.
struct Hit {
    leaf: IUIAutomationElement,
    leaf_bounds: RECT,
    element: IUIAutomationElement,
    snapshot: UiElementSnapshot,
    pattern: click::Pattern,
}

pub(super) struct PointControl {
    hit: Hit,
    request: IUIAutomationCacheRequest,
    point: (i32, i32),
    foreground: HWND,
    probe: FastProbe,
}

impl PointControl {
    fn hit(
        probe: &FastProbe,
        request: &IUIAutomationCacheRequest,
        window: &WindowSnapshot,
        point: (i32, i32),
    ) -> Option<Hit> {
        let (x, y) = point;
        let leaf = unsafe {
            probe
                .automation
                .ElementFromPointBuildCache(windows::Win32::Foundation::POINT { x, y }, request)
        }
        .ok()?;
        Self::from_leaf(&probe.automation, request, window, point, leaf)
    }

    fn from_leaf(
        automation: &IUIAutomation,
        request: &IUIAutomationCacheRequest,
        window: &WindowSnapshot,
        point: (i32, i32),
        leaf: IUIAutomationElement,
    ) -> Option<Hit> {
        let eligible = |node: &IUIAutomationElement| unsafe {
            let bounds = node.CachedBoundingRectangle().ok()?;
            (inside(bounds, point)
                && !node.CachedIsPassword().ok()?.as_bool()
                && node.CachedIsEnabled().ok()?.as_bool()
                && !node.CachedIsOffscreen().ok()?.as_bool()
                && node.CurrentProcessId().ok()? as u32 == window.pid
                && !bool::try_from(
                    &node
                        .GetCachedPropertyValue(UIA_IsValuePatternAvailablePropertyId)
                        .ok()?,
                )
                .ok()?)
            .then_some(bounds)
        };
        let leaf_bounds = eligible(&leaf)?;
        let role = unsafe { leaf.CachedControlType() }.ok()?;
        let element = if role == UIA_TextControlTypeId || role == UIA_ImageControlTypeId {
            let interactive = INTERACTIVE_PATTERNS.iter().any(|property| unsafe {
                leaf.GetCachedPropertyValue(*property)
                    .ok()
                    .and_then(|value| bool::try_from(&value).ok())
                    .unwrap_or(true)
            });
            if !decoration(
                role,
                interactive,
                unsafe { leaf.CachedIsKeyboardFocusable() }.ok()?.as_bool(),
                !unsafe { leaf.CurrentNativeWindowHandle() }
                    .ok()?
                    .0
                    .is_null(),
            ) {
                return None;
            }
            let parent = unsafe {
                automation
                    .RawViewWalker()
                    .ok()?
                    .GetParentElementBuildCache(&leaf, request)
            }
            .ok()?;
            if !contained(leaf_bounds, eligible(&parent)?) {
                return None;
            }
            parent
        } else {
            leaf.clone()
        };
        let role = unsafe { element.CachedControlType() }.ok()?;
        if !ROLES.contains(&role) && role != UIA_ListItemControlTypeId {
            return None;
        }
        let snapshot = cached_element_snapshot(&element, window, window.width, window.height)?;
        if !snapshot.enabled
            || snapshot.password
            || !snapshot.actions.iter().any(|a| a == "invoke")
            || !click::on_surface(automation, &element, window)
        {
            return None;
        }
        let pattern = click::Pattern::bind(automation, &element, &snapshot, window)?;
        Some(Hit {
            leaf,
            leaf_bounds,
            element,
            snapshot,
            pattern,
        })
    }

    pub(super) fn at(window: &WindowSnapshot, point: (i32, i32)) -> Option<Self> {
        let foreground = unsafe { GetForegroundWindow() };
        if foreground.0.is_null() || window.window_class == "#32768" {
            return None;
        }
        let probe = FastProbe::open()?;
        let request = semantic_cache_request(&probe.automation).ok()?;
        for property in INTERACTIVE_PATTERNS {
            unsafe { request.AddProperty(property) }.ok()?;
        }
        let hit = Self::hit(&probe, &request, window, point)?;
        Some(Self {
            hit,
            request,
            point,
            foreground,
            probe,
        })
    }

    pub(super) fn invoke(
        &self,
        window: &WindowSnapshot,
        observed: &ObservedWindow,
        tracker: &ControlCommitTracker,
    ) -> Result<&'static str, ControlFailure> {
        self.hit.pattern.invoke(
            &self.probe.automation,
            &self.hit.element,
            window,
            tracker,
            || self.verify(window, observed),
        )
    }

    fn verify(&self, window: &WindowSnapshot, observed: &ObservedWindow) -> Result<(), CoreError> {
        let stale = || invalid("The visible control changed before invocation. Observe again.");
        let current =
            Self::hit(&self.probe, &self.request, window, self.point).ok_or_else(stale)?;
        let automation = &self.probe.automation;
        let same = |a: &IUIAutomationElement, b: &IUIAutomationElement| {
            unsafe { automation.CompareElements(a, b) }.is_ok_and(|same| same.as_bool())
        };
        if !semantic_identity_matches(&self.hit.snapshot, &current.snapshot)
            || self.hit.leaf_bounds != current.leaf_bounds
            || !same(&self.hit.leaf, &current.leaf)
            || !same(&self.hit.element, &current.element)
            || !self.hit.pattern.same_receiver(automation, &current.pattern)
        {
            return Err(stale());
        }
        check_fast_surface(window, &[self.point], false)?;
        ensure_target_patches_fresh(observed, window, [self.point])?;
        if unsafe { GetForegroundWindow() } != self.foreground
            || !capture::desktop_mapping().is_some_and(|mapping| mapping.current())
        {
            return Err(stale());
        }
        ensure_point_targets_window(self.point, window)
    }
}

fn candidate(
    automation: &IUIAutomation,
    node: &IUIAutomationElement,
    window: &WindowSnapshot,
    policy: &ChatPrivacyPolicy,
    targeted: bool,
    search_fields: bool,
    visible: &dyn Fn([i32; 4]) -> bool,
) -> Option<Hint> {
    unsafe {
        let id = node.CachedControlType().ok()?;
        let search = search_fields && id == UIA_EditControlTypeId;
        if !(ROLES.contains(&id) || search)
            || node.CachedProcessId().ok()? as u32 != window.pid
            || node.CachedIsPassword().ok()?.as_bool()
            || node.CachedIsOffscreen().ok()?.as_bool()
            || !node.CachedIsEnabled().ok()?.as_bool()
            || !search
                && bool::try_from(
                    &node
                        .GetCachedPropertyValue(UIA_IsValuePatternAvailablePropertyId)
                        .ok()?,
                )
                .ok()?
        {
            return None;
        }
        let rect = node.CachedBoundingRectangle().ok()?;
        let w = rect.right.checked_sub(rect.left)?;
        let h = rect.bottom.checked_sub(rect.top)?;
        if w < 12
            || h < 12
            || rect.left < window.x
            || rect.top < window.y
            || rect.right > window.x.saturating_add_unsigned(window.width)
            || rect.bottom > window.y.saturating_add_unsigned(window.height)
            || !visible([rect.left, rect.top, rect.right, rect.bottom])
        {
            return None;
        }
        let center = (rect.left + w / 2, rect.top + h / 2);
        // Only a current, unobscured control in the verified window can
        // supply a name. An unexpected sibling never crosses this boundary.
        if !window.focused
            || GetAncestor(window_at(center), GA_ROOT) != hwnd(window.id)
            || !click::on_surface(automation, node, window)
            || node.CurrentIsPassword().ok()?.as_bool()
            || node.CurrentIsOffscreen().ok()?.as_bool()
            || node.CurrentControlType().ok()? != id
            || !node.CurrentIsEnabled().ok()?.as_bool()
            || node.CurrentBoundingRectangle().ok()? != rect
        {
            return None;
        }
        if search {
            // A search box can expose the entered query as its Name or Value.
            // Read neither. A role-only hint cannot authorize typing or Enter.
            if node.CurrentAriaRole().ok()? != "searchbox" {
                return None;
            }
            return Some(Hint {
                role: "search_box",
                name: "search_control".into(),
                center,
            });
        }
        let name = node.CurrentName().ok()?;
        if name.len() > 80 {
            return None;
        }
        let selected = prefer_selected(node, id, targeted);
        Some(Hint {
            role: if selected {
                "tab_item_selected"
            } else {
                control_role(id)
            },
            name: target_name(name.to_string(), policy, targeted)?,
            center,
        })
    }
}

fn prefer_selected(node: &IUIAutomationElement, role: UIA_CONTROLTYPE_ID, targeted: bool) -> bool {
    use windows::Win32::UI::Accessibility::UIA_SelectionItemIsSelectedPropertyId;
    targeted
        && role == UIA_TabItemControlTypeId
        && unsafe { node.GetCurrentPropertyValue(UIA_SelectionItemIsSelectedPropertyId) }
            .ok()
            .and_then(|value| bool::try_from(&value).ok())
            == Some(true)
}

fn target_name(name: String, policy: &ChatPrivacyPolicy, targeted: bool) -> Option<String> {
    // A credential-shaped prefix is also a product name. Only recognize
    // these exact public labels for local classification. No suffix, key,
    // account or other arbitrary text may use this route.
    if targeted
        && !name.chars().any(char::is_control)
        && matches!(
            name.trim().replace('　', " ").to_ascii_lowercase().as_str(),
            "token plan"
                | "token plan 个人版"
                | "token plan 团队版"
                | "token plan personal"
                | "token plan team"
        )
        && policy.project_text(&name) == name
    {
        return public_name("TokenPlan".into(), policy);
    }
    public_name(name, policy)
}

fn public_name(name: String, policy: &ChatPrivacyPolicy) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    if policy.project_text(&name) != name {
        return None;
    }
    // Apply the same 40-character, plain-text and credential filters as
    // public guide labels. Never truncate a secret into a seemingly safe name.
    let name = super::super::GuideLabel::try_from(name).ok()?;
    let label = name.as_str();
    let normalized = label.nfkc().collect::<String>();
    (!editor::sensitive_field_hint(&normalized)
        && policy.project_text(label) == label
        && policy.project_text(&normalized) == normalized)
        .then(|| label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hybrid_uia_only_promotes_inert_contained_captions() {
        for role in [UIA_TextControlTypeId, UIA_ImageControlTypeId] {
            assert!(decoration(role, false, false, false));
            assert!(!decoration(role, true, false, false));
            assert!(!decoration(role, false, true, false));
            assert!(!decoration(role, false, false, true));
        }
        for role in [
            UIA_EditControlTypeId,
            UIA_PaneControlTypeId,
            UIA_HyperlinkControlTypeId,
        ] {
            assert!(!decoration(role, false, false, false));
        }
        let parent = RECT {
            left: -600,
            top: 100,
            right: -450,
            bottom: 140,
        };
        let caption = RECT {
            left: -580,
            top: 105,
            right: -480,
            bottom: 135,
        };
        assert!(inside(caption, (-580, 105)));
        assert!(!inside(caption, (-480, 110)));
        assert!(contained(caption, parent));
        assert!(!contained(
            RECT {
                left: -605,
                ..caption
            },
            parent
        ));
        assert!(!ROLES.contains(&UIA_ListItemControlTypeId));
    }

    #[test]
    #[ignore = "requires Windows PowerShell and WPF, creates only a non-activating offscreen fixture"]
    fn hybrid_uia_private_wpf_caption_selects_one_row_and_preserves_multi_selection() {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        use windows::Win32::UI::Accessibility::TreeScope_Descendants;
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let mut host = Fixture(
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-STA",
                    "-Command",
                    include_str!("hybrid_fixture.ps1"),
                ])
                .env("NEXA_HYBRID_FIXTURE", folder.path())
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let handle = loop {
            if let Some(handle) = std::fs::read_to_string(folder.path().join("hwnd"))
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
            {
                break hwnd(handle);
            }
            assert!(host.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
            thread::sleep(Duration::from_millis(25));
        };
        let _pixels = PhysicalPixels::enter().unwrap();
        let window = snapshot(&Window::from_raw_hwnd(handle.0)).unwrap();
        assert_eq!(window.pid, host.0.id());
        assert!(window.x < -20000 && window.y < -20000 && !window.focused);
        let _apartment = ComApartment::initialize().unwrap();
        let automation = create_automation().unwrap();
        let request = semantic_cache_request(&automation).unwrap();
        for property in INTERACTIVE_PATTERNS {
            unsafe { request.AddProperty(property) }.unwrap();
        }
        let root = unsafe { automation.ElementFromHandle(handle) }.unwrap();
        let nodes = unsafe {
            root.FindAllBuildCache(
                TreeScope_Descendants,
                &automation.CreateTrueCondition().unwrap(),
                &request,
            )
        }
        .unwrap();
        let mut rows = Vec::new();
        for i in 0..unsafe { nodes.Length() }.unwrap() {
            let leaf = unsafe { nodes.GetElement(i) }.unwrap();
            if unsafe { leaf.CachedControlType() }.unwrap() != UIA_TextControlTypeId
                || unsafe { leaf.CachedName() }.unwrap().to_string() != "Second"
            {
                continue;
            }
            let bounds = unsafe { leaf.CachedBoundingRectangle() }.unwrap();
            let point = (
                (bounds.left + bounds.right) / 2,
                (bounds.top + bounds.bottom) / 2,
            );
            rows.push((point, leaf));
        }
        rows.sort_by_key(|row| row.0 .1);
        assert_eq!(rows.len(), 2);
        let bind = |index: usize| {
            PointControl::from_leaf(
                &automation,
                &request,
                &window,
                rows[index].0,
                rows[index].1.clone(),
            )
        };
        assert!(
            bind(1).is_none(),
            "multi-selection must not route to Select"
        );
        let single = bind(0).expect("caption belongs to a single-select list row");
        assert!(matches!(single.pattern, click::Pattern::Select { .. }));
        let route = single
            .pattern
            .invoke(
                &automation,
                &single.element,
                &window,
                &ControlCommitTracker::default(),
                || {
                    let fresh = bind(0).unwrap();
                    assert!(single.pattern.same_receiver(&automation, &fresh.pattern));
                    assert_eq!(
                        unsafe { single.element.CurrentProcessId() }.unwrap() as u32,
                        host.0.id()
                    );
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(route, "selection_item_pattern");
        assert!(
            bind(0).is_none(),
            "a selected row must not be clicked again"
        );
        assert_eq!(
            std::fs::read_to_string(folder.path().join("events")).unwrap(),
            "S1"
        );
        assert_ne!(unsafe { GetForegroundWindow() }, handle);
    }

    #[test]
    fn fast_hint_names_and_roles_never_accept_edit_values_or_protected_fields() {
        let db = crate::db::Database::open_memory().unwrap();
        db.save_privacy_config(&crate::privacy::PrivacyConfig {
            redact_patterns: vec![crate::privacy::RedactRule {
                name: "fixture".into(),
                pattern: "private-team".into(),
                replacement: "hidden".into(),
            }],
            ..Default::default()
        })
        .unwrap();
        let lease = db.privacy_lease(&Default::default()).unwrap();
        for name in [
            "Password",
            "Ｃａｒｄ　ｎｕｍｂｅｒ",
            "信用卡",
            "Card number",
            "123456",
            "a@b.com",
            "private-team",
            "<b>OK</b>",
            "line\nbreak",
        ] {
            assert!(public_name(name.into(), &lease.policy).is_none(), "{name}");
        }
        assert_eq!(
            public_name("保存".into(), &lease.policy).as_deref(),
            Some("保存")
        );
        assert_eq!(
            target_name("Token Plan 个人版".into(), &lease.policy, true).as_deref(),
            Some("TokenPlan")
        );
        assert_eq!(
            target_name("Token Plan　个人版".into(), &lease.policy, true).as_deref(),
            Some("TokenPlan")
        );
        for label in [
            "Token\nPlan",
            "Token Plan secret",
            "token sensitive-value",
            "Token Plan private-team",
        ] {
            assert!(target_name(label.into(), &lease.policy, true).is_none());
        }
        for role in [
            UIA_EditControlTypeId,
            UIA_ComboBoxControlTypeId,
            UIA_DocumentControlTypeId,
            UIA_TextControlTypeId,
        ] {
            assert!(!ROLES.contains(&role));
        }
    }
}
