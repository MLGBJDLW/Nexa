//! Title-free app discovery for a full desktop observation. Only the
//! controller's own verified app label can affect its navigation decision.
//! No inventory entry grants permission to type or click.
use super::{platform, WindowSnapshot};
use serde_json::{json, Value};
use std::time::Duration;

fn app_label(w: &WindowSnapshot) -> String {
    w.app_name
        .chars()
        .filter(|c| !c.is_control())
        .take(96)
        .collect()
}

fn summary(
    windows: &[WindowSnapshot],
    requested: Option<&str>,
    foreground: Option<(u64, u32, u64)>,
) -> Value {
    let mut active = None;
    let mut background = Vec::new();
    let mut minimized = Vec::new();
    let mut state = "absent";
    for w in windows.iter().filter(|w| !w.observation_only) {
        let name = app_label(w);
        if name.trim().is_empty() {
            continue;
        }
        let front = !w.minimized
            && w.focused
            && foreground == Some((w.id, w.pid, w.process_started_at_100ns));
        if front {
            active = Some(name);
        } else {
            let names = if w.minimized {
                &mut minimized
            } else {
                &mut background
            };
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if requested.is_some_and(|label| {
            crate::tools::desktop_app_catalog::matches_running_app(label, &w.app_name)
        }) {
            // A label is enough to avoid an unnecessary launch. It is
            // never proof that the requested program is in front.
            if front {
                state = "foreground";
            } else if !w.minimized && state != "foreground" {
                state = "running";
            } else if state == "absent" {
                state = "minimized";
            }
        }
    }
    let mut data =
        json!({"runningApps":{"foreground":active,"background":background,"minimized":minimized}});
    if requested.is_some() {
        data["requestedAppState"] = json!(state);
    }
    data
}

// One process may own several documents or browser profiles. Only an
// already focused match or a single background window is unambiguous.
fn candidate<'a>(windows: &'a [WindowSnapshot], requested: &str) -> Option<&'a WindowSnapshot> {
    let mut found = windows.iter().filter(|w| {
        !w.observation_only
            && w.modal_owner.is_none()
            && crate::tools::desktop_app_catalog::matches_running_app(requested, &w.app_name)
            && (!w.app_name.eq_ignore_ascii_case("explorer.exe")
                || w.window_class == "CabinetWClass")
            && (!w.app_name.eq_ignore_ascii_case("chrome.exe")
                || w.window_class == "Chrome_WidgetWin_1")
    });
    let first = found.next()?;
    if first.focused {
        return Some(first);
    }
    let Some(second) = found.next() else {
        return Some(first);
    };
    std::iter::once(second).chain(found).find(|w| w.focused)
}

/// Check all windows, including ones that cannot be controlled. A hidden
/// or protected instance must not cause a second launch.
pub(in crate::tools) async fn still_absent(label: String) -> bool {
    tokio::time::timeout(
        Duration::from_millis(300),
        super::blocking(move || {
            Ok(!platform::list_windows()?.iter().any(|w| {
                crate::tools::desktop_app_catalog::matches_running_app(&label, &w.app_name)
            }))
        }),
    )
    .await
    .is_ok_and(|result| matches!(result, Ok(true)))
}

pub(in crate::tools) async fn inventory(
    camera: &super::fast_live::Desktop,
    frame: u64,
    requested: Option<String>,
    foreground: Option<(u64, u32, u64)>,
) -> Option<Value> {
    bind_inventory(camera, frame, requested, foreground, collect().await?)
}

/// Discovery is read-only. Bind an existing-window candidate only after
/// every concurrent check for this frame has finished successfully.
pub(in crate::tools) struct Inventory(Vec<WindowSnapshot>);

pub(in crate::tools) async fn collect() -> Option<Inventory> {
    tokio::time::timeout(
        Duration::from_millis(200),
        super::blocking(platform::running_windows),
    )
    .await
    .ok()?
    .ok()
    .map(Inventory)
}

pub(in crate::tools) fn bind_inventory(
    camera: &super::fast_live::Desktop,
    frame: u64,
    requested: Option<String>,
    foreground: Option<(u64, u32, u64)>,
    Inventory(windows): Inventory,
) -> Option<Value> {
    if foreground.is_some() && platform::foreground_receiver() != foreground {
        return None;
    }
    let mut info = summary(&windows, requested.as_deref(), foreground);
    if let Some(name) = requested {
        if let Some(target) = candidate(&windows, &name) {
            if target.focused {
                info["requestedAppVisible"] = json!(camera.visible_app(frame, target));
            } else if camera.bind_existing(frame, name, target.clone()) {
                info["canSwitchExisting"] = json!(true);
            }
        }
    }
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_desktop_running_apps_distinguish_minimized_and_foreground_without_titles() {
        let window = |id: u64, name: &str, minimized: bool| -> WindowSnapshot {
            serde_json::from_value(json!({
                "id":id, "pid":7,"processStartedAt100ns":8,"executablePathHash":"private",
                "windowClass":"Main","sessionId":1,"appName":name,"title":"secret title",
                "x":0,"y":0,"width":200,"height":200,"minimized":minimized,"maximized":false,
                "focused":id==1,"observationOnly":false
            }))
            .unwrap()
        };
        let mut w = vec![
            window(1, "editor.exe", false),
            window(2, "CHROME.EXE", true),
            window(3, "Weixin.exe", false),
        ];
        w[1].window_class = "Chrome_WidgetWin_1".into();
        assert_eq!(candidate(&w, "chrome").map(|t| t.id), Some(2));
        let mut ambiguous = w.clone();
        ambiguous.push(ambiguous[1].clone());
        assert!(candidate(&ambiguous, "chrome").is_none());
        ambiguous[3].id = 4;
        ambiguous[3].minimized = false;
        assert!(candidate(&ambiguous, "chrome").is_none());
        ambiguous[1].minimized = false;
        assert!(candidate(&ambiguous, "chrome").is_none());
        ambiguous[3].focused = true;
        assert_eq!(candidate(&ambiguous, "chrome").map(|w| w.id), Some(4));
        let mut barred = window(4, "hidden.exe", false);
        barred.observation_only = true;
        w.push(barred);
        let read = |w: &[WindowSnapshot], query: &str| summary(w, Some(query), Some((1, 7, 8)));
        let d = read(&w, "谷歌浏览器");
        assert_eq!(d["requestedAppState"], "minimized");
        assert_eq!(d["runningApps"]["minimized"], json!(["CHROME.EXE"]));
        assert_eq!(d["runningApps"]["foreground"], "editor.exe");
        assert_eq!(read(&w, "微信")["requestedAppState"], "running");
        assert_eq!(read(&w, "Excel")["requestedAppState"], "absent");
        assert!(
            !d.to_string().contains("private")
                && !d.to_string().contains("secret")
                && !d.to_string().contains("hidden")
        );
        w[0].app_name = "chrome.exe".into();
        assert_eq!(read(&w, "chrome")["requestedAppState"], "foreground");
        assert_eq!(
            summary(&w, Some("chrome"), None)["requestedAppState"],
            "running"
        );
    }
}
