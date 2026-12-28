//! Host-owned pacing for the Windows text and realtime control bar.
//! Tools cannot select a faster pace through their arguments.
use crate::{db::Database, error::CoreError};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

const KEY: &str = "desktop_action_pace";
const REVIEW: &str = "desktop_review_after_click";

#[cfg(all(windows, feature = "desktop-control"))]
tokio::task_local! {
    // The already-admitted pace is captured into ControlCommitTracker before
    // crossing the native thread boundary. A model cannot choose its own pace.
    pub(in crate::tools) static MOTION: DesktopActionPace;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopActionPace {
    #[default]
    Fast,
    Standard,
    Follow,
}

impl Database {
    pub fn desktop_click_review(&self) -> Result<bool, CoreError> {
        let value = self
            .conn()
            .query_row(
                "SELECT value FROM app_config WHERE key=?1",
                [REVIEW],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(value
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or(false))
    }

    pub fn save_desktop_click_review(&self, enabled: bool) -> Result<(), CoreError> {
        self.conn().execute(
            "INSERT INTO app_config (key,value,updated_at) VALUES (?1,?2,datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            [REVIEW, if enabled { "true" } else { "false" }],
        )?;
        Ok(())
    }

    pub fn desktop_action_pace(&self) -> Result<DesktopActionPace, CoreError> {
        let raw = self
            .conn()
            .query_row("SELECT value FROM app_config WHERE key=?1", [KEY], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        Ok(raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default())
    }

    pub fn save_desktop_action_pace(&self, pace: DesktopActionPace) -> Result<(), CoreError> {
        self.conn().execute(
            "INSERT INTO app_config (key,value,updated_at) VALUES (?1,?2,datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            [KEY, &serde_json::to_string(&pace)?],
        )?;
        Ok(())
    }
}

#[cfg(any(all(windows, feature = "desktop-control"), test))]
impl DesktopActionPace {
    fn needs_pause(gesture: &str) -> bool {
        !matches!(gesture, "observe" | "look" | "list_windows" | "highlight")
    }

    fn delay_ms(self, gesture: &str) -> u64 {
        if !Self::needs_pause(gesture) {
            return 0;
        }
        match self {
            Self::Fast => 0,
            Self::Standard => 180,
            Self::Follow => 600,
        }
    }
}

#[cfg(any(all(windows, feature = "desktop-control"), test))]
async fn wait_for_dispatch(
    delay_ms: u64,
    stop: &crate::agent::CancellationToken,
    cancel: &crate::agent::CancellationToken,
    input_changed: impl Fn() -> bool,
) -> Result<bool, CoreError> {
    use tokio::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_millis(delay_ms);
    loop {
        if stop.is_cancelled() || cancel.is_cancelled() {
            return Err(CoreError::Cancelled(
                "Control cancelled before input.".into(),
            ));
        }
        if input_changed() {
            return Ok(false);
        }
        if Instant::now() >= until {
            return Ok(true);
        }
        tokio::select! {
            biased;
            _ = stop.cancelled() => {}
            _ = cancel.cancelled() => {}
            _ = tokio::time::sleep_until(until.min(Instant::now()+Duration::from_millis(20))) => {}
        }
    }
}

#[cfg(all(windows, feature = "desktop-control"))]
pub(in crate::tools) async fn before_input(
    ctx: &crate::tools::ToolExecutionContext<'_>,
    gesture: &str,
    motion: &mut DesktopActionPace,
) -> Result<Option<crate::tools::ToolResult>, CoreError> {
    use crate::tools::{
        computer_input, structured_tool_error_result_with_side_effect, ToolSideEffect,
    };
    if !DesktopActionPace::needs_pause(gesture) {
        return Ok(None);
    }
    let stop = super::desktop_session_stop_token(ctx.conversation_id, ctx.turn_id);
    let cancel = ctx.cancel_token.unwrap_or(&stop);
    let input = computer_input::physical_epoch();
    // Keep database contention off the dispatcher. No connection guard,
    // pointer capture, pressed key or input permit crosses the delay.
    let db = ctx.db.clone();
    let pace = tokio::select! {
        biased;
        _ = stop.cancelled() => return Err(CoreError::Cancelled("Desktop stopped.".into())),
        _ = cancel.cancelled() => return Err(CoreError::Cancelled("Control cancelled.".into())),
        value = tokio::task::spawn_blocking(move || db.desktop_action_pace()) =>
            value.map_err(|_| CoreError::Agent("Desktop pace is unavailable.".into()))??,
    };
    *motion = pace;
    let delay = pace.delay_ms(gesture);
    if wait_for_dispatch(delay, &stop, cancel, || {
        delay != 0 && (!input.is_monitored() || input != computer_input::physical_epoch())
    })
    .await?
    {
        return Ok(None);
    }
    // A takeover closes this turn's input authority. Re-observing cannot
    // resume the same interrupted command behind the user's back.
    if let (Some(chat), Some(turn)) = (ctx.conversation_id, ctx.turn_id) {
        super::stop_desktop_session(chat, turn);
    }
    Ok(Some(structured_tool_error_result_with_side_effect(
        ctx.call_id,
        "desktop_pace_interrupted",
        "Manual input or a monitor change interrupted the pause. This action was not sent.",
        serde_json::json!({"tool":"computer_use","recovery":"Stop desktop actions. Wait for a new user request."}),
        false,
        ToolSideEffect::NotStarted,
        None,
    )))
}

/// Require a real click receipt. Observations, withheld hover clicks,
/// incomplete edits and uncertain deliveries keep their own recovery path.
#[cfg(any(all(windows, feature = "desktop-control"), test))]
pub(crate) fn review_reason(
    db: &Database,
    args: &serde_json::Value,
    artifacts: Option<&serde_json::Value>,
) -> Option<&'static str> {
    let data = artifacts?.get("data")?;
    if args["action"] != "click"
        || data["evidence"]["delivery"] != "delivered"
        || data["evidence"]["uncertain"] != false
    {
        return None;
    }
    match args["intent"].as_str() {
        Some("submit") => Some("submit"),
        Some("close") => Some("close"),
        _ if db.desktop_click_review().unwrap_or(true) => Some("follow"),
        _ => None,
    }
}

#[cfg(any(all(windows, feature = "desktop-control"), test))]
pub(crate) fn record_review(result: &mut crate::tools::ToolResult, continued: bool) {
    let Some(artifacts) = result.artifacts.as_mut() else {
        return;
    };
    let status = if continued { "continued" } else { "taken_over" };
    for path in ["/data", "/toolOutput/data"] {
        if let Some(data) = artifacts
            .pointer_mut(path)
            .and_then(serde_json::Value::as_object_mut)
        {
            data.insert("afterClickReview".into(), serde_json::json!(status));
        }
    }
    if !continued {
        let note=" The reviewed click was already sent. Control returned to the user. Do not repeat it or attempt any further desktop actions.";
        if let Some(serde_json::Value::String(text)) =
            artifacts.pointer_mut("/toolOutput/llmContent")
        {
            text.push_str(note);
        } else {
            result.content.push_str(note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::CancellationToken;

    #[test]
    fn pace_is_host_owned_and_skips_observation_and_guidance() {
        let db = Database::open_memory().unwrap();
        assert_eq!(db.desktop_action_pace().unwrap(), DesktopActionPace::Fast);
        for (pace, wait) in [
            (DesktopActionPace::Fast, 0),
            (DesktopActionPace::Standard, 180),
            (DesktopActionPace::Follow, 600),
        ] {
            db.save_desktop_action_pace(pace).unwrap();
            let saved = db.desktop_action_pace().unwrap();
            for action in [
                "click",
                "switch_app",
                "activate_installed",
                "press",
                "type",
                "scroll",
                "drag",
            ] {
                assert_eq!(saved.delay_ms(action), wait);
            }
            for read in ["observe", "look", "list_windows", "highlight"] {
                assert_eq!(saved.delay_ms(read), 0);
            }
        }
        assert!(serde_json::from_str::<DesktopActionPace>(r#""skip_review""#).is_err());
    }

    #[test]
    fn click_takeover_preserves_completed_delivery_and_blocks_replay() {
        use crate::tools::{ToolOutput, ToolResult};
        let mut output = ToolOutput::text("Delivery complete.");
        output.data =
            Some(serde_json::json!({"evidence":{"delivery":"delivered","uncertain":false}}));
        let mut result = ToolResult::from_output("click", false, output);
        record_review(&mut result, false);
        assert!(!result.is_error);
        let data = &result.artifacts.as_ref().unwrap()["data"];
        assert_eq!(data["evidence"]["delivery"], "delivered");
        assert_eq!(data["afterClickReview"], "taken_over");
        assert!(result.llm_context_content().contains("Do not repeat"));
    }

    #[test]
    fn review_is_risk_sensitive_and_never_turns_uncertainty_into_a_click() {
        use serde_json::json;
        let db = Database::open_memory().unwrap();
        let click = json!({"action":"click"});
        let mut delivered = json!({"data":{"evidence":{"delivery":"delivered","uncertain":false}}});
        assert_eq!(review_reason(&db, &click, Some(&delivered)), None);
        for reason in ["submit", "close"] {
            assert_eq!(
                review_reason(
                    &db,
                    &json!({"action":"click","intent":reason}),
                    Some(&delivered)
                ),
                Some(reason)
            );
        }
        db.save_desktop_click_review(true).unwrap();
        assert_eq!(review_reason(&db, &click, Some(&delivered)), Some("follow"));
        assert_eq!(
            review_reason(&db, &json!({"action":"observe"}), Some(&delivered)),
            None
        );
        delivered["data"]["evidence"]["uncertain"] = json!(true);
        assert_eq!(review_reason(&db, &click, Some(&delivered)), None);
        delivered["data"]["evidence"] = json!({"delivery":"partial","uncertain":false});
        assert_eq!(review_reason(&db, &click, Some(&delivered)), None);
        db.save_desktop_click_review(false).unwrap();
        assert!(!db.desktop_click_review().unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn pacing_wait_yields_to_stop_cancellation_or_physical_input() {
        use tokio::time::{Duration, Instant};
        for delay in [0, 180, 600] {
            let stop = CancellationToken::new();
            let cancel = CancellationToken::new();
            let start = Instant::now();
            assert!(wait_for_dispatch(delay, &stop, &cancel, || false)
                .await
                .unwrap());
            assert_eq!(start.elapsed(), Duration::from_millis(delay));
        }
        for desktop in [true, false] {
            let stop = CancellationToken::new();
            let cancel = CancellationToken::new();
            let start = Instant::now();
            let interrupt = async {
                tokio::time::sleep(Duration::from_millis(51)).await;
                if desktop {
                    stop.cancel()
                } else {
                    cancel.cancel()
                }
            };
            let (decision, ()) =
                tokio::join!(wait_for_dispatch(600, &stop, &cancel, || false), interrupt);
            assert!(matches!(decision, Err(CoreError::Cancelled(_))));
            assert!(start.elapsed() < Duration::from_millis(100));
        }
        let start = Instant::now();
        let token = CancellationToken::new();
        let dispatch = wait_for_dispatch(600, &token, &token, || {
            start.elapsed() >= Duration::from_millis(55)
        })
        .await
        .unwrap();
        assert!(!dispatch);
        assert!(start.elapsed() < Duration::from_millis(100));
    }
}
