//! OpenRouter Realtime alpha. The authenticated URL chooses the upstream
//! model. Provider-native GPT-Live and the shared GA events are separate.
use super::{protocol, Frame, LiveOptions, NativeLiveConfig, NativeLiveProtocol};
use serde_json::{json, Value};

const ROUTER: NativeLiveProtocol = NativeLiveProtocol::OpenRouterRealtime;

pub(super) fn transcribe(options: &LiveOptions) -> bool {
    // A normal voice reply requires no separately metered caller transcript.
    // Desktop voice tools bind execution to verified speech. A restored
    // context also needs a new caller turn before it can authorize a tool.
    options.input_only
        || options.meeting.is_some()
        || options
            .tool_bridge
            .as_ref()
            .is_some_and(|b| b.fast_control())
        || (options.chat_tools && (options.tool_bridge.is_some() || !options.history.is_empty()))
}

pub(super) fn without_transcription(packet: &mut Value) {
    if let Some(input) = packet
        .pointer_mut("/session/audio/input")
        .and_then(Value::as_object_mut)
    {
        input.remove("transcription");
    }
}

pub(super) fn configure_transcription(
    config: &NativeLiveConfig,
    packet: &mut Value,
    required: bool,
) {
    // Other relays have built-in transcription or reject the option entirely.
    if config.protocol == ROUTER && correlated(&config.model) && !required {
        without_transcription(packet);
    }
}

pub(super) fn correlated(model: &str) -> bool {
    ROUTER
        .profile(model)
        .is_some_and(|p| p.fast_control && p.transcriber.is_some())
}

pub(super) fn video(model: &str) -> bool {
    ROUTER
        .profile(model)
        .is_some_and(|p| p.non_blocking && p.frames)
}

pub(super) fn accepts_text(model: &str) -> bool {
    ROUTER
        .profile(model)
        .is_some_and(|p| p.text_input != Some(false) && p.wire != "gptLive")
}

pub(super) fn validate_options(model: &str, options: &LiveOptions) -> Result<(), String> {
    if ROUTER.profile(model).is_none() || model.trim() != model {
        return Err("Choose an available OpenRouter realtime model".into());
    }
    if !options.voice_conversation && !correlated(model) {
        return Err("Choose voice conversation for this OpenRouter model".into());
    }
    if options
        .tool_bridge
        .as_ref()
        .is_some_and(|b| b.fast_control())
        && !correlated(model)
    {
        return Err("Nexa Mode requires correlated voice and visual input".into());
    }
    if options.chat_tools
        && !ROUTER.supports_function_tools(model)
        && !ROUTER.supports_session_delegation(model)
    {
        return Err("This OpenRouter model does not support the selected tools".into());
    }
    Ok(())
}

pub(super) fn setup(config: &NativeLiveConfig, instructions: &str, voice: bool) -> Value {
    let model = config.model.as_str();
    let profile = ROUTER.profile(model);
    let mut input = json!({"format":{"type":"audio/pcm","rate":24000}});
    if let Some(transcriber) = profile.and_then(|p| p.transcriber.as_deref()) {
        input["transcription"] = json!({"model":transcriber});
        input["turn_detection"] =
            json!({"type":"server_vad","create_response":voice,"interrupt_response":voice});
    } else if !profile.is_some_and(|p| p.continuous)
        && (video(model)
            || model.starts_with("meta/")
            || model.starts_with("x-ai/")
            || model.starts_with("elevenlabs/"))
    {
        // These endpoints accept built-in transcription without a model.
        // Duplex has it enabled by default. Other models reject this key.
        input["transcription"] = json!({});
    }
    let mut session = json!({
        "type":"realtime", "instructions":instructions,
        "output_modalities":[if voice { "audio" } else { "text" }],
        "audio":{"input":input}
    });
    if voice {
        if let Some(default) = ROUTER.default_voice(model) {
            session["audio"]["output"]["voice"] = json!(default);
        }
    }
    json!({"type":"session.update","session":session})
}

impl NativeLiveConfig {
    pub(super) fn router_google(&self) -> bool {
        self.protocol == ROUTER && video(&self.model)
    }

    pub(super) fn uses_gpt_live(&self) -> bool {
        self.protocol
            .profile(&self.model)
            .is_some_and(|p| p.wire == "gptLive")
    }

    pub(super) fn frame_event(&self, frame: &Frame, id: &str) -> Option<Value> {
        if self.router_google() {
            return (frame.mime_type == "image/jpeg").then(|| {
                json!({
                    "type":"input_video_buffer.append","video":frame.data
                })
            });
        }
        if self.protocol == ROUTER && !ROUTER.supports_frame_input(&self.model) {
            return None;
        }
        protocol::frame(self.protocol, frame, id)
    }

    pub(super) fn supports_truncate(&self) -> bool {
        matches!(
            self.protocol,
            NativeLiveProtocol::OpenAiRealtime | NativeLiveProtocol::GrokVoice
        ) || self.protocol == ROUTER
            && !self.router_google()
            && !self.model.starts_with("fish-audio/")
            && !self.model.starts_with("meta/")
            && !self.uses_gpt_live()
    }
}

#[cfg(test)]
mod tests;
