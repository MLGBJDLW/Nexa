//! A single explicit selection request. Pixels, model claims and a successful
//! SendInput are never proof that the requested item became selected.
use super::*;
use crate::tools::{
    computer_input::{physical_epoch, InputEpoch},
    computer_use_tool::FormField,
};
use std::sync::Mutex;

struct Request<'a> {
    label: &'a str,
    role: &'static str,
    chinese: bool,
}

fn parse(words: &str) -> Option<Request<'_>> {
    if words.len() > 320
        || words.chars().any(char::is_control)
        || crate::nexa_mode::restrict_gestures(words)
        || control_session::sensitive_action(words, &json!({"action":"click"}))
    {
        return None;
    }
    let words = words.trim();
    let words = words.strip_suffix(['.', '。']).unwrap_or(words).trim_end();
    let (open, close) = [('"', '"'), ('“', '”'), ('「', '」')]
        .into_iter()
        .find(|(q, _)| words.contains(*q))?;
    let (prefix, rest) = words.split_once(open)?;
    let (label, suffix) = rest.split_once(close)?;
    if label.is_empty()
        || label.trim() != label
        || label.chars().count() > 64
        || !label.chars().any(char::is_alphanumeric)
        || !label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return None;
    }
    // Match the entire utterance. Do not normalize the literal control name.
    let prefix = prefix.trim().to_ascii_lowercase();
    let suffix = suffix.trim().to_ascii_lowercase();
    let (role, chinese) = if let Some(rest) = prefix
        .strip_prefix("please ")
        .unwrap_or(&prefix)
        .strip_prefix("click")
    {
        let role = match (rest, suffix.as_str()) {
            ("" | " the", "tab" | "tab once") | (" the tab", "" | "once") => "tab",
            ("" | " the", "list item" | "list item once") | (" the list item", "" | "once") => {
                "list_item"
            }
            _ => return None,
        };
        (role, false)
    } else {
        let prefix = prefix.strip_prefix('请').unwrap_or(&prefix);
        let rest = prefix
            .strip_prefix("点击")
            .or_else(|| prefix.strip_prefix("单击"))?
            .trim();
        let suffix = suffix.strip_suffix("一次").unwrap_or(&suffix).trim_end();
        let role = match (rest, suffix) {
            ("", "选项卡") | ("选项卡", "") => "tab",
            ("", "列表项") | ("列表项", "") => "list_item",
            _ => return None,
        };
        (role, true)
    };
    Some(Request {
        label,
        role,
        chinese,
    })
}

pub(crate) fn requested(words: &str) -> bool {
    parse(words).is_some()
}

pub(crate) fn reply(words: &str) -> String {
    if parse(words).is_some_and(|r| r.chinese) {
        "已确认该项已选中。"
    } else {
        "The item is selected."
    }
    .into()
}

#[derive(Default)]
enum Phase {
    Ready,
    Claimed(String),
    Confirmed(String, Value),
    #[default]
    Closed,
}

impl Phase {
    fn claim(&mut self, call: &str) -> bool {
        if matches!(std::mem::take(self), Self::Ready) && !call.is_empty() {
            *self = Self::Claimed(call.to_owned());
            return true;
        }
        false
    }

    fn confirm(&mut self, call: &str, proof: &Value) -> bool {
        if let Self::Claimed(id) = std::mem::take(self) {
            if id == call {
                *self = Self::Confirmed(id, proof.clone());
                return true;
            }
        }
        false
    }

    fn consume(&mut self, call: &str, proof: &Value) -> bool {
        matches!(std::mem::take(self), Self::Confirmed(id, p) if id == call && p == *proof)
    }
}

#[derive(Clone)]
pub(crate) struct BoundSelection {
    session: uuid::Uuid,
    source: u64,
    epoch: InputEpoch,
    deadline: Instant,
    receiver: (u64, u32, u64),
    point: (i32, i32),
    field: FormField,
    role: &'static str,
    args: Value,
    bind_ms: u64,
    phase: Arc<Mutex<Phase>>,
}

tokio::task_local! {
    pub(crate) static BOUND: Option<BoundSelection>;
}

pub(super) fn current() -> Option<BoundSelection> {
    BOUND.try_with(Clone::clone).ok().flatten()
}

fn full_view(camera: &Desktop, frame: u64) -> bool {
    camera.non_shell_foreground(frame)
        && camera.frame_metadata(frame).is_some_and(|m| {
            m["view"] == m["desktop"]
                && m["cropped"] == false
                && m["redacted"] == false
                && m["menuVisible"] == false
        })
}

pub(crate) async fn propose(
    camera: &Desktop,
    frame: u64,
    words: &str,
) -> Option<(Value, BoundSelection)> {
    let request = parse(words)?;
    let start = Instant::now();
    let epoch = physical_epoch();
    let deadline = camera.published_deadline(frame)?;
    let receiver = camera.inventory_foreground(frame)?;
    if !epoch.is_monitored() || start >= deadline || !full_view(camera, frame) {
        return None;
    }
    // Reuse the bounded foreground form probe. It rejects duplicate labels,
    // obscured, protected, already selected and multi-action items.
    let mut targets = camera
        .form_positions(frame, vec![(request.label.to_owned(), false)])
        .await?;
    let (field, (x, y)) = targets.pop()?;
    let args = json!({"action":"click","frame":frame,"x":x,"y":y});
    let point = camera.desktop_point(&args)?;
    let center = field.center();
    if !targets.is_empty()
        || field.selection_role()? != request.role
        || !fast_control::valid_proposal(&args)
        || center.0.abs_diff(point.0) > 3
        || center.1.abs_diff(point.1) > 3
        || camera.receiver(&args) != Some(receiver)
        || physical_epoch() != epoch
        || Instant::now() >= deadline
    {
        return None;
    }
    let bound = BoundSelection {
        session: camera.session_id,
        source: frame,
        epoch,
        deadline,
        receiver,
        point,
        field,
        role: request.role,
        args: args.clone(),
        bind_ms: start.elapsed().as_millis() as u64,
        phase: Arc::new(Mutex::new(Phase::Ready)),
    };
    Some((args, bound))
}

fn readback(source: u64, data: &Value) -> Option<u64> {
    let next = sequence::verified_readback(source, "select", data)?;
    (data["evidence"]["effectObserved"] == true
        && data["pointerDispatch"]["button"] == "left"
        && data["captureMs"].is_u64())
    .then_some(next)
}

impl BoundSelection {
    fn live(&self) -> bool {
        self.epoch.is_monitored()
            && physical_epoch() == self.epoch
            && Instant::now() < self.deadline
    }

    fn same_view(&self, camera: &Desktop, frame: u64) -> bool {
        self.session == camera.session_id
            && self.live()
            && full_view(camera, frame)
            && camera.inventory_foreground(frame) == Some(self.receiver)
    }

    pub(super) fn claim(
        &self,
        camera: &Desktop,
        ctx: &ToolExecutionContext<'_>,
        args: &Value,
    ) -> Option<FormField> {
        (self.phase.lock().ok()?.claim(ctx.call_id)
            && args == &self.args
            && !stopped(ctx)
            && self.same_view(camera, self.source)
            && camera.receiver(args) == Some(self.receiver)
            && camera.desktop_point(args) == Some(self.point))
        .then_some(self.field)
    }

    pub(super) async fn confirm(
        &self,
        camera: &Desktop,
        ctx: &ToolExecutionContext<'_>,
        pointer: Option<&Value>,
        result: &mut ToolResult,
    ) {
        if result.is_error || result.call_id != ctx.call_id || stopped(ctx) {
            return;
        }
        let (Some(artifacts), Some(pointer)) = (result.artifacts.as_mut(), pointer) else {
            return;
        };
        // run_single attaches this same dispatch after the camera gate closes.
        let mut data = artifacts["data"].clone();
        if !data.is_object() || !artifacts["toolOutput"]["data"].is_object() {
            return;
        }
        data["pointerDispatch"] = pointer.clone();
        let Some(next) = readback(self.source, &data) else {
            return;
        };
        let ready =
            || !stopped(ctx) && self.same_view(camera, next) && camera.pointer_drifted(self.point);
        let start = Instant::now();
        if !ready() || !camera.confirm_selection(self.field, self.deadline).await || !ready() {
            return;
        }
        let proof = json!({"check":"selection_matched","role":self.role,
            "sourceFrame":self.source,"frame":next,"beforeSelected":false,"afterSelected":true,
            "bindMs":self.bind_ms,"verifyMs":start.elapsed().as_millis() as u64});
        if self
            .phase
            .lock()
            .is_ok_and(|mut phase| phase.confirm(ctx.call_id, &proof))
        {
            artifacts["data"]["selectionReceipt"] = proof.clone();
            artifacts["toolOutput"]["data"]["selectionReceipt"] = proof;
        }
    }

    pub(crate) fn verified(&self, call_id: &str, args: &Value, artifacts: &Value) -> bool {
        let data = &artifacts["data"];
        let receipt = &data["selectionReceipt"];
        self.phase
            .lock()
            .is_ok_and(|mut p| p.consume(call_id, receipt))
            && &self.args == args
            && self.live()
            && readback(self.source, data).is_some_and(|frame| receipt["frame"] == frame)
            && artifacts["toolOutput"]["data"]["selectionReceipt"] == *receipt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_selection_is_a_complete_literal_single_click_request() {
        for (text, role, label) in [
            ("点击「日历」选项卡", "tab", "日历"),
            ("单击列表项「周一」", "list_item", "周一"),
            ("请点击“收件箱”选项卡一次。", "tab", "收件箱"),
            ("Click the \"Notes\" tab once.", "tab", "Notes"),
            (
                "Please click the \"Monday\" list item.",
                "list_item",
                "Monday",
            ),
            (
                "Click the list item \"Q4 Results\".",
                "list_item",
                "Q4 Results",
            ),
        ] {
            let request = parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!((request.role, request.label), (role, label));
            assert!(!reply(text).contains(label));
        }
        for text in [
            "点击日历选项卡",
            "点击「日历」",
            "点击「日历」按钮",
            "点击「支付」选项卡",
            "单击「周一」列表项，然后删除它",
            "只看，不要点击「日历」选项卡",
            "Click \"Notes\" tab?",
            "Click the \"Notes\" tab twice.",
            "Click the \"Notes\" tab, then \"Tasks\".",
            "Click the \"Delete\" tab.",
            "Click the \"Notes\" tab.\nGo on",
            "Click the \"Notes \" tab",
            "Don't click the \"Notes\" tab.",
            "Click the \"Notes\" link",
            "Double-click the \"Notes\" tab.",
        ] {
            assert!(!requested(text), "{text}");
        }
    }

    #[test]
    fn named_selection_proof_is_private_single_use_and_call_bound() {
        let proof = json!({"check":"selection_matched","frame":8});
        let mut phase = Phase::Ready;
        assert!(!phase.consume("click", &proof));
        assert!(!phase.claim("click"));
        let mut twice = Phase::Ready;
        assert!(twice.claim("click"));
        assert!(!twice.claim("click"));
        assert!(!twice.confirm("click", &proof));
        let mut wrong = Phase::Ready;
        assert!(wrong.claim("click"));
        assert!(!wrong.confirm("other", &proof));
        for (id, receipt, expected) in [
            ("click", proof.clone(), true),
            ("other", proof.clone(), false),
            (
                "click",
                json!({"check":"selection_matched","frame":9}),
                false,
            ),
        ] {
            let mut phase = Phase::Ready;
            assert!(phase.claim("click"));
            assert!(phase.confirm("click", &proof));
            assert_eq!(phase.consume(id, &receipt), expected);
            assert!(!phase.consume("click", &proof));
        }
    }

    #[test]
    fn named_selection_readback_needs_fresh_same_view_one_complete_click() {
        let good = json!({
            "frame":8, "sourceFrame":7, "baselineFrame":7, "captureMs":2,
            "status":"input_delivered", "sameView":true,"sameReceiver":true,
            "fullDesktop":true, "inputEpochMatched":true, "foregroundChanged":false,
            "focusChanged":true, "menuVisible":false, "menuChanged":false,
            "selectionChanged":false, "screenChanged":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false},
            "pointerDispatch":{"action":"click","button":"left","buttonDown":1,"buttonUp":1,
                "requestedDelivered":true,"incompleteBatch":false}
        });
        assert_eq!(readback(7, &good), Some(8));
        for (path, value) in [
            ("/frame", json!(7)),
            ("/sourceFrame", json!(6)),
            ("/baselineFrame", json!(6)),
            ("/captureMs", Value::Null),
            ("/sameReceiver", json!(false)),
            ("/sameView", json!(false)),
            ("/fullDesktop", json!(false)),
            ("/inputEpochMatched", json!(false)),
            ("/foregroundChanged", json!(true)),
            ("/focusChanged", Value::Null),
            ("/menuVisible", json!(true)),
            ("/menuChanged", json!(true)),
            ("/evidence/effectObserved", json!(false)),
            ("/evidence/uncertain", json!(true)),
            ("/pointerDispatch/button", json!("right")),
            ("/pointerDispatch/buttonDown", json!(2)),
            ("/pointerDispatch/buttonUp", json!(0)),
            ("/pointerDispatch/requestedDelivered", Value::Null),
            ("/pointerDispatch/incompleteBatch", json!(true)),
            ("/pointerDispatch", Value::Null),
        ] {
            let mut broken = good.clone();
            *broken.pointer_mut(path).unwrap() = value;
            broken["selectionChanged"] = json!(true);
            assert_eq!(readback(7, &broken), None, "{path}");
        }
    }
}
