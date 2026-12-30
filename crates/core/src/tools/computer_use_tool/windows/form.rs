//! Bind explicit foreground edits and single-selection clicks to native controls.
//! Never focus a control by name or invoke a setter.
//! Identifiers and values stay inside the current observation and dispatch.
use super::*;
#[path = "page_search.rs"]
mod page_search;
use windows::Win32::UI::Accessibility::{
    IUIAutomationSelectionPattern, TreeScope_Descendants,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId, UIA_ListControlTypeId, UIA_SelectionPatternId,
    UIA_TabControlTypeId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tools) struct FormField {
    receiver: Receiver,
    name: blake3::Hash,
    id: blake3::Hash,
    bounds: [i32; 4],
    // The selection container must also be identical on revalidation.
    selection: Option<Selection>,
    // A page-search guard exists only within a native compound action.
    search: Option<page_search::Search>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Selection {
    kind: i32,
    owner: blake3::Hash,
    // A standalone receipt must also identify both live UIA objects.
    runtime: Option<blake3::Hash>,
}

/// No buttons, submit controls, menu items, shell actions, or controls with
/// ambiguous click semantics. Only a one-of-many selection may be clicked.
unsafe fn selection(
    field: &IUIAutomationElement,
    kind: UIA_CONTROLTYPE_ID,
    receiver: Receiver,
) -> Option<(Selection, bool)> {
    let owner_kind = if kind == UIA_ListItemControlTypeId {
        UIA_ListControlTypeId
    } else if kind == UIA_TabItemControlTypeId {
        UIA_TabControlTypeId
    } else {
        return None;
    };
    for property in [
        UIA_IsInvokePatternAvailablePropertyId,
        UIA_IsTogglePatternAvailablePropertyId,
        UIA_IsExpandCollapsePatternAvailablePropertyId,
    ] {
        if bool::try_from(&field.GetCurrentPropertyValue(property).ok()?).ok()? {
            return None;
        }
    }
    let item = field
        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        .ok()?;
    let owner = item.CurrentSelectionContainer().ok()?;
    let id = owner.CurrentAutomationId().ok()?.to_string();
    if owner.CurrentControlType().ok()? != owner_kind
        || id.trim().is_empty()
        || sensitive_field_hint(&id)
        || owner.CurrentProcessId().ok()? as u32 != receiver.1
        || owner.CurrentIsPassword().ok()?.as_bool()
        || owner.CurrentIsOffscreen().ok()?.as_bool()
        || !owner.CurrentIsEnabled().ok()?.as_bool()
        || owner
            .GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)
            .ok()?
            .CurrentCanSelectMultiple()
            .ok()?
            .as_bool()
    {
        return None;
    }
    let runtime = page_search::runtime_id(field)
        .zip(page_search::runtime_id(&owner))
        .filter(|(item, container)| item != container)
        .map(|(item, container)| {
            let mut hash = blake3::Hasher::new();
            hash.update(item.as_bytes());
            hash.update(container.as_bytes());
            hash.finalize()
        });
    Some((
        Selection {
            kind: kind.0,
            owner: blake3::hash(id.as_bytes()),
            runtime,
        },
        item.CurrentIsSelected().ok()?.as_bool(),
    ))
}

impl FormField {
    pub(in crate::tools) fn selection_role(self) -> Option<&'static str> {
        let selection = self.selection?;
        selection.runtime?;
        match selection.kind {
            k if k == UIA_TabItemControlTypeId.0 => Some("tab"),
            k if k == UIA_ListItemControlTypeId.0 => Some("list_item"),
            _ => None,
        }
    }

    /// Bind only the editor the user already approved typing into. Never
    /// search by label or make a different control the keyboard recipient.
    pub(in crate::tools) fn focused_editor(receiver: Receiver) -> Option<Self> {
        let _dpi = PhysicalPixels::enter().ok()?;
        if foreground_receiver() != Some(receiver) {
            return None;
        }
        PROTECTION_CLIENT.with(|probe| {
            let (client, _) = probe.as_ref()?;
            let field = unsafe { client.GetFocusedElement() }.ok()?;
            if !unsafe { field.CurrentHasKeyboardFocus() }.ok()?.as_bool() {
                return None;
            }
            Self::bind(&field, receiver, true, false)
        })
    }

    pub(in crate::tools) fn center(self) -> (i32, i32) {
        let [left, top, right, bottom] = self.bounds;
        (left + (right - left) / 2, top + (bottom - top) / 2)
    }

    fn bind(
        field: &IUIAutomationElement,
        receiver: Receiver,
        editor: bool,
        selected: bool,
    ) -> Option<Self> {
        unsafe {
            let kind = field.CurrentControlType().ok()?;
            if (kind == UIA_EditControlTypeId) != editor
                || field.CurrentProcessId().ok()? as u32 != receiver.1
                || field.CurrentIsPassword().ok()?.as_bool()
                || field.CurrentIsOffscreen().ok()?.as_bool()
                || !field.CurrentIsEnabled().ok()?.as_bool()
                || (editor && !field.CurrentIsKeyboardFocusable().ok()?.as_bool())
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
                || crate::live_analysis::control_session::sensitive_words(&label)
                || crate::live_analysis::control_session::sensitive_words(&id)
                || !(12..=2400).contains(&rect.right.checked_sub(rect.left)?)
                || !(12..=320).contains(&rect.bottom.checked_sub(rect.top)?)
            {
                return None;
            }
            let selection = if editor {
                None
            } else {
                let (binding, state) = selection(field, kind, receiver)?;
                if state != selected {
                    return None;
                }
                Some(binding)
            };
            Some(Self {
                receiver,
                name: blake3::hash(label.as_bytes()),
                id: blake3::hash(id.as_bytes()),
                bounds: [rect.left, rect.top, rect.right, rect.bottom],
                selection,
                search: None,
            })
        }
    }

    /// Query control metadata only. A duplicate, obscured, readonly or nonempty
    /// field invalidates the entire proposal before the first pointer move.
    pub(in crate::tools::computer_use_tool) fn locate(
        probe: &FastProbe,
        window: &WindowSnapshot,
        labels: &[(String, bool)],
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
            let role = |kind: UIA_CONTROLTYPE_ID| {
                client
                    .CreatePropertyCondition(UIA_ControlTypePropertyId, &kind.0.into())
                    .ok()
            };
            let mut condition = role(UIA_EditControlTypeId)?;
            if labels.iter().any(|(_, editor)| !editor) {
                for kind in [UIA_TabItemControlTypeId, UIA_ListItemControlTypeId] {
                    condition = client.CreateOrCondition(&condition, &role(kind)?).ok()?;
                }
            }
            root.FindAllBuildCache(TreeScope_Descendants, &condition, &probe.request)
                .ok()?
        };
        let count = unsafe { edits.Length() }.ok()?;
        if labels.is_empty() || !(1..=64).contains(&count) {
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
            let Some(index) = labels.iter().position(|(name, _)| *name == label) else {
                continue;
            };
            let bound = Self::bind(&field, receiver, labels[index].1, false)?;
            if found[index].is_some()
                || bound.name != blake3::hash(label.as_bytes())
                || found.iter().flatten().any(|old: &Self| old.id == bound.id)
                || bound.selection.is_some_and(|selection| {
                    found.iter().flatten().any(|old| {
                        old.selection
                            .is_some_and(|previous| previous.owner == selection.owner)
                    })
                })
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
        if self.search.is_some() {
            return focused && expected.is_empty() && self.search_matches(false);
        }
        self.check(point, focused, expected, false)
    }

    pub(in crate::tools) fn verified(self, focused: bool, expected: &str) -> bool {
        self.check(self.center(), focused, expected, true)
    }

    fn check(self, point: (i32, i32), focused: bool, expected: &str, selected: bool) -> bool {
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
                let hit = if self.selection.is_some() {
                    probe::selection_hit(client, hit, point, self.receiver.1)?
                } else {
                    hit
                };
                if Self::bind(&hit, self.receiver, self.selection.is_none(), selected)? != self {
                    return None;
                }
                if self.selection.is_some() {
                    // Selection controls must never be accepted as editors.
                    return Some(!focused && expected.is_empty());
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
