use super::{
    meeting::{self, Skill},
    Frame, Input, LiveOptions, LivePhase, LiveSnapshot, Session,
};
use crate::llm::{CompletionRequest, ContentPart, LlmProvider, Message, ProviderStreamEvent, Role};
use futures::StreamExt;
use std::{
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};

pub(super) async fn run(
    session: &Session,
    provider: Arc<dyn LlmProvider>,
    mut request: CompletionRequest,
    options: LiveOptions,
    mut input: mpsc::Receiver<Input>,
    mut frames: watch::Receiver<Option<Frame>>,
) -> Result<(), String> {
    super::host::prepare_live_request(&mut request);
    request.messages.clear();
    let mut ticker = tokio::time::interval(if options.meeting.is_some() {
        Duration::from_secs(1)
    } else {
        options.interval
    });
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut frame_sequence = 0;
    let mut transcript_revision = 0;
    let mut last_observation = String::new();
    let mut processed = std::collections::HashMap::<String, String>::new();
    let mut previous_task = None;
    let mut retry_at = Instant::now();
    let mut backoff = 2;
    let mut pending = false;
    let mut typed = None;
    session.phase(LivePhase::Listening, None);
    loop {
        // ASR can publish its last final immediately before stop. Run the
        // remaining translation batches now, within the host's close deadline.
        // Keep any in-flight request and its streamed rows instead of restarting it.
        let stopping = tokio::select! {
            biased;
            _ = session.cancel.cancelled() => true,
            _ = std::future::ready(()), if typed.is_some() => false,
            Some(Input::Typed(turn)) = input.recv(), if options.meeting.is_none() => {
                typed = Some(turn);
                false
            }
            _ = super::observation_tick(&mut ticker, &mut frames, frame_sequence == 0 && options.meeting.is_none()) => false,
        };
        if stopping && !session.drains_on_stop() {
            return Ok(());
        }
        if session.expired() {
            return Ok(());
        }
        let typed_request = typed
            .take()
            .filter(|turn| !turn.accepted.is_closed())
            .map(|turn| {
                let request = (turn.id.clone(), turn.text.clone());
                turn.commit(session);
                ticker.reset();
                request
            });
        let frame = frames.borrow_and_update().clone();
        let frame_changed = !stopping
            && frame
                .as_ref()
                .is_some_and(|frame| frame.sequence > frame_sequence);
        let current_revision = session.transcript_revision.load(Ordering::Acquire);
        if !pending && !frame_changed && current_revision == transcript_revision {
            if stopping {
                return Ok(());
            }
            continue;
        }
        if options.meeting.is_some() {
            // A new task must not inherit the 30s minutes cadence or another language's context.
            // Avoid cloning the rolling transcript on each tick while a request is throttled.
            let task = session
                .snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .meeting
                .as_ref()
                .map(|m| (m.skill, m.language.clone()));
            if previous_task != task {
                last_observation.clear();
                if task
                    .as_ref()
                    .is_some_and(|(skill, _)| *skill != Skill::Translate)
                {
                    processed.clear();
                }
                previous_task = task;
                retry_at = Instant::now();
                backoff = 2;
            }
        }
        if !stopping && Instant::now() < retry_at {
            continue;
        }
        let snapshot = session.snapshot();
        if let Some(settings) = &snapshot.meeting {
            // Do not grow the comparison set beyond the rolling transcript.
            let visible: std::collections::HashSet<_> = snapshot
                .entries
                .iter()
                .map(|entry| entry.id.as_str())
                .collect();
            processed.retain(|id, _| visible.contains(id.as_str()));
            let (batch, more) = stable_delta(&snapshot, &processed);
            pending = more;
            transcript_revision = current_revision;
            if batch.is_empty() && !frame_changed {
                if stopping {
                    return Ok(());
                }
                continue;
            }
            let speech = batch
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let mut user = Message::text(
                Role::User,
                format!(
                    "Previous notes for reference only:\n{}\nNew or corrected evidence:\n{}",
                    if settings.skill == Skill::Translate {
                        ""
                    } else {
                        &last_observation
                    },
                    speech
                ),
            );
            if let Some(frame) = frame.filter(|_| frame_changed) {
                user.parts.push(ContentPart::Image {
                    media_type: frame.mime_type.clone(),
                    data: frame.data.clone(),
                });
                session.frame_sent(&frame, &mut frame_sequence);
            }
            request.messages = vec![
                Message::text(Role::System, settings.live_instructions(&options.purpose)),
                user,
            ];
            match observe(session, provider.as_ref(), &request, settings.rolling()).await {
                Ok(output) => {
                    if settings.rolling() && !session.publish_result(settings, &output) {
                        // An edit raced generation. Retry corrected evidence, but
                        // don't replay old speech as new translation turns.
                        if session
                            .snapshot()
                            .meeting
                            .is_some_and(|m| m.skill == Skill::Translate)
                        {
                            processed.extend(batch);
                        }
                        pending = true;
                        session.phase(LivePhase::Listening, None);
                        continue;
                    }
                    processed.extend(batch);
                    last_observation = output;
                    backoff = 2;
                    let seconds = match settings.skill {
                        Skill::Translate => 1,
                        Skill::Minutes => 30,
                        Skill::Actions | Skill::Questions => 10,
                    };
                    retry_at = Instant::now() + Duration::from_secs(if more { 1 } else { seconds });
                }
                Err(_) if stopping => {
                    session.incomplete_translation();
                    return Ok(());
                }
                Err(_) => {
                    // A failed analysis must never terminate a healthy microphone or ASR socket.
                    session.entry("meeting-analysis-error", "notice", "Meeting analysis interrupted. Captions are still active. Retrying with backoff.", false, true);
                    pending = true;
                    retry_at = Instant::now() + Duration::from_secs(backoff);
                    backoff = (backoff * 2).min(60);
                }
            }
            session.phase(LivePhase::Listening, None);
            continue;
        }
        transcript_revision = current_revision;
        let mut recent_inputs = snapshot
            .entries
            .iter()
            .rev()
            .filter(|entry| {
                entry.role == "user" && typed_request.as_ref().is_none_or(|(id, _)| entry.id != *id)
            })
            .take(6)
            .map(|entry| entry.text.as_str())
            .collect::<Vec<_>>();
        recent_inputs.reverse();
        // Keep the user's new instruction intact. Omit oldest context first
        // when a transcript is long, without replaying old directions as new.
        let history = recent_inputs.join("\n");
        let budget = super::MAX_ENTRY_CHARS.saturating_sub(
            typed_request
                .as_ref()
                .map_or(0, |(_, text)| text.chars().count()),
        );
        let start = history
            .char_indices()
            .rev()
            .nth(budget)
            .map_or(0, |(index, c)| index + c.len_utf8());
        let instruction = typed_request.as_ref().map_or(
            "Describe only the useful changes visible or audible now.",
            |(_, text)| text.as_str(),
        );
        let mut user = Message::text(Role::User, format!("Recent user context (speech may be incomplete):\n{}\nPrevious observation:\n{}\nCurrent request:\n{instruction}", &history[start..], last_observation));
        if let Some(frame) = frame {
            user.parts.push(ContentPart::Image {
                media_type: frame.mime_type.clone(),
                data: frame.data.clone(),
            });
            if frame_changed {
                session.frame_sent(&frame, &mut frame_sequence);
            }
        }
        request.messages = vec![
            Message::text(
                Role::System,
                super::observation_instructions(&options.purpose),
            ),
            user,
        ];
        let output = tokio::select! {
            biased;
            _ = session.cancel.cancelled() => return Ok(()),
            Some(Input::Typed(turn)) = input.recv() => {
                // Dropping the superseded stream stops its output immediately,
                // without restarting the microphone, ASR or frame capture.
                typed = Some(turn);
                continue;
            }
            result = observe(session, provider.as_ref(), &request, false) => result?,
        };
        last_observation = output;
        session.phase(LivePhase::Listening, None);
    }
}

type Batch = Vec<(String, String)>;
fn stable_delta(
    snapshot: &LiveSnapshot,
    processed: &std::collections::HashMap<String, String>,
) -> (Batch, bool) {
    let mut batch = Vec::new();
    let mut size = 0;
    for entry in snapshot
        .entries
        .iter()
        .filter(|e| e.role == "user" && e.complete && !e.text.trim().is_empty())
    {
        let text = format!(
            "[{:02}:{:02}] {}",
            entry.at_ms / 60_000,
            entry.at_ms / 1_000 % 60,
            meeting::evidence_text(snapshot, entry)
        );
        if processed.get(&entry.id) == Some(&text) {
            continue;
        }
        size += text.len();
        if size > 24_000 && !batch.is_empty() {
            return (batch, true);
        }
        batch.push((entry.id.clone(), text));
    }
    (batch, false)
}

async fn observe(
    session: &Session,
    provider: &dyn LlmProvider,
    request: &CompletionRequest,
    rolling: bool,
) -> Result<String, String> {
    let turn = uuid::Uuid::new_v4();
    let mut id = format!("observation:{turn}");
    let started = Instant::now();
    session.phase(LivePhase::Analyzing, None);
    let mut stream = tokio::time::timeout(Duration::from_secs(20), provider.stream_events(request))
        .await
        .map_err(|_| "Live observation could not connect to the model")?
        .map_err(|error| error.to_string())?;
    // Keep only the context for the next request. The session owns the text
    // and journals each row, even when one model delta spans several rows.
    let mut context = String::new();
    let mut written = 0usize;
    let mut has_text = false;
    let mut completed = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let event = tokio::time::timeout_at(deadline, stream.next())
            .await
            .map_err(|_| "Live observation stopped receiving model output")?;
        let Some(event) = event else {
            break;
        };
        match event {
            ProviderStreamEvent::Chunk { chunk } => {
                let mut delta = chunk.delta.as_str();
                has_text |= !delta.trim().is_empty();
                if rolling {
                    // Do not replace a good document with partial output. Publish
                    // once per turn instead of cloning the text on every token.
                    written += delta.chars().count();
                    if written > super::MAX_ENTRY_CHARS {
                        return Err("Meeting notes exceeded the response budget".into());
                    }
                    context.push_str(delta);
                    delta = "";
                }
                while !delta.is_empty() {
                    let used = written % super::MAX_ENTRY_CHARS;
                    if written > 0 && used == 0 {
                        session.entry(&id, "assistant", "", true, true);
                        id = format!("observation:{turn}:{written}");
                    }
                    let end = delta
                        .char_indices()
                        .nth(super::MAX_ENTRY_CHARS - used)
                        .map_or(delta.len(), |(byte, _)| byte);
                    let (part, rest) = delta.split_at(end);
                    context.extend(part.chars().take(2_000usize.saturating_sub(written)));
                    session.entry(&id, "assistant", part, true, false);
                    written += part.chars().count();
                    delta = rest;
                }
                if let Some(reason) = chunk.finish_reason {
                    completed = reason == crate::llm::FinishReason::Stop;
                }
            }
            ProviderStreamEvent::RecoverableError { message, .. }
            | ProviderStreamEvent::Cancelled { message } => return Err(message),
            ProviderStreamEvent::TerminalError { failure } => {
                return Err(format!("Live observation failed: {failure:?}"))
            }
            ProviderStreamEvent::HostedTool { .. } => {
                return Err("Live observation cannot execute tools".into())
            }
            ProviderStreamEvent::ReplayState { .. } => {}
        }
    }
    if !rolling {
        session.entry(&id, "assistant", "", true, completed);
    }
    session.response_time(started);
    if (!completed || !has_text) && (rolling || session.snapshot().meeting.is_some()) {
        return Err("Incomplete meeting analysis".into());
    }
    Ok(context)
}
