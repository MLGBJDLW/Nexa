//! A navigation click can establish that the visible document changed.
//! Only the host can decide that a particular change is the intended site.
//! Keep all identities local and pin the final input to that same document.
use super::*;
use computer_use_tool::fast_live::SearchDocument;

#[derive(Clone, Copy)]
pub(super) struct Trace {
    request: blake3::Hash,
    source: u64,
    origin: SearchDocument,
    clicked: bool,
    destination: Option<blake3::Hash>,
}

impl Trace {
    fn delivered(source: u64, args: &Value, data: &Value) -> bool {
        standalone_click(args)
            && source > 0
            && args["frame"] == source
            && data["sourceFrame"] == source
            && data["baselineFrame"] == source
            && data["frame"].as_u64().is_some_and(|n| n > source)
            && data["status"] == "input_delivered"
            && data["sameReceiver"] == true
            && data["inputEpochMatched"] == true
            && data["evidence"]["delivery"] == "delivered"
            && data["evidence"]["effectObserved"] == true
            && data["evidence"]["uncertain"] == false
    }

    fn same_owner(&self, page: SearchDocument) -> bool {
        self.origin.receiver == page.receiver && self.origin.epoch == page.epoch
    }

    fn compare(&mut self, page: SearchDocument) -> Option<bool> {
        if !self.clicked || !self.same_owner(page) {
            return None;
        }
        // Never follow a chain of redirects, a tab switch, or a second
        // unsolicited navigation by silently replacing an established pin.
        if let Some(pin) = self.destination {
            if pin == page.id {
                return Some(false);
            }
            self.destination = None;
            self.clicked = false;
            return Some(true);
        }
        if page.id == self.origin.id {
            return Some(false);
        }
        self.destination = Some(page.id);
        Some(true)
    }

    fn permits(&self, request: blake3::Hash, page: SearchDocument, on_site: bool) -> bool {
        on_site
            && self.clicked
            && self.request == request
            && self.same_owner(page)
            && self.origin.id != page.id
            && self.destination == Some(page.id)
    }
}

pub(super) fn request_key(
    camera: &Desktop,
    ctx: &ToolExecutionContext<'_>,
    words: &str,
) -> Option<blake3::Hash> {
    let mut h = blake3::Hasher::new();
    h.update(camera.session_id.as_bytes());
    for value in [ctx.conversation_id?, ctx.turn_id?, words] {
        if value.trim().is_empty() {
            return None;
        }
        h.update(&(value.len() as u64).to_le_bytes());
        h.update(value.as_bytes());
    }
    Some(h.finalize())
}

fn request(
    camera: &Desktop,
    ctx: &ToolExecutionContext<'_>,
    args: &Value,
) -> Option<(blake3::Hash, bool)> {
    HINT_QUERY
        .try_with(|words| {
            let words = words.as_deref()?;
            let terms = crate::nexa_mode::browser_search_terms(words)?;
            let term = terms.on_site?;
            let on_site = SEARCH_ON_SITE.try_with(|v| *v).unwrap_or(false);
            Some((
                request_key(camera, ctx, words)?,
                args["text"] == term && (on_site || terms.initial != Some(term)),
            ))
        })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(name: &str) -> SearchDocument {
        SearchDocument {
            receiver: (1, 2, 3),
            epoch: Default::default(),
            id: blake3::hash(name.as_bytes()),
        }
    }

    fn trace() -> Trace {
        Trace {
            request: blake3::hash(b"turn"),
            source: 9,
            origin: document("listing"),
            clicked: false,
            destination: None,
        }
    }

    #[test]
    fn page_search_document_requires_a_receipt_for_the_exact_navigation_click() {
        let origin = trace();
        let args = json!({"action":"click","frame":9,"x":140,"y":300});
        let data = json!({"frame":10,"sourceFrame":9,"baselineFrame":9,
            "status":"input_delivered","sameReceiver":true,"inputEpochMatched":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}});
        assert!(Trace::delivered(origin.source, &args, &data));
        for key in data.as_object().unwrap().keys() {
            let mut missing = data.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!Trace::delivered(origin.source, &args, &missing), "{key}");
        }
        for changes in [
            json!({"frame":8}),
            json!({"action":"scroll"}),
            json!({"submit":true}),
            json!({"text":"other"}),
        ] {
            let mut different = args.clone();
            different
                .as_object_mut()
                .unwrap()
                .extend(changes.as_object().unwrap().clone());
            assert!(!Trace::delivered(origin.source, &different, &data));
        }
    }

    #[test]
    fn page_search_document_change_never_authorizes_the_site_by_itself() {
        let mut trace = trace();
        let key = trace.request;
        let landing = document("site");
        assert_eq!(trace.compare(landing), None);
        trace.clicked = true;
        assert_eq!(trace.compare(document("listing")), Some(false));
        assert!(!trace.permits(key, document("listing"), true));
        assert!(!trace.permits(key, landing, true));
        assert_eq!(trace.compare(landing), Some(true));
        assert_eq!(trace.compare(landing), Some(false));
        assert!(!trace.permits(key, landing, false));
        assert!(trace.permits(key, landing, true));
        assert!(!trace.permits(blake3::hash(b"other turn"), landing, true));
        for other in [
            document("listing"),
            document("another site"),
            SearchDocument {
                receiver: (1, 2, 4),
                ..landing
            },
            SearchDocument {
                receiver: (2, 2, 3),
                ..landing
            },
        ] {
            assert!(!trace.permits(key, other, true));
            let mut changed = trace;
            assert_eq!(
                changed.compare(other),
                trace.same_owner(other).then_some(true)
            );
            assert!(!changed.permits(key, other, true));
            if trace.same_owner(other) {
                assert!(!changed.permits(key, landing, true));
                assert_eq!(changed.compare(landing), None);
            }
        }
    }
}

impl SessionTool {
    fn replace_trace(&self, trace: Option<Trace>) {
        if let Ok(mut state) = self.staged_search.lock() {
            *state = trace;
        }
    }

    pub(super) async fn before_search_document(
        &self,
        camera: &Desktop,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
        lookup: Option<bool>,
    ) -> Result<Option<blake3::Hash>, CoreError> {
        let on_site = SEARCH_ON_SITE.try_with(|v| *v).unwrap_or(false);
        let denied = || {
            invalid(
                "The destination search field is not bound to the approved page. No input sent.",
            )
        };
        let Some((key, site_term)) = request(camera, ctx, args) else {
            if on_site && args["text"].is_string() {
                return Err(denied());
            }
            return Ok(None);
        };
        if args["text"].is_string() && (site_term || on_site) {
            if !(site_term && on_site && lookup == Some(true)) || self.streaming || self.visual_only
            {
                return Err(denied());
            }
            let trace = self
                .staged_search
                .lock()
                .ok()
                .and_then(|t| *t)
                .ok_or_else(denied)?;
            let frame = args["frame"].as_u64().ok_or_else(denied)?;
            let page = camera
                .search_document(frame, ctx.db)
                .await
                .ok_or_else(denied)?;
            if !trace.permits(key, page, on_site) || stopped(ctx) {
                self.replace_trace(None);
                return Err(denied());
            }
            return Ok(Some(page.id));
        }
        if !on_site {
            self.replace_trace(None);
            if standalone_click(args) && !self.streaming && !self.visual_only {
                if let Some(source) = args["frame"].as_u64() {
                    if let Some(origin) = camera.search_document(source, ctx.db).await {
                        self.replace_trace(Some(Trace {
                            request: key,
                            source,
                            origin,
                            clicked: false,
                            destination: None,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }

    pub(super) async fn search_document_readback(
        &self,
        camera: &Desktop,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
        data: &mut Value,
    ) {
        let Some(mut trace) = self.staged_search.lock().ok().and_then(|t| *t) else {
            return;
        };
        if request(camera, ctx, args).is_none_or(|(key, _)| key != trace.request) {
            return;
        }
        let Some(number) = data["frame"].as_u64() else {
            return;
        };
        if data["status"] == "submitted" {
            self.replace_trace(None);
            return;
        }
        if !trace.clicked {
            if !Trace::delivered(trace.source, args, data) {
                self.replace_trace(None);
                return;
            }
            trace.clicked = true;
        } else {
            let passive = matches!(args["action"].as_str(), Some("look" | "observe"))
                && data["status"] == "inspection"
                && data["evidence"]["delivery"] == "not_sent"
                && data["sameReceiver"] == true
                && data["inputEpochMatched"] != false
                && data["evidence"]["uncertain"] == false
                && number > trace.source;
            let site_click = trace.destination.is_some()
                && args["frame"]
                    .as_u64()
                    .is_some_and(|n| n > trace.source && Trace::delivered(n, args, data));
            if !(passive || site_click) {
                return;
            }
        }
        if stopped(ctx) {
            self.replace_trace(None);
            return;
        }
        // Delayed loads can finish after the click receipt. A fresh
        // inspection can compare against the same pre-click document.
        let Some(page) = camera.search_document(number, ctx.db).await else {
            self.replace_trace(Some(trace));
            return;
        };
        let Some(changed) = trace.compare(page).filter(|_| !stopped(ctx)) else {
            self.replace_trace(None);
            return;
        };
        self.replace_trace(trace.clicked.then_some(trace));
        data["searchDocumentChanged"] = json!(changed);
    }
}
