//! Opt-in Qwen Omni trial. Run scripts/test-nexa-omni.ps1 on Windows.
//! One live session, synthetic audio and numbered images, no desktop executor.

use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::{live_analysis::*, llm::ToolDefinition};
use serde_json::Value;
use std::{
    env, fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const OWNER: &str = "synthetic-omni";
const FIRST: u64 = 200;
const PACKET: usize = 1280; // 40 ms of mono PCM16 at 16 kHz

// Frame before speech and exact inputs expected from the production controller.
// The read-only question leaves Notes active for the following two-step task.
const CASES: [(u64, &[&str]); 9] = [
    (200, &["open_app"]),
    (201, &["ctrl+w"]),
    (202, &["ctrl+shift+t"]),
    (203, &["ctrl+tab"]),
    (204, &["ctrl+shift+tab"]),
    (205, &["ctrl+t"]),
    (206, &["ctrl+w"]),
    (207, &[]),
    (207, &["ctrl+t", "ctrl+shift+tab"]),
];

#[derive(Default)]
struct Trial {
    frame: u64,
    expected: &'static [&'static str],
    inputs: Vec<String>,
    answer: String,
    changed: bool,
    rejected: bool,
}

impl Trial {
    fn tasks_answer(&self) -> bool {
        self.answer
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("tasks"))
    }

    fn passed(&self) -> bool {
        !self.rejected
            && self.inputs.as_slice() == self.expected
            && (!self.expected.is_empty() || self.tasks_answer())
    }
}

struct Host {
    images: Vec<String>,
    trial: Mutex<Trial>,
}

#[async_trait::async_trait]
impl LiveToolBridge for Host {
    fn fast_control(&self) -> bool {
        true
    }
    fn allows_desktop_open(&self) -> bool {
        true
    }
    fn definitions(&self) -> Vec<ToolDefinition> {
        vec![fast_control::definition()]
    }
    fn fast_answer(&self, text: &str) {
        self.trial.lock().unwrap().answer = text.to_owned();
    }

    async fn execute(&self, _: &str, name: &str, args: Value) -> Result<String, String> {
        let mut trial = self.trial.lock().unwrap();
        let action = args["action"].as_str().unwrap_or("invalid");
        trial.changed = false;
        if name == "computer_use" && action == "look" {
            return Ok(control_session::INSPECTED.into());
        }
        let op = match action {
            "press" => args["key_sequence"].as_str().unwrap_or("invalid"),
            "open_app" if !matches!(args["app"].as_str(), Some("browser" | "default browser")) => {
                "wrong_app"
            }
            other => other,
        };
        let expected = trial.expected.get(trial.inputs.len()).copied();
        trial.inputs.push(op.to_owned());
        if name != "computer_use"
            || expected != Some(op)
            || (action != "open_app" && args["frame"].as_u64() != Some(trial.frame))
        {
            trial.rejected = true;
            return Err("Unexpected simulated input. Stop.".into());
        }
        trial.frame += 1;
        trial.changed = true;
        Ok(if action == "open_app" {
            control_session::OPENED
        } else {
            "delivered"
        }
        .into())
    }

    async fn next_control_view(&self) -> Option<control_session::View> {
        let trial = self.trial.lock().unwrap();
        Some(control_session::View {
            number: trial.frame,
            jpeg: self.images.get((trial.frame - FIRST) as usize)?.clone(),
            changed: trial.changed,
        })
    }
}

fn configured() -> Result<NativeLiveConfig, String> {
    let protocol = NativeLiveProtocol::QwenRealtime;
    let base = env::var("NEXA_QWEN_LIVE_TEST_BASE")
        .unwrap_or_else(|_| "https://dashscope.aliyuncs.com/compatible-mode/v1".into());
    let base_url = protocol.connection_endpoint(Some(&base), None)?;
    let api_key = env::var("NEXA_QWEN_LIVE_TEST_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .ok_or("Set NEXA_QWEN_LIVE_TEST_KEY to opt in")?;
    Ok(NativeLiveConfig {
        protocol,
        base_url,
        api_key,
        model: protocol.default_model_for_connection(Some(&base)).into(),
    })
}

async fn run(
    manager: &LiveSessionManager,
    id: &str,
    host: &Host,
    audio: Vec<Vec<u8>>,
) -> Result<(), String> {
    let connected = Instant::now();
    loop {
        let phase = manager.input_state(OWNER, id)?.1;
        if phase == LivePhase::Listening {
            break;
        }
        if phase.is_terminal() || connected.elapsed() >= Duration::from_secs(20) {
            return Err("Omni session did not start".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut failures = 0;
    for (index, ((frame, expected), pcm)) in CASES.into_iter().zip(audio).enumerate() {
        let transcripts = |s: &LiveSnapshot| {
            s.entries
                .iter()
                .filter(|e| e.role == "user" && e.complete)
                .count()
        };
        let before = transcripts(&manager.snapshot(OWNER, id)?);
        *host.trial.lock().unwrap() = Trial {
            frame,
            expected,
            ..Trial::default()
        };
        manager.desktop_frame(OWNER, id, frame, &host.images[(frame - FIRST) as usize])?;
        let began = Instant::now();
        let mut clock = tokio::time::interval(Duration::from_millis(40));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        for packet in pcm.chunks_exact(PACKET) {
            clock.tick().await;
            manager.audio(OWNER, id, packet.to_vec())?;
        }
        // Do not count an empty action log as a successful negative query.
        // Require a new final transcript, a completed response and a quiet tail.
        let mut quiet = 0;
        for _ in 0..225 {
            clock.tick().await;
            manager.audio(OWNER, id, vec![0; PACKET])?;
            let snapshot = manager.snapshot(OWNER, id)?;
            if snapshot.phase.is_terminal() {
                return Err("Omni session ended early".into());
            }
            let trial = host.trial.lock().unwrap();
            if snapshot.phase == LivePhase::Listening
                && transcripts(&snapshot) > before
                && (trial.passed() || trial.rejected)
            {
                quiet += 1;
                if quiet >= 15 {
                    break;
                }
            } else {
                quiet = 0;
            }
        }
        let trial = host.trial.lock().unwrap();
        let passed = quiet >= 15 && trial.passed();
        if !passed {
            failures += 1;
        }
        println!(
            "case {} {}  expected {:?}  observed {:?}  {:?}",
            index + 1,
            if passed { "OK" } else { "MISS" },
            expected,
            trial.inputs,
            began.elapsed()
        );
        if expected.is_empty() {
            println!(
                "  no inputs = {}, answer contains Tasks = {}",
                trial.inputs.is_empty(),
                trial.tasks_answer()
            );
        }
    }
    if failures == 0 {
        Ok(())
    } else {
        Err(format!("{failures} of {} trials failed", CASES.len()))
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    if !cfg!(windows) {
        return Err("The speech fixtures require Windows".into());
    }
    let token = env::args()
        .nth(1)
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Run scripts/test-nexa-omni.ps1 to generate a trial")?;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("nexa-omni-{token}"));
    let read = |file: String| -> Result<Vec<u8>, String> {
        let path = dir.join(file);
        if dir.is_symlink() || path.is_symlink() || !path.is_file() {
            return Err("Invalid trial fixture".into());
        }
        fs::read(path).map_err(|_| "Could not read trial fixture".into())
    };
    // Preload fixed names before connecting. Provider output never selects a path.
    let mut images = Vec::new();
    for n in FIRST..=209 {
        images.push(STANDARD.encode(read(format!("{n}.jpg"))?));
    }
    let mut audio = Vec::new();
    for n in 1..=CASES.len() {
        let mut pcm = vec![0; 5 * PACKET];
        pcm.extend(read(format!("{n}.pcm"))?);
        pcm.resize(pcm.len().div_ceil(PACKET) * PACKET, 0);
        audio.push(pcm);
    }
    let host = Arc::new(Host {
        images,
        trial: Mutex::default(),
    });
    let manager = LiveSessionManager::default();
    let session = manager.start(
        OWNER,
        LiveRoute::Native(configured()?),
        fast_control::options(host.clone()),
    )?;
    let result = run(&manager, &session.id, &host, audio).await;
    let stopped = manager.stop(OWNER, &session.id).await;
    result?;
    stopped.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_trial_requires_both_the_answer_and_no_input() {
        let mut question = Trial::default();
        assert!(!question.passed());
        question.answer = "第二个标签页是 Tasks。".into();
        assert!(question.passed());
        question.inputs.push("ctrl+w".into());
        assert!(!question.passed());
    }

    #[test]
    fn partial_or_repeated_input_never_passes_a_two_step_trial() {
        let mut trial = Trial {
            expected: CASES[8].1,
            ..Trial::default()
        };
        trial.inputs.push("ctrl+t".into());
        assert!(!trial.passed());
        trial.inputs.push("ctrl+shift+tab".into());
        assert!(trial.passed());
        trial.inputs.push("ctrl+shift+tab".into());
        assert!(!trial.passed());
    }
}
