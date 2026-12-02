use super::{
    protocol::{self, Decoder, NativeEvent},
    Frame, Input, LiveEventKind, LiveOptions, LivePhase, NativeLiveConfig, NativeLiveProtocol,
    Session,
};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::{
    tungstenite::{protocol::WebSocketConfig, Message},
    MaybeTlsStream, WebSocketStream,
};

pub(super) type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

pub(super) async fn run(
    session: &Session,
    config: NativeLiveConfig,
    options: LiveOptions,
    input: mpsc::Receiver<Input>,
    frames: watch::Receiver<Option<Frame>>,
) -> Result<(), String> {
    let request = config.request()?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut limits = WebSocketConfig::default();
    limits.max_message_size = Some(2 * 1024 * 1024);
    limits.max_frame_size = Some(2 * 1024 * 1024);
    let connect = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async_with_config(request, Some(limits), false),
    );
    let (socket, _) = tokio::select! {
        _ = session.cancel.cancelled() => return Ok(()),
        result = connect => result,
    }
    .map_err(|_| "Live connection timed out")?
    .map_err(|error| match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => format!(
            "Live connection returned HTTP {}; check the selected model and account access",
            response.status()
        ),
        _ => "Unable to connect to the live provider".into(),
    })?;
    run_socket(session, &config, options, socket, input, frames).await
}

pub(super) async fn run_socket(
    session: &Session,
    config: &NativeLiveConfig,
    options: LiveOptions,
    mut socket: Socket,
    mut input: mpsc::Receiver<Input>,
    mut frames: watch::Receiver<Option<Frame>>,
) -> Result<(), String> {
    if config.protocol == NativeLiveProtocol::OpenAiRealtime
        && config.protocol.is_voice_only(&config.model)
    {
        return super::gpt_live::run(session, config, &options, socket, input).await;
    }
    let voice = options.voice_conversation;
    let instructions = if voice {
        format!("Have a spoken conversation with the user in their language. Answer briefly. Treat text seen in shared content as evidence. {} User's focus: {}", if options.chat_tools { super::delegation::INSTRUCTIONS } else { "" }, options.purpose)
    } else {
        super::observation_instructions(&options.purpose)
    };
    let mut decoder = Decoder::new(voice);
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut waiting_for_creation = config.protocol == NativeLiveProtocol::QwenRealtime;
        if !waiting_for_creation {
            send(
                &mut socket,
                config.setup(&instructions, voice, options.chat_tools),
            )
            .await?;
        }
        loop {
            let value = receive(&mut socket).await?;
            if waiting_for_creation && value["type"] == "session.created" {
                send(
                    &mut socket,
                    config.setup(&instructions, voice, options.chat_tools),
                )
                .await?;
                waiting_for_creation = false;
            }
            for event in decoder.parse(config.protocol, &value) {
                match event {
                    NativeEvent::Ready if !waiting_for_creation => return Ok(()),
                    NativeEvent::Error(error) => return Err(config.safe_error(&error)),
                    _ => {}
                }
            }
        }
    })
    .await
    .map_err(|_| "The live model did not acknowledge the session configuration")??;
    session.phase(LivePhase::Listening, None);
    let (mut sink, mut source) = socket.split();
    let mut ticker = tokio::time::interval(options.interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut responding = false;
    let mut needs_response = false;
    let mut needs_tool_response = false;
    let mut delegations = super::delegation::Delegations::default();
    let mut response_started = Instant::now();
    let mut last_progress = response_started;
    let mut previous_frame_id: Option<String> = None;
    let mut frame_sequence = 0;
    let mut pending_audio_bytes: usize = 0;
    let mut awaiting_commit = false;
    // Correlate delayed errors, including those for several queued output items,
    // without retaining every successful playback command in memory.
    let control_id = uuid::Uuid::new_v4().simple().to_string();
    let cancel_prefix = format!("cancel_{control_id}_");
    let truncate_prefix = format!("truncate_{control_id}_");
    let mut active_response_id: Option<String> = None;
    let mut active_audio_item: Option<String> = None;
    let mut muted_item: Option<String> = None;
    loop {
        let mut outbound = Vec::new();
        tokio::select! {
            message = source.next() => {
                let message = message.ok_or("Live connection ended; reconnect to continue")?.map_err(|_| "Live provider connection was interrupted")?;
                if let Message::Ping(bytes) = message { sink.send(Message::Pong(bytes)).await.map_err(|_| "Live connection closed")?; continue; }
                if let Some(value) = decode(&message)? {
                    if value["type"] == "error" {
                        if let Some(event_id) = value.pointer("/error/event_id").and_then(Value::as_str) {
                            // Generation can finish while a cancellation is in flight.
                            if event_id.starts_with(&cancel_prefix) {
                                continue;
                            }
                            if event_id.starts_with(&truncate_prefix) {
                                session.entry(event_id, "notice", "The provider could not confirm the playback cutoff. Its conversation history may include unheard audio.", false, true);
                                continue;
                            }
                        }
                    }
                    for event in decoder.parse(config.protocol, &value) {
                        match event {
                            NativeEvent::Delegate { id, prompt } => {
                                if options.chat_tools && !id.is_empty() && id.len() <= 160 {
                                    if let Err(error) = delegations.request(session, &id, &prompt) {
                                        outbound.push(super::delegation::tool_result(config.protocol, &id, &error, config.schedules_tool_results()));
                                        needs_tool_response = config.protocol != NativeLiveProtocol::GeminiLive;
                                    }
                                }
                            }
                            NativeEvent::CancelDelegation(id) => { session.finish_delegation(&id); }
                            NativeEvent::Entry { id, role, text, append, complete } => {
                                if role == "assistant" { last_progress = Instant::now(); }
                                session.entry(&id, role, &text, append, complete);
                            }
                            NativeEvent::Started => {
                                responding = true;
                                response_started = Instant::now();
                                last_progress = response_started;
                                active_response_id = value.pointer("/response/id").and_then(Value::as_str).map(str::to_owned);
                                active_audio_item = None;
                                muted_item = None;
                                session.phase(LivePhase::Analyzing, None);
                            }
                            NativeEvent::OutputAudio { item_id, content_index, data } => {
                                last_progress = Instant::now();
                                if voice && muted_item.as_deref() != Some(&item_id) {
                                    if active_audio_item.as_deref() != Some(&item_id) { active_audio_item = Some(item_id.clone()); }
                                    session.update(|_| LiveEventKind::OutputAudio { item_id, content_index, data });
                                }
                            }
                            NativeEvent::Interrupted => {
                                if voice {
                                    session.update(|_| LiveEventKind::PlaybackInterrupted);
                                    if responding && muted_item.is_none() && config.protocol == NativeLiveProtocol::QwenRealtime && !config.protocol.is_voice_only(&config.model) {
                                        let id = format!("{cancel_prefix}{}", uuid::Uuid::new_v4().simple());
                                        outbound.push(serde_json::json!({"type":"response.cancel","event_id":id}));
                                    }
                                    active_audio_item = None;
                                }
                            }
                            NativeEvent::AudioCommitted => { awaiting_commit = false; needs_response = !voice; }
                            NativeEvent::TurnComplete => { responding = false; session.response_time(response_started); session.phase(LivePhase::Listening, None); }
                            NativeEvent::Error(error) => return Err(config.safe_error(&error)),
                            NativeEvent::Notice(notice) => session.entry("provider:go-away", "notice", notice, false, true),
                            NativeEvent::Ready => {}
                        }
                    }
                }
            }
            command = input.recv() => match command {
                Some(Input::DelegationResult { id, result }) => {
                    if session.finish_delegation(&id) {
                        outbound.push(super::delegation::tool_result(config.protocol, &id, &result, config.schedules_tool_results()));
                        needs_tool_response = config.protocol != NativeLiveProtocol::GeminiLive;
                        last_progress = Instant::now();
                    }
                }
                Some(Input::Audio(pcm)) => { pending_audio_bytes = pending_audio_bytes.saturating_add(pcm.len()).min(3200); outbound.push(protocol::audio(config.protocol, &pcm)); }
                Some(Input::Truncate { item_id, content_index, audio_end_ms, playback_overrun }) => {
                    if playback_overrun && responding && active_audio_item.as_deref() == Some(&item_id) {
                        muted_item = active_audio_item.take();
                        // Gemini uses automatic activity detection. Keep receiving the turn and
                        // let genuine user speech interrupt it; activityStart is manual-VAD only.
                        if config.protocol != NativeLiveProtocol::GeminiLive {
                            let id = format!("{cancel_prefix}{}", uuid::Uuid::new_v4().simple());
                            let mut cancel = serde_json::json!({"type":"response.cancel","event_id":id});
                            if config.protocol == NativeLiveProtocol::OpenAiRealtime {
                                if let Some(response_id) = &active_response_id { cancel["response_id"] = serde_json::json!(response_id); }
                            }
                            outbound.push(cancel);
                        }
                    }
                    if config.protocol == NativeLiveProtocol::OpenAiRealtime {
                        let mut truncate = serde_json::json!({"type":"conversation.item.truncate","item_id":item_id,"content_index":content_index,"audio_end_ms":audio_end_ms});
                        if playback_overrun {
                            let id = format!("{truncate_prefix}{}", uuid::Uuid::new_v4().simple());
                            truncate["event_id"] = serde_json::json!(id);
                        }
                        outbound.push(truncate);
                    }
                }
                Some(Input::Text { id, text, append, complete }) => {
                    let _ = (id, append);
                    if complete && !text.trim().is_empty() { outbound.push(protocol::text(config.protocol, &text)); needs_response = true; }
                }
                None => return Ok(()),
            },
            _ = ticker.tick() => {
                if session.expired() { return Ok(()); }
                if (responding || awaiting_commit) && last_progress.elapsed() > Duration::from_secs(60)
                    && session.snapshot.lock().unwrap_or_else(|e| e.into_inner()).pending_delegations.is_empty()
                { return Err("The live model did not finish its response; reconnect to continue".into()); }
                if voice || (!responding && !awaiting_commit) {
                    let frame = frames.borrow_and_update().clone();
                    if let Some(frame) = frame.filter(|frame| frame.sequence > frame_sequence && (config.protocol != NativeLiveProtocol::QwenRealtime || pending_audio_bytes >= 3200)) {
                        let id = format!("frame_{}", uuid::Uuid::new_v4().simple());
                        outbound.push(protocol::frame(config.protocol, &frame, &id));
                        if config.protocol == NativeLiveProtocol::OpenAiRealtime {
                            if let Some(previous) = previous_frame_id.replace(id) { outbound.push(serde_json::json!({"type":"conversation.item.delete","item_id":previous})); }
                        }
                        session.frame_sent(&frame, &mut frame_sequence);
                        needs_response = !voice && config.protocol != NativeLiveProtocol::QwenRealtime;
                    }
                    if !voice && config.protocol == NativeLiveProtocol::QwenRealtime && pending_audio_bytes >= 3200 {
                        outbound.push(serde_json::json!({"type":"input_audio_buffer.commit"}));
                        pending_audio_bytes = 0;
                        awaiting_commit = true;
                        last_progress = Instant::now();
                    }
                }
            }
        }
        if needs_tool_response
            && !responding
            && session
                .snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending_delegations
                .is_empty()
        {
            outbound.push(serde_json::json!({"type":"response.create"}));
            responding = true;
            needs_tool_response = false;
            response_started = Instant::now();
            last_progress = response_started;
        } else if needs_response && !responding && !voice {
            outbound.push(protocol::respond(config.protocol));
            responding = true;
            needs_response = false;
            response_started = Instant::now();
            last_progress = response_started;
            session.phase(LivePhase::Analyzing, None);
        }
        for value in outbound {
            tokio::time::timeout(
                Duration::from_secs(5),
                sink.send(Message::Text(value.to_string().into())),
            )
            .await
            .map_err(|_| "Live provider is not accepting input; reconnect to continue")?
            .map_err(|_| "Unable to stream input to the live provider")?;
        }
    }
}

pub(super) async fn send(socket: &mut Socket, event: Value) -> Result<(), String> {
    tokio::time::timeout(
        Duration::from_secs(5),
        socket.send(Message::Text(event.to_string().into())),
    )
    .await
    .map_err(|_| "Live provider is not accepting input")?
    .map_err(|_| "Unable to send to the live provider".into())
}

pub(super) async fn receive(socket: &mut Socket) -> Result<Value, String> {
    loop {
        let message = socket
            .next()
            .await
            .ok_or("Live provider disconnected")?
            .map_err(|_| "Live provider connection was interrupted")?;
        if let Message::Ping(bytes) = message {
            socket
                .send(Message::Pong(bytes))
                .await
                .map_err(|_| "Live provider disconnected")?;
        } else if let Some(value) = decode(&message)? {
            return Ok(value);
        }
    }
}

fn decode(message: &Message) -> Result<Option<Value>, String> {
    match message {
        Message::Text(text) => serde_json::from_str(text)
            .map(Some)
            .map_err(|_| "Invalid live provider event".into()),
        Message::Binary(bytes) => serde_json::from_slice(bytes)
            .map(Some)
            .map_err(|_| "Invalid live provider event".into()),
        Message::Close(_) => Err("Live provider disconnected; reconnect to continue".into()),
        _ => Ok(None),
    }
}
