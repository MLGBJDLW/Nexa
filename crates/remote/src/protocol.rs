//! The remote surface is an explicit allowlist, independent of desktop IPC.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MODEL_CONNECTION_SYNC_CAPABILITY: &str = "model-connection-sync-v1";
pub const WORKSPACE_CAPABILITY: &str = "portable-workspace-v1";
pub const SCREEN_VIEW_CAPABILITY: &str = "screen-view-v2";
/// Optional AVC Annex B access units on the existing authenticated pull.
/// An offer never grants a capture source or input permission.
pub const SCREEN_AVC_CAPABILITY: &str = "screen-avc-pull-v1";

#[derive(Clone, Copy, Deserialize)]
pub enum ScreenCodec {
    #[serde(rename = "avc1.42E01F")]
    Avc,
}

#[derive(Deserialize)]
#[serde(
    tag = "method",
    content = "params",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RemoteCommand {
    #[serde(rename = "chat.fastTarget")]
    FastTarget,
    #[serde(rename = "screen.status")]
    ScreenStatus,
    #[serde(rename = "screen.frame")]
    ScreenFrame,
    #[serde(rename = "screen.pull")]
    ScreenPull {
        known_frame_id: Option<String>,
        accept_video: Option<ScreenCodec>,
    },
    #[serde(rename = "screen.input")]
    ScreenInput {
        input: Value,
        session_id: Option<String>,
    },
    #[serde(rename = "screen.stop")]
    ScreenStop,
    #[serde(rename = "screen.release")]
    ScreenRelease { session_id: String },
    #[serde(rename = "device.control.result")]
    PhoneControlResult {
        request_id: String,
        session_id: String,
        result: Value,
    },
    #[serde(rename = "connection.certificate")]
    Certificate,
    #[serde(rename = "connection.preferences")]
    Preferences,
    #[serde(rename = "appearance.background")]
    ThemeBackground { asset_id: String },
    #[serde(rename = "files.preview")]
    FilePreview {
        path: String,
        verify_content_hash: Option<bool>,
        start_line: Option<u32>,
        focus_slide: Option<u32>,
        sheet_window: Option<[u32; 3]>,
    },
    #[serde(rename = "files.data")]
    FileData {
        path: String,
        expected_hash: Option<String>,
    },
    #[serde(rename = "preview.html")]
    PreviewHtml { html: String },
    #[serde(rename = "preview.release")]
    ReleasePreview { id: String },
    #[serde(rename = "evidence.get")]
    Evidence {
        chunk_id: String,
        reference: Option<Value>,
    },
    #[serde(rename = "evidence.context")]
    EvidenceContext { reference: Value },
    #[serde(rename = "evidence.outline")]
    EvidenceOutline {
        reference: Value,
        after_index: Option<i64>,
    },
    #[serde(rename = "voice.start")]
    VoiceStart { request_id: String },
    #[serde(rename = "voice.audio")]
    VoiceAudio { session_id: String, data: String },
    #[serde(rename = "voice.snapshot")]
    VoiceSnapshot { session_id: String },
    #[serde(rename = "voice.finish")]
    VoiceFinish { session_id: String },
    #[serde(rename = "voice.cancel")]
    VoiceCancel { session_id: String },
    #[serde(rename = "connections.list")]
    Connections,
    #[serde(rename = "workspace.exchange")]
    Workspace { request: Value },
    #[serde(rename = "sync.connections")]
    SyncConnections { input: Value },
    #[serde(rename = "sync.serviceCredentials")]
    ServiceCredentials { request: Value },
    #[serde(rename = "chat.scheduleDecision")]
    ScheduleDecision {
        conversation_id: String,
        run_id: String,
        allow: bool,
    },
    #[serde(rename = "chat.schedules")]
    ConversationSchedules {
        conversation_id: String,
        input: Value,
    },
    #[serde(rename = "models.list")]
    Models {
        connection_id: String,
        model: Option<String>,
        #[serde(default)]
        external_agent: bool,
    },
    #[serde(rename = "chat.refineDraft")]
    RefineDraft {
        connection_id: String,
        model_selection: Option<Value>,
        draft: String,
    },
    #[serde(rename = "chat.tasks")]
    Tasks { before: Option<[String; 3]> },
    #[serde(rename = "chat.fleet")]
    Fleet { conversation_id: String },
    #[serde(rename = "chat.list")]
    Conversations { before: Option<String> },
    #[serde(rename = "chat.search")]
    SearchChats {
        query: String,
        before: Option<[String; 2]>,
        #[serde(default)]
        archived: bool,
    },
    #[serde(rename = "chat.read")]
    Conversation {
        conversation_id: String,
        before_order: Option<i64>,
    },
    #[serde(rename = "chat.message")]
    Message {
        conversation_id: String,
        message_id: String,
        offset: u32,
        channel: Option<String>,
    },
    #[serde(rename = "chat.attachment")]
    MessageAttachment {
        conversation_id: String,
        message_id: String,
        index: u32,
    },
    #[serde(rename = "chat.archive")]
    ArchiveConversation { conversation_id: String },
    #[serde(rename = "chat.archived")]
    ArchivedConversations { before: Option<String> },
    #[serde(rename = "chat.restore")]
    RestoreConversation { conversation_id: String },
    #[serde(rename = "chat.delete")]
    DeleteConversation { conversation_id: String },
    #[serde(rename = "chat.discardEmpty")]
    DiscardEmptyConversation { conversation_id: String },
    #[serde(rename = "chat.deleteArchived")]
    DeleteArchivedConversation { conversation_id: String },
    #[serde(rename = "chat.create")]
    CreateConversation {
        connection_id: String,
        model_selection: Option<Value>,
        #[serde(default)]
        for_duplex: bool,
    },
    /// The caller cannot attach files, escalate tool policy or start a goal.
    /// A distinct method makes old peers reject rather than silently run Chat.
    #[serde(rename = "chat.fastStart")]
    StartFastTurn {
        #[serde(default)]
        target_id: Option<String>,
        conversation_id: String,
        connection_id: String,
        message: String,
        idempotency_key: String,
        model_selection: Option<Value>,
        #[serde(default)]
        read_only: bool,
        #[serde(default)]
        spoken: bool,
        #[serde(default)]
        reasoning: bool,
        #[serde(default)]
        adaptive: bool,
    },
    #[serde(rename = "chat.start")]
    StartTurn {
        conversation_id: String,
        connection_id: String,
        message: String,
        idempotency_key: String,
        model_selection: Option<Value>,
        #[serde(default)]
        attachments: Vec<Value>,
        execution_mode: Option<String>,
        power_mode: Option<String>,
        collaboration_mode: Option<String>,
        vision_turn_override: Option<Value>,
        goal: Option<Box<Value>>,
    },
    #[serde(rename = "chat.goal")]
    Goal {
        conversation_id: String,
        action: String,
        goal_id: Option<String>,
    },
    #[serde(rename = "chat.stop")]
    StopTurn {
        conversation_id: String,
        run_id: Option<String>,
    },
    #[serde(rename = "chat.canContinue")]
    CanContinue {
        conversation_id: String,
        run_id: String,
    },
    #[serde(rename = "chat.continue")]
    ContinueTurn {
        conversation_id: String,
        run_id: String,
    },
    #[serde(rename = "chat.retry")]
    RetryTurn {
        conversation_id: String,
        run_id: String,
        retry_revision: String,
        plan_only: bool,
    },
    #[serde(rename = "chat.steer")]
    SteerTurn {
        conversation_id: String,
        run_id: String,
        message: String,
    },
    #[serde(rename = "chat.resume")]
    Resume {
        conversation_id: String,
        run_id: Option<String>,
        after_sequence: Option<u64>,
        durable_high_water: Option<u64>,
    },
    #[serde(rename = "interactions.list")]
    Interactions { conversation_id: Option<String> },
    #[serde(rename = "interactions.respond")]
    RespondInteraction { input: Value },
    #[serde(rename = "approvals.list")]
    Approvals,
    #[serde(rename = "approvals.respond")]
    RespondApproval {
        request_id: String,
        decision: String,
    },
    #[serde(rename = "live.connections")]
    LiveConnections,
    #[serde(rename = "live.meetingAsr")]
    LiveMeetingAsr,
    #[serde(rename = "live.duplexPreference")]
    LiveDuplexPreference,
    #[serde(rename = "live.start")]
    LiveStart { request: Value },
    #[serde(rename = "live.snapshot")]
    LiveSnapshot { session_id: String },
    #[serde(rename = "live.text")]
    LiveText { session_id: String, text: String },
    #[serde(rename = "live.frame")]
    LiveFrame {
        session_id: String,
        mime_type: String,
        data: String,
    },
    #[serde(rename = "live.audio")]
    LiveAudio { session_id: String, data: String },
    #[serde(rename = "live.truncatePlayback")]
    LiveTruncatePlayback {
        session_id: String,
        item_id: String,
        content_index: u32,
        audio_end_ms: u32,
        #[serde(default)]
        playback_overrun: bool,
    },
    #[serde(rename = "live.resolveDelegation")]
    LiveResolveDelegation {
        session_id: String,
        id: String,
        result: String,
    },
    #[serde(rename = "live.editMeeting")]
    LiveEditMeeting { session_id: String, meeting: Value },
    #[serde(rename = "live.stop")]
    LiveStop { session_id: String },
    #[serde(rename = "live.summarize")]
    LiveSummarize {
        session_id: String,
        connection_id: String,
        model_selection: Option<Value>,
    },
    #[serde(rename = "live.list")]
    LiveRecords,
    #[serde(rename = "live.older")]
    OlderLiveRecords { before: (String, String) },
    #[serde(rename = "live.load")]
    LiveRecord { session_id: String },
    #[serde(rename = "live.delete")]
    DeleteLiveRecord { session_id: String },
}

impl RemoteCommand {
    pub fn validate(&self) -> Result<(), String> {
        if let Self::SteerTurn {
            run_id, message, ..
        } = self
        {
            if run_id.is_empty() || message.trim().is_empty() {
                return Err("Specify an active run and a nonempty steering message".into());
            }
        }
        if let Self::PhoneControlResult {
            request_id,
            session_id,
            result,
        } = self
        {
            uuid::Uuid::parse_str(request_id).map_err(|_| "Invalid phone request identity")?;
            uuid::Uuid::parse_str(session_id).map_err(|_| "Invalid phone connection identity")?;
            if !result.is_object()
                || serde_json::to_vec(result)
                    .map_err(|_| "Invalid phone result")?
                    .len()
                    > 8 * 1024 * 1024
            {
                return Err("Phone result exceeds its transport envelope".into());
            }
        }
        if let Self::Message {
            channel: Some(channel),
            ..
        } = self
        {
            if !matches!(channel.as_str(), "content" | "thinking") {
                return Err("Unsupported message channel".into());
            }
        }
        if let Self::StartFastTurn {
            target_id,
            message,
            idempotency_key,
            conversation_id,
            connection_id,
            ..
        } = self
        {
            if target_id.as_ref().is_some_and(|id| {
                id.is_empty()
                    || id.len() > 128
                    || id.chars().any(|c| c.is_control() || c.is_whitespace())
            }) {
                return Err("Invalid Nexa Mode computer target".into());
            }
            if message.trim().is_empty()
                || message.chars().count() > 4000
                || connection_id.trim().is_empty()
                || conversation_id.trim().is_empty()
            {
                return Err("Invalid Nexa Mode command".into());
            }
            uuid::Uuid::parse_str(idempotency_key)
                .map_err(|_| "A stable control request ID is required".to_string())?;
        }
        if let Self::StartTurn {
            message,
            idempotency_key,
            attachments,
            ..
        } = self
        {
            if message.trim().is_empty() && attachments.is_empty() {
                return Err("Enter a message or attach a file".into());
            }
            if attachments.len() > 8
                || attachments
                    .iter()
                    .map(|item| item["base64Data"].as_str().map_or(0, str::len))
                    .sum::<usize>()
                    > 11_200_000
            {
                return Err("Attachments exceed the remote limit (8 files, 8 MiB total)".into());
            }
            uuid::Uuid::parse_str(idempotency_key)
                .map_err(|_| "A stable request ID is required for reconnection")?;
        }
        if let Self::RespondApproval { decision, .. } = self {
            let selected = decision
                .strip_prefix("select_option:")
                .and_then(|index| index.parse::<u32>().ok())
                .is_some_and(|index| index < 64);
            if !matches!(decision.as_str(), "allow_once" | "deny") && !selected {
                return Err("Remote approvals must be explicit for this action".into());
            }
        }
        if let Self::LiveAudio { data, .. } | Self::VoiceAudio { data, .. } = self {
            if data.len() > 44_000 {
                return Err("Audio packet is too large".into());
            }
        }
        Ok(())
    }
    pub fn is_audio(&self) -> bool {
        matches!(self, Self::LiveAudio { .. } | Self::VoiceAudio { .. })
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub url: String,
    pub kind: EndpointKind,
}
#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EndpointKind {
    Lan,
    Tunnel,
    Ssh,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteEvent {
    pub event: String,
    pub payload: Value,
    #[serde(skip)]
    pub owner: Option<String>,
}

#[derive(Deserialize)]
pub struct RpcRequest {
    pub id: Option<u64>,
    #[serde(flatten)]
    pub command: RemoteCommand,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionManifest {
    pub server_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_name: Option<String>,
    pub endpoints: Vec<Endpoint>,
    pub reconnect_grace_seconds: u64,
    pub capabilities: Vec<String>,
}

#[derive(Clone)]
pub struct WebAsset {
    pub bytes: Vec<u8>,
    pub mime_type: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_live_input_cannot_supply_authority_or_an_existing_turn() {
        let mut input = serde_json::json!({
            "method":"live.text", "params":{"sessionId":"active", "text":"Pause here"}
        });
        assert!(matches!(
            serde_json::from_value::<RemoteCommand>(input.clone()),
            Ok(RemoteCommand::LiveText { session_id, text }) if session_id == "active" && text == "Pause here"
        ));
        for field in ["owner", "role", "entryId", "toolApprovalMode", "callId"] {
            input["params"][field] = Value::String("untrusted".into());
            assert!(serde_json::from_value::<RemoteCommand>(input.clone()).is_err());
            input["params"].as_object_mut().unwrap().remove(field);
        }
    }

    #[test]
    fn remote_native_choices_preserve_explicit_selection_without_persistent_grants() {
        for (decision, valid) in [
            ("select_option:0", true),
            ("select_option:63", true),
            ("select_option:64", false),
            ("select_option:-1", false),
            ("allow_once", true),
            ("deny", true),
            ("allow_session", false),
            ("never", false),
        ] {
            let command = RemoteCommand::RespondApproval {
                request_id: "native-question".into(),
                decision: decision.into(),
            };
            assert_eq!(command.validate().is_ok(), valid, "{decision}");
        }
    }
}
