//! Compile a small, same-target batch into a single audited gesture.
//! No free-form macro or held OS state can survive a tool call.
use serde_json::{json, Value};

const INVALID: &str = "Use one same-frame sequence: click → type [→ enter for search], move → click at that point, or hold → drag → release. No independent inputs.";

pub(crate) fn compile(args: &mut Value) -> Result<(), &'static str> {
    if args["action"] != "sequence" {
        return Ok(());
    }
    let wrapper = args.as_object().ok_or(INVALID)?;
    if !wrapper.keys().all(|k| {
        matches!(
            k.as_str(),
            "frame" | "action" | "commands" | "more" | "confirm_ms" | "wait_for_previous"
        )
    }) {
        return Err(INVALID);
    }
    let frame = args["frame"].as_u64().ok_or(INVALID)?;
    let commands = args["commands"].as_array().ok_or(INVALID)?;
    let keys = |v: &Value, names: &[&str]| {
        v.as_object()
            .is_some_and(|o| o.keys().all(|k| names.contains(&k.as_str())))
    };
    let mut out = match commands.as_slice() {
        [first, second, rest @ ..]
            if first["action"] == "click"
                && second["action"] == "type"
                && keys(first, &["action", "x", "y"])
                && keys(second, &["action", "text", "intent"]) =>
        {
            let mut v = first.clone();
            v["text"] = second["text"].clone();
            if let Some(intent) = second.get("intent") {
                v["intent"] = intent.clone();
            }
            match rest {
                [] => (),
                [last]
                    if *last == json!({"action":"press","key_sequence":"enter"})
                        && v.get("intent").is_none() =>
                {
                    v["submit"] = json!(true)
                }
                _ => return Err(INVALID),
            }
            v
        }
        [a, b]
            if a["action"] == "move"
                && keys(a, &["action", "x", "y", "wait_ms"])
                && *b == json!({"action":"click"}) =>
        {
            json!({"action":"click","x":a["x"],"y":a["y"],"hover_ms":a.get("wait_ms").cloned().unwrap_or(json!(100))})
        }
        [hold, drag, release]
            if hold["action"] == "hold"
                && drag["action"] == "drag"
                && keys(hold, &["action", "key", "duration_ms"])
                && keys(release, &["action", "key"])
                && keys(drag, &["action", "x", "y", "to_x", "to_y", "waypoints"])
                && release["action"] == "release"
                && hold["key"] == release["key"] =>
        {
            let mut v = drag.clone();
            match hold["key"].as_str() {
                Some("left") => {
                    v["hold_ms"] = hold.get("duration_ms").cloned().unwrap_or(json!(80))
                }
                Some(key @ ("shift" | "ctrl" | "alt")) if hold.get("duration_ms").is_none() => {
                    v["modifiers"] = json!([key])
                }
                _ => return Err(INVALID),
            }
            v
        }
        _ => return Err(INVALID),
    };
    out["frame"] = json!(frame);
    for key in ["more", "confirm_ms"] {
        if let Some(v) = args.get(key) {
            out[key] = v.clone();
        }
    }
    if !super::fast_control::valid_proposal(&out) {
        return Err(INVALID);
    }
    if let Some(wait) = args.get("wait_for_previous") {
        if !wait.is_boolean() {
            return Err(INVALID);
        }
        out["wait_for_previous"] = wait.clone();
    }
    *args = out;
    Ok(())
}

#[test]
fn fast_batch_only_compiles_balanced_combinations() {
    let make = |cmd: Value| json!({"action":"sequence","frame":5,"commands":cmd});
    let click = json!({"action":"click","x":90,"y":170});
    let edit = json!({"action":"type","text":"query"});
    let enter = json!({"action":"press","key_sequence":"enter"});
    let mut query = make(json!([click, edit, enter]));
    compile(&mut query).unwrap();
    assert_eq!(
        query,
        json!({"action":"click","x":90,"y":170,"frame":5,"text":"query","submit":true})
    );
    let drag = json!({"action":"drag","x":3,"y":300,"to_x":750,"to_y":400,"waypoints":[[350,440]]});
    let mut hold =
        make(json!([{"action":"hold","key":"left"},drag,{"action":"release","key":"left"}]));
    compile(&mut hold).unwrap();
    assert_eq!(hold["hold_ms"], 80);
    for bad in [
        json!([click, click]),
        json!([click, edit, enter, enter]),
        json!([click,{"action":"type","text":"hello","intent":"draft"},enter]),
        json!([{"action":"hold","key":"left"},drag,{"action":"release","key":"alt"}]),
        json!([{"action":"hold","key":"shift"},drag]),
    ] {
        assert!(compile(&mut make(bad)).is_err());
    }
}
