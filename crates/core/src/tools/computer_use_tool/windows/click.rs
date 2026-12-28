//! Bind a single click to one UIA operation before the commit boundary.
//! A list's default Invoke can open a file. Select is safe here only for
//! single-selection owners. A submenu header must never invoke its command.
use super::*;
use windows::Win32::UI::Accessibility::{
    IUIAutomationSelectionPattern, UIA_ListControlTypeId, UIA_SelectionPatternId,
    UIA_TabControlTypeId,
};

/// XAML descendants may not have HWNDs. Stop at the first native ancestor,
/// without crossing a process boundary or accepting a different root.
pub(super) fn on_surface(
    automation: &IUIAutomation,
    element: &IUIAutomationElement,
    window: &WindowSnapshot,
) -> bool {
    let deadline = Instant::now() + Duration::from_millis(100);
    let Ok(walker) = (unsafe { automation.RawViewWalker() }) else {
        return false;
    };
    let mut node = element.clone();
    for _ in 0..32 {
        if Instant::now() >= deadline
            || !unsafe { node.CurrentProcessId() }.is_ok_and(|pid| pid as u32 == window.pid)
        {
            return false;
        }
        let Ok(native) = (unsafe { node.CurrentNativeWindowHandle() }) else {
            return false;
        };
        if !native.0.is_null() {
            let mut pid = 0;
            return unsafe {
                GetWindowThreadProcessId(native, Some(&mut pid)) != 0
                    && pid == window.pid
                    && GetAncestor(native, GA_ROOT) == hwnd(window.id)
            };
        }
        let Ok(parent) = (unsafe { walker.GetParentElement(&node) }) else {
            return false;
        };
        node = parent;
    }
    false
}

pub(super) enum Pattern {
    Simple,
    Select {
        item: IUIAutomationSelectionItemPattern,
        owner: IUIAutomationElement,
    },
    Menu {
        pattern: IUIAutomationExpandCollapsePattern,
        expand: bool,
    },
}

fn single_unselected(selected: Option<bool>, multi: Option<bool>, toggle: bool) -> bool {
    selected == Some(false) && multi == Some(false) && !toggle
}

impl Pattern {
    pub(super) fn bind(
        automation: &IUIAutomation,
        element: &IUIAutomationElement,
        snapshot: &UiElementSnapshot,
        window: &WindowSnapshot,
    ) -> Option<Self> {
        if !snapshot.enabled || snapshot.password {
            return None;
        }
        match snapshot.role.as_str() {
            "list_item" | "tab_item" => unsafe {
                let item = element
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                        UIA_SelectionItemPatternId,
                    )
                    .ok()?;
                let owner = item.CurrentSelectionContainer().ok()?;
                let expected = if snapshot.role == "list_item" {
                    UIA_ListControlTypeId
                } else {
                    UIA_TabControlTypeId
                };
                if owner.CurrentControlType().ok()? != expected
                    || owner.CurrentIsPassword().ok()?.as_bool()
                    || !owner.CurrentIsEnabled().ok()?.as_bool()
                    || !on_surface(automation, &owner, window)
                {
                    return None;
                }
                let selection = owner
                    .GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)
                    .ok()?;
                if !single_unselected(
                    snapshot.state.selected,
                    selection
                        .CurrentCanSelectMultiple()
                        .ok()
                        .map(|v| v.as_bool()),
                    snapshot.state.toggle_state.is_some(),
                ) || item.CurrentIsSelected().ok()?.as_bool()
                    || snapshot
                        .state
                        .expand_collapse_state
                        .is_some_and(|s| s != "leaf")
                {
                    return None;
                }
                Some(Self::Select { item, owner })
            },
            "menu_item"
                if snapshot
                    .state
                    .expand_collapse_state
                    .is_some_and(|s| s != "leaf") =>
            {
                let expand = match snapshot.state.expand_collapse_state {
                    Some("collapsed") => true,
                    Some("expanded") => false,
                    _ => return None,
                };
                if snapshot.state.toggle_state.is_some() {
                    return None;
                }
                let pattern = unsafe {
                    element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                        UIA_ExpandCollapsePatternId,
                    )
                }
                .ok()?;
                Some(Self::Menu { pattern, expand })
            }
            _ => Some(Self::Simple),
        }
    }

    pub(super) fn same_receiver(&self, automation: &IUIAutomation, other: &Self) -> bool {
        match (self, other) {
            (Self::Simple, Self::Simple) => true,
            (Self::Menu { expand: left, .. }, Self::Menu { expand: right, .. }) => left == right,
            (Self::Select { owner: left, .. }, Self::Select { owner: right, .. }) => {
                unsafe { automation.CompareElements(left, right) }.is_ok_and(|v| v.as_bool())
            }
            _ => false,
        }
    }

    pub(super) fn invoke(
        &self,
        automation: &IUIAutomation,
        element: &IUIAutomationElement,
        window: &WindowSnapshot,
        tracker: &ControlCommitTracker,
        verify: impl FnOnce() -> Result<(), CoreError>,
    ) -> Result<&'static str, ControlFailure> {
        if matches!(self, Self::Simple) {
            return invoke_element(element, window, tracker, verify);
        }
        tracker.progress(crate::observed_interaction::InteractionPhase::Committing);
        tracker.result_as(PreCommitFailureKind::ObservationStale, verify())?;
        match self {
            Self::Select { item, owner } => {
                tracker.result(tracker.mark())?;
                tracker.delivered(
                    unsafe { item.Select() }.map_err(|e| platform_error("select single item", e)),
                )?;
                acknowledge(tracker, || unsafe {
                    let selected = item.CurrentIsSelected().ok()?.as_bool();
                    let container = item.CurrentSelectionContainer().ok()?;
                    (automation
                        .CompareElements(owner, &container)
                        .ok()?
                        .as_bool())
                    .then_some(selected)
                })?;
                Ok("selection_item_pattern")
            }
            Self::Menu { pattern, expand } => {
                let desired = if *expand {
                    ExpandCollapseState_Expanded
                } else {
                    ExpandCollapseState_Collapsed
                };
                tracker.result(tracker.mark())?;
                tracker.delivered(
                    unsafe {
                        if *expand {
                            pattern.Expand()
                        } else {
                            pattern.Collapse()
                        }
                    }
                    .map_err(|e| platform_error("set submenu state", e)),
                )?;
                acknowledge(tracker, || {
                    Some(unsafe { pattern.CurrentExpandCollapseState() }.ok()? == desired)
                })?;
                Ok(if *expand {
                    "expand_pattern"
                } else {
                    "collapse_pattern"
                })
            }
            Self::Simple => unreachable!(),
        }
    }
}

/// Poll only the provider's original object. A timeout or invalidated
/// container is uncertain delivery, never permission for a second input.
fn acknowledge(
    tracker: &ControlCommitTracker,
    mut matched: impl FnMut() -> Option<bool>,
) -> Result<(), ControlFailure> {
    let until = Instant::now() + Duration::from_millis(600);
    loop {
        tracker.result(tracker.ensure_running())?;
        match matched() {
            Some(true) => return Ok(()),
            Some(false) if Instant::now()<until => thread::sleep(Duration::from_millis(20)),
            _ => return Err(tracker.failure(invalid("The control did not confirm its new state. Observe the result without repeating the click."))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_uia_only_selects_unambiguous_single_rows() {
        for selected in [None, Some(false), Some(true)] {
            for multiple in [None, Some(false), Some(true)] {
                for toggle in [false, true] {
                    assert_eq!(
                        single_unselected(selected, multiple, toggle),
                        selected == Some(false) && multiple == Some(false) && !toggle
                    );
                }
            }
        }
    }

    #[test]
    fn hybrid_uia_confirmation_never_repeats_dispatch_after_error_or_takeover() {
        let tracker = ControlCommitTracker::default();
        tracker.mark().unwrap();
        let mut probes = 0;
        assert!(acknowledge(&tracker, || {
            probes += 1;
            Some(probes == 2)
        })
        .is_ok());
        assert_eq!(probes, 2);
        assert!(acknowledge(&tracker, || None)
            .unwrap_err()
            .phase
            .effect_may_have_occurred());
        tracker.call_cancel.cancel();
        assert!(acknowledge(&tracker, || panic!("must stop before querying provider")).is_err());
    }
}
