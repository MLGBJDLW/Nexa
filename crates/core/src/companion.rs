//! Durable Agent lifecycle projection and safe Companion Pack contract.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::agent_run::{AgentRunEvent, AgentRunEventKind, AgentRunPhase};
use crate::conversation::AgentTaskRun;
use crate::db::Database;
use crate::error::CoreError;

pub const COMPANION_PACK_SCHEMA_VERSION: u16 = 1;
const MAX_SPRITESHEET_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DECODED_SPRITESHEET_BYTES: u64 = 32 * 1024 * 1024;
const DECODED_RGBA_BYTES_PER_PIXEL: u64 = 4;
const MAX_FRAME_EDGE: u32 = 512;
const MAX_GRID_EDGE: u32 = 16;
const MAX_TOTAL_FRAMES: u32 = 256;
const MAX_ANIMATION_FPS: u16 = 60;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_CATALOG_ERRORS: usize = 64;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CompanionState {
    Idle,
    Thinking,
    Searching,
    Browsing,
    ReadingFiles,
    RunningTool,
    Coding,
    WaitingForApproval,
    WaitingForUser,
    Reviewing,
    Succeeded,
    Failed,
    Cancelled,
    Sleeping,
}

impl CompanionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Thinking => "thinking",
            Self::Searching => "searching",
            Self::Browsing => "browsing",
            Self::ReadingFiles => "readingFiles",
            Self::RunningTool => "runningTool",
            Self::Coding => "coding",
            Self::WaitingForApproval => "waitingForApproval",
            Self::WaitingForUser => "waitingForUser",
            Self::Reviewing => "reviewing",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Sleeping => "sleeping",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionProjection {
    pub run_id: String,
    pub state: CompanionState,
    pub label: String,
    pub source_event_seq: Option<u64>,
    pub terminal: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPackManifest {
    pub schema_version: u16,
    pub id: String,
    pub display_name: String,
    pub spritesheet: String,
    pub frame: CompanionFrameGrid,
    pub animations: HashMap<String, CompanionAnimation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionFrameGrid {
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionAnimation {
    pub row: u32,
    pub start_column: u32,
    pub frames: u32,
    pub fps: u16,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompanionPackDialect {
    NexaV1,
    NexaV2,
    CodexTuiV1,
    CodexDesktopV2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedAnimation {
    pub frames: Vec<u16>,
    pub fps: f32,
    pub looping: bool,
    #[serde(default)]
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedCompanionPack {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub dialect: CompanionPackDialect,
    pub compatibility: String,
    pub spritesheet_path: String,
    pub content_hash: String,
    pub frame: CompanionFrameGrid,
    pub animations: HashMap<String, NormalizedAnimation>,
    #[serde(default)]
    pub experimental_features: Vec<String>,
    pub managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPackCatalog {
    pub packs: Vec<NormalizedCompanionPack>,
    pub errors: Vec<CompanionPackCatalogError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompanionPackCatalogError {
    pub manifest_path: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExplicitFrameAnimation {
    frames: Vec<u16>,
    fps: f32,
    #[serde(default, rename = "loop")]
    looping: bool,
    #[serde(default)]
    fallback: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexCompanionManifest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default = "default_codex_spritesheet_path")]
    spritesheet_path: String,
    #[serde(default)]
    sprite_version_number: Option<u16>,
    #[serde(default)]
    frame: Option<CompanionFrameGrid>,
    #[serde(default)]
    animations: HashMap<String, ExplicitFrameAnimation>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NexaV2CompanionManifest {
    schema_version: u16,
    id: String,
    display_name: String,
    #[serde(default)]
    description: Option<String>,
    spritesheet: String,
    frame: CompanionFrameGrid,
    animations: HashMap<String, NormalizedAnimation>,
}

/// Metadata used to select the pet's active run. Excludes plans, artifacts,
/// message bodies, and history counts, which can grow throughout a tool run.
pub struct CompanionRunCandidate {
    pub id: String,
    pub status: String,
    pub finished_at: Option<String>,
    pub project_id: Option<String>,
    pub conversation_id: String,
    pub projection: CompanionProjection,
}

struct CompanionEventHead<'a> {
    sequence: u64,
    kind: AgentRunEventKind,
    phase: AgentRunPhase,
    label: &'a str,
    status: Option<&'a str>,
}

// Read one indexed event header per eligible run. Never replay the ledger or
// deserialize plans and tool payloads to choose an animation. SQLite task
// writers use datetime('now'), while the display timer needs RFC 3339 UTC.
const COMPANION_RUN_HEAD: &str = "
    SELECT r.id, r.status, strftime('%Y-%m-%dT%H:%M:%fZ', r.finished_at),
           t.launch_project_id, r.conversation_id, r.phase, r.title, r.error_message,
           e.event_seq, e.kind, e.phase, e.label, e.status
    FROM agent_task_runs r
    LEFT JOIN conversation_turns t ON t.id = r.turn_id
    LEFT JOIN agent_run_events e ON e.run_id = r.id AND e.event_seq =
        (SELECT MAX(event_seq) FROM agent_run_events WHERE run_id = r.id)";

fn companion_run_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CompanionRunCandidate> {
    let id: String = row.get(0)?;
    let status: String = row.get(1)?;
    // A newer event kind must not hide all the other active tasks. Fall
    // back to the durable run phase when its event head is unfamiliar.
    let latest = match (
        row.get::<_, Option<u64>>(8)?,
        row.get_ref(9)?
            .as_str()
            .ok()
            .and_then(AgentRunEventKind::from_wire),
        row.get_ref(10)?
            .as_str()
            .ok()
            .and_then(AgentRunPhase::from_wire),
    ) {
        (Some(sequence), Some(kind), Some(phase)) => Some(CompanionEventHead {
            sequence,
            kind,
            phase,
            label: row.get_ref(11)?.as_str().unwrap_or_default(),
            status: row.get_ref(12)?.as_str().ok(),
        }),
        _ => None,
    };
    let projection = project_companion_head(
        &id,
        &status,
        row.get_ref(5)?.as_str().unwrap_or_default(),
        row.get_ref(6)?.as_str().unwrap_or_default(),
        row.get_ref(7)?.as_str().ok(),
        latest,
    );
    Ok(CompanionRunCandidate {
        id,
        status,
        finished_at: row.get(2)?,
        project_id: row.get(3)?,
        conversation_id: row.get(4)?,
        projection,
    })
}

impl Database {
    pub fn companion_run_candidate(
        &self,
        run_id: &str,
    ) -> Result<Option<CompanionRunCandidate>, CoreError> {
        let conn = self.conn();
        let mut statement =
            conn.prepare_cached(&format!("{COMPANION_RUN_HEAD} WHERE r.id = ?1"))?;
        Ok(statement
            .query_row([run_id], companion_run_from_row)
            .optional()?)
    }

    pub fn list_companion_run_candidates(&self) -> Result<Vec<CompanionRunCandidate>, CoreError> {
        self.companion_run_candidates_for_project(None)
    }

    pub fn companion_run_candidates_for_project(
        &self,
        project: Option<&str>,
    ) -> Result<Vec<CompanionRunCandidate>, CoreError> {
        let conn = self.conn();
        // Both branches seek by status/recency. A busy history must never
        // push an older pending approval out of the active set. The desktop
        // applies the exact hold durations within the 30 s settings maximum.
        let archived = crate::conversation::CONVERSATION_IS_ARCHIVED;
        let mut statement = conn.prepare_cached(&format!(
            "{COMPANION_RUN_HEAD}
             JOIN conversations c ON c.id = r.conversation_id
             WHERE (?1 IS NULL OR t.launch_project_id = ?1)
               AND NOT {archived}
               AND r.id IN (
                   SELECT id FROM agent_task_runs
                   WHERE status IN ('queued', 'running', 'waiting_approval', 'awaiting_user_input',
                                    'paused', 'resuming', 'cancelling')
                   UNION ALL
                   SELECT id FROM agent_task_runs
                   WHERE status IN ('completed', 'succeeded', 'failed', 'timed_out', 'cancelled', 'canceled')
                     AND updated_at >= datetime('now', '-30 seconds')
                     AND datetime(finished_at) >= datetime('now', '-30 seconds')
               )
             ORDER BY r.updated_at DESC, r.created_at DESC, r.id DESC"
        ))?;
        let rows = statement.query_map([project], companion_run_from_row)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(CoreError::Database)
    }

    pub fn get_companion_projection(&self, run_id: &str) -> Result<CompanionProjection, CoreError> {
        self.companion_run_candidate(run_id)?
            .map(|run| run.projection)
            .ok_or_else(|| CoreError::NotFound(format!("Agent task run {run_id}")))
    }
}

pub fn project_companion_state(
    run: &AgentTaskRun,
    events: &[AgentRunEvent],
) -> CompanionProjection {
    project_companion_head(
        &run.id,
        &run.status,
        &run.phase,
        &run.title,
        run.error_message.as_deref(),
        events.last().map(|event| CompanionEventHead {
            sequence: event.event_seq,
            kind: event.kind,
            phase: event.phase,
            label: &event.label,
            status: event.status.as_deref(),
        }),
    )
}

fn project_companion_head(
    run_id: &str,
    status: &str,
    phase: &str,
    title: &str,
    error_message: Option<&str>,
    latest: Option<CompanionEventHead<'_>>,
) -> CompanionProjection {
    if let Some(state) = terminal_state(status) {
        return CompanionProjection {
            run_id: run_id.to_string(),
            state,
            label: error_message
                .filter(|message| !message.trim().is_empty())
                .unwrap_or_else(|| terminal_label(state))
                .to_string(),
            source_event_seq: latest.as_ref().map(|event| event.sequence),
            terminal: true,
        };
    }

    let (state, label) = latest
        .as_ref()
        .map(state_from_event)
        .unwrap_or_else(|| state_from_run_phase(phase, title));
    // Buffered usage and tool events can arrive while a durable input
    // barrier is still open. Only a run status change releases the wait.
    let (state, label) = match status {
        "waiting_approval" if state != CompanionState::WaitingForApproval => {
            (CompanionState::WaitingForApproval, title.to_owned())
        }
        "awaiting_user_input" if state != CompanionState::WaitingForUser => {
            (CompanionState::WaitingForUser, title.to_owned())
        }
        _ => (state, label),
    };
    CompanionProjection {
        run_id: run_id.to_string(),
        state,
        label,
        source_event_seq: latest.map(|event| event.sequence),
        terminal: false,
    }
}

fn terminal_state(status: &str) -> Option<CompanionState> {
    match status.trim().to_ascii_lowercase().as_str() {
        "completed" | "succeeded" => Some(CompanionState::Succeeded),
        "failed" | "timed_out" => Some(CompanionState::Failed),
        "cancelled" | "canceled" => Some(CompanionState::Cancelled),
        _ => None,
    }
}

fn terminal_label(state: CompanionState) -> &'static str {
    match state {
        CompanionState::Succeeded => "Task completed",
        CompanionState::Failed => "Task failed",
        CompanionState::Cancelled => "Task cancelled",
        _ => "Task finished",
    }
}

fn state_from_event(event: &CompanionEventHead<'_>) -> (CompanionState, String) {
    let label = if event.label.trim().is_empty() {
        event.phase.as_str().replace('_', " ")
    } else {
        event.label.to_string()
    };
    let state = match event.kind {
        AgentRunEventKind::ApprovalRequested => CompanionState::WaitingForApproval,
        AgentRunEventKind::ApprovalResolved => CompanionState::Thinking,
        AgentRunEventKind::Error => CompanionState::Failed,
        AgentRunEventKind::Done => match event.status {
            Some("cancelled") => CompanionState::Cancelled,
            Some("failed" | "timed_out") => CompanionState::Failed,
            Some("completed") => CompanionState::Succeeded,
            _ => CompanionState::Reviewing,
        },
        AgentRunEventKind::ToolPreparing
        | AgentRunEventKind::ToolStarted
        | AgentRunEventKind::ToolProgress
        | AgentRunEventKind::ToolCompleted => tool_state(event.label),
        AgentRunEventKind::Thinking
        | AgentRunEventKind::PlanUpdated
        | AgentRunEventKind::OutputDelta
        | AgentRunEventKind::OutputSnapshot
        | AgentRunEventKind::StreamReset
        | AgentRunEventKind::RecoveryAttempt => CompanionState::Thinking,
        AgentRunEventKind::AutoCompacted => CompanionState::Reviewing,
        AgentRunEventKind::Status => match event.phase {
            AgentRunPhase::AwaitingUserInput => CompanionState::WaitingForUser,
            AgentRunPhase::Approval => CompanionState::WaitingForApproval,
            AgentRunPhase::Tooling => tool_state(event.label),
            AgentRunPhase::Done => CompanionState::Reviewing,
            _ => CompanionState::Thinking,
        },
        AgentRunEventKind::UsageUpdated => CompanionState::Reviewing,
    };
    (state, label)
}

fn state_from_run_phase(phase: &str, title: &str) -> (CompanionState, String) {
    let state = match phase.trim().to_ascii_lowercase().as_str() {
        "approval" | "waiting_approval" => CompanionState::WaitingForApproval,
        "awaiting_user_input" | "waiting_user" => CompanionState::WaitingForUser,
        "tooling" => CompanionState::RunningTool,
        "accounting" | "reviewing" => CompanionState::Reviewing,
        "done" => CompanionState::Succeeded,
        _ => CompanionState::Thinking,
    };
    (state, title.to_string())
}

fn tool_state(tool_name: &str) -> CompanionState {
    let tool_name = tool_name.trim().to_ascii_lowercase();
    if ["web_search", "native_search", "search_web"]
        .iter()
        .any(|needle| tool_name.contains(needle))
    {
        return CompanionState::Searching;
    }
    if ["browser", "fetch_url", "navigate", "http"]
        .iter()
        .any(|needle| tool_name.contains(needle))
    {
        return CompanionState::Browsing;
    }
    if [
        "read_file",
        "read_files",
        "list_dir",
        "glob",
        "grep",
        "document_info",
    ]
    .iter()
    .any(|needle| tool_name.contains(needle))
    {
        return CompanionState::ReadingFiles;
    }
    if [
        "edit_file",
        "write_file",
        "create_file",
        "apply_patch",
        "run_shell",
    ]
    .iter()
    .any(|needle| tool_name.contains(needle))
    {
        return CompanionState::Coding;
    }
    CompanionState::RunningTool
}

pub fn validate_companion_pack(
    manifest: &CompanionPackManifest,
    spritesheet_size: u64,
) -> Result<(), CoreError> {
    if manifest.schema_version != COMPANION_PACK_SCHEMA_VERSION {
        return Err(CoreError::InvalidInput(format!(
            "Unsupported Companion Pack schema version {}; expected {}",
            manifest.schema_version, COMPANION_PACK_SCHEMA_VERSION
        )));
    }
    if manifest.id.trim().is_empty() || manifest.display_name.trim().is_empty() {
        return Err(CoreError::InvalidInput(
            "Companion Pack id and display name must not be empty".to_string(),
        ));
    }
    validate_asset_path(&manifest.spritesheet)?;
    if spritesheet_size == 0 || spritesheet_size > MAX_SPRITESHEET_BYTES {
        return Err(CoreError::InvalidInput(format!(
            "Companion spritesheet must be between 1 byte and {MAX_SPRITESHEET_BYTES} bytes"
        )));
    }
    let frame = &manifest.frame;
    if frame.width == 0
        || frame.height == 0
        || frame.width > MAX_FRAME_EDGE
        || frame.height > MAX_FRAME_EDGE
    {
        return Err(CoreError::InvalidInput(format!(
            "Companion frame dimensions must be between 1 and {MAX_FRAME_EDGE} pixels"
        )));
    }
    if frame.columns == 0
        || frame.rows == 0
        || frame.columns > MAX_GRID_EDGE
        || frame.rows > MAX_GRID_EDGE
        || frame.columns.saturating_mul(frame.rows) > MAX_TOTAL_FRAMES
    {
        return Err(CoreError::InvalidInput(
            "Companion frame grid exceeds the safe frame limit".to_string(),
        ));
    }
    validate_decoded_spritesheet_budget(
        frame.width.saturating_mul(frame.columns),
        frame.height.saturating_mul(frame.rows),
    )?;
    if manifest.animations.is_empty() {
        return Err(CoreError::InvalidInput(
            "Companion Pack must define at least one animation".to_string(),
        ));
    }
    for (name, animation) in &manifest.animations {
        if name.trim().is_empty()
            || animation.frames == 0
            || animation.fps == 0
            || animation.fps > MAX_ANIMATION_FPS
            || animation.row >= frame.rows
            || animation.start_column >= frame.columns
            || animation.start_column.saturating_add(animation.frames) > frame.columns
        {
            return Err(CoreError::InvalidInput(format!(
                "Companion animation '{name}' exceeds the safe grid or FPS limits"
            )));
        }
        if let Some(fallback) = animation.fallback.as_deref() {
            if fallback == name || !manifest.animations.contains_key(fallback) {
                return Err(CoreError::InvalidInput(format!(
                    "Companion animation '{name}' has an invalid fallback"
                )));
            }
        }
    }
    Ok(())
}

fn validate_asset_path(value: &str) -> Result<(), CoreError> {
    let path = Path::new(value.trim());
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if value.trim().is_empty()
        || path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
        || !matches!(extension.as_str(), "png" | "webp")
    {
        return Err(CoreError::InvalidInput(
            "Companion spritesheet must be a safe relative PNG or WebP path".to_string(),
        ));
    }
    Ok(())
}

pub fn companion_pack_cache_key(
    manifest: &CompanionPackManifest,
    spritesheet_bytes: &[u8],
) -> Result<String, CoreError> {
    let mut hasher = Sha256::new();
    hasher.update(serde_json::to_vec(manifest)?);
    hasher.update([0]);
    hasher.update(spritesheet_bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

fn default_codex_spritesheet_path() -> String {
    "spritesheet.webp".to_string()
}

fn validate_pack_id(id: &str) -> Result<String, CoreError> {
    let id = id.trim();
    if id.is_empty()
        || id.len() > 96
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(CoreError::InvalidInput(
            "Companion Pack id must use 1-96 ASCII letters, numbers, '-' or '_'".to_string(),
        ));
    }
    Ok(id.to_string())
}

fn validate_normalized_animations(
    animations: &HashMap<String, NormalizedAnimation>,
    total_frames: u32,
) -> Result<(), CoreError> {
    if animations.is_empty() {
        return Err(CoreError::InvalidInput(
            "Companion Pack must define at least one animation".to_string(),
        ));
    }
    for (name, animation) in animations {
        if name.trim().is_empty()
            || animation.frames.is_empty()
            || !animation.fps.is_finite()
            || animation.fps <= 0.0
            || animation.fps > f32::from(MAX_ANIMATION_FPS)
            || animation
                .frames
                .iter()
                .any(|frame| u32::from(*frame) >= total_frames)
        {
            return Err(CoreError::InvalidInput(format!(
                "Companion animation '{name}' exceeds the safe frame or FPS limits"
            )));
        }
        if let Some(fallback) = animation.fallback.as_deref() {
            if fallback == name || !animations.contains_key(fallback) {
                return Err(CoreError::InvalidInput(format!(
                    "Companion animation '{name}' has an invalid fallback"
                )));
            }
        }
    }
    Ok(())
}

fn validate_frame_grid(frame: &CompanionFrameGrid) -> Result<u32, CoreError> {
    let total_frames = frame.columns.saturating_mul(frame.rows);
    if frame.width == 0
        || frame.height == 0
        || frame.width > MAX_FRAME_EDGE
        || frame.height > MAX_FRAME_EDGE
        || frame.columns == 0
        || frame.rows == 0
        || frame.columns > MAX_GRID_EDGE
        || frame.rows > MAX_GRID_EDGE
        || total_frames > MAX_TOTAL_FRAMES
    {
        return Err(CoreError::InvalidInput(
            "Companion frame grid exceeds the safe frame limit".to_string(),
        ));
    }
    validate_decoded_spritesheet_budget(
        frame.width.saturating_mul(frame.columns),
        frame.height.saturating_mul(frame.rows),
    )?;
    Ok(total_frames)
}

fn validate_decoded_spritesheet_budget(width: u32, height: u32) -> Result<(), CoreError> {
    let decoded_bytes = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(DECODED_RGBA_BYTES_PER_PIXEL);
    if decoded_bytes > MAX_DECODED_SPRITESHEET_BYTES {
        return Err(CoreError::InvalidInput(format!(
            "Companion spritesheet exceeds the {MAX_DECODED_SPRITESHEET_BYTES}-byte decoded cache limit"
        )));
    }
    Ok(())
}

fn default_codex_frame(rows: u32) -> CompanionFrameGrid {
    CompanionFrameGrid {
        width: 192,
        height: 208,
        columns: 8,
        rows,
    }
}

fn animation_row(row: u16, frame_count: u16, fps: f32) -> NormalizedAnimation {
    const CODEX_COLUMNS: u16 = 8;
    let start = row.saturating_mul(CODEX_COLUMNS);
    NormalizedAnimation {
        frames: (start..start.saturating_add(frame_count)).collect(),
        fps,
        looping: true,
        fallback: None,
    }
}

const CODEX_TUI_V1_STANDARD_TRACKS: [(&str, u16, u16, f32); 9] = [
    ("idle", 0, 6, 8.0),
    ("moveRight", 1, 8, 10.0),
    ("moveLeft", 2, 8, 10.0),
    ("waving", 3, 4, 10.0),
    ("jumping", 4, 5, 10.0),
    ("failed", 5, 8, 8.0),
    ("waiting", 6, 6, 8.0),
    ("running", 7, 6, 12.0),
    ("review", 8, 6, 8.0),
];

// The public Codex contract currently covers only v1's 8x9 atlas. Keep the
// observed desktop v2 8x11 layout separate so that extending one dialect never
// silently changes the other. The audited v2 packs use seven idle cells and a
// transparent eighth cell; the remaining standard rows match v1's counts.
const CODEX_DESKTOP_V2_STANDARD_TRACKS: [(&str, u16, u16, f32); 9] = [
    ("idle", 0, 7, 8.0),
    ("moveRight", 1, 8, 10.0),
    ("moveLeft", 2, 8, 10.0),
    ("waving", 3, 4, 10.0),
    ("jumping", 4, 5, 10.0),
    ("failed", 5, 8, 8.0),
    ("waiting", 6, 6, 8.0),
    ("running", 7, 6, 12.0),
    ("review", 8, 6, 8.0),
];

fn supplement_codex_v2_look_tracks(animations: &mut HashMap<String, NormalizedAnimation>) {
    let fallback = animations.contains_key("idle").then(|| "idle".to_string());
    for direction in 0_u16..16 {
        animations
            .entry(format!("look{direction}"))
            .or_insert_with(|| NormalizedAnimation {
                frames: vec![72 + direction],
                fps: 1.0,
                looping: true,
                fallback: fallback.clone(),
            });
    }
}

fn default_codex_animations(sprite_version: u16) -> HashMap<String, NormalizedAnimation> {
    // Codex atlases reserve eight cells per row, but several standard states
    // intentionally use fewer. Playing padding cells makes the pet disappear
    // once per loop. Select the audited table for the declared dialect instead
    // of treating grid width as animation length.
    let standard_tracks = if sprite_version == 2 {
        &CODEX_DESKTOP_V2_STANDARD_TRACKS
    } else {
        &CODEX_TUI_V1_STANDARD_TRACKS
    };
    let mut animations = standard_tracks
        .iter()
        .map(|(name, row, frame_count, fps)| {
            ((*name).to_string(), animation_row(*row, *frame_count, *fps))
        })
        .collect::<HashMap<_, _>>();
    if sprite_version == 2 {
        supplement_codex_v2_look_tracks(&mut animations);
    }
    animations
}

struct NormalizedNexaV1 {
    id: String,
    display_name: String,
    description: Option<String>,
    frame: CompanionFrameGrid,
    animations: HashMap<String, NormalizedAnimation>,
}

fn normalize_nexa_v1(manifest: CompanionPackManifest) -> Result<NormalizedNexaV1, CoreError> {
    validate_companion_pack(&manifest, 1)?;
    let animations = manifest
        .animations
        .into_iter()
        .map(|(name, animation)| {
            let start = animation
                .row
                .saturating_mul(manifest.frame.columns)
                .saturating_add(animation.start_column);
            let end = start.saturating_add(animation.frames);
            (
                name,
                NormalizedAnimation {
                    frames: (start..end)
                        .filter_map(|frame| u16::try_from(frame).ok())
                        .collect(),
                    fps: f32::from(animation.fps),
                    looping: animation.looping,
                    fallback: animation.fallback,
                },
            )
        })
        .collect();
    Ok(NormalizedNexaV1 {
        id: manifest.id,
        display_name: manifest.display_name,
        description: None,
        frame: manifest.frame,
        animations,
    })
}

fn resolve_pack_asset(package_root: &Path, relative: &str) -> Result<PathBuf, CoreError> {
    validate_asset_path(relative)?;
    let canonical_root = package_root.canonicalize().map_err(|error| {
        CoreError::InvalidInput(format!("Companion Pack root is unavailable: {error}"))
    })?;
    let candidate = canonical_root.join(relative);
    let metadata = fs::metadata(&candidate).map_err(|error| {
        CoreError::InvalidInput(format!("Companion spritesheet is unavailable: {error}"))
    })?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_SPRITESHEET_BYTES {
        return Err(CoreError::InvalidInput(format!(
            "Companion spritesheet must be between 1 byte and {MAX_SPRITESHEET_BYTES} bytes"
        )));
    }
    let canonical_asset = candidate.canonicalize().map_err(|error| {
        CoreError::InvalidInput(format!("Companion spritesheet is unavailable: {error}"))
    })?;
    if !canonical_asset.starts_with(&canonical_root) {
        return Err(CoreError::InvalidInput(
            "Companion spritesheet resolves outside its package".to_string(),
        ));
    }
    Ok(canonical_asset)
}

fn validate_spritesheet_geometry(
    path: &Path,
    bytes: &[u8],
    frame: &CompanionFrameGrid,
) -> Result<(), CoreError> {
    let format = image::ImageFormat::from_path(path).map_err(|error| {
        CoreError::InvalidInput(format!("Unsupported Companion image: {error}"))
    })?;
    let (actual_width, actual_height) = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|error| {
            CoreError::InvalidInput(format!("Companion spritesheet cannot be decoded: {error}"))
        })?;
    let expected_width = frame.width.saturating_mul(frame.columns);
    let expected_height = frame.height.saturating_mul(frame.rows);
    validate_decoded_spritesheet_budget(actual_width, actual_height)?;
    if actual_width != expected_width || actual_height != expected_height {
        return Err(CoreError::InvalidInput(format!(
            "Companion spritesheet is {actual_width}x{actual_height}; expected {expected_width}x{expected_height}"
        )));
    }
    Ok(())
}

pub fn load_companion_pack(
    manifest_path: &Path,
    managed: bool,
) -> Result<NormalizedCompanionPack, CoreError> {
    load_pack_data(manifest_path, managed, |_| true)?
        .map(|(pack, _)| pack)
        .ok_or_else(|| CoreError::NotFound("Companion Pack".into()))
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, CoreError> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(CoreError::InvalidInput(
            "Companion file exceeds the safe size limit".into(),
        ));
    }
    Ok(bytes)
}

fn load_pack_data(
    manifest_path: &Path,
    managed: bool,
    accept_id: impl FnOnce(&str) -> bool,
) -> Result<Option<(NormalizedCompanionPack, Vec<u8>)>, CoreError> {
    let metadata = fs::metadata(manifest_path).map_err(|error| {
        CoreError::InvalidInput(format!("Companion manifest is unavailable: {error}"))
    })?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_MANIFEST_BYTES {
        return Err(CoreError::InvalidInput(format!(
            "Companion manifest must be between 1 byte and {MAX_MANIFEST_BYTES} bytes"
        )));
    }
    let manifest_bytes = read_bounded(manifest_path, MAX_MANIFEST_BYTES)?;
    let manifest_value: serde_json::Value = serde_json::from_slice(&manifest_bytes)?;
    if let Some(schema_version) = manifest_value
        .get("schemaVersion")
        .and_then(|value| value.as_u64())
    {
        if !matches!(schema_version, 1 | 2) {
            return Err(CoreError::InvalidInput(format!(
                "Unsupported Nexa Companion schemaVersion {schema_version}"
            )));
        }
    }
    let package_root = manifest_path.parent().ok_or_else(|| {
        CoreError::InvalidInput("Companion manifest has no package directory".to_string())
    })?;

    let (
        dialect,
        compatibility,
        id,
        display_name,
        description,
        relative_asset,
        frame,
        animations,
        experimental_features,
    ) = if manifest_value
        .get("schemaVersion")
        .and_then(|value| value.as_u64())
        == Some(1)
    {
        let manifest: CompanionPackManifest = serde_json::from_value(manifest_value)?;
        let relative_asset = manifest.spritesheet.clone();
        let normalized = normalize_nexa_v1(manifest)?;
        (
            CompanionPackDialect::NexaV1,
            "native".to_string(),
            normalized.id,
            normalized.display_name,
            normalized.description,
            relative_asset,
            normalized.frame,
            normalized.animations,
            Vec::new(),
        )
    } else if manifest_value
        .get("schemaVersion")
        .and_then(|value| value.as_u64())
        == Some(2)
    {
        let manifest: NexaV2CompanionManifest = serde_json::from_value(manifest_value)?;
        if manifest.schema_version != 2 {
            return Err(CoreError::InvalidInput(
                "Unsupported Nexa Companion schema".to_string(),
            ));
        }
        (
            CompanionPackDialect::NexaV2,
            "native".to_string(),
            manifest.id,
            manifest.display_name,
            manifest.description,
            manifest.spritesheet,
            manifest.frame,
            manifest.animations,
            Vec::new(),
        )
    } else {
        let manifest: CodexCompanionManifest = serde_json::from_value(manifest_value)?;
        let sprite_version = manifest.sprite_version_number.unwrap_or(1);
        if !matches!(sprite_version, 1 | 2) {
            return Err(CoreError::InvalidInput(format!(
                "Unsupported Codex spriteVersionNumber {sprite_version}"
            )));
        }
        let dialect = if sprite_version == 2 {
            CompanionPackDialect::CodexDesktopV2
        } else {
            CompanionPackDialect::CodexTuiV1
        };
        let frame = manifest
            .frame
            .unwrap_or_else(|| default_codex_frame(if sprite_version == 2 { 11 } else { 9 }));
        if frame != default_codex_frame(if sprite_version == 2 { 11 } else { 9 }) {
            return Err(CoreError::InvalidInput(
                "Codex Companion frame geometry must match its versioned atlas".to_string(),
            ));
        }
        let id = manifest.id.unwrap_or_else(|| {
            package_root
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("codex-pet")
                .to_string()
        });
        let display_name = manifest.display_name.unwrap_or_else(|| id.clone());
        let mut animations = if manifest.animations.is_empty() {
            default_codex_animations(sprite_version)
        } else {
            manifest
                .animations
                .into_iter()
                .map(|(name, animation)| {
                    (
                        name,
                        NormalizedAnimation {
                            frames: animation.frames,
                            fps: animation.fps,
                            looping: animation.looping,
                            fallback: animation.fallback,
                        },
                    )
                })
                .collect()
        };
        if sprite_version == 2 {
            // A desktop v2 author may override any semantic animation without
            // having to duplicate the fixed directional lookup rows. Preserve
            // authored look tracks and synthesize only missing directions.
            supplement_codex_v2_look_tracks(&mut animations);
        }
        let experimental = if sprite_version == 2 {
            vec!["directional_look_rows".to_string()]
        } else {
            Vec::new()
        };
        (
            dialect,
            if sprite_version == 2 {
                "experimental".to_string()
            } else {
                "compatible".to_string()
            },
            id,
            display_name,
            manifest.description,
            manifest.spritesheet_path,
            frame,
            animations,
            experimental,
        )
    };

    let id = validate_pack_id(&id)?;
    if !accept_id(&id) {
        return Ok(None);
    }
    if managed && package_root.file_name().and_then(|value| value.to_str()) != Some(id.as_str()) {
        return Err(CoreError::InvalidInput(
            "Managed Companion Pack directory must match its validated id".to_string(),
        ));
    }
    if display_name.trim().is_empty() || display_name.len() > 160 {
        return Err(CoreError::InvalidInput(
            "Companion Pack display name must use 1-160 characters".to_string(),
        ));
    }
    let total_frames = validate_frame_grid(&frame)?;
    validate_normalized_animations(&animations, total_frames)?;
    let asset_path = resolve_pack_asset(package_root, &relative_asset)?;
    let asset_bytes = read_bounded(&asset_path, MAX_SPRITESHEET_BYTES)?;
    validate_spritesheet_geometry(&asset_path, &asset_bytes, &frame)?;
    let mut hasher = Sha256::new();
    hasher.update(&manifest_bytes);
    hasher.update([0]);
    hasher.update(&asset_bytes);

    let pack = NormalizedCompanionPack {
        id,
        display_name: display_name.trim().to_string(),
        description: description.filter(|value| !value.trim().is_empty()),
        dialect,
        compatibility,
        spritesheet_path: asset_path.to_string_lossy().to_string(),
        content_hash: format!("{:x}", hasher.finalize()),
        frame,
        animations,
        experimental_features,
        managed,
    };
    Ok(Some((pack, asset_bytes)))
}

fn collect_manifest_candidates(root: &Path, names: &[&str]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return candidates;
    };
    for entry in entries.flatten().take(512) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(candidate) = names
            .iter()
            .map(|name| path.join(name))
            .find(|candidate| candidate.is_file())
        {
            candidates.push(candidate);
        }
    }
    candidates.sort();
    candidates
}

pub fn resolve_codex_home(configured_path: Option<&str>) -> Option<PathBuf> {
    let raw = configured_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("CODEX_HOME").ok())?;

    #[cfg(target_os = "windows")]
    let raw = {
        let normalized = raw.replace('\\', "/");
        if let Some(rest) = normalized.strip_prefix("/mnt/") {
            let mut parts = rest.splitn(2, '/');
            let drive = parts.next().unwrap_or_default();
            let tail = parts.next().unwrap_or_default();
            if drive.len() == 1 && drive.as_bytes()[0].is_ascii_alphabetic() {
                format!(
                    "{}:\\{}",
                    drive.to_ascii_uppercase(),
                    tail.replace('/', "\\")
                )
            } else {
                raw
            }
        } else {
            raw
        }
    };

    let path = if raw == "~" {
        dirs::home_dir()?
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        dirs::home_dir()?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    Some(path)
}

pub fn discover_codex_home(configured_path: Option<&str>) -> Option<PathBuf> {
    resolve_codex_home(configured_path).or_else(|| dirs::home_dir().map(|home| home.join(".codex")))
}

fn companion_candidates(managed_root: &Path, codex_home: Option<&Path>) -> Vec<(PathBuf, bool)> {
    let mut candidates = collect_manifest_candidates(managed_root, &["companion.json", "pet.json"])
        .into_iter()
        .map(|path| (path, true))
        .collect::<Vec<_>>();
    if let Some(codex_home) = codex_home {
        candidates.extend(
            collect_manifest_candidates(&codex_home.join("pets"), &["pet.json"])
                .into_iter()
                .map(|path| (path, false)),
        );
        candidates.extend(
            collect_manifest_candidates(&codex_home.join("avatars"), &["avatar.json"])
                .into_iter()
                .map(|path| (path, false)),
        );
    }

    candidates
}

/// Resolve only the requested identity. Both validation and the caller use the
/// same bytes, even if an external author replaces a sheet during the request.
pub fn read_companion_asset(
    managed_root: &Path,
    codex_home: Option<&Path>,
    pet_id: &str,
    content_hash: &str,
) -> Result<(NormalizedCompanionPack, Vec<u8>), CoreError> {
    let mut candidates = companion_candidates(managed_root, codex_home);
    candidates.sort_by_key(|(manifest, _)| {
        manifest
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            != Some(pet_id)
    });
    for (manifest, managed) in candidates {
        if let Ok(Some((pack, bytes))) = load_pack_data(&manifest, managed, |id| id == pet_id) {
            if pack.content_hash == content_hash {
                return Ok((pack, bytes));
            }
        }
    }
    Err(CoreError::NotFound(
        "Companion Pack identity is stale or unavailable".into(),
    ))
}

pub fn scan_companion_packs(
    managed_root: &Path,
    codex_home: Option<&Path>,
) -> CompanionPackCatalog {
    let candidates = companion_candidates(managed_root, codex_home);
    let mut packs = Vec::new();
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    for (manifest, managed) in candidates {
        // Managed packs are enumerated first. A valid pack owns its stable
        // id before display sorting, so skip reading any shadowed atlases.
        match load_pack_data(&manifest, managed, |id| !seen.contains(id)) {
            Ok(Some((pack, _))) => {
                seen.insert(pack.id.clone());
                packs.push(pack);
            }
            Ok(None) => {}
            Err(error) if errors.len() < MAX_CATALOG_ERRORS => {
                errors.push(CompanionPackCatalogError {
                    manifest_path: manifest.to_string_lossy().to_string(),
                    message: error.to_string(),
                });
            }
            Err(_) => {}
        }
    }
    packs.sort_by(|left, right| left.display_name.cmp(&right.display_name));
    CompanionPackCatalog { packs, errors }
}

pub fn companion_animation_for_state(
    state: CompanionState,
    animations: &HashMap<String, NormalizedAnimation>,
) -> Option<String> {
    let candidates: &[&str] = match state {
        CompanionState::Idle | CompanionState::Sleeping => &["idle"],
        CompanionState::WaitingForApproval | CompanionState::WaitingForUser => &["waiting", "idle"],
        CompanionState::Reviewing | CompanionState::ReadingFiles => &["review", "running", "idle"],
        CompanionState::Succeeded => &["waving", "wave", "jumping", "idle"],
        CompanionState::Failed | CompanionState::Cancelled => &["failed", "sad", "idle"],
        CompanionState::Thinking
        | CompanionState::Searching
        | CompanionState::Browsing
        | CompanionState::RunningTool
        | CompanionState::Coding => &["running", "idle"],
    };
    candidates
        .iter()
        .find(|candidate| animations.contains_key(**candidate))
        .map(|candidate| (*candidate).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_run::{
        AgentRunDisplayKind, AgentRunEventImportance, AgentRunEventPersistence,
        AgentRunEventVisibility, AGENT_RUN_EVENT_VERSION,
    };

    fn run(status: &str, phase: &str) -> AgentTaskRun {
        AgentTaskRun {
            id: "run-1".into(),
            conversation_id: "conversation-1".into(),
            turn_id: "turn-1".into(),
            user_message_id: "message-1".into(),
            status: status.into(),
            phase: phase.into(),
            title: "Task".into(),
            route_kind: None,
            summary: None,
            error_message: None,
            provider: None,
            model: None,
            plan: None,
            artifacts: None,
            created_at: "2026-08-08T00:00:00Z".into(),
            updated_at: "2026-08-08T00:00:00Z".into(),
            started_at: None,
            finished_at: None,
        }
    }

    fn event(kind: AgentRunEventKind, phase: AgentRunPhase, label: &str) -> AgentRunEvent {
        AgentRunEvent {
            version: AGENT_RUN_EVENT_VERSION,
            run_id: "run-1".into(),
            turn_id: "turn-1".into(),
            event_seq: 1,
            kind,
            phase,
            visibility: AgentRunEventVisibility::User,
            persistence: AgentRunEventPersistence::Durable,
            display_kind: AgentRunDisplayKind::Status,
            importance: AgentRunEventImportance::Normal,
            label: label.into(),
            status: Some("running".into()),
            payload: serde_json::json!({}),
            created_at: Some("2026-08-08T00:00:00Z".into()),
        }
    }

    #[test]
    fn projects_semantic_tool_and_waiting_states_from_durable_events() {
        let searching = project_companion_state(
            &run("running", "tooling"),
            &[event(
                AgentRunEventKind::ToolStarted,
                AgentRunPhase::Tooling,
                "web_search",
            )],
        );
        assert_eq!(searching.state, CompanionState::Searching);

        let waiting = project_companion_state(
            &run("running", "approval"),
            &[event(
                AgentRunEventKind::ApprovalRequested,
                AgentRunPhase::Approval,
                "run_shell",
            )],
        );
        assert_eq!(waiting.state, CompanionState::WaitingForApproval);
    }

    #[test]
    fn terminal_run_status_wins_over_stale_event_state() {
        let projection = project_companion_state(
            &run("completed", "done"),
            &[event(
                AgentRunEventKind::ToolStarted,
                AgentRunPhase::Tooling,
                "edit_file",
            )],
        );
        assert_eq!(projection.state, CompanionState::Succeeded);
        assert!(projection.terminal);
    }

    #[test]
    fn durable_projection_does_not_read_history_or_tool_payloads() {
        let db = Database::open_memory().unwrap();
        // Payload bodies are irrelevant to the pet. Deliberately unreadable
        // bodies make a full-history/full-run read fail deterministically.
        db.conn().execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO agent_task_runs
                (id, conversation_id, turn_id, user_message_id, title, status, phase, plan_json, artifacts_json)
             VALUES ('run-1', 'conversation-1', 'turn-1', 'message-1', 'Task', 'running', 'tooling', 'unreadable', 'unreadable');
             INSERT INTO agent_run_events
                (run_id, turn_id, event_seq, version, kind, phase, label, status, payload_json)
             VALUES ('run-1', 'turn-1', 1, 2, 'toolStarted', 'tooling', 'read_file', 'running', 'unreadable'),
                    ('run-1', 'turn-1', 2, 2, 'approvalRequested', 'approval', 'run_shell', 'running', 'unreadable');"
        ).unwrap();
        let projection = db.get_companion_projection("run-1").unwrap();
        assert_eq!(projection.state, CompanionState::WaitingForApproval);
        assert_eq!(projection.source_event_seq, Some(2));
        assert_eq!(projection.label, "run_shell");
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET status = 'cancelled' WHERE id = 'run-1'",
                [],
            )
            .unwrap();
        let projection = db.get_companion_projection("run-1").unwrap();
        assert_eq!(projection.state, CompanionState::Cancelled);
        assert!(projection.terminal);
        assert_eq!(projection.source_event_seq, Some(2));
        assert!(matches!(
            db.get_companion_projection("missing"),
            Err(CoreError::NotFound(_))
        ));
    }

    #[test]
    fn recent_history_does_not_hide_an_old_approval() {
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO conversations (id, provider, model) VALUES ('chat', 'test', 'test');
             WITH RECURSIVE ids(n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM ids WHERE n < 65)
             INSERT INTO conversation_turns (id, conversation_id, user_message_id, launch_project_id)
             SELECT 'turn-' || n, 'chat', 'msg-' || n, CASE WHEN n = 0 THEN 'a' ELSE 'b' END FROM ids;
             INSERT INTO agent_task_runs (id, conversation_id, turn_id, user_message_id,
                                         status, phase, updated_at, finished_at)
             SELECT id, conversation_id, id, user_message_id, 'completed', 'done',
                    datetime('now', '-1 hour'), datetime('now', '-1 hour') FROM conversation_turns;
             UPDATE agent_task_runs SET status = 'waiting_approval', phase = 'approval',
                 updated_at = datetime('now', '-1 day'), finished_at = NULL WHERE id = 'turn-0';
             INSERT INTO agent_run_events (run_id, turn_id, event_seq, version, kind, phase, payload_json)
             VALUES ('turn-0', 'turn-0', 1, 2, 'usageUpdated', 'accounting', '{}');
             UPDATE agent_task_runs SET updated_at = datetime('now'), finished_at = datetime('now')
                 WHERE id = 'turn-65';"
        ).unwrap();
        let runs = db.list_companion_run_candidates().unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].id, "turn-65");
        chrono::DateTime::parse_from_rfc3339(runs[0].finished_at.as_deref().unwrap()).unwrap();
        assert_eq!(runs[1].projection.state, CompanionState::WaitingForApproval);
        let pinned = db.companion_run_candidates_for_project(Some("a")).unwrap();
        assert_eq!(pinned.len(), 1);
        assert_eq!(pinned[0].conversation_id, "chat");
        assert_eq!(pinned[0].id, "turn-0");
    }

    #[test]
    fn validates_safe_pack_and_hashes_manifest_with_asset() {
        let manifest = CompanionPackManifest {
            schema_version: COMPANION_PACK_SCHEMA_VERSION,
            id: "nexa-orbit".into(),
            display_name: "Nexa Orbit".into(),
            spritesheet: "sprites/orbit.webp".into(),
            frame: CompanionFrameGrid {
                width: 192,
                height: 208,
                columns: 8,
                rows: 9,
            },
            animations: HashMap::from([
                (
                    "idle".into(),
                    CompanionAnimation {
                        row: 0,
                        start_column: 0,
                        frames: 4,
                        fps: 8,
                        looping: true,
                        fallback: None,
                    },
                ),
                (
                    "thinking".into(),
                    CompanionAnimation {
                        row: 1,
                        start_column: 0,
                        frames: 6,
                        fps: 12,
                        looping: true,
                        fallback: Some("idle".into()),
                    },
                ),
            ]),
        };
        validate_companion_pack(&manifest, 1024).unwrap();
        let first = companion_pack_cache_key(&manifest, b"asset-a").unwrap();
        let second = companion_pack_cache_key(&manifest, b"asset-b").unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn rejects_parent_paths_scripts_and_unsafe_animation_limits() {
        let mut manifest = CompanionPackManifest {
            schema_version: 1,
            id: "unsafe".into(),
            display_name: "Unsafe".into(),
            spritesheet: "../pet.js".into(),
            frame: CompanionFrameGrid {
                width: 64,
                height: 64,
                columns: 8,
                rows: 1,
            },
            animations: HashMap::from([(
                "idle".into(),
                CompanionAnimation {
                    row: 0,
                    start_column: 0,
                    frames: 8,
                    fps: 12,
                    looping: true,
                    fallback: None,
                },
            )]),
        };
        assert!(validate_companion_pack(&manifest, 1024).is_err());
        manifest.spritesheet = "pet.webp".into();
        manifest.animations.get_mut("idle").unwrap().fps = 61;
        assert!(validate_companion_pack(&manifest, 1024).is_err());
    }

    fn write_test_atlas(path: &Path, width: u32, height: u32) {
        image::RgbaImage::from_pixel(width, height, image::Rgba([32, 64, 96, 255]))
            .save(path)
            .expect("write test atlas");
    }

    #[test]
    fn scans_and_normalizes_confirmed_codex_v1_packages() {
        let root = tempfile::tempdir().expect("tempdir");
        let package = root.path().join("pets").join("seedy");
        fs::create_dir_all(&package).unwrap();
        write_test_atlas(&package.join("spritesheet.png"), 1536, 1872);
        fs::write(
            package.join("pet.json"),
            serde_json::to_vec(&serde_json::json!({
                "id": "seedy",
                "displayName": "Seedy",
                "spritesheetPath": "spritesheet.png",
                "animations": {
                    "idle": { "frames": [0, 1, 2], "fps": 8, "loop": true },
                    "running": { "frames": [56, 57, 58], "fps": 12, "loop": true, "fallback": "idle" }
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let catalog = scan_companion_packs(&root.path().join("managed"), Some(root.path()));
        assert!(catalog.errors.is_empty());
        assert_eq!(catalog.packs.len(), 1);
        assert_eq!(catalog.packs[0].dialect, CompanionPackDialect::CodexTuiV1);
        assert_eq!(catalog.packs[0].compatibility, "compatible");
        assert_eq!(catalog.packs[0].frame, default_codex_frame(9));
        let managed = root.path().join("managed");
        let (_, bytes) = read_companion_asset(
            &managed,
            Some(root.path()),
            "seedy",
            &catalog.packs[0].content_hash,
        )
        .unwrap();
        assert_eq!(bytes, fs::read(package.join("spritesheet.png")).unwrap());
        assert!(read_companion_asset(&managed, Some(root.path()), "seedy", "outdated").is_err());
        assert!(validate_pack_id("builtin:miso").is_err());
        assert_eq!(
            companion_animation_for_state(CompanionState::Coding, &catalog.packs[0].animations)
                .as_deref(),
            Some("running")
        );

        let installed = managed.join("seedy");
        fs::create_dir_all(&installed).unwrap();
        fs::copy(
            package.join("spritesheet.png"),
            installed.join("spritesheet.png"),
        )
        .unwrap();
        fs::write(
            installed.join("pet.json"),
            fs::read_to_string(package.join("pet.json"))
                .unwrap()
                .replace("Seedy", "Ziggy"),
        )
        .unwrap();
        let merged = scan_companion_packs(&managed, Some(root.path()));
        assert!(merged.errors.is_empty());
        assert_eq!(merged.packs.len(), 1);
        assert!(merged.packs[0].managed);
        assert_eq!(merged.packs[0].display_name, "Ziggy");
    }

    #[test]
    fn codex_v2_is_feature_detected_and_unknown_versions_fail_closed() {
        let root = tempfile::tempdir().expect("tempdir");
        let package = root.path().join("v2-pet");
        fs::create_dir_all(&package).unwrap();
        write_test_atlas(&package.join("spritesheet.png"), 1536, 2288);
        let manifest = package.join("pet.json");
        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "v2-pet",
                "displayName": "V2 Pet",
                "spriteVersionNumber": 2,
                "spritesheetPath": "spritesheet.png"
            }))
            .unwrap(),
        )
        .unwrap();

        let loaded = load_companion_pack(&manifest, false).expect("load v2 fixture");
        assert_eq!(loaded.dialect, CompanionPackDialect::CodexDesktopV2);
        assert_eq!(loaded.compatibility, "experimental");
        assert_eq!(loaded.experimental_features, vec!["directional_look_rows"]);
        assert_eq!(loaded.animations["idle"].frames, vec![0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(loaded.animations["waving"].frames, vec![24, 25, 26, 27]);
        assert_eq!(
            loaded.animations["jumping"].frames,
            vec![32, 33, 34, 35, 36]
        );
        assert_eq!(
            loaded.animations["running"].frames,
            vec![56, 57, 58, 59, 60, 61]
        );
        assert_eq!(loaded.animations["look0"].frames, vec![72]);
        assert_eq!(loaded.animations["look15"].frames, vec![87]);

        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "v2-explicit-pet",
                "displayName": "V2 Explicit Pet",
                "spriteVersionNumber": 2,
                "spritesheetPath": "spritesheet.png",
                "animations": {
                    "idle": { "frames": [0, 2, 4], "fps": 6, "loop": true },
                    "look0": { "frames": [73], "fps": 1, "loop": true }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let explicit = load_companion_pack(&manifest, false).expect("load explicit v2 fixture");
        assert_eq!(explicit.animations["idle"].frames, vec![0, 2, 4]);
        assert_eq!(
            explicit.animations["look0"].frames,
            vec![73],
            "an authored direction must not be overwritten"
        );
        assert_eq!(
            explicit.animations["look15"].frames,
            vec![87],
            "missing v2 look directions must be supplemented"
        );
        assert_eq!(
            explicit.animations["look15"].fallback.as_deref(),
            Some("idle")
        );

        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "v2-no-idle-pet",
                "displayName": "V2 No Idle Pet",
                "spriteVersionNumber": 2,
                "spritesheetPath": "spritesheet.png",
                "animations": {
                    "running": { "frames": [56, 57], "fps": 8, "loop": true }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let without_idle =
            load_companion_pack(&manifest, false).expect("load explicit v2 fixture without idle");
        assert!(!without_idle.animations.contains_key("idle"));
        assert_eq!(without_idle.animations["look0"].fallback, None);

        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "future-pet",
                "displayName": "Future Pet",
                "spriteVersionNumber": 3,
                "spritesheetPath": "spritesheet.png"
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(load_companion_pack(&manifest, false)
            .expect_err("unknown versions must not be guessed")
            .to_string()
            .contains("spriteVersionNumber 3"));
    }

    #[test]
    fn rejects_decoded_geometry_mismatch_and_manifest_path_escape() {
        let root = tempfile::tempdir().expect("tempdir");
        let package = root.path().join("unsafe-pet");
        fs::create_dir_all(&package).unwrap();
        write_test_atlas(&package.join("spritesheet.png"), 32, 32);
        let manifest = package.join("pet.json");
        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "unsafe-pet",
                "displayName": "Unsafe Pet",
                "spritesheetPath": "spritesheet.png"
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(load_companion_pack(&manifest, false)
            .expect_err("wrong atlas geometry must fail")
            .to_string()
            .contains("expected 1536x1872"));

        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "unsafe-pet",
                "displayName": "Unsafe Pet",
                "spritesheetPath": "../spritesheet.png"
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(load_companion_pack(&manifest, false).is_err());
    }

    #[test]
    fn rejects_managed_manifest_id_directory_mismatch() {
        let root = tempfile::tempdir().expect("tempdir");
        let package = root.path().join("other");
        fs::create_dir_all(&package).unwrap();
        write_test_atlas(&package.join("spritesheet.png"), 32, 32);
        let manifest = package.join("pet.json");
        fs::write(
            &manifest,
            serde_json::to_vec(&serde_json::json!({
                "id": "victim",
                "displayName": "Mismatched Pack",
                "spritesheetPath": "spritesheet.png"
            }))
            .unwrap(),
        )
        .unwrap();

        assert!(load_companion_pack(&manifest, true)
            .expect_err("managed identity must be bound to its directory")
            .to_string()
            .contains("directory must match"));
    }

    #[test]
    fn rejects_atlas_over_decoded_cache_budget() {
        assert!(validate_decoded_spritesheet_budget(1536, 2288).is_ok());
        assert!(validate_decoded_spritesheet_budget(8192, 8192)
            .expect_err("large compressed atlases must fail before WebView decode")
            .to_string()
            .contains("decoded cache limit"));
    }
}
