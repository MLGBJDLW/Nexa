//! A local, single-use binding from a finalized caller entry to the first
//! navigation step. The model never receives this object or supplies its label.
use super::Floor;
use crate::tools::desktop_app_catalog::{literal_open, open_for_inspection};
use serde_json::{json, Value};
use std::cell::Cell;
use std::time::Instant;

pub struct SpokenOpening {
    call: String,
    utterance: blake3::Hash,
    words: blake3::Hash,
    frame: u64,
    started: Instant,
}

tokio::task_local! {
    // The desktop bridge takes this once before spawning the ledger job.
    pub(in crate::live_analysis) static OPENING: Cell<Option<SpokenOpening>>;
}

impl SpokenOpening {
    pub fn take(utterance: &str, call: &str, words: &str, args: &Value) -> Option<Self> {
        OPENING
            .try_with(Cell::take)
            .ok()
            .flatten()
            .filter(|ticket| {
                ticket.utterance == blake3::hash(utterance.as_bytes())
                    && ticket.validate(call, words, args).is_some()
            })
    }

    pub(crate) fn validate(&self, call: &str, words: &str, args: &Value) -> Option<u64> {
        (self.call == call
            && self.started.elapsed() < std::time::Duration::from_secs(15)
            && self.words == blake3::hash(words.as_bytes())
            && *args == json!({"action":"switch_app","frame":self.frame}))
        .then_some(self.frame)
    }
}

impl Floor {
    // This runs *after* authorization and before Sequence reserves a step.
    // Never upgrade a click, a look, or an operation after another gesture.
    pub(in crate::live_analysis) fn bind_opening(
        &self,
        call: &str,
        speech: Option<&(String, String)>,
        args: &mut Value,
    ) -> Option<SpokenOpening> {
        let (utterance, words) = speech?;
        if !self.consumed
            || self.superseded
            || !self.sequence.at_start()
            || (!self.typed && (!self.transcript_complete || self.gemini_preview()))
            || crate::nexa_mode::restrict_gestures(words)
            || crate::nexa_mode::hybrid::screen_only(words)
        {
            return None;
        }
        let frame = args["frame"].as_u64().filter(|n| *n > 0)?;
        let mut gesture = args.clone();
        if gesture
            .as_object_mut()?
            .remove("more")
            .is_some_and(|v| !v.is_boolean())
        {
            return None;
        }
        if gesture != json!({"action":"switch_app","frame":frame})
            && gesture != json!({"action":"press","key_sequence":"win","frame":frame})
        {
            return None;
        }
        let compound = open_for_inspection(words).is_some();
        if !compound && literal_open(words).is_none() {
            return None;
        }
        let started = self.started?;
        // Keep the complete original request. Only replace the first gesture.
        // A compound request must return to the caller's visual model.
        *args =
            json!({"action":"switch_app","frame":frame,"more":compound || args["more"] != false});
        Some(SpokenOpening {
            call: call.to_owned(),
            utterance: blake3::hash(utterance.as_bytes()),
            words: blake3::hash(words.as_bytes()),
            frame,
            started,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admitted(words: &str) -> (Floor, Option<(String, String)>, Value) {
        let mut floor = Floor::default();
        floor.start();
        floor.transcript_complete = true;
        let speech = Some(("input:1".to_string(), words.to_string()));
        let args = json!({"action":"switch_app","frame":7,"more":false});
        assert!(floor.authorize_action(speech.as_ref(), &args));
        (floor, speech, args)
    }

    #[test]
    fn spoken_opening_requires_final_first_navigation_and_resumes_inspection_once() {
        let (mut floor, mut speech, mut args) = admitted("打开微信看一下");
        floor.transcript_complete = false;
        assert!(floor
            .bind_opening("a", speech.as_ref(), &mut args)
            .is_none());
        floor.transcript_complete = true;
        for mut other in [
            json!({"action":"click","frame":7,"x":1,"y":2}),
            json!({"action":"press","frame":7,"key_sequence":"win+s"}),
            json!({"action":"look","view":"desktop","frame":7}),
            json!({"action":"switch_app","frame":7,"app":"微信"}),
        ] {
            assert!(floor
                .bind_opening("a", speech.as_ref(), &mut other)
                .is_none());
        }
        let ticket = floor.bind_opening("a", speech.as_ref(), &mut args).unwrap();
        let step = floor.sequence.begin("computer_use", &mut args, &mut speech);
        assert!(step.more);
        assert_eq!(ticket.validate("a", "打开微信看一下", &args), Some(7));
        let outcome = Ok(crate::live_analysis::control_session::REUSED.into());
        let view = crate::live_analysis::control_session::View {
            number: 8,
            jpeg: String::new(),
            changed: true,
        };
        assert!(floor.resume_after(&step, &outcome, &view));
        let mut retry = json!({"action":"switch_app","frame":8});
        assert!(!floor.sequence.accepts("computer_use", &retry));
        assert!(floor
            .bind_opening("b", speech.as_ref(), &mut retry)
            .is_none());
        assert!(floor.sequence.accepts(
            "computer_use",
            &json!({"action":"look","frame":8,"view":"desktop"})
        ));
    }

    #[test]
    fn spoken_opening_respects_user_selected_mouse_or_screen_route() {
        for request in [
            "只用鼠标打开微信",
            "打开微信看一下，只用鼠标",
            "Only use the mouse to open WeChat",
        ] {
            let mut floor = Floor::default();
            floor.typed();
            let speech = Some(("typed:user".to_string(), request.to_string()));
            for args in [
                json!({"action":"switch_app","frame":4}),
                json!({"action":"press","key_sequence":"win","frame":4}),
                json!({"action":"click","x":1,"y":2,"text":"demo","frame":4}),
            ] {
                assert!(
                    !floor.authorize_action(speech.as_ref(), &args),
                    "{request}: {args}"
                );
            }
            let mut click = json!({"action":"click","x":1,"y":2,"frame":4});
            assert!(floor.authorize_action(speech.as_ref(), &click), "{request}");
            assert!(floor
                .bind_opening("a", speech.as_ref(), &mut click)
                .is_none());
        }
    }

    #[test]
    fn spoken_opening_binds_exact_words_call_and_frame_and_rejects_synthetic_wire_actions() {
        let bind = || {
            let (floor, speech, mut args) = admitted("打开微信");
            floor.bind_opening("a", speech.as_ref(), &mut args).unwrap()
        };
        let args = json!({"action":"switch_app","frame":7});
        assert!(bind().validate("b", "打开微信", &args).is_none());
        assert!(bind().validate("a", "打开记事本", &args).is_none());
        assert!(bind()
            .validate("a", "打开微信", &json!({"action":"switch_app","frame":8}))
            .is_none());
        for protocol in [
            super::super::NativeLiveProtocol::OpenAiRealtime,
            super::super::NativeLiveProtocol::QwenRealtime,
            super::super::NativeLiveProtocol::GeminiLive,
        ] {
            assert!(super::super::canonical_args(
                protocol,
                json!({"action":"activate_installed","frame":7})
            )
            .is_none());
        }
    }
}
