//! A host-only fallback after an observed click on a prefilled search box.
//! No UIA value, request text, or field identity crosses the receipt boundary.
use super::*;
use crate::tools::computer_input::{physical_epoch, InputEpoch};
use computer_use_tool::FormField;
use tokio_util::sync::CancellationToken;

pub(super) fn active() -> bool {
    REUSE_SEARCH_ONLY.try_with(|v| *v).unwrap_or(false)
}

pub(super) fn denied() -> CoreError {
    invalid("The original prefilled search is no longer verified. No input sent.")
}

fn prefilled(words: &str) -> Option<&str> {
    let plan = crate::nexa_mode::browser_search_terms(words)?;
    if !plan.prefilled {
        return None;
    }
    plan.initial
}

fn request(camera: &Desktop, ctx: &ToolExecutionContext<'_>) -> Option<(blake3::Hash, String)> {
    if SEARCH_ON_SITE.try_with(|v| *v).ok() != Some(false) {
        return None;
    }
    HINT_QUERY
        .try_with(|query| {
            let words = query.as_deref()?;
            Some((
                search_document::request_key(camera, ctx, words)?,
                prefilled(words)?.to_owned(),
            ))
        })
        .ok()
        .flatten()
}

fn matches(args: &Value, text: &str, frame: u64) -> bool {
    frame > 0
        && !text.trim().is_empty()
        && args["action"] == "type"
        && args["frame"] == frame
        && args["text"] == text
        && args["submit"] == true
        && args.as_object().is_some_and(|fields| fields.len() == 4)
}

pub(super) fn submission(args: &Value) -> Vec<Value> {
    vec![json!({"action":"press","frame":args["frame"],"key_sequence":"enter"})]
}

#[derive(Clone, Copy)]
pub(super) struct Proof {
    frame: u64,
    epoch: InputEpoch,
    receiver: (u64, u32, u64),
    pub(super) field: FormField,
}

impl Proof {
    pub(super) fn bound(
        self,
        camera: &Desktop,
        args: &Value,
        receiver: Option<(u64, u32, u64)>,
    ) -> bool {
        args["frame"] == self.frame
            && self.field.reuses_query()
            && self.epoch.is_monitored()
            && self.epoch == physical_epoch()
            && receiver == Some(self.receiver)
            && camera.inventory_foreground(self.frame) == Some(self.receiver)
    }
}

pub(super) struct Store<T = Proof> {
    pending: Option<(blake3::Hash, T)>,
    spent: Option<blake3::Hash>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            pending: None,
            spent: None,
        }
    }
}

impl<T> Store<T> {
    fn arm(&mut self, key: blake3::Hash, proof: T) -> bool {
        if self.spent == Some(key) {
            return false;
        }
        self.pending = Some((key, proof));
        true
    }
    fn consume(&mut self) -> Option<(blake3::Hash, T)> {
        let (key, proof) = self.pending.take()?;
        self.spent = Some(key);
        Some((key, proof))
    }
}

impl SessionTool {
    pub(super) fn take_search_reuse(
        &self,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
    ) -> Result<Option<Proof>, CoreError> {
        if !active() {
            // The model may have issued its own combined query without
            // asking for a preceding focus click. Do not arm a later fallback.
            let submitted = (args["action"] == "type"
                && args["submit"] == true
                && HINT_QUERY.try_with(Option::is_some).unwrap_or(false))
            .then(|| request(&self.camera_for(ctx.conversation_id?), ctx))
            .flatten();
            if let Ok(mut slot) = self.reuse_search.lock() {
                if args["submit"] == true {
                    slot.consume();
                    if let Some((key, _)) = submitted {
                        slot.spent = Some(key);
                    }
                } else {
                    slot.pending = None;
                }
            }
            return Ok(None);
        }
        // Consume before any validation or await. Even a refusal cannot
        // be retried against a different frame or target.
        let (key, proof) = self
            .reuse_search
            .lock()
            .ok()
            .and_then(|mut slot| slot.consume())
            .ok_or_else(denied)?;
        let camera = self.camera_for(ctx.conversation_id.ok_or_else(denied)?);
        let (expected, text) = request(&camera, ctx).ok_or_else(denied)?;
        if self.streaming
            || self.visual_only
            || self.guide_only
            || stopped(ctx)
            || LOOKUP_INPUT.try_with(|v| *v).ok().flatten()
                != Some(crate::nexa_mode::LookupScope::Search)
            || key != expected
            || !matches(args, &text, proof.frame)
            || !proof.bound(&camera, args, camera.receiver(args))
        {
            return Err(denied());
        }
        Ok(Some(proof))
    }
}

pub(super) struct Candidate {
    camera: Arc<Desktop>,
    stop: CancellationToken,
    source: u64,
    receiver: (u64, u32, u64),
    point: (i32, i32),
    key: blake3::Hash,
    text: String,
    epoch: InputEpoch,
}

fn click_only(args: &Value, data: &Value) -> bool {
    data["status"] == "input_delivered"
        && data["sourceFrame"] == args["frame"]
        && data["baselineFrame"] == args["frame"]
        && data["sameReceiver"] == true
        && data["inputEpochMatched"] == true
        && data["searchDocumentChanged"] != true
        && data["browserSearchVerified"] != true
        && data["textSent"] != true
        && data["submitSent"] != true
        && data["captureMs"].is_u64()
        && data["sameView"] == true
        && data["evidence"]["delivery"] == "delivered"
        && data["evidence"]["effectObserved"] == true
        && data["evidence"]["uncertain"] == false
        && (standalone_click(args)
            || (data["searchInput"] == "focus_only"
                && data["textSent"] == false
                && data["submitSent"] == false))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_search_reuse_requires_explicit_prefill_and_only_emits_one_guarded_enter() {
        let words = "我在 Bing 搜索框已经输入了百炼，帮我打开官网，然后站内搜索 Token Plan";
        assert_eq!(prefilled(words), Some("百炼"));
        for words in [
            "打开百炼官网并搜索 Token Plan",
            "在当前页搜索百炼",
            "搜索框已经输入了旧词，打开北极星官网",
            "我在记事本已经输入了内部项目代号，帮我打开百炼官网并搜索文档",
            "搜索框里是百炼，先不要点击搜索",
        ] {
            assert_eq!(prefilled(words), None, "{words}");
        }
        let args = json!({"action":"type","frame":8,"text":"百炼","submit":true});
        assert!(matches(&args, "百炼", 8));
        assert_eq!(
            submission(&args),
            vec![json!({"action":"press","key_sequence":"enter","frame":8})]
        );
        for changed in [
            json!({"frame":7}),
            json!({"text":"百炼 "}),
            json!({"text":"Token Plan"}),
            json!({"text":""}),
            json!({"submit":false}),
            json!({"intent":"submit"}),
            json!({"action":"press"}),
            json!({"action":"click"}),
            json!({"key_sequence":"enter"}),
            json!({"more":false}),
            json!({"wait_ms":100}),
        ] {
            let mut altered = args.clone();
            altered
                .as_object_mut()
                .unwrap()
                .extend(changed.as_object().unwrap().clone());
            assert!(!matches(&altered, "百炼", 8));
        }
    }

    #[test]
    fn page_search_reuse_refuses_uncertain_delivery_or_a_previous_commit() {
        let click = json!({"action":"click","frame":7,"x":450,"y":240});
        let combined =
            json!({"action":"click","frame":7,"x":450,"y":240,"text":"百炼","submit":true});
        let mut data = json!({"status":"input_delivered","frame":8,"sourceFrame":7,"baselineFrame":7,
            "captureMs":3,"sameView":true,"sameReceiver":true,"inputEpochMatched":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}});
        assert!(click_only(&click, &data));
        assert!(!click_only(&combined, &data));
        data["searchInput"] = json!("focus_only");
        data["submitSent"] = json!(false);
        data["textSent"] = json!(false);
        assert!(click_only(&combined, &data));
        for key in [
            "submitSent",
            "textSent",
            "browserSearchVerified",
            "searchDocumentChanged",
        ] {
            let mut inconsistent = data.clone();
            inconsistent[key] = json!(true);
            assert!(!click_only(&combined, &inconsistent), "{key}");
        }
        for key in [
            "sameView",
            "inputEpochMatched",
            "evidence",
            "sameReceiver",
            "submitSent",
            "textSent",
        ] {
            let mut missing = data.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!click_only(&combined, &missing), "{key}");
        }
        data["evidence"]["uncertain"] = json!(true);
        assert!(!click_only(&click, &data));
    }

    #[test]
    fn page_search_reuse_consumes_before_attempt_and_never_rearms_the_request() {
        let mut state = Store::default();
        let first = blake3::hash(b"turn one");
        assert!(state.arm(first, 8));
        assert_eq!(state.consume(), Some((first, 8)));
        assert_eq!(state.consume(), None);
        assert!(!state.arm(first, 9));
        let next = blake3::hash(b"turn two");
        assert!(state.arm(next, 9));
        assert_eq!(state.consume(), Some((next, 9)));
    }
}

impl Candidate {
    pub(super) fn new(
        tool: &SessionTool,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
    ) -> Option<Self> {
        if tool.streaming
            || tool.visual_only
            || tool.guide_only
            || args["action"] != "click"
            || !HINT_QUERY.try_with(Option::is_some).unwrap_or(false)
        {
            return None;
        }
        let camera = tool.camera_for(ctx.conversation_id?);
        let (key, text) = request(&camera, ctx)?;
        let mut plain = args.clone();
        if args["text"] == text {
            plain.as_object_mut()?.remove("text");
            plain.as_object_mut()?.remove("submit");
        }
        if !standalone_click(&plain) || stopped(ctx) {
            return None;
        }
        let source = args["frame"].as_u64()?;
        let epoch = physical_epoch();
        let receiver = camera.receiver(args)?;
        if !epoch.is_monitored() || camera.inventory_foreground(source) != Some(receiver) {
            return None;
        }
        Some(Self {
            point: camera.desktop_point(args)?,
            camera,
            source,
            epoch,
            receiver,
            key,
            text,
            stop: computer_use_tool::desktop_session_stop_token(ctx.conversation_id, ctx.turn_id),
        })
    }

    pub(super) async fn verify(
        self,
        tool: &SessionTool,
        args: &Value,
        result: &mut ToolResult,
        pointer: Option<&Value>,
        cancel: Option<&CancellationToken>,
    ) {
        if args["submit"] == true
            && (result.is_error
                || result
                    .artifacts
                    .as_ref()
                    .is_none_or(|r| !click_only(args, &r["data"])))
        {
            if let Ok(mut slot) = tool.reuse_search.lock() {
                slot.spent = Some(self.key);
            }
            return;
        }
        if result.is_error {
            return;
        }
        let Some(root) = result.artifacts.as_mut() else {
            return;
        };
        let data = &root["data"];
        let Some(frame) = data["frame"].as_u64() else {
            return;
        };
        if !click_only(args, data) {
            return;
        }
        let Ok(_guard) = self.camera.gate.try_lock() else {
            return;
        };
        let Some(meta) = self.camera.frame_metadata(frame) else {
            return;
        };
        if !pointer.is_some_and(|p| page_search::known_click(self.source, frame, p, &meta)) {
            return;
        }
        let current = || {
            !self.stop.is_cancelled()
                && !cancel.is_some_and(CancellationToken::is_cancelled)
                && self.epoch == physical_epoch()
                && self.camera.inventory_foreground(frame) == Some(self.receiver)
        };
        if !current() {
            return;
        }
        let (receiver, point, text) = (self.receiver, self.point, self.text);
        let Ok(Ok(Some(field))) = tokio::time::timeout(
            Duration::from_millis(450),
            tokio::task::spawn_blocking(move || {
                FormField::prefilled_search(receiver, point, &text)
            }),
        )
        .await
        else {
            return;
        };
        if !current() {
            return;
        }
        let proof = Proof {
            field,
            frame,
            receiver,
            epoch: self.epoch,
        };
        if tool
            .reuse_search
            .lock()
            .is_ok_and(|mut slot| slot.arm(self.key, proof))
        {
            for path in ["/data", "/toolOutput/data"] {
                if let Some(row) = root.pointer_mut(path).filter(|v| v.is_object()) {
                    row["searchReuseVerified"] = json!(true);
                }
            }
        }
    }
}
