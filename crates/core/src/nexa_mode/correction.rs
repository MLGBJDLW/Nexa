//! A microphone can interrupt an uncommitted model sample. At every other
//! boundary the host must revoke the turn, including during tool execution.
use crate::agent::CancellationToken;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// Only a single, explicitly amended destination in the current application.
/// Keep the original transcript for the actor. This predicate cannot authorize
/// a gesture or a new application, and always requires another observation.
pub fn named_target_correction(text: &str) -> bool {
    if text.len() > 120 || text.chars().any(char::is_control) {
        return false;
    }
    let text = text.trim().trim_end_matches(['。', '.', '！', '!']).trim();
    let text = text.to_ascii_lowercase();
    let text = text
        .strip_prefix("不对，")
        .or_else(|| text.strip_prefix("不對，"))
        .or_else(|| text.strip_prefix("no, "))
        .unwrap_or(&text);
    if let Some(target) = ["改点", "改點", "改为点击", "改為點擊", "改选", "改選"]
        .into_iter()
        .find_map(|verb| text.strip_prefix(verb))
    {
        return matches!(
            target.trim(),
            "设置"
                | "設定"
                | "設置"
                | "设置按钮"
                | "設定按鈕"
                | "設置按鈕"
                | "搜索框"
                | "搜尋框"
                | "搜索栏"
                | "搜尋欄"
                | "筛选器"
                | "篩選器"
                | "地址栏"
                | "網址列"
                | "地址欄"
        );
    }
    matches!(
        text,
        "click settings instead"
            | "click the settings button instead"
            | "click the search box instead"
            | "click the address bar instead"
            | "select the filter instead"
    )
}

#[derive(Clone, Debug, Default)]
pub struct VoiceCorrection(Arc<Mutex<Samples>>);

#[derive(Debug, Default)]
struct Samples {
    generation: u64,
    window: Option<Window>,
}

#[derive(Debug)]
struct Window {
    frame: u64,
    interrupt: oneshot::Sender<oneshot::Receiver<Resolution>>,
}

#[derive(Debug)]
enum Resolution {
    Correction(String),
    BackgroundSound,
}

pub struct PausedSample {
    pub frame: u64,
    reply: oneshot::Sender<Resolution>,
}

impl PausedSample {
    pub fn steer(self, text: &str) -> bool {
        let text = text.trim();
        !text.is_empty() && self.reply.send(Resolution::Correction(text.into())).is_ok()
    }

    /// Only after the host confirms a non-speech caption and revalidates
    /// the original target. A timeout, silence or unclear words cannot resume.
    pub fn background_sound(self) -> bool {
        self.reply.send(Resolution::BackgroundSound).is_ok()
    }
}

impl VoiceCorrection {
    pub fn pause(&self) -> Option<PausedSample> {
        let window = self.0.lock().ok()?.window.take()?;
        let (reply, receiver) = oneshot::channel();
        window.interrupt.send(receiver).ok()?;
        Some(PausedSample {
            frame: window.frame,
            reply,
        })
    }

    /// Closing the offer and accepting a pause race on the same oneshot.
    /// Hold even an already-ready proposal until the pause is resolved.
    pub(crate) async fn wait<T>(
        &self,
        frame: u64,
        cancel: &CancellationToken,
        progress: impl std::future::Future<Output = T>,
    ) -> Result<T, Option<String>> {
        let (interrupt, mut request) = oneshot::channel();
        let generation = {
            let mut state = self.0.lock().unwrap();
            state.generation = state.generation.wrapping_add(1);
            state.window = Some(Window { frame, interrupt });
            state.generation
        };
        // A late decoder or held proposal must neither resume a superseded
        // sample nor close the newer pause window, even on the same frame.
        let retire = || {
            let mut state = self.0.lock().unwrap();
            if state.generation != generation {
                return false;
            }
            state.window.take();
            !cancel.is_cancelled()
        };
        tokio::pin!(progress);
        loop {
            let mut held = None;
            let mut pending = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    request.close();
                    retire();
                    return Err(None);
                }
                signal = &mut request => match signal {
                    Ok(signal) => signal,
                    Err(_) => return Err(None),
                },
                result = &mut progress => {
                    // Serialize an already accepted interruption with a
                    // concurrently ready provider event.
                    request.close();
                    if !retire() { return Err(None); }
                    match request.try_recv() {
                        Ok(signal) => { held = Some(result); signal }
                        Err(_) => return Ok(result),
                    }
                }
            };
            // Listening may overlap the provider wait, never dispatch.
            // Buffer at most this one provider event. A confirmed edit or
            // stop discards it and late decoders cannot release another turn.
            let deadline = tokio::time::sleep(std::time::Duration::from_secs(15));
            tokio::pin!(deadline);
            let resolution = loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break None,
                    _ = &mut deadline => break None,
                    result = &mut pending => break result.ok(),
                    value = &mut progress, if held.is_none() => {held=Some(value);}
                }
            };
            match resolution {
                Some(Resolution::Correction(text)) => return Err(retire().then_some(text)),
                Some(Resolution::BackgroundSound) => {
                    if let Some(value) = held {
                        return if retire() { Ok(value) } else { Err(None) };
                    }
                    // The same network wait can span multiple sounds. The
                    // next real correction still needs a live pause window.
                    let (interrupt, next) = oneshot::channel();
                    let mut state = self.0.lock().unwrap();
                    if state.generation != generation || cancel.is_cancelled() {
                        return Err(None);
                    }
                    state.window = Some(Window { frame, interrupt });
                    request = next;
                }
                None => {
                    retire();
                    return Err(None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nexa_mode_listening_keeps_sampling_but_cannot_commit_before_resolution() {
        for correction in [false, true] {
            let voice = VoiceCorrection::default();
            let cancel = CancellationToken::new();
            let (send, decoded) = oneshot::channel();
            let ready = std::sync::atomic::AtomicBool::new(false);
            let event = voice.wait(80, &cancel, async {
                let value = decoded.await.unwrap();
                ready.store(true, std::sync::atomic::Ordering::SeqCst);
                value
            });
            tokio::pin!(event);
            assert!(futures::poll!(&mut event).is_pending());
            let paused = voice.pause().unwrap();
            assert!(futures::poll!(&mut event).is_pending());
            send.send("one provider event").unwrap();
            assert!(futures::poll!(&mut event).is_pending());
            assert!(ready.load(std::sync::atomic::Ordering::SeqCst));
            if correction {
                assert!(paused.steer("改成第二个"));
                assert_eq!(event.await, Err(Some("改成第二个".into())));
            } else {
                assert!(paused.background_sound());
                assert_eq!(event.await, Ok("one provider event"));
            }
        }
    }

    #[tokio::test]
    async fn nexa_mode_repeated_noise_does_not_disable_the_next_real_interruption() {
        let voice = VoiceCorrection::default();
        let cancel = CancellationToken::new();
        let (send, ready) = oneshot::channel::<()>();
        let event = voice.wait(33, &cancel, ready);
        tokio::pin!(event);
        assert!(futures::poll!(&mut event).is_pending());
        for _ in 0..8 {
            let pause = voice.pause().expect("listener should be armed");
            assert_eq!(pause.frame, 33);
            assert!(pause.background_sound());
            assert!(futures::poll!(&mut event).is_pending());
        }
        let last = voice.pause().unwrap();
        assert!(last.steer("换一个位置"));
        send.send(()).unwrap();
        assert!(matches!(event.await,Err(Some(text)) if text=="换一个位置"));
        assert!(voice.pause().is_none());
    }

    #[tokio::test]
    async fn nexa_mode_new_generation_retires_held_sound_and_corrections_on_same_frame() {
        for noise in [true, false] {
            let correction = VoiceCorrection::default();
            let cancel = CancellationToken::new();
            let old = correction
                .wait(7, &cancel, async {
                    let paused = correction.pause().unwrap();
                    let newer = correction.wait(7, &cancel, std::future::pending::<()>());
                    tokio::pin!(newer);
                    assert!(futures::poll!(&mut newer).is_pending());
                    if noise {
                        assert!(paused.background_sound());
                    } else {
                        assert!(paused.steer("改点搜索框"));
                    }
                    "stale"
                })
                .await;
            assert!(matches!(old, Err(None)));
        }
    }

    #[tokio::test]
    async fn nexa_mode_pause_discards_ready_proposal_and_is_single_use() {
        let correction = VoiceCorrection::default();
        let cancel = CancellationToken::new();
        assert!(correction.pause().is_none());
        let result = correction
            .wait(17, &cancel, async {
                let paused = correction.pause().unwrap();
                assert_eq!(paused.frame, 17);
                assert!(correction.pause().is_none());
                assert!(paused.steer("改成周五"));
                "obsolete action"
            })
            .await;
        assert_eq!(result.unwrap_err().unwrap(), "改成周五");
        assert_eq!(
            correction.wait(18, &cancel, async { 42 }).await.unwrap(),
            42
        );
        assert!(correction.pause().is_none());
    }

    #[tokio::test]
    async fn nexa_mode_confirmed_noise_continues_the_same_model_wait_once() {
        for ready in [true, false] {
            let correction = VoiceCorrection::default();
            let cancel = CancellationToken::new();
            let mut starts = 0;
            let result = correction
                .wait(12, &cancel, async {
                    starts += 1;
                    let paused = correction.pause().unwrap();
                    assert!(paused.background_sound());
                    if !ready {
                        tokio::task::yield_now().await;
                    }
                    55
                })
                .await;
            assert_eq!(result.unwrap(), 55);
            assert_eq!(starts, 1);
        }
    }

    #[tokio::test]
    async fn nexa_mode_stop_wins_before_and_during_a_ready_model_sample() {
        for early in [true, false] {
            let correction = VoiceCorrection::default();
            let cancel = CancellationToken::new();
            if early {
                cancel.cancel();
            }
            let result = correction
                .wait(22, &cancel, async {
                    assert!(!early);
                    cancel.cancel();
                    "obsolete"
                })
                .await;
            assert!(matches!(result, Err(None)));
            assert!(correction.pause().is_none());
        }
    }

    #[tokio::test]
    async fn nexa_mode_empty_correction_cannot_resume_or_replace_the_task() {
        let correction = VoiceCorrection::default();
        let cancel = CancellationToken::new();
        let result = correction
            .wait(9, &cancel, async {
                assert!(!correction.pause().unwrap().steer(" \t\n"));
                "obsolete"
            })
            .await;
        assert!(matches!(result, Err(None)));
    }

    #[tokio::test]
    async fn nexa_mode_pause_cannot_resume_on_stop_or_lost_transcript() {
        for stop in [false, true] {
            let correction = VoiceCorrection::default();
            let cancel = CancellationToken::new();
            let mut held = None;
            let result = correction
                .wait(12, &cancel, async {
                    let paused = correction.pause().unwrap();
                    if stop {
                        held = Some(paused);
                        cancel.cancel();
                    }
                })
                .await;
            assert!(matches!(result, Err(None)));
            if let Some(late) = held {
                assert!(!late.steer("改成周五"));
            }
        }
    }
}
