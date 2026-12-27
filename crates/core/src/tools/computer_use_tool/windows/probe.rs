//! A worker-local UIA client for hints and bounded, read-only hit tests.
use super::*;
use crate::privacy::ChatPrivacyPolicy;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomationTreeWalker, UIA_IsValuePatternAvailablePropertyId,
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
    walker: IUIAutomationTreeWalker,
    // Release the client and all interfaces before leaving the apartment.
    _apartment: ComApartment,
}

impl FastProbe {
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
                UIA_NamePropertyId,
                UIA_BoundingRectanglePropertyId,
            ] {
                request.AddProperty(property).ok()?;
            }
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
            let walker = automation.CreateTreeWalker(&condition).ok()?;
            Some(Self {
                automation,
                request,
                walker,
                _apartment: apartment,
            })
        }
    }

    pub fn hints(
        &self,
        window: &WindowSnapshot,
        policy: &ChatPrivacyPolicy,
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
        walk_controls(
            &self.walker,
            &root,
            &self.request,
            28,
            || valid() && Instant::now() < stop,
            |node| {
                if let Some(hint) = candidate(node, window, policy) {
                    hints.push(hint);
                }
                Ok(())
            },
        )
        .ok()?;
        if !valid() {
            return None;
        }
        check_fast_surface(window, &[], false).ok()?;
        // WindowFromPoint is read-only. Do not move even the status overlay.
        hints.retain(|h| unsafe { GetAncestor(window_at(h.center), GA_ROOT) } == hwnd(window.id));
        valid().then_some(hints)
    }
}

/// A plain visual click may use the UIA control at that exact point.
/// Never search the desktop by label, infer an action from nearby text
/// or click a parent if the hit itself is not actionable.
pub(super) struct PointControl {
    pub(super) element: IUIAutomationElement,
    snapshot: UiElementSnapshot,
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
    ) -> Option<(IUIAutomationElement, UiElementSnapshot)> {
        let (x, y) = point;
        let element = unsafe {
            probe
                .automation
                .ElementFromPointBuildCache(windows::Win32::Foundation::POINT { x, y }, request)
        }
        .ok()?;
        let rect = unsafe { element.CachedBoundingRectangle() }.ok()?;
        if !(rect.left..rect.right).contains(&x)
            || !(rect.top..rect.bottom).contains(&y)
            || !ROLES.contains(&unsafe { element.CachedControlType() }.ok()?)
            || unsafe { element.CachedIsOffscreen() }.ok()?.as_bool()
            || unsafe { element.CurrentProcessId() }.ok()? as u32 != window.pid
        {
            return None;
        }
        let snapshot = cached_element_snapshot(&element, window, window.width, window.height)?;
        if !snapshot.enabled
            || snapshot.password
            || !snapshot.actions.iter().any(|action| action == "invoke")
        {
            return None;
        }
        // Many XAML controls have no HWND. In that case bind the first
        // native ancestor to the same top-level window as WindowFromPoint.
        let walker = unsafe { probe.automation.RawViewWalker() }.ok()?;
        let mut node = element.clone();
        let deadline = Instant::now() + Duration::from_millis(100);
        for _ in 0..32 {
            let native = unsafe { node.CurrentNativeWindowHandle() }.ok()?;
            if !native.0.is_null() {
                return (unsafe { GetAncestor(native, GA_ROOT) } == hwnd(window.id))
                    .then_some((element, snapshot));
            }
            if Instant::now() >= deadline {
                break;
            }
            node = unsafe { walker.GetParentElement(&node) }.ok()?;
        }
        None
    }

    pub(super) fn at(window: &WindowSnapshot, point: (i32, i32)) -> Option<Self> {
        let foreground = unsafe { GetForegroundWindow() };
        if foreground.0.is_null() || window.window_class == "#32768" {
            return None;
        }
        let probe = FastProbe::open()?;
        let request = semantic_cache_request(&probe.automation).ok()?;
        let (element, snapshot) = Self::hit(&probe, &request, window, point)?;
        Some(Self {
            element,
            snapshot,
            request,
            point,
            foreground,
            probe,
        })
    }

    pub(super) fn verify(
        &self,
        window: &WindowSnapshot,
        observed: &ObservedWindow,
    ) -> Result<(), CoreError> {
        let stale = || invalid("The visible control changed before invocation. Observe again.");
        let (hit, current) =
            Self::hit(&self.probe, &self.request, window, self.point).ok_or_else(stale)?;
        if !semantic_identity_matches(&self.snapshot, &current)
            || !unsafe { self.probe.automation.CompareElements(&self.element, &hit) }
                .is_ok_and(|same| same.as_bool())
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
    node: &IUIAutomationElement,
    window: &WindowSnapshot,
    policy: &ChatPrivacyPolicy,
) -> Option<Hint> {
    unsafe {
        let id = node.CachedControlType().ok()?;
        if !ROLES.contains(&id)
            || node.CachedIsPassword().ok()?.as_bool()
            || node.CachedIsOffscreen().ok()?.as_bool()
            || !node.CachedIsEnabled().ok()?.as_bool()
            || bool::try_from(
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
        {
            return None;
        }
        let name = node.CachedName().ok()?;
        if name.len() > 80 {
            return None;
        }
        Some(Hint {
            role: control_role(id),
            name: public_name(name.to_string(), policy)?,
            center: (rect.left + w / 2, rect.top + h / 2),
        })
    }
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
