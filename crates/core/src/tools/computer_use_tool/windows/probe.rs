//! A worker-local UIA client for read-only hints and exact guide lookups.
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
