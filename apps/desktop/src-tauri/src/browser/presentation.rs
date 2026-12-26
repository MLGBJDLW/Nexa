//! Bounded, cancellation-safe presentation coordination. These acknowledgements
//! describe decoration only; host leases and target checks still authorize input.
use super::webview_host::eval_json;
use std::time::Duration;
use tauri::Webview;

struct FeedbackScope {
    webview: Webview,
    id: String,
    cleanup: &'static str,
}

impl FeedbackScope {
    fn new(webview: &Webview, id: &str, cleanup: &'static str) -> Self {
        Self {
            webview: webview.clone(),
            id: serde_json::to_string(id).expect("string"),
            cleanup,
        }
    }

    fn expression(&self, method: &str) -> String {
        format!("window.__NEXA_BROWSER_RUNTIME__?.{method}({})", self.id)
    }

    async fn wait(&self, method: &str, ready: &str, glide: Option<u64>) -> Result<(), String> {
        let (first_poll, budget) = arrival_window(glide);
        tokio::time::timeout(budget, async {
            if !first_poll.is_zero() {
                tokio::time::sleep(first_poll).await;
            }
            loop {
                let value = eval_json(&self.webview, &self.expression(method)).await?;
                if serde_json::to_string(&value["id"]).ok().as_deref() != Some(&self.id) {
                    return Err("Browser presentation identity changed; observe again".into());
                }
                match value["status"].as_str() {
                    Some(status) if status == ready => return Ok(()),
                    Some("pending") => tokio::time::sleep(Duration::from_millis(16)).await,
                    _ => return Err("Browser presentation was interrupted; observe again".into()),
                }
            }
        })
        .await
        .map_err(|_| "Browser feedback did not settle before capture or input".to_string())?
    }
}

// Page feedback is advisory. Only a host-selected Fast pointer can shorten
// the wait. Capture and standard presentation keep their usual deadline.
fn arrival_window(glide: Option<u64>) -> (Duration, Duration) {
    let Some(duration) = glide else {
        return (Duration::ZERO, Duration::from_millis(1500));
    };
    let duration = duration.min(145);
    (
        Duration::from_millis(duration.saturating_sub(8)),
        Duration::from_millis(duration + 120),
    )
}

impl Drop for FeedbackScope {
    fn drop(&mut self) {
        let _ = self.webview.eval(&self.expression(self.cleanup));
    }
}

pub(super) struct PresentationGuard(FeedbackScope);
impl PresentationGuard {
    pub fn new(webview: &Webview, id: &str) -> Self {
        Self(FeedbackScope::new(webview, id, "cancelPresentation"))
    }
    /// Keep only a successfully settled cursor. Errors and abandoned futures
    /// still use the original, operation-scoped cancellation path.
    pub fn finish(mut self) {
        self.0.cleanup = "finishPresentation";
    }
    pub async fn wait_for_arrival(&self, glide: Option<u64>) -> bool {
        if self
            .0
            .wait("presentationStatus", "arrived", glide)
            .await
            .is_ok()
        {
            return true;
        }
        // Decoration is optional. Remove an interrupted/stalled animation and
        // let the caller revalidate the real lease and target before input.
        let _ = self
            .0
            .webview
            .eval(&self.0.expression("cancelPresentation"));
        false
    }
}

pub(super) struct CaptureFeedbackGuard(FeedbackScope);
impl CaptureFeedbackGuard {
    pub async fn begin(webview: &Webview) -> Result<Self, String> {
        let scope = Self(FeedbackScope::new(
            webview,
            &uuid::Uuid::new_v4().to_string(),
            "endCapture",
        ));
        eval_json(webview, &scope.0.expression("beginCapture")).await?;
        scope.0.wait("captureStatus", "ready", None).await?;
        Ok(scope)
    }
}

#[test]
fn fast_arrival_is_bounded_even_for_stalled_or_malformed_feedback() {
    assert_eq!(arrival_window(None).1.as_millis(), 1500);
    assert_eq!(arrival_window(Some(100)).0.as_millis(), 92);
    assert_eq!(arrival_window(Some(u64::MAX)).1.as_millis(), 265);
}
