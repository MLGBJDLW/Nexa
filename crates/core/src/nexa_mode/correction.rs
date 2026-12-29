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
        let mut held = None;
        let pending = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                request.close();
                retire();
                return Err(None);
            }
            pending = &mut request => pending.ok(),
            result = &mut progress => {
                request.close();
                if !retire() {
                    return Err(None);
                }
                match request.try_recv() {
                    Ok(pending) => {
                        held = Some(result);
                        Some(pending)
                    }
                    Err(_) => return Ok(result),
                }
            }
        };
        let Some(pending) = pending else {
            return Err(None);
        };
        let resolution = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(None),
            result = tokio::time::timeout(std::time::Duration::from_secs(15), pending) =>
                result.ok().and_then(Result::ok),
        };
        let result = match resolution {
            Some(Resolution::Correction(text)) => Err(Some(text)),
            Some(Resolution::BackgroundSound) => match held {
                Some(value) => Ok(value),
                None => tokio::select! {
                    biased;
                    _ = cancel.cancelled() => Err(None),
                    value = &mut progress => Ok(value),
                },
            },
            None => Err(None),
        };
        if retire() {
            result
        } else {
            Err(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
