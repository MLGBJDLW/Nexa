//! Local form binding. Never focus a control by name or invoke a setter.
//! Identifiers and values stay inside the current observation and dispatch.
use super::*;
use windows::Win32::UI::Accessibility::TreeScope_Descendants;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tools) struct FormField {
    receiver: Receiver,
    name: blake3::Hash,
    id: blake3::Hash,
    bounds: [i32; 4],
}

impl FormField {
    pub(in crate::tools) fn center(self) -> (i32, i32) {
        let [left, top, right, bottom] = self.bounds;
        (left + (right - left) / 2, top + (bottom - top) / 2)
    }

    fn bind(field: &IUIAutomationElement, receiver: Receiver) -> Option<Self> {
        unsafe {
            if field.CurrentControlType().ok()? != UIA_EditControlTypeId
                || field.CurrentProcessId().ok()? as u32 != receiver.1
                || field.CurrentIsPassword().ok()?.as_bool()
                || field.CurrentIsOffscreen().ok()?.as_bool()
                || !field.CurrentIsEnabled().ok()?.as_bool()
                || !field.CurrentIsKeyboardFocusable().ok()?.as_bool()
            {
                return None;
            }
            let label = field.CurrentName().ok()?.to_string();
            let id = field.CurrentAutomationId().ok()?.to_string();
            let rect = field.CurrentBoundingRectangle().ok()?;
            if id.trim().is_empty()
                || label.trim().is_empty()
                || sensitive_field_hint(&label)
                || sensitive_field_hint(&id)
                || !(12..=2400).contains(&rect.right.checked_sub(rect.left)?)
                || !(12..=320).contains(&rect.bottom.checked_sub(rect.top)?)
            {
                return None;
            }
            Some(Self {
                receiver,
                name: blake3::hash(label.as_bytes()),
                id: blake3::hash(id.as_bytes()),
                bounds: [rect.left, rect.top, rect.right, rect.bottom],
            })
        }
    }

    /// Query edit metadata only. A duplicate, obscured, readonly or nonempty
    /// field invalidates the entire proposal before the first pointer move.
    pub(in crate::tools::computer_use_tool) fn locate(
        probe: &FastProbe,
        window: &WindowSnapshot,
        labels: &[String],
        valid: impl Fn() -> bool,
    ) -> Option<Vec<Self>> {
        let _dpi = PhysicalPixels::enter().ok()?;
        let receiver = (window.id, window.pid, window.process_started_at_100ns);
        if !valid() || foreground_receiver() != Some(receiver) {
            return None;
        }
        check_fast_surface(window, &[], false).ok()?;
        let client = &probe.automation;
        let edits = unsafe {
            let root = client.ElementFromHandle(hwnd(window.id)).ok()?;
            let condition = client
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &UIA_EditControlTypeId.0.into())
                .ok()?;
            root.FindAllBuildCache(TreeScope_Descendants, &condition, &probe.request)
                .ok()?
        };
        let count = unsafe { edits.Length() }.ok()?;
        if !(2..=64).contains(&count) {
            return None;
        }
        let mut found = vec![None; labels.len()];
        for i in 0..count {
            if !valid() {
                return None;
            }
            let field = unsafe { edits.GetElement(i) }.ok()?;
            if unsafe { field.CachedIsPassword() }.ok()?.as_bool() {
                return None;
            }
            let label = unsafe { field.CachedName() }.ok()?.to_string();
            let Some(index) = labels.iter().position(|name| *name == label) else {
                continue;
            };
            let bound = Self::bind(&field, receiver)?;
            if found[index].is_some()
                || bound.name != blake3::hash(label.as_bytes())
                || found.iter().flatten().any(|old: &Self| old.id == bound.id)
                || !click::on_surface(client, &field, window)
                || !bound.matches(bound.center(), false, "")
            {
                return None;
            }
            found[index] = Some(bound);
        }
        let fields = found.into_iter().collect::<Option<Vec<_>>>()?;
        let points = fields.iter().map(|f| f.center()).collect::<Vec<_>>();
        check_fast_surface(window, &points, false).ok()?;
        valid().then_some(fields)
    }

    /// Compare only an already-bound field. Verify the actual cursor hit,
    /// then keyboard ownership before typing and during the first readback.
    pub(in crate::tools) fn matches(
        self,
        point: (i32, i32),
        focused: bool,
        expected: &str,
    ) -> bool {
        let Ok(_dpi) = PhysicalPixels::enter() else {
            return false;
        };
        let center = self.center();
        if center.0.abs_diff(point.0) > 3
            || center.1.abs_diff(point.1) > 3
            || foreground_receiver() != Some(self.receiver)
            || unsafe { GetAncestor(window_at(point), GA_ROOT) } != hwnd(self.receiver.0)
        {
            return false;
        }
        PROTECTION_CLIENT.with(|probe| {
            let (client, _) = probe.as_ref()?;
            let (x, y) = point;
            unsafe {
                let hit = client
                    .ElementFromPoint(windows::Win32::Foundation::POINT { x, y })
                    .ok()?;
                if Self::bind(&hit, self.receiver)? != self {
                    return None;
                }
                if focused
                    && (!hit.CurrentHasKeyboardFocus().ok()?.as_bool()
                        || !client
                            .CompareElements(&hit, &client.GetFocusedElement().ok()?)
                            .ok()?
                            .as_bool())
                {
                    return None;
                }
                let pattern = hit
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()?;
                if pattern.CurrentIsReadOnly().ok()?.as_bool()
                    || hit.CurrentIsPassword().ok()?.as_bool()
                {
                    return None;
                }
                let value = pattern.CurrentValue().ok()?;
                Some(
                    value.iter().copied().eq(expected.encode_utf16())
                        && (!focused || hit.CurrentHasKeyboardFocus().ok()?.as_bool()),
                )
            }
        }) == Some(true)
            && foreground_receiver() == Some(self.receiver)
    }
}
