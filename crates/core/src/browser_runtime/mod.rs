//! Shared browser-domain types and safety primitives.
//!
//! The desktop Browser Workspace owns its native WebView lifecycle directly.
//! Keep only contracts with multiple real consumers here.

/// Observation and later action lookup must enumerate the same control set on both hosts.
pub const INTERACTIVE_SELECTOR: &str = include_str!("interactive-selector.txt");

mod control_lease;
mod native_pointer;
mod policy;
mod types;

pub use control_lease::ControlLease;
#[cfg(windows)]
pub use native_pointer::{absolute_pointer_input, ForegroundInputWatch};
pub use native_pointer::{
    acquire_desktop_input_permit, desktop_input_arbiter, try_acquire_cross_process_input,
    CrossProcessDesktopInputGuard,
};
pub use policy::{classify_action_risk, BrowserActionRisk};
pub use types::*;

/// Shared by browser observation and the agent's outer tool deadline so a
/// condition wait leaves enough time to return its final visual evidence.
pub const BROWSER_FINAL_OBSERVATION_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(20);
