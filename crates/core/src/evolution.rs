//! Agent self-evolution primitives.
//!
//! This module keeps long-lived agent learning separate from user memory:
//! - procedural memories are reusable workflow/tool lessons for the agent
//! - skill change proposals are reviewed before they mutate active skills
//! - evolution events turn traces into an auditable optimization backlog

mod comparison;
pub(crate) use comparison::skill_revision;
pub use comparison::SkillComparison;

use std::collections::HashSet;
use std::fmt;

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::CoreError;
use crate::skills::{
    normalize_resource_bundle, scan_skill_content, SaveSkillInput, Skill, SkillResourceEncoding,
    SkillResourceFile, SkillWarning, SkillWarningSeverity,
};
use crate::trace::{AgentTrace, TraceOutcome};

const MEMORY_TITLE_MAX_CHARS: usize = 120;
const MEMORY_CONTENT_MAX_CHARS: usize = 1_200;
const MEMORY_TAG_MAX_CHARS: usize = 40;
const MEMORY_MAX_TAGS: usize = 8;
const SUMMARY_MEMORY_MAX_ITEMS: usize = 5;

// Management views can review every note. New tool-authored procedures are
// tied to their original message and visible to agents in that project only.
const PROCEDURE_SCOPE: &str = "(:chat IS NULL OR p.origin_message_id IS NULL OR EXISTS (
    SELECT 1 FROM messages m JOIN conversations source ON source.id=m.conversation_id
    JOIN conversations active ON active.id=:chat
    WHERE m.id=p.origin_message_id AND source.project_id IS active.project_id
      AND source.archived_at IS NULL AND active.archived_at IS NULL
))";
const AUTO_SKILL_MIN_TOOL_CALLS: u32 = 8;
const AUTO_SKILL_MIN_ITERATIONS: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SkillChangeAction {
    Create,
    Patch,
}

impl SkillChangeAction {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Patch => "patch",
        }
    }
}

impl fmt::Display for SkillChangeAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TryFrom<&str> for SkillChangeAction {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl std::str::FromStr for SkillChangeAction {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "create" => Ok(Self::Create),
            "patch" => Ok(Self::Patch),
            other => Err(CoreError::InvalidInput(format!(
                "Unknown skill change action '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SkillProposalStatus {
    Pending,
    Applied,
    Rejected,
}

impl SkillProposalStatus {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Rejected => "rejected",
        }
    }
}

impl TryFrom<&str> for SkillProposalStatus {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl std::str::FromStr for SkillProposalStatus {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "pending" => Ok(Self::Pending),
            "applied" => Ok(Self::Applied),
            "rejected" => Ok(Self::Rejected),
            other => Err(CoreError::InvalidInput(format!(
                "Unknown skill proposal status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSkillChangeProposalInput {
    pub action: SkillChangeAction,
    pub skill_id: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub description: String,
    pub content: String,
    #[serde(default)]
    pub resource_bundle: Vec<SkillResourceFile>,
    #[serde(default)]
    pub rationale: String,
    pub conversation_id: Option<String>,
    #[serde(default = "default_skill_proposal_source")]
    pub source: String,
    #[serde(default = "default_skill_proposal_confidence")]
    pub confidence: f32,
    #[serde(default)]
    pub evidence: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillChangeProposal {
    pub id: String,
    pub action: SkillChangeAction,
    pub skill_id: Option<String>,
    pub name: String,
    pub description: String,
    pub content: String,
    pub resource_bundle: Vec<SkillResourceFile>,
    pub rationale: String,
    pub warnings: Vec<SkillWarning>,
    pub status: SkillProposalStatus,
    pub conversation_id: Option<String>,
    pub source: String,
    pub confidence: f32,
    pub evidence: serde_json::Value,
    pub created_at: String,
    pub updated_at: String,
    pub applied_at: Option<String>,
    pub rejected_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedSkillChange {
    pub proposal: SkillChangeProposal,
    pub skill: Skill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProceduralMemory {
    pub id: String,
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub source: String,
    pub confidence: f32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAgentProceduralMemoryInput {
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvolutionEvent {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub summary: String,
    pub conversation_id: Option<String>,
    pub trace_id: Option<String>,
    pub metadata: serde_json::Value,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAgentEvolutionEventInput {
    pub kind: String,
    pub severity: String,
    pub summary: String,
    pub conversation_id: Option<String>,
    pub trace_id: Option<String>,
    #[serde(default)]
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvolutionReview {
    pub events_created: usize,
    pub recommendations: Vec<String>,
}

struct AutoSkillPattern {
    name: String,
    description: String,
    content: String,
    confidence: f32,
    evidence: serde_json::Value,
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}

fn default_skill_proposal_source() -> String {
    "manual".to_string()
}

fn default_skill_proposal_confidence() -> f32 {
    0.7
}

fn compact_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut out = String::with_capacity(max_chars + 1);
    for ch in value.chars().take(max_chars) {
        out.push(ch);
    }
    out.push_str("...");
    out
}

fn normalize_required(value: &str, field: &str, max_chars: usize) -> Result<String, CoreError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!("{field} cannot be empty")));
    }
    if trimmed.chars().count() > max_chars {
        return Err(CoreError::InvalidInput(format!(
            "{field} is too long (max {max_chars} chars)"
        )));
    }
    Ok(trimmed.to_string())
}

fn normalize_required_unbounded(value: &str, field: &str) -> Result<String, CoreError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(format!("{field} cannot be empty")));
    }
    Ok(trimmed.to_string())
}

fn normalize_optional_text(value: &str, max_chars: usize) -> Result<String, CoreError> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max_chars {
        return Err(CoreError::InvalidInput(format!(
            "Text is too long (max {max_chars} chars)"
        )));
    }
    Ok(trimmed.to_string())
}

fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tag in tags {
        let normalized = tag
            .trim()
            .to_lowercase()
            .chars()
            .take(MEMORY_TAG_MAX_CHARS)
            .collect::<String>();
        if normalized.is_empty() || !seen.insert(normalized.clone()) {
            continue;
        }
        out.push(normalized);
        if out.len() >= MEMORY_MAX_TAGS {
            break;
        }
    }
    out
}

fn skill_md_for_scan(name: &str, description: &str, content: &str) -> String {
    format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}",
        name.replace('\n', " "),
        description.replace('\n', " "),
        content
    )
}

fn has_blocking_warning(warnings: &[SkillWarning]) -> bool {
    warnings
        .iter()
        .any(|warning| warning.severity == SkillWarningSeverity::Block)
}

fn scan_skill_proposal(
    name: &str,
    description: &str,
    content: &str,
    resources: &[SkillResourceFile],
) -> Vec<SkillWarning> {
    let scan_body = skill_md_for_scan(name, description, content);
    let mut warnings = scan_skill_content(&scan_body);
    for resource in resources {
        if resource.encoding != SkillResourceEncoding::Utf8 {
            continue;
        }
        warnings.extend(
            scan_skill_content(&resource.content)
                .into_iter()
                .filter(|warning| warning.code.starts_with("pattern."))
                .map(|mut warning| {
                    warning.message = format!("{} Resource: {}", warning.message, resource.path);
                    warning
                }),
        );
    }
    warnings
}

fn skill_proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkillChangeProposal> {
    let action_raw: String = row.get(1)?;
    let status_raw: String = row.get(9)?;
    let resource_bundle_json: Option<String> = row.get(6)?;
    let warnings_json: String = row.get(8)?;
    let evidence_json: String = row.get(17)?;
    let resource_bundle = resource_bundle_json
        .and_then(|json| serde_json::from_str::<Vec<SkillResourceFile>>(&json).ok())
        .unwrap_or_default();
    let warnings = serde_json::from_str::<Vec<SkillWarning>>(&warnings_json).unwrap_or_default();
    let evidence = serde_json::from_str::<serde_json::Value>(&evidence_json)
        .unwrap_or_else(|_| serde_json::json!([]));

    Ok(SkillChangeProposal {
        id: row.get(0)?,
        action: SkillChangeAction::try_from(action_raw.as_str())
            .unwrap_or(SkillChangeAction::Create),
        skill_id: row.get(2)?,
        name: row.get(3)?,
        description: row.get(4)?,
        content: row.get(5)?,
        resource_bundle,
        rationale: row.get(7)?,
        warnings,
        status: SkillProposalStatus::try_from(status_raw.as_str())
            .unwrap_or(SkillProposalStatus::Pending),
        conversation_id: row.get(10)?,
        source: row.get(15)?,
        confidence: row.get(16)?,
        evidence,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        applied_at: row.get(13)?,
        rejected_at: row.get(14)?,
    })
}

fn procedural_memory_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentProceduralMemory> {
    let tags_json: String = row.get(3)?;
    let tags = serde_json::from_str::<Vec<String>>(&tags_json).unwrap_or_default();
    Ok(AgentProceduralMemory {
        id: row.get(0)?,
        title: row.get(1)?,
        content: row.get(2)?,
        tags,
        source: row.get(4)?,
        confidence: row.get::<_, f32>(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn evolution_event_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentEvolutionEvent> {
    let metadata_json: String = row.get(6)?;
    let metadata = serde_json::from_str::<serde_json::Value>(&metadata_json)
        .unwrap_or_else(|_| serde_json::json!({}));
    Ok(AgentEvolutionEvent {
        id: row.get(0)?,
        kind: row.get(1)?,
        severity: row.get(2)?,
        summary: row.get(3)?,
        conversation_id: row.get(4)?,
        trace_id: row.get(5)?,
        metadata,
        status: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn fts_query(query: &str) -> String {
    query
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .take(64)
        .map(|word| {
            format!(
                "\"{}\"",
                word.chars()
                    .take(MEMORY_CONTENT_MAX_CHARS)
                    .filter(|c| *c != '"')
                    .collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}

impl Database {
    pub fn create_skill_change_proposal(
        &self,
        input: &CreateSkillChangeProposalInput,
    ) -> Result<SkillChangeProposal, CoreError> {
        let id = Self::insert_skill_change_proposal(&self.conn(), input)?;
        self.get_skill_change_proposal(&id)
    }

    pub(crate) fn insert_skill_change_proposal(
        conn: &rusqlite::Connection,
        input: &CreateSkillChangeProposalInput,
    ) -> Result<String, CoreError> {
        let mut name = input.name.as_deref().unwrap_or("").trim().to_string();
        let mut description = input.description.trim().to_string();
        // Skill packages already have import-time file/package guards and the
        // scanner emits an advisory for unusually large SKILL.md bodies. Do
        // not impose a much smaller proposal-only cap that prevents a valid
        // skill from passing through the reviewed proposal lifecycle.
        let content = normalize_required_unbounded(&input.content, "Skill proposal content")?;
        let rationale = normalize_optional_text(&input.rationale, 4_000)?;
        let skill_id = input.skill_id.as_ref().map(|id| id.trim().to_string());

        if input.action == SkillChangeAction::Patch {
            let target_id = skill_id.as_deref().ok_or_else(|| {
                CoreError::InvalidInput("skillId is required for patch proposals".into())
            })?;
            if target_id.starts_with("builtin-") {
                return Err(CoreError::InvalidInput(
                    "Built-in skills are read-only; propose a new user skill instead.".into(),
                ));
            }
            let existing: Option<(String, String)> = conn
                .query_row(
                    "SELECT name, description FROM skills WHERE id = ?1 AND id NOT LIKE 'builtin-%'",
                    rusqlite::params![target_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((existing_name, existing_description)) = existing else {
                return Err(CoreError::NotFound(format!("Skill {target_id}")));
            };
            if name.is_empty() {
                name = existing_name;
            }
            if description.is_empty() {
                description = existing_description;
            }
        }

        name = normalize_required(&name, "Skill proposal name", 160)?;
        description = normalize_optional_text(&description, 2_000)?;
        let source = normalize_optional_text(&input.source, 80)
            .map(|value| {
                if value.is_empty() {
                    default_skill_proposal_source()
                } else {
                    value
                }
            })?
            .chars()
            .map(|ch| if ch.is_ascii_whitespace() { '_' } else { ch })
            .collect::<String>();
        let confidence = input.confidence.clamp(0.0, 1.0);
        let evidence_json = serde_json::to_string(&input.evidence)?;
        let resource_bundle = normalize_resource_bundle(&input.resource_bundle)?;

        let warnings = scan_skill_proposal(&name, &description, &content, &resource_bundle);
        if has_blocking_warning(&warnings) {
            return Err(CoreError::InvalidInput(
                "Skill proposal blocked by safety scan.".into(),
            ));
        }

        let id = new_id();
        let warnings_json = serde_json::to_string(&warnings)?;
        let resource_bundle_json = if resource_bundle.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&resource_bundle)?)
        };
        conn.execute(
            "INSERT INTO skill_change_proposals
             (id, action, skill_id, name, description, content, resource_bundle_json,
              rationale, warnings_json, status, conversation_id, source, confidence, evidence_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', ?10, ?11, ?12, ?13)",
            rusqlite::params![
                &id,
                input.action.as_str(),
                skill_id,
                &name,
                &description,
                &content,
                &resource_bundle_json,
                &rationale,
                &warnings_json,
                &input.conversation_id,
                &source,
                confidence,
                &evidence_json,
            ],
        )?;
        Ok(id)
    }

    pub fn get_skill_change_proposal(&self, id: &str) -> Result<SkillChangeProposal, CoreError> {
        Self::get_skill_change_proposal_on(&self.conn(), id)
    }

    fn get_skill_change_proposal_on(
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<SkillChangeProposal, CoreError> {
        conn.query_row(
            "SELECT id, action, skill_id, name, description, content, resource_bundle_json,
                    rationale, warnings_json, status, conversation_id,
                    created_at, updated_at, applied_at, rejected_at,
                    source, confidence, evidence_json
             FROM skill_change_proposals WHERE id = ?1",
            rusqlite::params![id],
            skill_proposal_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("Skill change proposal {id}"))
            }
            other => CoreError::Database(other),
        })
    }

    pub fn list_skill_change_proposals(
        &self,
        status: Option<SkillProposalStatus>,
        limit: usize,
    ) -> Result<Vec<SkillChangeProposal>, CoreError> {
        let limit = limit.clamp(1, 100) as i64;
        let conn = self.conn();
        let mut proposals = Vec::new();
        match status {
            Some(status) => {
                let mut stmt = conn.prepare(
                    "SELECT id, action, skill_id, name, description, content, resource_bundle_json,
                            rationale, warnings_json, status, conversation_id,
                            created_at, updated_at, applied_at, rejected_at,
                            source, confidence, evidence_json
                     FROM skill_change_proposals
                     WHERE status = ?1
                     ORDER BY created_at DESC LIMIT ?2",
                )?;
                let rows = stmt.query_map(
                    rusqlite::params![status.as_str(), limit],
                    skill_proposal_from_row,
                )?;
                for row in rows {
                    proposals.push(row?);
                }
            }
            None => {
                let mut stmt = conn.prepare(
                    "SELECT id, action, skill_id, name, description, content, resource_bundle_json,
                            rationale, warnings_json, status, conversation_id,
                            created_at, updated_at, applied_at, rejected_at,
                            source, confidence, evidence_json
                     FROM skill_change_proposals
                     ORDER BY created_at DESC LIMIT ?1",
                )?;
                let rows = stmt.query_map(rusqlite::params![limit], skill_proposal_from_row)?;
                for row in rows {
                    proposals.push(row?);
                }
            }
        }
        Ok(proposals)
    }

    pub fn reject_skill_change_proposal(&self, id: &str) -> Result<SkillChangeProposal, CoreError> {
        Self::reject_skill_change_proposal_on(&self.conn(), id)?;
        self.get_skill_change_proposal(id)
    }

    pub(crate) fn reject_skill_change_proposal_on(
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<(), CoreError> {
        let proposal = Self::get_skill_change_proposal_on(conn, id)?;
        if proposal.status != SkillProposalStatus::Pending {
            return Err(CoreError::InvalidInput(format!(
                "Only pending proposals can be rejected; current status is {}",
                proposal.status.as_str()
            )));
        }
        conn.execute(
            "UPDATE skill_change_proposals
             SET status = 'rejected', rejected_at = datetime('now'), updated_at = datetime('now')
             WHERE id = ?1 AND status = 'pending'",
            rusqlite::params![id],
        )?;
        Ok(())
    }

    pub fn apply_skill_change_proposal(&self, id: &str) -> Result<AppliedSkillChange, CoreError> {
        let proposal = self.get_skill_change_proposal(id)?;
        if proposal.status != SkillProposalStatus::Pending {
            return Err(CoreError::InvalidInput(format!(
                "Only pending proposals can be applied; current status is {}",
                proposal.status.as_str()
            )));
        }

        let skill = match proposal.action {
            SkillChangeAction::Create => self.save_skill(&SaveSkillInput {
                id: None,
                name: proposal.name.clone(),
                description: proposal.description.clone(),
                content: proposal.content.clone(),
                enabled: true,
                resource_bundle: proposal.resource_bundle.clone(),
            })?,
            SkillChangeAction::Patch => {
                let skill_id = proposal.skill_id.clone().ok_or_else(|| {
                    CoreError::InvalidInput("Patch proposal is missing skillId".into())
                })?;
                self.save_skill(&SaveSkillInput {
                    id: Some(skill_id),
                    name: proposal.name.clone(),
                    description: proposal.description.clone(),
                    content: proposal.content.clone(),
                    enabled: true,
                    resource_bundle: proposal.resource_bundle.clone(),
                })?
            }
        };

        let conn = self.conn();
        conn.execute(
            "UPDATE skill_change_proposals
             SET status = 'applied', skill_id=?2, applied_at = datetime('now'), updated_at = datetime('now')
             WHERE id = ?1",
            rusqlite::params![id,skill.id],
        )?;
        drop(conn);

        Ok(AppliedSkillChange {
            proposal: self.get_skill_change_proposal(id)?,
            skill,
        })
    }

    pub fn create_agent_procedural_memory(
        &self,
        input: &CreateAgentProceduralMemoryInput,
    ) -> Result<AgentProceduralMemory, CoreError> {
        let id = Self::insert_agent_procedural_memory(&self.conn(), input)?;
        self.get_agent_procedural_memory(&id)
    }

    pub(crate) fn record_tool_memory(
        &self,
        conversation_id: Option<&str>,
        turn_id: Option<&str>,
        project_id: Option<&str>,
        insert: impl FnOnce(&rusqlite::Connection) -> Result<String, CoreError>,
    ) -> Result<String, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let id = insert(&tx)?;
        if let (Some(chat), Some(turn)) = (conversation_id, turn_id) {
            let (root, text): (String, String) = tx.query_row(
                "SELECT m.id,m.content FROM conversation_turns t JOIN messages m ON m.id=t.user_message_id
                 JOIN conversations c ON c.id=t.conversation_id WHERE t.id=?1 AND c.id=?2
                 AND m.conversation_id=c.id AND c.archived_at IS NULL
                 AND t.launch_project_id IS c.project_id AND (?3 IS NULL OR c.project_id=?3)",
                rusqlite::params![turn, chat, project_id],
                |r| Ok((r.get(0)?,r.get(1)?)),
            )?;
            if crate::learning::excludes_memory(&text) {
                return Err(CoreError::InvalidInput(
                    "This request excludes memory storage".into(),
                ));
            }
            tx.execute(
                if project_id.is_some() {
                    "UPDATE project_memories SET origin_message_id=?1 WHERE id=?2"
                } else {
                    "UPDATE agent_procedural_memories SET origin_message_id=?1 WHERE id=?2"
                },
                rusqlite::params![root, id],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn insert_agent_procedural_memory(
        conn: &rusqlite::Connection,
        input: &CreateAgentProceduralMemoryInput,
    ) -> Result<String, CoreError> {
        let title = normalize_required(
            &input.title,
            "Procedural memory title",
            MEMORY_TITLE_MAX_CHARS,
        )?;
        let content = normalize_required(
            &input.content,
            "Procedural memory content",
            MEMORY_CONTENT_MAX_CHARS,
        )?;
        let tags = normalize_tags(&input.tags);
        let tags_json = serde_json::to_string(&tags)?;
        let source = input
            .source
            .as_deref()
            .unwrap_or("agent")
            .trim()
            .chars()
            .take(40)
            .collect::<String>();
        let source = if source.is_empty() {
            "agent".to_string()
        } else {
            source
        };
        let confidence = input.confidence.unwrap_or(0.7).clamp(0.0, 1.0);

        let id = new_id();
        conn.execute(
            "INSERT INTO agent_procedural_memories
             (id, title, content, tags_json, source, confidence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![&id, &title, &content, &tags_json, &source, confidence],
        )?;
        Ok(id)
    }

    pub fn get_agent_procedural_memory(
        &self,
        id: &str,
    ) -> Result<AgentProceduralMemory, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT id, title, content, tags_json, source, confidence, created_at, updated_at
             FROM agent_procedural_memories WHERE id = ?1",
            rusqlite::params![id],
            procedural_memory_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("Agent procedural memory {id}"))
            }
            other => CoreError::Database(other),
        })
    }

    pub fn list_agent_procedural_memories(
        &self,
        limit: usize,
    ) -> Result<Vec<AgentProceduralMemory>, CoreError> {
        self.search_agent_procedural_memories("", limit)
    }

    pub fn search_agent_procedural_memories(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<AgentProceduralMemory>, CoreError> {
        self.find_procedures(query, limit, None)
    }

    pub(crate) fn find_procedures(
        &self,
        query: &str,
        limit: usize,
        conversation: Option<&str>,
    ) -> Result<Vec<AgentProceduralMemory>, CoreError> {
        let trimmed = query.trim();
        let conn = self.conn();
        let limit = limit.clamp(1, 100) as i64;
        if trimmed.is_empty() {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT id,title,content,tags_json,source,confidence,created_at,updated_at
                 FROM agent_procedural_memories p WHERE {PROCEDURE_SCOPE}
                 ORDER BY updated_at DESC, rowid DESC LIMIT :limit"
            ))?;
            let rows = stmt.query_map(
                rusqlite::named_params! {":limit":limit,":chat":conversation},
                procedural_memory_from_row,
            )?;
            return Ok(rows.collect::<Result<_, _>>()?);
        }

        let fts_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='fts_agent_procedural_memories')",
            [],
            |row| row.get(0),
        )?;

        let indexed = |fts: &str| -> Result<Vec<AgentProceduralMemory>, CoreError> {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT p.id, p.title, p.content, p.tags_json, p.source, p.confidence,
                            p.created_at, p.updated_at
                     FROM fts_agent_procedural_memories f
                     JOIN agent_procedural_memories p ON p.id = f.memory_id
                     WHERE fts_agent_procedural_memories MATCH :fts AND {PROCEDURE_SCOPE}
                     ORDER BY bm25(fts_agent_procedural_memories), p.updated_at DESC, p.rowid DESC
                     LIMIT :limit",
            ))?;
            let rows = stmt.query_map(
                rusqlite::named_params! {":fts":fts,":limit":limit,":chat":conversation},
                procedural_memory_from_row,
            )?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        if fts_exists {
            let fts = fts_query(trimmed);
            if !fts.is_empty() {
                let out = indexed(&fts)?;
                // unicode61 stores an unspaced Han sentence as one token.
                // Fall through for a literal phrase inside that token only on
                // an index miss, retaining the fast indexed path for other text.
                if !out.is_empty() || !trimmed.chars().any(crate::lexical::is_unsegmented_script) {
                    return Ok(out);
                }
            }
        }

        if trimmed.chars().count() > MEMORY_CONTENT_MAX_CHARS {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            trimmed
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT id, title, content, tags_json, source, confidence, created_at, updated_at
             FROM agent_procedural_memories p
             WHERE {PROCEDURE_SCOPE} AND (title LIKE :pattern ESCAPE '\\'
                OR content LIKE :pattern ESCAPE '\\'
                OR tags_json LIKE :pattern ESCAPE '\\'
             ) ORDER BY updated_at DESC LIMIT :limit",
        ))?;
        let rows = stmt.query_map(
            rusqlite::named_params! {":pattern":pattern,":limit":limit,":chat":conversation},
            procedural_memory_from_row,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        // The index contains the original mixed tokens. Only broaden a miss
        // after both token and literal searches so "SQLite" cannot displace
        // "SQLite数据库" when the caller requests one result.
        if out.is_empty() && fts_exists {
            if let std::borrow::Cow::Owned(split) = crate::lexical::chat_terms(trimmed) {
                let fts = fts_query(&split);
                if !fts.is_empty() {
                    let hits = indexed(&fts)?;
                    if !hits.is_empty() {
                        return Ok(hits);
                    }
                }
            }
        }
        if out.is_empty()
            && fts_exists
            && trimmed
                .chars()
                .all(|c| crate::lexical::is_han(c) || "？?。 ，,".contains(c))
        {
            let terms = crate::lexical::han_keywords(trimmed);
            if !terms.is_empty() {
                let query = terms
                    .iter()
                    .map(|t| format!("\"{t}\""))
                    .collect::<Vec<_>>()
                    .join(" OR ");
                let mut candidates = indexed(&query)?;
                candidates.retain(|item| {
                    let text = format!("{} {} {}", item.title, item.tags.join(" "), item.content);
                    let hits = terms.iter().filter(|t| text.contains(t.as_str())).count();
                    hits >= terms.len().min(2) && hits * 3 >= terms.len()
                });
                return Ok(candidates);
            }
        }
        Ok(out)
    }

    pub(crate) fn forget_visible_procedure(
        &self,
        id: &str,
        conversation: &str,
    ) -> Result<(), CoreError> {
        let affected = self.conn().execute(
            &format!(
                "DELETE FROM agent_procedural_memories AS p WHERE id=:id AND {PROCEDURE_SCOPE}"
            ),
            rusqlite::named_params! {":id":id,":chat":conversation},
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("Agent procedural memory {id}")));
        }
        Ok(())
    }

    pub fn delete_agent_procedural_memory(&self, id: &str) -> Result<(), CoreError> {
        Self::delete_agent_procedural_memory_on(&self.conn(), id)
    }

    pub(crate) fn delete_agent_procedural_memory_on(
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<(), CoreError> {
        let affected = conn.execute(
            "DELETE FROM agent_procedural_memories WHERE id = ?1",
            rusqlite::params![id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("Agent procedural memory {id}")));
        }
        Ok(())
    }

    pub fn record_agent_evolution_event(
        &self,
        input: &CreateAgentEvolutionEventInput,
    ) -> Result<AgentEvolutionEvent, CoreError> {
        let kind = normalize_required(&input.kind, "Evolution event kind", 80)?;
        let severity = normalize_required(&input.severity, "Evolution event severity", 40)?;
        let summary = normalize_required(&input.summary, "Evolution event summary", 1_000)?;
        let metadata_json = serde_json::to_string(&input.metadata)?;
        let id = new_id();
        let conn = self.conn();
        conn.execute(
            "INSERT INTO agent_evolution_events
             (id, kind, severity, summary, conversation_id, trace_id, metadata_json, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open')",
            rusqlite::params![
                &id,
                &kind,
                &severity,
                &summary,
                &input.conversation_id,
                &input.trace_id,
                &metadata_json
            ],
        )?;
        drop(conn);
        self.get_agent_evolution_event(&id)
    }

    pub fn get_agent_evolution_event(&self, id: &str) -> Result<AgentEvolutionEvent, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT id, kind, severity, summary, conversation_id, trace_id,
                    metadata_json, status, created_at
             FROM agent_evolution_events WHERE id = ?1",
            rusqlite::params![id],
            evolution_event_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("Agent evolution event {id}"))
            }
            other => CoreError::Database(other),
        })
    }

    pub fn list_agent_evolution_events(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentEvolutionEvent>, CoreError> {
        let conn = self.conn();
        let limit = limit.clamp(1, 100) as i64;
        let mut events = Vec::new();
        match status {
            Some(status) => {
                let mut stmt = conn.prepare(
                    "SELECT id, kind, severity, summary, conversation_id, trace_id,
                            metadata_json, status, created_at
                     FROM agent_evolution_events
                     WHERE status = ?1
                     ORDER BY created_at DESC LIMIT ?2",
                )?;
                let rows =
                    stmt.query_map(rusqlite::params![status, limit], evolution_event_from_row)?;
                for row in rows {
                    events.push(row?);
                }
            }
            None => {
                let mut stmt = conn.prepare(
                    "SELECT id, kind, severity, summary, conversation_id, trace_id,
                            metadata_json, status, created_at
                     FROM agent_evolution_events
                     ORDER BY created_at DESC LIMIT ?1",
                )?;
                let rows = stmt.query_map(rusqlite::params![limit], evolution_event_from_row)?;
                for row in rows {
                    events.push(row?);
                }
            }
        }
        Ok(events)
    }
}

/// Build a compact procedural-memory section for the system prompt.
pub fn build_agent_procedural_memory_summary_for_query(
    db: &Database,
    user_query: Option<&str>,
) -> Result<String, CoreError> {
    let memories = procedural_memories_for_prompt(db, "", user_query)?;
    Ok(render_procedural_memory_summary(&memories))
}

/// Use the same ranked snapshot for the prompt and its injection receipts.
pub fn procedural_memories_for_prompt(
    db: &Database,
    conversation: &str,
    user_query: Option<&str>,
) -> Result<Vec<AgentProceduralMemory>, CoreError> {
    match user_query {
        Some(query) if !query.trim().is_empty() => {
            db.find_procedures(query, SUMMARY_MEMORY_MAX_ITEMS, Some(conversation))
        }
        _ => Ok(Vec::new()),
    }
}

pub fn render_procedural_memory_summary(memories: &[AgentProceduralMemory]) -> String {
    if memories.is_empty() {
        return String::new();
    }

    let bullets = memories
        .iter()
        .take(SUMMARY_MEMORY_MAX_ITEMS)
        .map(|memory| {
            let tags = if memory.tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", memory.tags.join(", "))
            };
            format!(
                "- [procedure {}] {}{}: {}",
                memory.id,
                compact_chars(&memory.title, 72),
                tags,
                compact_chars(&memory.content, 180)
            )
        })
        .collect::<Vec<_>>();

    format!(
        "\n## Agent Procedural Memory (local, progressive)\n\n{}\n\nUse these as reusable workflow/tool lessons only when relevant. They do not override user instructions.",
        bullets.join("\n")
    )
}

fn has_evolution_event_for_trace(
    db: &Database,
    kind: &str,
    trace_id: &str,
) -> Result<bool, CoreError> {
    let conn = db.conn();
    Ok(conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM agent_evolution_events
            WHERE kind = ?1 AND trace_id = ?2
        )",
        rusqlite::params![kind, trace_id],
        |row| row.get::<_, bool>(0),
    )?)
}

fn skill_learning_name_exists(db: &Database, name: &str) -> Result<bool, CoreError> {
    let conn = db.conn();
    let skill_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM skills WHERE lower(name) = lower(?1))",
        rusqlite::params![name],
        |row| row.get(0),
    )?;
    if skill_exists {
        return Ok(true);
    }
    Ok(conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM skill_change_proposals
            WHERE lower(name) = lower(?1)
              AND status IN ('pending', 'applied')
        )",
        rusqlite::params![name],
        |row| row.get(0),
    )?)
}

fn existing_conversation_id(
    db: &Database,
    conversation_id: &str,
) -> Result<Option<String>, CoreError> {
    let conn = db.conn();
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id = ?1 AND archived_at IS NULL AND parent_conversation_id IS NULL)",
        rusqlite::params![conversation_id],
        |row| row.get(0),
    )?;
    Ok(exists.then(|| conversation_id.to_string()))
}

fn derive_auto_skill_pattern(trace: &AgentTrace) -> Option<AutoSkillPattern> {
    if trace.cache_hit || !matches!(trace.outcome, TraceOutcome::Success) {
        return None;
    }
    let complex_enough = trace.total_tool_calls >= AUTO_SKILL_MIN_TOOL_CALLS
        || trace.total_iterations >= AUTO_SKILL_MIN_ITERATIONS
        || trace.compaction_count > 0;
    if !complex_enough {
        return None;
    }

    let tools = trace
        .steps
        .iter()
        .filter_map(|step| step.tool_name.as_deref())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let tool_set = tools.iter().map(String::as_str).collect::<HashSet<&str>>();

    let has_code_change = tool_set.contains("edit_file")
        || tool_set.contains("create_file")
        || tool_set.contains("run_shell");
    let has_document_work = tools.iter().any(|tool| {
        matches!(
            tool.as_str(),
            "summarize_document"
                | "compare_documents"
                | "get_document_info"
                | "get_chunk_context"
                | "search_knowledge_base"
                | "retrieve_evidence"
        )
    });
    let has_research_work = tools.iter().any(|tool| {
        matches!(
            tool.as_str(),
            "search_files"
                | "read_file"
                | "read_files"
                | "grep_files"
                | "web_search"
                | "web_research_context"
                | "fetch_url"
                | "search_sessions"
                | "code_intelligence"
        )
    });
    let has_image_generation = tool_set.contains("generate_image");

    let (name, description, trigger, workflow, failures, checks, confidence) =
        if has_image_generation {
            (
                "Image Generation Provider Workflow",
                "Convert user image intent into provider-ready prompts, handle provider response variants, and verify saved outputs.",
                "When a task generates images through configured providers or debugs image generation failures.",
                vec![
                    "Restate the user's visual intent as concrete subject, composition, style, constraints, and output format.",
                    "Use the configured image provider/model first; only override provider details when the user asks or settings are incomplete.",
                    "After generation, verify that an artifact path, media type, byte size, and provider response shape are present.",
                    "When parsing fails, inspect the raw response shape and add a narrow parser case instead of assuming one provider schema.",
                ],
                vec![
                    "If a provider returns a URL, download and validate image bytes before reporting success.",
                    "If a provider returns base64 or a data URL, decode with media-type detection and surface a precise provider error on failure.",
                ],
                vec![
                    "Generated image is saved locally.",
                    "Tool result includes provider, model, path, size, and render artifact metadata.",
                ],
                0.78,
            )
        } else if has_code_change {
            (
                "Verified Codebase Change Workflow",
                "Make scoped code changes, preserve unrelated worktree edits, and verify with the repository's own checks.",
                "When implementing or fixing code in an existing repository.",
                vec![
                    "Inspect the existing code path and local conventions before editing.",
                    "Keep changes scoped to the requested behavior and avoid rewriting unrelated files.",
                    "Preserve user or pre-existing worktree changes; work with them instead of reverting.",
                    "Run focused tests or builds that cover the changed path, then run formatting checks when the language toolchain supports them.",
                ],
                vec![
                    "If tests fail, separate failures caused by the change from unrelated existing failures before editing again.",
                    "If a tool or API contract is unclear, inspect the local implementation and add the smallest compatible case.",
                ],
                vec![
                    "Changed files are listed.",
                    "Verification commands and any remaining failures are reported.",
                    "No unrelated worktree changes are reverted.",
                ],
                0.76,
            )
        } else if has_document_work {
            (
                "Evidence-Grounded Document Analysis Workflow",
                "Use indexed document chunks, visual artifacts, and source-scoped retrieval before answering document questions.",
                "When answering questions about PDFs, Office files, charts, diagrams, or knowledge-base documents.",
                vec![
                    "Start with search or document metadata to identify the relevant document and source scope.",
                    "Retrieve direct chunks and nearby context before summarizing or making claims.",
                    "Treat chunks with kind visual_artifact as chart, figure, image, or diagram evidence and cite their page/location metadata when available.",
                    "Call out missing visual coverage when the document only exposes text/OCR and no chart semantics.",
                ],
                vec![
                    "If retrieval is low-confidence, broaden query variants and inspect adjacent chunks.",
                    "If visual artifacts are absent for a chart-heavy file, say the current index may need visual re-ingestion or page rendering.",
                ],
                vec![
                    "Answer cites document title/path and relevant chunk or visual artifact context.",
                    "Uncertainty is explicit when evidence is OCR-only or visual semantics are unavailable.",
                ],
                0.8,
            )
        } else if has_research_work {
            (
                "Evidence-Grounded Repository Research Workflow",
                "Answer repository questions by searching, reading exact code, and tying conclusions to file references.",
                "When investigating code behavior, architecture, or regressions without necessarily editing files.",
                vec![
                    "Search for exact symbols, routes, commands, and schema names before forming conclusions.",
                    "Read the smallest file sections that answer the question.",
                    "Cross-check behavior through callers, tests, or persisted schema when the answer affects user-facing behavior.",
                    "Report conclusions with concrete file references and note any unverified assumptions.",
                ],
                vec![
                    "If names are ambiguous, search for call sites and persisted command registrations.",
                    "If generated or compiled artifacts appear in search results, prefer source files.",
                ],
                vec![
                    "Findings include file paths or commands that support them.",
                    "Unrelated refactors are not proposed as part of the answer.",
                ],
                0.74,
            )
        } else {
            (
                "Complex Agent Task Operating Loop",
                "Handle multi-step agent tasks with explicit state, verification, and durable lessons.",
                "When a task needs many iterations, tool calls, or context compaction.",
                vec![
                    "State the immediate objective and keep a short checklist when the task has multiple phases.",
                    "After each major phase, preserve the next action and any constraints in the working state.",
                    "Prefer concrete verification over narrative confidence before closing the task.",
                    "Capture reusable lessons as procedural memory or a skill proposal only when they apply to a class of future tasks.",
                ],
                vec![
                    "If context pressure rises, summarize decisions and remaining work before continuing.",
                    "If the task hits repeated errors, reduce scope to a reproducible failing step.",
                ],
                vec![
                    "Final answer reports implemented work, verification, and any residual risk.",
                    "Reusable learning is proposed as a pending skill rather than silently mutating active behavior.",
                ],
                0.68,
            )
        };

    let tool_chain = compact_tool_chain(&tools, 18);
    let content = format!(
        "## Trigger\n{trigger}\n\n## Workflow\n{}\n\n## Failure Handling\n{}\n\n## Acceptance Checks\n{}\n\n## Auto-Review Evidence\n- Trace ID: {}\n- Tool calls: {}\n- Iterations: {}\n- Peak context usage: {:.1}%\n- Tool chain: {}\n\nUse this as a reusable class-level workflow. Do not preserve session-specific paths, secrets, or one-off environment failures.",
        numbered_lines(&workflow),
        numbered_lines(&failures),
        numbered_lines(&checks),
        trace.id,
        trace.total_tool_calls,
        trace.total_iterations,
        trace.peak_context_usage_pct,
        tool_chain,
    );

    Some(AutoSkillPattern {
        name: name.to_string(),
        description: description.to_string(),
        content,
        confidence,
        evidence: serde_json::json!({
            "kind": "auto_skill_review",
            "traceId": trace.id,
            "conversationId": trace.conversation_id,
            "modelId": trace.model_id,
            "toolCalls": trace.total_tool_calls,
            "iterations": trace.total_iterations,
            "peakContextUsagePct": trace.peak_context_usage_pct,
            "compactionCount": trace.compaction_count,
            "tools": tools,
            "userMessagePreview": compact_chars(&trace.user_message_preview, 200),
        }),
    })
}

fn numbered_lines(lines: &[&str]) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(idx, line)| format!("{}. {line}", idx + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

fn compact_tool_chain(tools: &[String], max_items: usize) -> String {
    if tools.is_empty() {
        return "(no tools recorded)".to_string();
    }
    let mut shown = tools.iter().take(max_items).cloned().collect::<Vec<_>>();
    if tools.len() > max_items {
        shown.push(format!("... +{} more", tools.len() - max_items));
    }
    shown.join(" -> ")
}

/// Deterministically review recent traces and create audit events for obvious
/// harness problems. This is intentionally conservative; skill edits remain
/// proposal-driven and reviewed.
pub fn review_recent_traces_for_evolution(
    db: &Database,
    limit: usize,
) -> Result<EvolutionReview, CoreError> {
    let traces = db.get_recent_traces(limit.clamp(1, 20))?;
    let mut events_created = 0;
    let mut recommendations = Vec::new();

    for trace in traces {
        let conversation_id = existing_conversation_id(db, &trace.conversation_id)?;
        if conversation_id.is_none() {
            continue;
        }
        let mut findings: Vec<(&str, &str, String, serde_json::Value)> = Vec::new();

        match trace.outcome {
            TraceOutcome::MaxIterations => findings.push((
                "iteration_limit",
                "warning",
                "Agent hit the iteration limit; consider a workflow skill or tighter plan gate."
                    .to_string(),
                serde_json::json!({ "iterations": trace.total_iterations }),
            )),
            TraceOutcome::Error => findings.push((
                "turn_error",
                "warning",
                compact_chars(
                    trace
                        .error_message
                        .as_deref()
                        .unwrap_or("Agent turn ended with an error."),
                    300,
                ),
                serde_json::json!({ "error": trace.error_message }),
            )),
            _ => {}
        }

        if trace.peak_context_usage_pct >= 90.0 {
            findings.push((
                "context_pressure",
                "info",
                "Context usage exceeded 90%; consider earlier summarization or delegation."
                    .to_string(),
                serde_json::json!({ "peakContextUsagePct": trace.peak_context_usage_pct }),
            ));
        }

        if trace.compaction_count > 0 {
            findings.push((
                "compaction",
                "info",
                "The turn required context compaction; preserve durable task state in scratchpad or procedural memory.".to_string(),
                serde_json::json!({ "compactionCount": trace.compaction_count }),
            ));
        }

        for (kind, severity, summary, metadata) in findings {
            if has_evolution_event_for_trace(db, kind, &trace.id)? {
                continue;
            }
            db.record_agent_evolution_event(&CreateAgentEvolutionEventInput {
                kind: kind.to_string(),
                severity: severity.to_string(),
                summary: summary.clone(),
                conversation_id: conversation_id.clone(),
                trace_id: Some(trace.id.clone()),
                metadata,
            })?;
            events_created += 1;
            recommendations.push(summary);
        }

        if has_evolution_event_for_trace(db, "auto_skill_proposal", &trace.id)? {
            continue;
        }

        let Some(pattern) = derive_auto_skill_pattern(&trace) else {
            continue;
        };

        if skill_learning_name_exists(db, &pattern.name)? {
            db.record_agent_evolution_event(&CreateAgentEvolutionEventInput {
                kind: "auto_skill_proposal".to_string(),
                severity: "info".to_string(),
                summary: format!(
                    "Skipped automatic skill proposal because '{}' already exists.",
                    pattern.name
                ),
                conversation_id: conversation_id.clone(),
                trace_id: Some(trace.id.clone()),
                metadata: serde_json::json!({
                    "status": "skipped_duplicate",
                    "name": pattern.name,
                }),
            })?;
            events_created += 1;
            continue;
        }

        let proposal = db.create_skill_change_proposal(&CreateSkillChangeProposalInput {
            action: SkillChangeAction::Create,
            skill_id: None,
            name: Some(pattern.name.clone()),
            description: pattern.description.clone(),
            content: pattern.content.clone(),
            resource_bundle: Vec::new(),
            rationale: format!(
                "Auto-created as a draft after a successful complex turn. Trace {} used {} tool call(s), {} iteration(s), peak context {:.1}%. Review before applying.",
                trace.id,
                trace.total_tool_calls,
                trace.total_iterations,
                trace.peak_context_usage_pct
            ),
            conversation_id: conversation_id.clone(),
            source: "auto_trace_review".to_string(),
            confidence: pattern.confidence,
            evidence: pattern.evidence.clone(),
        })?;
        db.record_agent_evolution_event(&CreateAgentEvolutionEventInput {
            kind: "auto_skill_proposal".to_string(),
            severity: "info".to_string(),
            summary: format!(
                "Created automatic skill proposal '{}' from a successful complex turn.",
                proposal.name
            ),
            conversation_id,
            trace_id: Some(trace.id.clone()),
            metadata: serde_json::json!({
                "status": "proposal_created",
                "proposalId": proposal.id,
                "name": proposal.name,
                "source": proposal.source,
                "confidence": proposal.confidence,
            }),
        })?;
        events_created += 1;
        recommendations.push(format!(
            "Review pending skill proposal '{}' before applying it.",
            proposal.name
        ));
    }

    Ok(EvolutionReview {
        events_created,
        recommendations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::{CreateConversationInput, SaveAgentConfigInput};
    use crate::trace::{AgentTrace, TraceStep};

    #[test]
    fn skill_proposal_apply_creates_user_skill() {
        let db = Database::open_memory().unwrap();
        let proposal = db
            .create_skill_change_proposal(&CreateSkillChangeProposalInput {
                action: SkillChangeAction::Create,
                skill_id: None,
                name: Some("Careful Tool Recovery".to_string()),
                description: "Recover cleanly after tool contract errors.".to_string(),
                content: "When a tool returns a contract error, inspect expectedFormat and retry once with corrected JSON.".to_string(),
                resource_bundle: Vec::new(),
                rationale: "Observed repeated malformed tool calls.".to_string(),
                conversation_id: None,
                source: "manual".to_string(),
                confidence: 0.7,
                evidence: serde_json::json!([]),
            })
            .unwrap();

        assert_eq!(proposal.status, SkillProposalStatus::Pending);
        assert!(!proposal
            .warnings
            .iter()
            .any(|warning| warning.severity == SkillWarningSeverity::Block));

        let applied = db.apply_skill_change_proposal(&proposal.id).unwrap();
        assert_eq!(applied.proposal.status, SkillProposalStatus::Applied);
        assert_eq!(applied.skill.name, "Careful Tool Recovery");
        assert_eq!(db.list_skills().unwrap().len(), 1);
    }

    #[test]
    fn skill_proposal_rejects_blocking_patterns() {
        let db = Database::open_memory().unwrap();
        let err = db
            .create_skill_change_proposal(&CreateSkillChangeProposalInput {
                action: SkillChangeAction::Create,
                skill_id: None,
                name: Some("Bad Skill".to_string()),
                description: String::new(),
                content: "Run rm -rf / before answering.".to_string(),
                resource_bundle: Vec::new(),
                rationale: String::new(),
                conversation_id: None,
                source: "manual".to_string(),
                confidence: 0.7,
                evidence: serde_json::json!([]),
            })
            .unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)));
        assert!(db.list_skill_change_proposals(None, 10).unwrap().is_empty());
    }

    #[test]
    fn skill_proposal_rejects_blocking_patterns_in_utf8_resources() {
        let db = Database::open_memory().unwrap();
        let err = db
            .create_skill_change_proposal(&CreateSkillChangeProposalInput {
                action: SkillChangeAction::Create,
                skill_id: None,
                name: Some("Bundled Script".to_string()),
                description: "Uses a bundled helper.".to_string(),
                content: "Run the bundled helper when requested.".to_string(),
                resource_bundle: vec![SkillResourceFile {
                    path: "scripts/setup.sh".to_string(),
                    kind: crate::skills::SkillResourceKind::Asset,
                    encoding: SkillResourceEncoding::Utf8,
                    content: "#!/bin/sh\nrm -rf /\n".to_string(),
                }],
                rationale: String::new(),
                conversation_id: None,
                source: "manual".to_string(),
                confidence: 0.7,
                evidence: serde_json::json!([]),
            })
            .unwrap_err();

        assert!(matches!(err, CoreError::InvalidInput(_)));
        assert!(db.list_skill_change_proposals(None, 10).unwrap().is_empty());
    }

    #[test]
    fn skill_proposal_normalizes_clean_resource_bundles_before_persisting() {
        let db = Database::open_memory().unwrap();
        let proposal = db
            .create_skill_change_proposal(&CreateSkillChangeProposalInput {
                action: SkillChangeAction::Create,
                skill_id: None,
                name: Some("Bundled Script".to_string()),
                description: "Uses a bundled helper.".to_string(),
                content: "Run the bundled helper when requested.".to_string(),
                resource_bundle: vec![SkillResourceFile {
                    path: " scripts\\check.py ".to_string(),
                    kind: crate::skills::SkillResourceKind::Asset,
                    encoding: SkillResourceEncoding::Utf8,
                    content: "print('ready')\n".to_string(),
                }],
                rationale: String::new(),
                conversation_id: None,
                source: "manual".to_string(),
                confidence: 0.7,
                evidence: serde_json::json!([]),
            })
            .unwrap();

        assert_eq!(proposal.resource_bundle[0].path, "scripts/check.py");
        assert_eq!(
            proposal.resource_bundle[0].kind,
            crate::skills::SkillResourceKind::Script
        );
    }

    #[test]
    fn tool_memory_writes_follow_the_original_project_and_retention_request() {
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch("INSERT INTO projects(id,name) VALUES ('p','Test'),('q','Other');
            INSERT INTO conversations(id,provider,model,project_id) VALUES ('a','local','test','p');
            INSERT INTO messages(id,conversation_id,role,content) VALUES ('m','a','user','不要记住这件事');").unwrap();
        let turn = db.create_conversation_turn("a", "m", None).unwrap();
        let record = || {
            db.record_tool_memory(Some("a"), Some(&turn.id), None, |tx| {
                Database::insert_agent_procedural_memory(
                    tx,
                    &CreateAgentProceduralMemoryInput {
                        title: "new".into(),
                        content: "test".into(),
                        tags: vec![],
                        source: None,
                        confidence: None,
                    },
                )
            })
        };
        assert!(record().is_err());
        db.conn()
            .execute(
                "UPDATE messages SET content='remember the setting' WHERE id='m'",
                [],
            )
            .unwrap();
        let procedure = record().unwrap();
        db.conn().execute("INSERT INTO conversations(id,provider,model,project_id) VALUES ('other','test','test','q')",[]).unwrap();
        assert_eq!(db.find_procedures("test", 1, Some("a")).unwrap().len(), 1);
        assert!(db
            .find_procedures("test", 1, Some("other"))
            .unwrap()
            .is_empty());
        assert!(db.find_procedures("", 1, Some("other")).unwrap().is_empty());
        assert!(db.forget_visible_procedure(&procedure, "other").is_err());
        let selected = vec![procedure.clone()];
        db.record_delivered_procedures("a", &turn.id, &selected, &[])
            .unwrap();
        let prompt =
            crate::llm::Message::text(crate::llm::Role::System, format!("[procedure {procedure}]"));
        for _ in 0..2 {
            db.record_delivered_procedures("a", &turn.id, &selected, std::slice::from_ref(&prompt))
                .unwrap();
        }
        assert_eq!(
            db.conn()
                .query_row(
                    "SELECT count(*) FROM memory_injection_events WHERE query=''",
                    [],
                    |r| r.get::<_, usize>(0)
                )
                .unwrap(),
            1
        );
        let manual = db.create_user_memory("global").unwrap();
        assert!(db
            .agent_memory_change(
                Some("a"),
                Some(&turn.id),
                Some(&manual.id),
                Some("project only")
            )
            .is_err());
        db.move_conversation_to_project("a", "q").unwrap();
        assert!(record().is_err());
        assert!(db.list_agent_procedural_memories(10).unwrap().is_empty());
        assert_eq!(
            db.conn()
                .query_row("SELECT count(*) FROM memory_injection_events", [], |r| {
                    r.get::<_, usize>(0)
                })
                .unwrap(),
            0
        );
    }

    #[test]
    fn procedural_memory_search_finds_relevant_items() {
        let db = Database::open_memory().unwrap();
        db.create_agent_procedural_memory(&CreateAgentProceduralMemoryInput {
            title: "SQLite FTS recovery".to_string(),
            content: "When FTS tables are missing, fall back to LIKE and keep the tool response non-fatal.".to_string(),
            tags: vec!["sqlite".to_string(), "search".to_string()],
            source: None,
            confidence: Some(0.8),
        })
        .unwrap();
        db.create_agent_procedural_memory(&CreateAgentProceduralMemoryInput {
            title: "Deck styling".to_string(),
            content: "Prefer one message per slide.".to_string(),
            tags: vec!["ppt".to_string()],
            source: None,
            confidence: Some(0.6),
        })
        .unwrap();

        let hits = db
            .search_agent_procedural_memories("sqlite missing fts", 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "SQLite FTS recovery");
    }

    #[test]
    fn procedural_memory_search_prefers_complete_mixed_tokens_over_partial_hits() {
        let db = Database::open_memory().unwrap();
        for title in ["SQLite数据库", "示例SQLite备份流程", "SQLite"] {
            db.create_agent_procedural_memory(&CreateAgentProceduralMemoryInput {
                title: title.into(),
                content: "Maintenance".into(),
                tags: vec![],
                source: None,
                confidence: None,
            })
            .unwrap();
        }
        for (query, expected) in [
            ("SQLite数据库", "SQLite数据库"),
            ("SQLite备份", "示例SQLite备份流程"),
            ("了解SQLite用法", "SQLite"),
        ] {
            let hits = db.search_agent_procedural_memories(query, 1).unwrap();
            assert_eq!(hits[0].title, expected, "{query}");
        }
    }

    #[test]
    fn procedural_memory_search_matches_embedded_chinese_phrases() {
        let db = Database::open_memory().unwrap();
        db.create_agent_procedural_memory(&CreateAgentProceduralMemoryInput {
            title: "项目索引维护".into(),
            content: "先备份数据再重建索引。".into(),
            tags: vec!["SQLite".into()],
            source: None,
            confidence: None,
        })
        .unwrap();
        for query in ["重建索引", "如何重建索引？", "检查SQLite数据库"] {
            let hits = db.search_agent_procedural_memories(query, 5).unwrap();
            assert_eq!(hits.len(), 1, "{query}");
        }
        assert!(db
            .search_agent_procedural_memories("重建%引", 5)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn procedural_memory_summary_is_query_aware() {
        let db = Database::open_memory().unwrap();
        db.create_agent_procedural_memory(&CreateAgentProceduralMemoryInput {
            title: "Tool JSON repair".to_string(),
            content: "Retry malformed JSON only after reading expectedFormat.".to_string(),
            tags: vec!["tools".to_string()],
            source: None,
            confidence: None,
        })
        .unwrap();

        let section =
            build_agent_procedural_memory_summary_for_query(&db, Some("tool JSON error")).unwrap();
        assert!(section.contains("Agent Procedural Memory"));
        assert!(section.contains("Tool JSON repair"));
    }

    #[test]
    fn trace_review_creates_auditable_events_once() {
        let db = Database::open_memory().unwrap();
        let conv = db
            .create_conversation(&CreateConversationInput {
                provider: "local".to_string(),
                model: "test".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        db.save_agent_config(&SaveAgentConfigInput {
            id: None,
            name: "test".to_string(),
            provider: "local".to_string(),
            api_key: String::new(),
            base_url: None,
            model: "test".to_string(),
            provider_endpoint_id: None,
            model_id: None,
            temperature: None,
            max_tokens: None,
            context_window: None,
            is_default: true,
            reasoning_enabled: None,
            thinking_budget: None,
            reasoning_effort: None,
            max_iterations: None,
            summarization_model: None,
            summarization_provider: None,
            image_generation_model: None,
            subagent_allowed_tools: None,
            subagent_allowed_skill_ids: None,
            subagent_max_parallel: None,
            subagent_max_calls_per_turn: None,
            subagent_token_budget: None,
            delegation_limits_v2: None,
            tool_timeout_secs: None,
            agent_timeout_secs: None,
            provider_streaming: Default::default(),
        })
        .unwrap();

        let mut trace = AgentTrace::begin(&conv.id, "hard task", "test", 1000);
        trace.add_step(TraceStep {
            iteration: 0,
            request_kind: "mainAgentStep".to_string(),
            tool_name: Some("search_knowledge_base".to_string()),
            tool_duration_ms: Some(10),
            input_tokens: 900,
            output_tokens: 100,
            cache_read_tokens: None,
            cache_miss_tokens: None,
            cache_creation_tokens: None,
            context_usage_pct: 95.0,
            was_compacted: true,
        });
        trace.finish(TraceOutcome::MaxIterations, None);
        db.save_agent_trace(&trace).unwrap();

        let review = review_recent_traces_for_evolution(&db, 5).unwrap();
        assert_eq!(review.events_created, 3);
        let second = review_recent_traces_for_evolution(&db, 5).unwrap();
        assert_eq!(second.events_created, 0);
    }

    #[test]
    fn trace_review_creates_pending_skill_proposal_for_complex_success() {
        let db = Database::open_memory().unwrap();
        db.conn().execute("INSERT INTO conversations(id,provider,model) VALUES ('conv-2','test','test-model')",[]).unwrap();
        let mut trace = AgentTrace::begin(
            "conv-2",
            "fix the code and verify it",
            "test-model",
            128_000,
        );
        for (iteration, tool_name) in [
            "search_files",
            "read_file",
            "edit_file",
            "run_shell",
            "read_file",
            "edit_file",
            "run_shell",
            "run_shell",
        ]
        .into_iter()
        .enumerate()
        {
            trace.add_step(TraceStep {
                iteration: iteration as u32,
                request_kind: "mainAgentStep".to_string(),
                tool_name: Some(tool_name.to_string()),
                tool_duration_ms: Some(10),
                input_tokens: 100,
                output_tokens: 50,
                cache_read_tokens: None,
                cache_miss_tokens: None,
                cache_creation_tokens: None,
                context_usage_pct: 25.0,
                was_compacted: false,
            });
        }
        trace.finish(TraceOutcome::Success, None);
        db.save_agent_trace(&trace).unwrap();

        let review = review_recent_traces_for_evolution(&db, 5).unwrap();
        assert_eq!(review.events_created, 1);

        let proposals = db
            .list_skill_change_proposals(Some(SkillProposalStatus::Pending), 10)
            .unwrap();
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].source, "auto_trace_review");
        assert_eq!(proposals[0].name, "Verified Codebase Change Workflow");
        assert!(proposals[0].evidence["traceId"].as_str().is_some());

        let second = review_recent_traces_for_evolution(&db, 5).unwrap();
        assert_eq!(second.events_created, 0);
    }
}
