//! Optional, turn-local inspection of the next validated model request.
//! The same decision covers a retried wait when a transport times out while
//! the native prompt is open. No request content is persisted by this hook.
use crate::{
    error::CoreError,
    llm::{CompletionRequest, ContentPart},
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock,
};
use tokio::sync::watch;

pub type DisclosureDecision = Box<dyn FnOnce(bool) + Send>;
type Presenter = dyn Fn(String, DisclosureDecision) + Send + Sync;
pub struct DisclosureReview {
    present: Box<Presenter>,
    decision: OnceLock<watch::Receiver<Option<bool>>>,
    matches: AtomicUsize,
}
impl DisclosureReview {
    pub fn new(present: impl Fn(String, DisclosureDecision) + Send + Sync + 'static) -> Self {
        Self {
            present: Box::new(present),
            decision: OnceLock::new(),
            matches: AtomicUsize::new(0),
        }
    }
}
tokio::task_local! { static REVIEW: DisclosureReview; }
pub async fn with_disclosure_review<F: std::future::Future>(
    review: Option<DisclosureReview>,
    future: F,
) -> F::Output {
    match review {
        Some(review) => REVIEW.scope(review, future).await,
        None => future.await,
    }
}

pub(super) fn counting_matches() -> bool {
    REVIEW
        .try_with(|r| r.decision.get().is_none())
        .unwrap_or(false)
}
pub(super) fn count_matches(count: usize) {
    let _ = REVIEW.try_with(|r| r.matches.fetch_add(count, Ordering::Relaxed));
}

fn summary(provider: &str, request: &CompletionRequest, matches: usize) -> String {
    use std::fmt::Write;
    let mut binary = 0;
    for message in &request.messages {
        binary += message
            .parts
            .iter()
            .filter(|part| {
                matches!(
                    part,
                    ContentPart::Image { .. } | ContentPart::Document { .. }
                )
            })
            .count();
    }
    let mut text = format!("{provider} · {}\n{} messages · {binary} media/document parts · {} tools\nRedaction matches during preparation: {matches}\n",request.model,request.messages.len(),request.tools.as_ref().map_or(0,Vec::len));
    // Native dialogs have no scroll view on some platforms. Show excerpts from
    // the newest messages first, bounded by displayed Unicode characters.
    for message in request.messages.iter().rev().take(4) {
        let _ = write!(text, "\n{:?}\n", message.role);
        let mut remaining = 220;
        for part in &message.parts {
            let value = match part {
                ContentPart::Text { text } => text.as_str(),
                ContentPart::Document { document } => document.name.as_str(),
                ContentPart::Image { media_type, .. } => media_type.as_str(),
                ContentPart::ProviderTurn { .. } => "[provider replay]",
            };
            let mut chars = value.chars();
            for character in chars.by_ref().take(remaining) {
                text.push(character);
                remaining -= 1;
            }
            if remaining == 0 {
                if chars.next().is_some() {
                    text.push('…');
                }
                break;
            }
            text.push('\n');
        }
    }
    text
}

pub(crate) async fn review_request(
    provider: &str,
    request: &CompletionRequest,
) -> Result<(), CoreError> {
    let receiver = REVIEW.try_with(|review| {
        review
            .decision
            .get_or_init(|| {
                let (sender, receiver) = watch::channel(None);
                (review.present)(
                    summary(provider, request, review.matches.load(Ordering::Relaxed)),
                    Box::new(move |accepted| {
                        let _ = sender.send(Some(accepted));
                    }),
                );
                receiver
            })
            .clone()
    });
    let Ok(mut receiver) = receiver else {
        return Ok(());
    };
    let approved = receiver
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|result| *result)
        .unwrap_or(false);
    if approved {
        super::runtime::ensure_invocation_current()
    } else {
        Err(CoreError::Cancelled(
            "Outgoing request cancelled during disclosure review.".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{Message, Role};

    #[tokio::test]
    async fn cancellation_stops_retries_before_dispatch_without_reopening_the_review() {
        let request = CompletionRequest {
            model: "test".into(),
            messages: vec![Message::text(Role::User, "masked excerpt")],
            ..Default::default()
        };
        let shown = std::sync::Arc::new(AtomicUsize::new(0));
        let observed = shown.clone();
        let review = DisclosureReview::new(move |summary, answer| {
            assert!(summary.contains("masked excerpt"));
            assert!(summary.contains("preparation: 2"));
            observed.fetch_add(1, Ordering::Relaxed);
            answer(false);
        });
        with_disclosure_review(Some(review), async {
            count_matches(2);
            for _ in 0..2 {
                assert!(matches!(
                    review_request("test", &request).await,
                    Err(CoreError::Cancelled(_))
                ));
            }
        })
        .await;
        assert_eq!(shown.load(Ordering::Relaxed), 1);
        assert!(review_request("test", &request).await.is_ok());
    }
}
