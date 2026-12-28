//! Background knowledge consolidation runs and reviewable artifacts.

use crate::compile::{upsert_entity_link_on, EntityLinkEvidence};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::db::Database;
use crate::error::CoreError;
use crate::evolution::{
    CreateAgentProceduralMemoryInput, CreateSkillChangeProposalInput, SkillChangeAction,
};
use crate::knowledge_graph::EntityLink;
use crate::knowledge_loop::KnowledgeGap;
use crate::lint::{CheckType, HealthIssue, Severity};
use crate::personalization::MemorySource;
use crate::project_memory::CreateProjectMemoryInput;

const MAX_HEALTH_ARTIFACTS_PER_RUN: usize = 8;
const MAX_GAP_ARTIFACTS_PER_RUN: usize = 8;
const MAX_PROJECT_MEMORY_ARTIFACTS_PER_RUN: usize = 8;
const DREAM_MESSAGE_BATCH_SIZE: usize = 80;
const MAX_GRAPH_RELATION_ARTIFACTS_PER_RUN: usize = 8;
const MAX_ENTITY_MERGE_ARTIFACTS_PER_RUN: usize = 8;
const MAX_ARTIFACT_TEXT_CHARS: usize = 4_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartDreamInput {
    pub trigger_kind: Option<String>,
    pub scope_json: Option<Value>,
    pub max_artifacts: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DreamRun {
    pub id: String,
    pub trigger_kind: String,
    pub scope_json: Value,
    pub status: String,
    pub phase: Option<String>,
    pub summary: Option<String>,
    pub stats_json: Value,
    pub error: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DreamRunEvent {
    pub id: String,
    pub run_id: String,
    pub event_type: String,
    pub status: Option<String>,
    pub summary: Option<String>,
    pub payload_json: Value,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DreamArtifact {
    pub id: String,
    pub run_id: String,
    pub kind: String,
    pub status: String,
    pub title: String,
    pub summary: String,
    pub payload_json: Value,
    pub evidence_json: Value,
    pub application_json: Value,
    pub confidence: f32,
    pub review_required: bool,
    pub created_at: String,
    pub applied_at: Option<String>,
    pub rejected_at: Option<String>,
    pub undone_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDreamArtifactInput {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub payload_json: Option<Value>,
    pub evidence_json: Option<Value>,
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone)]
struct NewDreamArtifact {
    kind: String,
    title: String,
    summary: String,
    payload_json: Value,
    evidence_json: Value,
    confidence: f32,
    review_required: bool,
}

#[derive(Debug, Clone, Default)]
struct DreamScope {
    conversation_id: Option<String>,
    source_ids: Vec<String>,
    project_ids: Vec<String>,
    source_scope_present: bool,
    project_scope_present: bool,
}

impl DreamScope {
    fn from_json(value: &Value) -> Self {
        Self {
            conversation_id: value
                .get("conversationId")
                .map(|id| id.as_str().unwrap_or("").trim().to_owned()),
            source_ids: collect_scope_ids(value, "sourceIds", "sourceId"),
            project_ids: collect_scope_ids(value, "projectIds", "projectId"),
            source_scope_present: value.get("sourceIds").is_some()
                || value.get("sourceId").is_some(),
            project_scope_present: value.get("projectIds").is_some()
                || value.get("projectId").is_some(),
        }
    }

    fn source_limited(&self) -> bool {
        // An explicit empty scope is a rejected intersection, not an omitted scope.
        self.source_scope_present
    }

    fn project_limited(&self) -> bool {
        self.project_scope_present
    }

    fn includes_source(&self, source_id: &str) -> bool {
        !self.source_limited() || self.source_ids.iter().any(|id| id == source_id)
    }

    fn source_filter_json(&self) -> Option<String> {
        self.source_limited()
            .then(|| json!(self.source_ids).to_string())
    }

    fn project_filter_json(&self) -> Option<String> {
        self.project_limited()
            .then(|| json!(self.project_ids).to_string())
    }
}

impl Database {
    pub fn start_dream_run(&self, input: StartDreamInput) -> Result<DreamRun, CoreError> {
        let run_id = Uuid::new_v4().to_string();
        let trigger_kind = normalize_trigger_kind(input.trigger_kind.as_deref())?;
        let scope_json = input.scope_json.unwrap_or_else(|| json!({}));
        let scope = DreamScope::from_json(&scope_json);
        let scope_raw = scope_json.to_string();

        {
            let conn = self.conn();
            conn.execute(
                "INSERT INTO dream_runs
                 (id, trigger_kind, scope_json, status, phase, started_at)
                 VALUES (?1, ?2, ?3, 'running', 'planning', datetime('now'))",
                params![&run_id, &trigger_kind, &scope_raw],
            )?;
        }

        Self::record_dream_run_event(
            &self.conn(),
            &run_id,
            "phase",
            Some("running"),
            Some("Planning background consolidation"),
            json!({
                "phase": "planning",
                "triggerKind": trigger_kind,
                "scope": scope_json
            }),
        )?;

        let mut remaining_artifacts = input.max_artifacts.unwrap_or(24).clamp(1, 100);
        let (project_memory_considered, project_memory_artifacts) =
            self.create_project_memory_dream_artifacts(&run_id, &scope, &mut remaining_artifacts)?;
        // Conversation-triggered consolidation must never fan out into a
        // workspace-wide graph, health or query-log scan.
        if scope.conversation_id.is_some() {
            remaining_artifacts = 0;
        }
        let (graph_relation_considered, graph_relation_artifacts) =
            self.create_graph_relation_dream_artifacts(&run_id, &scope, &mut remaining_artifacts)?;
        let (entity_merge_considered, entity_merge_artifacts) =
            self.create_entity_merge_dream_artifacts(&run_id, &scope, &mut remaining_artifacts)?;
        let (health_considered, health_artifacts) =
            self.create_health_dream_artifacts(&run_id, &scope, &mut remaining_artifacts)?;
        let (gap_considered, gap_artifacts) =
            self.create_gap_dream_artifacts(&run_id, &scope, &mut remaining_artifacts)?;
        let artifact_count = project_memory_artifacts
            + graph_relation_artifacts
            + entity_merge_artifacts
            + health_artifacts
            + gap_artifacts;
        let stats_json = json!({
            "artifactsCreated": artifact_count,
            "planning": {
                "project_memory_candidate":[project_memory_considered,project_memory_artifacts],
                "graph_relation_candidate":[graph_relation_considered,graph_relation_artifacts],
                "entity_merge_candidate":[entity_merge_considered,entity_merge_artifacts],
                "health_fix":[health_considered,health_artifacts],
                "knowledge_gap":[gap_considered,gap_artifacts],
            },
            "projectMemoryArtifacts": project_memory_artifacts,
            "graphRelationArtifacts": graph_relation_artifacts,
            "entityMergeArtifacts": entity_merge_artifacts,
            "healthArtifacts": health_artifacts,
            "knowledgeGapArtifacts": gap_artifacts,
            "reviewRequired": artifact_count,
            "mutationsApplied": 0,
            "sourceScopeCount": scope.source_ids.len(),
            "projectScopeCount": scope.project_ids.len()
        });
        let summary = if artifact_count == 0 {
            "No new review items were found.".to_string()
        } else {
            format!("Created {artifact_count} review item(s) for the insights inbox.")
        };

        {
            let conn = self.conn();
            conn.execute(
                "UPDATE dream_runs
                 SET status = 'completed',
                     phase = 'review',
                     summary = ?1,
                     stats_json = ?2,
                     finished_at = datetime('now')
                 WHERE id = ?3",
                params![&summary, stats_json.to_string(), &run_id],
            )?;
        }

        Self::record_dream_run_event(
            &self.conn(),
            &run_id,
            "completed",
            Some("completed"),
            Some(&summary),
            stats_json,
        )?;

        self.get_dream_run(&run_id)
    }

    pub fn get_dream_run(&self, run_id: &str) -> Result<DreamRun, CoreError> {
        let conn = self.conn();
        conn.query_row(
            &format!("{DREAM_RUN_SELECT} WHERE id = ?1"),
            params![run_id],
            dream_run_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("Dream run {run_id}"))
            }
            other => CoreError::Database(other),
        })
    }

    pub fn list_dream_runs(&self, limit: usize) -> Result<Vec<DreamRun>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "{DREAM_RUN_SELECT} ORDER BY created_at DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![clamp_limit(limit)], dream_run_from_row)?;
        collect_rows(rows)
    }

    pub fn list_dream_run_events(&self, run_id: &str) -> Result<Vec<DreamRunEvent>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, run_id, event_type, status, summary, payload_json, created_at
             FROM dream_run_events
             WHERE run_id = ?1
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], dream_run_event_from_row)?;
        collect_rows(rows)
    }

    pub fn list_dream_artifacts(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DreamArtifact>, CoreError> {
        let status = normalize_optional_filter(status);
        let kind = normalize_optional_filter(kind);
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, run_id, kind, status, title, summary, payload_json,
                    evidence_json, application_json, confidence, review_required, created_at,
                    applied_at, rejected_at, undone_at
             FROM dream_artifacts
             WHERE (?1 IS NULL OR status = ?1)
               AND (?2 IS NULL OR kind = ?2)
             ORDER BY created_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![status.as_deref(), kind.as_deref(), clamp_limit(limit)],
            dream_artifact_from_row,
        )?;
        collect_rows(rows)
    }

    pub fn get_dream_artifact(&self, id: &str) -> Result<DreamArtifact, CoreError> {
        Self::get_dream_artifact_on(&self.conn(), id)
    }

    fn get_dream_artifact_on(conn: &Connection, id: &str) -> Result<DreamArtifact, CoreError> {
        conn.query_row(
            "SELECT id, run_id, kind, status, title, summary, payload_json,
                    evidence_json, application_json, confidence, review_required, created_at,
                    applied_at, rejected_at, undone_at
             FROM dream_artifacts
             WHERE id = ?1",
            params![id],
            dream_artifact_from_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("Dream artifact {id}"))
            }
            other => CoreError::Database(other),
        })
    }

    fn review_dream_artifact(
        &self,
        id: &str,
        update: impl FnOnce(&Connection, &DreamArtifact) -> Result<(), CoreError>,
    ) -> Result<DreamArtifact, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let artifact = Self::get_dream_artifact_on(&tx, id)?;
        update(&tx, &artifact)?;
        let reviewed = Self::get_dream_artifact_on(&tx, id)?;
        tx.commit()?;
        Ok(reviewed)
    }

    pub fn apply_dream_artifact(&self, id: &str) -> Result<DreamArtifact, CoreError> {
        self.review_dream_artifact(id, |conn, artifact| {
            ensure_pending(artifact)?;
            ensure_current_dream_source(conn, artifact)?;
            let mut application_json = Self::apply_dream_artifact_payload(conn, artifact)?;
            if let Some(fingerprint) = memory_target_revision(conn, &application_json)? {
                application_json["targetRevision"] = json!(fingerprint);
            }

            conn.execute(
                "UPDATE dream_artifacts
                 SET status = 'applied',
                     applied_at = datetime('now'),
                     application_json = ?2
                 WHERE id = ?1",
                params![id, application_json.to_string()],
            )?;

            Self::record_dream_run_event(
                conn,
                &artifact.run_id,
                "artifact",
                Some("applied"),
                Some(&format!("Applied suggestion: {}", artifact.title)),
                json!({ "artifactId": id, "kind": artifact.kind, "application": application_json }),
            )
        })
    }

    pub fn update_dream_artifact(
        &self,
        id: &str,
        input: UpdateDreamArtifactInput,
    ) -> Result<DreamArtifact, CoreError> {
        self.review_dream_artifact(id, |conn, artifact| {
            ensure_pending(artifact)?;

            let title = match input.title {
                Some(value) => normalize_artifact_text(&value, "Dream artifact title")?,
                None => artifact.title.clone(),
            };
            let summary = match input.summary {
                Some(value) => normalize_artifact_text(&value, "Dream artifact summary")?,
                None => artifact.summary.clone(),
            };
            let payload_json = input
                .payload_json
                .unwrap_or_else(|| artifact.payload_json.clone());
            let evidence_json = input
                .evidence_json
                .unwrap_or_else(|| artifact.evidence_json.clone());
            let confidence = input
                .confidence
                .unwrap_or(artifact.confidence)
                .clamp(0.0, 1.0);

            conn.execute(
                "UPDATE dream_artifacts
                 SET pinned_origin_key = origin_key,
                     title = ?2,
                     summary = ?3,
                     payload_json = ?4,
                     evidence_json = ?5,
                     confidence = ?6
                 WHERE id = ?1",
                params![
                    id,
                    title,
                    summary,
                    payload_json.to_string(),
                    evidence_json.to_string(),
                    confidence
                ],
            )?;

            Self::record_dream_run_event(
                conn,
                &artifact.run_id,
                "artifact",
                Some("updated"),
                Some(&format!("Edited suggestion: {}", artifact.title)),
                json!({ "artifactId": id, "kind": artifact.kind }),
            )
        })
    }

    pub fn undo_dream_artifact(&self, id: &str) -> Result<DreamArtifact, CoreError> {
        self.review_dream_artifact(id, |conn, artifact| {
        ensure_applied(artifact)?;
        Self::undo_dream_artifact_application(conn, artifact)?;

        conn.execute(
                "UPDATE dream_artifacts
                 SET status = 'undone',
                     undone_at = datetime('now')
                 WHERE id = ?1",
                params![id],
            )?;

        Self::record_dream_run_event(conn,
            &artifact.run_id,
            "artifact",
            Some("undone"),
            Some(&format!("Undid suggestion: {}", artifact.title)),
            json!({ "artifactId": id, "kind": artifact.kind, "application": artifact.application_json }),
        )
        })
    }

    pub fn reject_dream_artifact(&self, id: &str) -> Result<DreamArtifact, CoreError> {
        self.review_dream_artifact(id, |conn, artifact| {
            ensure_pending(artifact)?;

            conn.execute(
                "UPDATE dream_artifacts
                 SET status = 'rejected',
                     rejected_at = datetime('now'), pinned_origin_key=origin_key,
                     title=kind,summary='',payload_json='{}',evidence_json='[]'
                 WHERE id = ?1",
                params![id],
            )?;

            Self::record_dream_run_event(
                conn,
                &artifact.run_id,
                "artifact",
                Some("rejected"),
                Some("Ignored suggestion"),
                json!({ "artifactId": id, "kind": artifact.kind }),
            )
        })
    }

    fn create_health_dream_artifacts(
        &self,
        run_id: &str,
        scope: &DreamScope,
        remaining_budget: &mut usize,
    ) -> Result<(usize, usize), CoreError> {
        let cap = (*remaining_budget).min(MAX_HEALTH_ARTIFACTS_PER_RUN);
        if cap == 0 {
            return Ok((0, 0));
        }
        let issues = self.get_unresolved_health_issues()?;
        let mut created = 0usize;
        let mut considered = 0;
        for issue in issues {
            if created >= cap {
                break;
            }
            if !self.health_issue_matches_scope(&issue, scope)? {
                continue;
            }
            let artifact = health_issue_to_artifact(issue);
            considered += 1;
            if self.insert_dream_artifact(run_id, artifact)? {
                created += 1;
            }
        }
        *remaining_budget = remaining_budget.saturating_sub(created);
        Ok((considered, created))
    }

    fn create_project_memory_dream_artifacts(
        &self,
        run_id: &str,
        scope: &DreamScope,
        remaining_budget: &mut usize,
    ) -> Result<(usize, usize), CoreError> {
        let cap = (*remaining_budget).min(MAX_PROJECT_MEMORY_ARTIFACTS_PER_RUN);
        if cap == 0 {
            return Ok((0, 0));
        }
        let candidates = self.find_project_memory_candidates(scope, cap)?;
        let mut created = 0usize;
        let mut considered = 0;
        for candidate in candidates {
            if created >= cap {
                break;
            }
            considered += 1;
            if self.insert_dream_artifact(run_id, candidate)? {
                created += 1;
            }
        }
        *remaining_budget = remaining_budget.saturating_sub(created);
        Ok((considered, created))
    }

    fn create_graph_relation_dream_artifacts(
        &self,
        run_id: &str,
        scope: &DreamScope,
        remaining_budget: &mut usize,
    ) -> Result<(usize, usize), CoreError> {
        let cap = (*remaining_budget).min(MAX_GRAPH_RELATION_ARTIFACTS_PER_RUN);
        if cap == 0 {
            return Ok((0, 0));
        }
        let candidates = self.find_graph_relation_candidates(scope)?;
        let mut created = 0usize;
        let mut considered = 0;
        for candidate in candidates {
            if created >= cap {
                break;
            }
            considered += 1;
            if self.insert_dream_artifact(run_id, candidate)? {
                created += 1;
            }
        }
        *remaining_budget = remaining_budget.saturating_sub(created);
        Ok((considered, created))
    }

    fn create_entity_merge_dream_artifacts(
        &self,
        run_id: &str,
        scope: &DreamScope,
        remaining_budget: &mut usize,
    ) -> Result<(usize, usize), CoreError> {
        let cap = (*remaining_budget).min(MAX_ENTITY_MERGE_ARTIFACTS_PER_RUN);
        if cap == 0 {
            return Ok((0, 0));
        }
        let candidates = self.find_entity_merge_candidates(scope)?;
        let mut created = 0usize;
        let mut considered = 0;
        for candidate in candidates {
            if created >= cap {
                break;
            }
            considered += 1;
            if self.insert_dream_artifact(run_id, candidate)? {
                created += 1;
            }
        }
        *remaining_budget = remaining_budget.saturating_sub(created);
        Ok((considered, created))
    }

    fn create_gap_dream_artifacts(
        &self,
        run_id: &str,
        scope: &DreamScope,
        remaining_budget: &mut usize,
    ) -> Result<(usize, usize), CoreError> {
        let cap = (*remaining_budget).min(MAX_GAP_ARTIFACTS_PER_RUN);
        // Query counts aggregate the whole log and carry no source or project attribution.
        if cap == 0 || scope.source_limited() || scope.project_limited() {
            return Ok((0, 0));
        }
        let gaps = self.query_knowledge_gaps(2, true)?;
        let mut created = 0usize;
        let mut considered = 0;
        for gap in gaps {
            if created >= cap {
                break;
            }
            let artifact = knowledge_gap_to_artifact(gap);
            considered += 1;
            if self.insert_dream_artifact(run_id, artifact)? {
                created += 1;
            }
        }
        *remaining_budget = remaining_budget.saturating_sub(created);
        Ok((considered, created))
    }

    fn find_project_memory_candidates(
        &self,
        scope: &DreamScope,
        limit: usize,
    ) -> Result<Vec<NewDreamArtifact>, CoreError> {
        let filter = scope.project_filter_json();
        let mut cursor: Option<(String, String)> = None;
        let mut candidates = Vec::new();
        loop {
            let mut conn = self.conn();
            let mut classifications = Vec::new();
            let mut scanned = 0;
            {
                let mut stmt = conn.prepare_cached(
                    "SELECT c.project_id, c.id, m.id, m.content, m.created_at, m.dream_content_revision, m.dream_memory_kind
                     FROM messages m
                     JOIN conversations c ON c.id = m.conversation_id
                     WHERE c.project_id IS NOT NULL
                       AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*' AND c.archived_at IS NULL
                       AND (?5 IS NULL OR c.id=?5)
                       AND COALESCE(m.display_artifact_kind,'') NOT IN ('questionResponse','checkpointContinuation','replayableRuntimeContext','interactionSupplement')
                       AND (?1 IS NULL OR c.project_id IN (SELECT value FROM json_each(?1)))
                       AND m.role = 'user'
                       AND (m.dream_memory_kind IS NULL OR m.dream_memory_kind <> '')
                       AND m.created_at > datetime('now', '-30 days')
                       AND (?2 IS NULL OR m.created_at < ?2 OR (m.created_at = ?2 AND m.id > ?3))
                       AND NOT EXISTS (
                           SELECT 1 FROM dream_artifacts a
                           WHERE a.kind = 'project_memory_candidate'
                             AND a.origin_key = json_array('conversation', c.project_id, m.id, m.dream_content_revision)
                       )
                     ORDER BY m.created_at DESC, m.id
                     LIMIT ?4",
                )?;
                let mut rows = stmt.query(params![
                    filter,
                    cursor.as_ref().map(|c| &c.0),
                    cursor.as_ref().map(|c| &c.1),
                    DREAM_MESSAGE_BATCH_SIZE,
                    scope.conversation_id
                ])?;
                while let Some(row) = rows.next()? {
                    scanned += 1;
                    let message_id: String = row.get(2)?;
                    let content = row.get_ref(3)?.as_str().map_err(rusqlite::Error::from)?;
                    let created_at: String = row.get(4)?;
                    let message_revision: i64 = row.get(5)?;
                    let cached: Option<String> = row.get(6)?;
                    let kind = cached
                        .as_deref()
                        .or_else(|| classify_project_memory_candidate(content));
                    let memory_content = kind
                        .map(|_| normalize_memory_candidate_content(content))
                        .unwrap_or_default();
                    let kind = kind.filter(|_| !memory_content.is_empty());
                    if cached.is_none() {
                        classifications.push((
                            message_id.clone(),
                            message_revision,
                            kind.unwrap_or("").to_owned(),
                        ));
                    }
                    cursor = Some((created_at.clone(), message_id.clone()));
                    let Some(kind) = kind else { continue };
                    let project_id: String = row.get(0)?;
                    let conversation_id: String = row.get(1)?;
                    let title = format!("Dreaming suggestion: {kind}");
                    candidates.push(NewDreamArtifact {
                        kind: "project_memory_candidate".to_string(),
                        title: title.clone(),
                        summary: format!(
                    "Suggested project memory from an explicit user message: {memory_content}"
                ),
                        payload_json: json!({
                            "source": "conversation",
                            "projectId": project_id,
                            "conversationId": conversation_id,
                            "messageId": message_id,
                            "messageRevision": message_revision,
                            "kind": kind,
                            "title": title,
                            "content": memory_content,
                            "conflictStatus": "clear"
                        }),
                        evidence_json: json!([{
                            "kind": "conversation_excerpt",
                            "projectId": project_id,
                            "conversationId": conversation_id,
                            "messageId": message_id,
                            "messageRevision": message_revision,
                            "excerpt": memory_content,
                            "createdAt": created_at
                        }]),
                        confidence: 0.72,
                        review_required: true,
                    });
                    if candidates.len() == limit {
                        break;
                    }
                }
            }
            if !classifications.is_empty() {
                let tx = conn.transaction()?;
                {
                    let mut update = tx.prepare_cached(
                        "UPDATE messages SET dream_memory_kind = ?3
                    WHERE id = ?1 AND dream_content_revision = ?2 AND dream_memory_kind IS NULL",
                    )?;
                    for (message, revision, kind) in classifications {
                        update.execute(params![message, revision, kind])?;
                    }
                }
                tx.commit()?;
            }
            if candidates.len() == limit || scanned < DREAM_MESSAGE_BATCH_SIZE {
                break;
            }
        }
        Ok(candidates)
    }

    fn find_entity_merge_candidates(
        &self,
        scope: &DreamScope,
    ) -> Result<Vec<NewDreamArtifact>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT
                a.id, a.name, a.entity_type, a.description, a.mention_count,
                b.id, b.name, b.entity_type, b.description, b.mention_count,
                da.source_id, db.source_id
             FROM entities a
             JOIN entities b
               ON a.id < b.id
              AND a.entity_type = b.entity_type
              AND LOWER(TRIM(a.name)) = LOWER(TRIM(b.name))
             LEFT JOIN documents da ON da.id = a.first_seen_doc
             LEFT JOIN documents db ON db.id = b.first_seen_doc
             WHERE TRIM(a.name) <> ''
               AND (?1 IS NULL OR (da.source_id IN (SELECT value FROM json_each(?1))
                               AND db.source_id IN (SELECT value FROM json_each(?1))))
               AND NOT EXISTS (
                   SELECT 1 FROM dream_artifacts seen
                   WHERE seen.kind = 'entity_merge_candidate'
                     AND seen.origin_key = json_array('entity_name_match', a.id, b.id)
               )
             ORDER BY (a.mention_count + b.mention_count) DESC, a.id, b.id
             LIMIT 40",
        )?;
        let rows = stmt.query_map([scope.source_filter_json()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
            ))
        })?;

        let mut candidates = Vec::new();
        for row in rows {
            let (
                a_id,
                a_name,
                a_type,
                a_description,
                a_mentions,
                b_id,
                b_name,
                b_type,
                b_description,
                b_mentions,
                a_source_id,
                b_source_id,
            ) = row?;
            let (canonical_id, canonical_name, duplicate_id, duplicate_name) =
                if a_mentions >= b_mentions {
                    (a_id, a_name, b_id, b_name)
                } else {
                    (b_id, b_name, a_id, a_name)
                };
            let source_ids = [a_source_id, b_source_id]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            candidates.push(NewDreamArtifact {
                kind: "entity_merge_candidate".to_string(),
                title: format!("Review duplicate entity: {canonical_name}"),
                summary: format!(
                    "Two {a_type} entities differ only by casing or whitespace and may refer to the same concept."
                ),
                payload_json: json!({
                    "source": "entity_name_match",
                    "canonicalEntityId": canonical_id,
                    "canonicalEntityName": canonical_name,
                    "duplicateEntityId": duplicate_id,
                    "duplicateEntityName": duplicate_name,
                    "entityType": a_type,
                    "relationType": "same_as",
                    "strength": 0.95,
                    "sourceIds": source_ids
                }),
                evidence_json: json!([{
                    "kind": "entity_metadata",
                    "entityType": b_type,
                    "aDescription": truncate_evidence_excerpt(&a_description),
                    "bDescription": truncate_evidence_excerpt(&b_description),
                    "aMentions": a_mentions,
                    "bMentions": b_mentions
                }]),
                confidence: 0.95,
                review_required: true,
            });
        }
        Ok(candidates)
    }

    fn find_graph_relation_candidates(
        &self,
        scope: &DreamScope,
    ) -> Result<Vec<NewDreamArtifact>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT
                de1.document_id,
                COALESCE(NULLIF(d.title, ''), d.path, d.id) AS document_title,
                d.path,
                d.source_id,
                e1.id,
                e1.name,
                e1.entity_type,
                e2.id,
                e2.name,
                e2.entity_type,
                de1.context_snippet,
                de2.context_snippet,
                ((de1.relevance + de2.relevance) / 2.0) AS strength
             FROM document_entities de1
             JOIN document_entities de2
               ON de2.document_id = de1.document_id
              AND de1.entity_id < de2.entity_id
             JOIN entities e1 ON e1.id = de1.entity_id
             JOIN entities e2 ON e2.id = de2.entity_id
             JOIN documents d ON d.id = de1.document_id
             WHERE NOT EXISTS (
                 SELECT 1 FROM entity_links el
                 WHERE (el.source_entity_id = de1.entity_id AND el.target_entity_id = de2.entity_id)
                    OR (el.source_entity_id = de2.entity_id AND el.target_entity_id = de1.entity_id)
             )
               AND (?1 IS NULL OR d.source_id IN (SELECT value FROM json_each(?1)))
               AND NOT EXISTS (
                   SELECT 1 FROM dream_artifacts a
                   WHERE a.kind = 'graph_relation_candidate'
                     AND a.origin_key = json_array('document_cooccurrence', d.id, de1.entity_id, de2.entity_id)
               )
               AND TRIM(e1.name) <> ''
               AND TRIM(e2.name) <> ''
             ORDER BY d.modified_at DESC, strength DESC, d.id, de1.entity_id, de2.entity_id
             LIMIT 40",
        )?;
        let rows = stmt.query_map([scope.source_filter_json()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, String>(10)?,
                row.get::<_, String>(11)?,
                row.get::<_, f64>(12)?,
            ))
        })?;

        let mut candidates = Vec::new();
        for row in rows {
            let (
                document_id,
                document_title,
                document_path,
                source_id,
                source_entity_id,
                source_entity_name,
                source_entity_type,
                target_entity_id,
                target_entity_name,
                target_entity_type,
                source_context,
                target_context,
                strength,
            ) = row?;
            let strength = strength.clamp(0.35, 0.9);
            candidates.push(NewDreamArtifact {
                kind: "graph_relation_candidate".to_string(),
                title: format!("Connect {source_entity_name} and {target_entity_name}"),
                summary: format!(
                    "{source_entity_name} and {target_entity_name} appear together in {document_title}."
                ),
                payload_json: json!({
                    "source": "document_cooccurrence",
                    "sourceEntityId": source_entity_id,
                    "sourceEntityName": source_entity_name,
                    "sourceEntityType": source_entity_type,
                    "targetEntityId": target_entity_id,
                    "targetEntityName": target_entity_name,
                    "targetEntityType": target_entity_type,
                    "relationType": "related_to",
                    "strength": strength,
                    "evidenceDocId": document_id,
                    "sourceId": source_id
                }),
                evidence_json: json!([{
                    "kind": "document_cooccurrence",
                    "documentId": document_id,
                    "sourceId": source_id,
                    "title": document_title,
                    "path": document_path,
                    "sourceContext": truncate_evidence_excerpt(&source_context),
                    "targetContext": truncate_evidence_excerpt(&target_context)
                }]),
                confidence: strength as f32,
                review_required: true,
            });
        }
        Ok(candidates)
    }

    fn insert_dream_artifact(
        &self,
        run_id: &str,
        artifact: NewDreamArtifact,
    ) -> Result<bool, CoreError> {
        let id = Uuid::new_v4().to_string();
        let review_required: i32 = if artifact.review_required { 1 } else { 0 };
        let payload_raw = artifact.payload_json.to_string();
        let evidence_raw = artifact.evidence_json.to_string();
        let conn = self.conn();
        let inserted = conn.execute(
            "INSERT INTO dream_artifacts
             (id, run_id, kind, status, title, summary, payload_json,
              evidence_json, confidence, review_required)
             SELECT ?1, ?2, ?3, 'pending', ?4, ?5, ?6, ?7, ?8, ?9
             WHERE ?3 <> 'project_memory_candidate' OR ?6 ->> 'source' IS NOT 'conversation' OR EXISTS (
                 SELECT 1 FROM messages m JOIN conversations c ON c.id = m.conversation_id
                 WHERE m.id = ?6 ->> 'messageId' AND m.role = 'user'
                   AND m.dream_content_revision = ?6 ->> 'messageRevision'
                   AND c.project_id = ?6 ->> 'projectId' AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*'
                   AND c.archived_at IS NULL AND c.id = ?6 ->> 'conversationId'
                   AND COALESCE(m.display_artifact_kind,'') NOT IN ('questionResponse','checkpointContinuation','replayableRuntimeContext','interactionSupplement')
             )
             ON CONFLICT(kind, origin_key) DO NOTHING",
            params![
                &id,
                run_id,
                &artifact.kind,
                &artifact.title,
                &artifact.summary,
                payload_raw,
                evidence_raw,
                artifact.confidence.clamp(0.0, 1.0),
                review_required
            ],
        )?;
        Ok(inserted == 1)
    }

    fn apply_dream_artifact_payload(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        match artifact.kind.as_str() {
            "project_memory_candidate" => Self::apply_project_memory_artifact(conn, artifact),
            "user_memory_candidate" => Self::apply_user_memory_artifact(conn, artifact),
            "graph_relation_candidate" => Self::apply_graph_relation_artifact(conn, artifact),
            "entity_merge_candidate" => Self::apply_entity_merge_artifact(conn, artifact),
            "procedural_memory_candidate" => Self::apply_procedural_memory_artifact(conn, artifact),
            "skill_proposal_candidate" => Self::apply_skill_proposal_artifact(conn, artifact),
            "health_fix" => Ok(json!({
                "target": "health_check",
                "mode": "acknowledged",
                "healthCheckId": artifact.payload_json.get("healthCheckId").cloned().unwrap_or(Value::Null)
            })),
            "knowledge_gap" => Ok(json!({
                "target": "insights_inbox",
                "mode": "acknowledged",
                "topic": artifact.payload_json.get("topic").cloned().unwrap_or(Value::Null)
            })),
            other => Err(CoreError::InvalidInput(format!(
                "Dream artifact kind '{other}' has no applier"
            ))),
        }
    }

    fn apply_project_memory_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let project_id = required_string(&artifact.payload_json, "projectId")?;
        let content = required_string(&artifact.payload_json, "content")?;
        let id = Self::insert_project_memory(
            conn,
            &project_id,
            &CreateProjectMemoryInput {
                kind: optional_string(&artifact.payload_json, "kind"),
                title: optional_string(&artifact.payload_json, "title"),
                content,
                pinned: optional_bool(&artifact.payload_json, "pinned"),
                source: Some("dream".to_string()),
                confidence: Some(artifact.confidence),
                expires_at: optional_string(&artifact.payload_json, "expiresAt"),
                conflict_status: optional_string(&artifact.payload_json, "conflictStatus"),
            },
        )?;
        Ok(json!({
            "target": "project_memory",
            "action": "created",
            "id": id,
            "projectId": project_id
        }))
    }

    fn apply_user_memory_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let content = required_string(&artifact.payload_json, "content")?;
        let id = Self::insert_user_memory(conn, &content, MemorySource::Dream)?;
        Ok(json!({
            "target": "user_memory",
            "action": "created",
            "id": id
        }))
    }

    fn apply_graph_relation_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let source_entity_id = required_string(&artifact.payload_json, "sourceEntityId")?;
        let target_entity_id = required_string(&artifact.payload_json, "targetEntityId")?;
        let relation_type = required_string(&artifact.payload_json, "relationType")?;
        let evidence_doc_id = optional_string(&artifact.payload_json, "evidenceDocId");
        let strength =
            optional_f64(&artifact.payload_json, "strength").unwrap_or(artifact.confidence as f64);

        let existing =
            Self::find_entity_link_on(conn, &source_entity_id, &target_entity_id, &relation_type)?;
        upsert_entity_link_on(
            conn,
            &source_entity_id,
            &target_entity_id,
            &relation_type,
            EntityLinkEvidence {
                strength: strength.clamp(0.0, 1.0),
                evidence_doc: evidence_doc_id.as_deref(),
                evidence_snippet: None,
                confidence: None,
            },
        )?;
        let applied =
            Self::find_entity_link_on(conn, &source_entity_id, &target_entity_id, &relation_type)?;
        let Some(link) = applied else {
            return Err(CoreError::Internal(
                "Graph relation was not found after applying dream artifact".to_string(),
            ));
        };
        Ok(json!({
            "target": "knowledge_graph",
            "action": if existing.is_some() { "updated" } else { "created" },
            "id": link.id,
            "sourceEntityId": link.source_entity_id,
            "targetEntityId": link.target_entity_id,
            "relationType": link.relation_type,
            "undoable": existing.is_none()
        }))
    }

    fn apply_entity_merge_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let canonical_entity_id = required_string(&artifact.payload_json, "canonicalEntityId")?;
        let duplicate_entity_id = required_string(&artifact.payload_json, "duplicateEntityId")?;
        if canonical_entity_id == duplicate_entity_id {
            return Err(CoreError::InvalidInput(
                "Entity merge candidate requires two distinct entities".to_string(),
            ));
        }
        let relation_type = optional_string(&artifact.payload_json, "relationType")
            .unwrap_or_else(|| "same_as".to_string());
        let strength =
            optional_f64(&artifact.payload_json, "strength").unwrap_or(artifact.confidence as f64);
        let existing = Self::find_entity_link_on(
            conn,
            &canonical_entity_id,
            &duplicate_entity_id,
            &relation_type,
        )?;
        upsert_entity_link_on(
            conn,
            &canonical_entity_id,
            &duplicate_entity_id,
            &relation_type,
            EntityLinkEvidence {
                strength: strength.clamp(0.0, 1.0),
                evidence_doc: None,
                evidence_snippet: None,
                confidence: None,
            },
        )?;
        let applied = Self::find_entity_link_on(
            conn,
            &canonical_entity_id,
            &duplicate_entity_id,
            &relation_type,
        )?;
        let Some(link) = applied else {
            return Err(CoreError::Internal(
                "Entity merge marker was not found after applying dream artifact".to_string(),
            ));
        };
        Ok(json!({
            "target": "entity_merge",
            "action": if existing.is_some() { "updated_same_as" } else { "created_same_as" },
            "id": link.id,
            "canonicalEntityId": canonical_entity_id,
            "duplicateEntityId": duplicate_entity_id,
            "relationType": link.relation_type,
            "undoable": existing.is_none()
        }))
    }

    fn apply_procedural_memory_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let id = Self::insert_agent_procedural_memory(
            conn,
            &CreateAgentProceduralMemoryInput {
                title: required_string(&artifact.payload_json, "title")?,
                content: required_string(&artifact.payload_json, "content")?,
                tags: optional_string_array(&artifact.payload_json, "tags"),
                source: Some("dream".to_string()),
                confidence: Some(artifact.confidence),
            },
        )?;
        Ok(json!({
            "target": "agent_procedural_memory",
            "action": "created",
            "id": id
        }))
    }

    fn apply_skill_proposal_artifact(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<Value, CoreError> {
        let action = optional_string(&artifact.payload_json, "action")
            .unwrap_or_else(|| "create".to_string());
        let id = Self::insert_skill_change_proposal(
            conn,
            &CreateSkillChangeProposalInput {
                action: SkillChangeAction::try_from(action.as_str())?,
                skill_id: optional_string(&artifact.payload_json, "skillId"),
                name: optional_string(&artifact.payload_json, "name"),
                description: optional_string(&artifact.payload_json, "description")
                    .unwrap_or_default(),
                content: required_string(&artifact.payload_json, "content")?,
                resource_bundle: artifact
                    .payload_json
                    .get("resourceBundle")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|err| {
                        CoreError::InvalidInput(format!(
                            "Invalid skill proposal resourceBundle: {err}"
                        ))
                    })?
                    .unwrap_or_default(),
                rationale: optional_string(&artifact.payload_json, "rationale").unwrap_or_default(),
                conversation_id: optional_string(&artifact.payload_json, "conversationId"),
                source: "dream".to_string(),
                confidence: artifact.confidence,
                evidence: artifact.evidence_json.clone(),
            },
        )?;
        Ok(json!({
            "target": "skill_change_proposal",
            "action": "created_pending_proposal",
            "id": id,
            "undoable": true
        }))
    }

    fn undo_dream_artifact_application(
        conn: &Connection,
        artifact: &DreamArtifact,
    ) -> Result<(), CoreError> {
        let target = required_string(&artifact.application_json, "target")?;
        if let Some(current) = memory_target_revision(conn, &artifact.application_json)? {
            if artifact.application_json["targetRevision"].as_str() != Some(current.as_str()) {
                return Err(CoreError::InvalidInput("The saved memory changed or predates revision tracking. Review it in Memory before deleting it.".into()));
            }
        }
        match target.as_str() {
            "project_memory" => Self::delete_project_memory_on(
                conn,
                &required_string(&artifact.application_json, "id")?,
            ),
            "user_memory" => Self::delete_user_memory_on(
                conn,
                &required_string(&artifact.application_json, "id")?,
            ),
            "agent_procedural_memory" => Self::delete_agent_procedural_memory_on(
                conn,
                &required_string(&artifact.application_json, "id")?,
            ),
            "skill_change_proposal" => {
                Self::reject_skill_change_proposal_on(
                    conn,
                    &required_string(&artifact.application_json, "id")?,
                )?;
                Ok(())
            }
            "knowledge_graph" => {
                let id = required_string(&artifact.application_json, "id")?;
                let undoable = artifact
                    .application_json
                    .get("undoable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !undoable {
                    return Err(CoreError::InvalidInput(
                        "Cannot undo a dream graph relation that updated an existing edge"
                            .to_string(),
                    ));
                }
                Self::delete_entity_link_on(conn, &id)
            }
            "entity_merge" => {
                let id = required_string(&artifact.application_json, "id")?;
                let undoable = artifact
                    .application_json
                    .get("undoable")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !undoable {
                    return Err(CoreError::InvalidInput(
                        "Cannot undo a dream entity merge marker that updated an existing same_as edge"
                            .to_string(),
                    ));
                }
                Self::delete_entity_link_on(conn, &id)
            }
            "health_check" | "insights_inbox" => Ok(()),
            other => Err(CoreError::InvalidInput(format!(
                "Dream application target '{other}' cannot be undone"
            ))),
        }
    }

    fn health_issue_matches_scope(
        &self,
        issue: &HealthIssue,
        scope: &DreamScope,
    ) -> Result<bool, CoreError> {
        if !scope.source_limited() {
            return Ok(true);
        }
        if let Some(doc_id) = issue.target_doc_id.as_deref() {
            return self.document_matches_source_scope(doc_id, scope);
        }
        if let Some(entity_id) = issue.target_entity_id.as_deref() {
            return self.entity_matches_source_scope(entity_id, scope);
        }
        Ok(false)
    }

    fn document_matches_source_scope(
        &self,
        document_id: &str,
        scope: &DreamScope,
    ) -> Result<bool, CoreError> {
        if !scope.source_limited() {
            return Ok(true);
        }
        let conn = self.conn();
        let source_id = conn.query_row(
            "SELECT source_id FROM documents WHERE id = ?1",
            params![document_id],
            |row| row.get::<_, String>(0),
        );
        match source_id {
            Ok(source_id) => Ok(scope.includes_source(&source_id)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(err) => Err(CoreError::Database(err)),
        }
    }

    fn entity_matches_source_scope(
        &self,
        entity_id: &str,
        scope: &DreamScope,
    ) -> Result<bool, CoreError> {
        if !scope.source_limited() {
            return Ok(true);
        }
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT d.source_id
             FROM document_entities de
             JOIN documents d ON d.id = de.document_id
             WHERE de.entity_id = ?1
             UNION
             SELECT d.source_id
             FROM entities e
             JOIN documents d ON d.id = e.first_seen_doc
             WHERE e.id = ?1",
        )?;
        let rows = stmt.query_map(params![entity_id], |row| row.get::<_, String>(0))?;
        for row in rows {
            if scope.includes_source(&row?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn find_entity_link_on(
        conn: &Connection,
        source_entity_id: &str,
        target_entity_id: &str,
        relation_type: &str,
    ) -> Result<Option<EntityLink>, CoreError> {
        match conn.query_row(
            "SELECT id, source_entity_id, target_entity_id, relation_type, strength, evidence_doc_id
             FROM entity_links
             WHERE source_entity_id = ?1 AND target_entity_id = ?2 AND relation_type = ?3",
            params![source_entity_id, target_entity_id, relation_type],
            entity_link_from_row,
        ) {
            Ok(link) => Ok(Some(link)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(CoreError::Database(err)),
        }
    }

    fn delete_entity_link_on(conn: &Connection, id: &str) -> Result<(), CoreError> {
        let affected = conn.execute("DELETE FROM entity_links WHERE id = ?1", params![id])?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("Entity link {id}")));
        }
        Ok(())
    }

    fn record_dream_run_event(
        conn: &Connection,
        run_id: &str,
        event_type: &str,
        status: Option<&str>,
        summary: Option<&str>,
        payload_json: Value,
    ) -> Result<(), CoreError> {
        let id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO dream_run_events
             (id, run_id, event_type, status, summary, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &id,
                run_id,
                event_type,
                status,
                summary,
                payload_json.to_string()
            ],
        )?;
        Ok(())
    }
}

fn health_issue_to_artifact(issue: HealthIssue) -> NewDreamArtifact {
    let check_type = check_type_string(&issue.check_type);
    let severity = severity_string(&issue.severity);
    let kind = match issue.check_type {
        CheckType::Gap => "knowledge_gap",
        CheckType::Duplicate => "health_fix",
        CheckType::Contradiction => "project_memory_candidate",
        CheckType::Stale | CheckType::Orphan => "health_fix",
    }
    .to_string();

    NewDreamArtifact {
        kind,
        title: health_artifact_title(&issue),
        summary: format!("{} {}", issue.description, issue.suggestion),
        payload_json: json!({
            "source": "health_check",
            "healthCheckId": issue.id,
            "checkType": check_type,
            "severity": severity,
            "targetDocId": issue.target_doc_id,
            "targetEntityId": issue.target_entity_id,
            "description": issue.description,
            "suggestion": issue.suggestion
        }),
        evidence_json: json!([{
            "kind": "health_check",
            "healthCheckId": issue.id,
            "targetDocId": issue.target_doc_id,
            "targetEntityId": issue.target_entity_id
        }]),
        confidence: health_confidence(&issue.severity),
        review_required: true,
    }
}

fn knowledge_gap_to_artifact(gap: KnowledgeGap) -> NewDreamArtifact {
    let confidence = if gap.avg_confidence < 1.0 {
        0.82
    } else if gap.avg_confidence < 2.0 {
        0.72
    } else {
        0.62
    };
    NewDreamArtifact {
        kind: "knowledge_gap".to_string(),
        title: format!("Add coverage for {}", gap.topic),
        summary: gap.suggestion,
        payload_json: json!({
            "source": "query_logs",
            "topic": gap.topic,
            "queryCount": gap.query_count,
            "avgResultCount": gap.avg_confidence
        }),
        evidence_json: json!([{
            "kind": "query_pattern",
            "topic": gap.topic,
            "queryCount": gap.query_count
        }]),
        confidence,
        review_required: true,
    }
}

fn classify_project_memory_candidate(content: &str) -> Option<&'static str> {
    let text = content.trim_start();
    if crate::learning::excludes_memory(content)
        || text.starts_with(['>', '"', '“', '「', '\u{0060}'])
        || ["example:", "e.g.", "例如", "示例", "举例", "for example"]
            .iter()
            .any(|prefix| text.to_ascii_lowercase().starts_with(prefix))
    {
        return None;
    }
    // A migration must clear cached classifications when these markers change.
    const RULES: &[(&str, &[&str])] = &[
        (
            "decision",
            &[
                "决定",
                "决策",
                "以后都",
                "以后要",
                "记住",
                "we decided",
                "decision:",
                "decide that",
                "from now on",
            ],
        ),
        (
            "constraint",
            &[
                "约束",
                "必须",
                "不要",
                "不能",
                "constraint:",
                "must ",
                "never ",
                "do not ",
            ],
        ),
        (
            "todo",
            &["待办", "todo", "需要做", "下一步", "follow up", "next step"],
        ),
        (
            "style",
            &["风格", "语气", "偏好", "style:", "tone:", "prefer"],
        ),
    ];
    let lower = content.trim().to_ascii_lowercase();
    RULES.iter().find_map(|(kind, markers)| {
        markers
            .iter()
            .any(|marker| lower.contains(marker))
            .then_some(*kind)
    })
}

fn normalize_memory_candidate_content(content: &str) -> String {
    const PREFIXES: &[&str] = &[
        "请记住",
        "记住",
        "decision:",
        "constraint:",
        "todo:",
        "style:",
        "tone:",
    ];
    let mut text = content.trim();
    for prefix in PREFIXES {
        if text
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        {
            text = text[prefix.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：' | '-'));
            break;
        }
    }
    let mut words = text.split_whitespace();
    words
        .next()
        .unwrap_or_default()
        .chars()
        .chain(words.flat_map(|word| std::iter::once(' ').chain(word.chars())))
        .take(600)
        .collect()
}

fn normalize_artifact_text(value: &str, field: &str) -> Result<String, CoreError> {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return Err(CoreError::InvalidInput(format!(
            "{field} must not be empty"
        )));
    }
    if normalized.chars().count() > MAX_ARTIFACT_TEXT_CHARS {
        Ok(normalized.chars().take(MAX_ARTIFACT_TEXT_CHARS).collect())
    } else {
        Ok(normalized)
    }
}

fn truncate_evidence_excerpt(value: &str) -> String {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() > 360 {
        normalized.chars().take(360).collect()
    } else {
        normalized
    }
}

fn normalize_trigger_kind(trigger_kind: Option<&str>) -> Result<String, CoreError> {
    let value = trigger_kind.unwrap_or("manual").trim().to_ascii_lowercase();
    match value.as_str() {
        "manual" | "idle" | "after_scan" | "after_turn" | "schedule" => Ok(value),
        "" => Ok("manual".to_string()),
        other => Err(CoreError::InvalidInput(format!(
            "Unsupported dream trigger kind: {other}"
        ))),
    }
}

fn normalize_optional_filter(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
}

fn memory_target_revision(conn: &Connection, receipt: &Value) -> Result<Option<String>, CoreError> {
    let sql = match receipt["target"].as_str() {
        Some("project_memory") => "SELECT json_array(project_id,kind,title,content,source,pinned,archived,confidence,expires_at,conflict_status,updated_at) FROM project_memories WHERE id=?1",
        Some("user_memory") => "SELECT json_array(nexa_read_history('personal',id,'memory.content',content),source,updated_at,fact_key,valid_until,superseded_by) FROM user_memories WHERE id=?1",
        Some("agent_procedural_memory") => "SELECT json_array(title,content,tags_json,source,confidence,updated_at) FROM agent_procedural_memories WHERE id=?1",
        Some("skill_change_proposal") => "SELECT json_array(name,description,content,resource_bundle_json,status,updated_at) FROM skill_change_proposals WHERE id=?1",
        _ => return Ok(None),
    };
    let payload: String =
        conn.query_row(sql, [required_string(receipt, "id")?], |row| row.get(0))?;
    Ok(Some(blake3::hash(payload.as_bytes()).to_hex().to_string()))
}

fn ensure_current_dream_source(
    conn: &Connection,
    artifact: &DreamArtifact,
) -> Result<(), CoreError> {
    if artifact.kind != "project_memory_candidate" {
        return Ok(());
    }
    let stale: bool = conn.query_row(
        "SELECT a.origin_key ->> '$[0]' = 'conversation' AND NOT EXISTS (
             SELECT 1 FROM messages m JOIN conversations c ON c.id = m.conversation_id
             WHERE c.project_id = a.origin_key ->> '$[1]' AND m.id = a.origin_key ->> '$[2]'
               AND m.dream_content_revision = a.origin_key ->> '$[3]'
               AND m.role = 'user' AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*' AND c.archived_at IS NULL
               AND COALESCE(m.display_artifact_kind,'') NOT IN ('questionResponse','checkpointContinuation','replayableRuntimeContext','interactionSupplement')
         ) FROM dream_artifacts a WHERE a.id = ?1",
        [&artifact.id],
        |row| row.get(0),
    )?;
    if stale {
        return Err(CoreError::InvalidInput(
            "The source message changed or moved. Run Dreaming to review the current version."
                .into(),
        ));
    }
    Ok(())
}

fn ensure_pending(artifact: &DreamArtifact) -> Result<(), CoreError> {
    if artifact.status == "pending" {
        return Ok(());
    }
    Err(CoreError::InvalidInput(format!(
        "Dream artifact {} is already {}",
        artifact.id, artifact.status
    )))
}

fn ensure_applied(artifact: &DreamArtifact) -> Result<(), CoreError> {
    if artifact.status == "applied" {
        return Ok(());
    }
    Err(CoreError::InvalidInput(format!(
        "Dream artifact {} is not applied; current status is {}",
        artifact.id, artifact.status
    )))
}

fn required_string(payload: &Value, key: &str) -> Result<String, CoreError> {
    optional_string(payload, key)
        .ok_or_else(|| CoreError::InvalidInput(format!("Dream artifact payload missing '{key}'")))
}

fn optional_string(payload: &Value, key: &str) -> Option<String> {
    payload
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToString::to_string)
}

fn optional_bool(payload: &Value, key: &str) -> Option<bool> {
    payload.get(key).and_then(Value::as_bool)
}

fn optional_f64(payload: &Value, key: &str) -> Option<f64> {
    payload.get(key).and_then(Value::as_f64)
}

fn optional_string_array(payload: &Value, key: &str) -> Vec<String> {
    payload
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn health_artifact_title(issue: &HealthIssue) -> String {
    match issue.check_type {
        CheckType::Stale => "Review stale document".to_string(),
        CheckType::Orphan => "Compile unanalyzed document".to_string(),
        CheckType::Gap => "Improve thin knowledge coverage".to_string(),
        CheckType::Duplicate => "Review possible duplicate entity".to_string(),
        CheckType::Contradiction => "Review possible knowledge conflict".to_string(),
    }
}

fn health_confidence(severity: &Severity) -> f32 {
    match severity {
        Severity::Critical => 0.9,
        Severity::Warning => 0.78,
        Severity::Info => 0.66,
    }
}

fn check_type_string(check_type: &CheckType) -> &'static str {
    match check_type {
        CheckType::Stale => "stale",
        CheckType::Orphan => "orphan",
        CheckType::Gap => "gap",
        CheckType::Duplicate => "duplicate",
        CheckType::Contradiction => "contradiction",
    }
}

fn severity_string(severity: &Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Critical => "critical",
    }
}

fn clamp_limit(limit: usize) -> i64 {
    limit.clamp(1, 200) as i64
}

const DREAM_RUN_SELECT: &str = "SELECT id, trigger_kind, scope_json, status, phase, summary,
                    stats_json, error, created_at, started_at, finished_at,
                    (SELECT json_group_object(kind,json_array(created,applied,undone)) FROM
                        (SELECT kind,count(*) AS created,count(applied_at) AS applied,count(undone_at) AS undone
                         FROM dream_artifacts WHERE run_id=dream_runs.id GROUP BY kind))
             FROM dream_runs";

fn dream_run_from_row(row: &rusqlite::Row<'_>) -> Result<DreamRun, rusqlite::Error> {
    let scope_raw: String = row.get(2)?;
    let stats_raw: String = row.get(6)?;
    let mut stats = parse_json_or(&stats_raw, json!({}));
    let review = parse_json_or(&row.get::<_, String>(11)?, json!({}));
    if let Some(kinds) = stats.get("planning").and_then(Value::as_object) {
        // Keep planning counts even when a source has since been forgotten.
        // Imported/review-only types have no automatic discovery count.
        let mut keys = kinds.keys().collect::<std::collections::BTreeSet<_>>();
        if let Some(reviewed) = review.as_object() {
            keys.extend(reviewed.keys());
        }
        let counts = keys
            .into_iter()
            .filter_map(|kind| {
                let considered = stats["planning"][kind][0].as_u64().unwrap_or(0);
                let created = stats["planning"][kind][1]
                    .as_u64()
                    .unwrap_or(0)
                    .max(review[kind][0].as_u64().unwrap_or(0));
                (considered > 0 || created > 0).then(|| {
                    json!({"kind":kind, "considered":considered,"created":created,
                "applied":review[kind][1].as_u64().unwrap_or(0),
                "undone":review[kind][2].as_u64().unwrap_or(0)})
                })
            })
            .collect::<Vec<_>>();
        stats["byKind"] = json!(counts);
    }
    Ok(DreamRun {
        id: row.get(0)?,
        trigger_kind: row.get(1)?,
        scope_json: parse_json_or(&scope_raw, json!({})),
        status: row.get(3)?,
        phase: row.get(4)?,
        summary: row.get(5)?,
        stats_json: stats,
        error: row.get(7)?,
        created_at: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

fn dream_run_event_from_row(row: &rusqlite::Row<'_>) -> Result<DreamRunEvent, rusqlite::Error> {
    let payload_raw: String = row.get(5)?;
    Ok(DreamRunEvent {
        id: row.get(0)?,
        run_id: row.get(1)?,
        event_type: row.get(2)?,
        status: row.get(3)?,
        summary: row.get(4)?,
        payload_json: parse_json_or(&payload_raw, json!({})),
        created_at: row.get(6)?,
    })
}

fn dream_artifact_from_row(row: &rusqlite::Row<'_>) -> Result<DreamArtifact, rusqlite::Error> {
    let payload_raw: String = row.get(6)?;
    let evidence_raw: String = row.get(7)?;
    let application_raw: String = row.get(8)?;
    Ok(DreamArtifact {
        id: row.get(0)?,
        run_id: row.get(1)?,
        kind: row.get(2)?,
        status: row.get(3)?,
        title: row.get(4)?,
        summary: row.get(5)?,
        payload_json: parse_json_or(&payload_raw, json!({})),
        evidence_json: parse_json_or(&evidence_raw, json!([])),
        application_json: parse_json_or(&application_raw, json!({})),
        confidence: row.get(9)?,
        review_required: row.get::<_, i32>(10)? != 0,
        created_at: row.get(11)?,
        applied_at: row.get(12)?,
        rejected_at: row.get(13)?,
        undone_at: row.get(14)?,
    })
}

fn entity_link_from_row(row: &rusqlite::Row<'_>) -> Result<EntityLink, rusqlite::Error> {
    Ok(EntityLink {
        id: row.get(0)?,
        source_entity_id: row.get(1)?,
        target_entity_id: row.get(2)?,
        relation_type: row.get(3)?,
        strength: row.get(4)?,
        evidence_doc_id: row.get(5)?,
    })
}

fn parse_json_or(raw: &str, fallback: Value) -> Value {
    serde_json::from_str(raw).unwrap_or(fallback)
}

fn collect_scope_ids(value: &Value, array_key: &str, single_key: &str) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(single) = value.get(single_key).and_then(Value::as_str) {
        let trimmed = single.trim();
        if !trimmed.is_empty() {
            ids.push(trimmed.to_string());
        }
    }
    if let Some(items) = value.get(array_key).and_then(Value::as_array) {
        for item in items {
            let Some(raw) = item.as_str() else {
                continue;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() || ids.iter().any(|id| id == trimmed) {
                continue;
            }
            ids.push(trimmed.to_string());
        }
    }
    ids
}

fn collect_rows<T, F>(rows: rusqlite::MappedRows<'_, F>) -> Result<Vec<T>, CoreError>
where
    F: FnMut(&rusqlite::Row<'_>) -> Result<T, rusqlite::Error>,
{
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(CoreError::Database)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::EntityType;
    use crate::evolution::SkillProposalStatus;
    use crate::project::CreateProjectInput;

    #[test]
    fn dream_run_creates_reviewable_query_gap_artifact() {
        let db = Database::open_memory().expect("open memory db");
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO query_logs (id, query_text, result_count)
                 VALUES ('q1', 'memory provenance', 0)",
                [],
            )
            .expect("insert query 1");
            conn.execute(
                "INSERT INTO query_logs (id, query_text, result_count)
                 VALUES ('q2', 'memory provenance', 1)",
                [],
            )
            .expect("insert query 2");
        }

        for scope in [
            json!({"sourceIds": ["source-a"]}),
            json!({"projectIds": []}),
        ] {
            let scoped = db
                .start_dream_run(StartDreamInput {
                    scope_json: Some(scope),
                    ..Default::default()
                })
                .expect("start scoped run");
            assert_eq!(scoped.stats_json["knowledgeGapArtifacts"], 0);
        }
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        assert_eq!(run.status, "completed");
        assert_eq!(run.stats_json["knowledgeGapArtifacts"], 1);

        let artifacts = db
            .list_dream_artifacts(Some("pending"), Some("knowledge_gap"), 10)
            .expect("list artifacts");
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].status, "pending");
        assert_eq!(artifacts[0].payload_json["source"], "query_logs");

        db.reject_dream_artifact(&artifacts[0].id).unwrap();
        db.conn().execute(
            "INSERT INTO query_logs (id, query_text, result_count) VALUES ('q3', 'MEMORY provenance', 1)",
            [],
        ).unwrap();
        let second = db
            .start_dream_run(StartDreamInput::default())
            .expect("start second dream run");
        assert_eq!(second.stats_json["artifactsCreated"], 0);
    }

    #[test]
    fn dream_runs_advance_past_the_first_page_of_query_gaps() {
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<25)
             INSERT INTO query_logs(id,query_text,result_count)
             SELECT i || '-' || seq, 'topic ' || i, 0 FROM n CROSS JOIN (SELECT 1 AS seq UNION ALL SELECT 2);"
        ).unwrap();
        for expected in [8, 8, 8, 1, 0] {
            let run = db.start_dream_run(StartDreamInput::default()).unwrap();
            assert_eq!(run.stats_json["knowledgeGapArtifacts"], expected);
        }
        assert_eq!(db.get_knowledge_gaps(2).unwrap().len(), 20);
    }

    #[test]
    fn dream_run_plans_project_memory_candidates_from_explicit_project_messages() {
        let db = Database::open_memory().expect("open memory db");
        let project = db
            .create_project(&CreateProjectInput {
                workspace_roots: None,
                name: "Product".to_string(),
                description: None,
                icon: None,
                color: None,
                system_prompt: None,
                source_scope: None,
            })
            .expect("create project");
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO conversations (id, provider, model, project_id)
                 VALUES ('conv-1', 'openai', 'gpt-test', ?1)",
                rusqlite::params![project.id],
            )
            .expect("insert conversation");
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES ('msg-1', 'conv-1', 'user', 'Decision: always explain tradeoffs before implementation.', 1)",
                [],
            )
            .expect("insert message");
        }
        let child = db
            .delegated_conversation("conv-1", "worker-1", "copilot", "fixture")
            .expect("create internal worker transcript");
        db.conn()
            .execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES ('worker-handoff', ?1, 'user', 'You must use the provided evidence and do not change the requested output format.', 1)",
                [&child.id],
            )
            .expect("store supervisor handoff");

        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        assert_eq!(run.stats_json["projectMemoryArtifacts"], 1);

        let artifacts = db
            .list_dream_artifacts(Some("pending"), Some("project_memory_candidate"), 10)
            .expect("list artifacts");
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].payload_json["kind"], "decision");
        assert_eq!(artifacts[0].evidence_json[0]["messageId"], "msg-1");
    }

    #[test]
    fn dream_run_finds_older_decisions_beneath_ordinary_messages_and_caches_the_scan() {
        let db = Database::open_memory().unwrap();
        db.conn()
            .execute_batch(
                "INSERT INTO projects(id,name) VALUES('p','Project');
             INSERT INTO conversations(id,provider,model,project_id) VALUES('c','test','test','p');
             INSERT INTO messages(id,conversation_id,role,content,created_at)
             VALUES('wanted','c','user','We decided to publish weekly.',datetime('now','-1 hour'));
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<241)
             INSERT INTO messages(id,conversation_id,role,content)
             SELECT 'noise-' || i,'c','user','How is the build going?' FROM n;",
            )
            .unwrap();
        let run = db.start_dream_run(StartDreamInput::default()).unwrap();
        assert_eq!(run.stats_json["projectMemoryArtifacts"], 1);
        let artifact = db
            .list_dream_artifacts(Some("pending"), None, 10)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(artifact.evidence_json[0]["messageId"], "wanted");
        let ordinary: usize = db
            .conn()
            .query_row(
                "SELECT count(*) FROM messages WHERE dream_memory_kind=''",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ordinary, 241);
        assert_eq!(
            db.start_dream_run(StartDreamInput::default())
                .unwrap()
                .stats_json["projectMemoryArtifacts"],
            0
        );
        db.conn()
            .execute(
                "UPDATE messages SET content='记住  以后用简体中文。' WHERE id='noise-1'",
                [],
            )
            .unwrap();
        assert_eq!(
            db.start_dream_run(StartDreamInput::default())
                .unwrap()
                .stats_json["projectMemoryArtifacts"],
            1
        );
    }

    #[test]
    fn dream_run_respects_project_scope_for_project_memory_candidates() {
        let db = Database::open_memory().expect("open memory db");
        let project_a = db
            .create_project(&CreateProjectInput {
                workspace_roots: None,
                name: "Project A".to_string(),
                description: None,
                icon: None,
                color: None,
                system_prompt: None,
                source_scope: None,
            })
            .expect("create project a");
        let project_b = db
            .create_project(&CreateProjectInput {
                workspace_roots: None,
                name: "Project B".to_string(),
                description: None,
                icon: None,
                color: None,
                system_prompt: None,
                source_scope: None,
            })
            .expect("create project b");
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO conversations (id, provider, model, project_id)
                 VALUES ('conv-a', 'openai', 'gpt-test', ?1)",
                rusqlite::params![project_a.id],
            )
            .expect("insert conversation a");
            conn.execute(
                "INSERT INTO conversations (id, provider, model, project_id)
                 VALUES ('conv-b', 'openai', 'gpt-test', ?1)",
                rusqlite::params![project_b.id],
            )
            .expect("insert conversation b");
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES ('msg-a', 'conv-a', 'user', 'Decision: Project A uses compact summaries.', 1)",
                [],
            )
            .expect("insert message a");
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES ('msg-b', 'conv-b', 'user', 'Decision: Project B uses detailed evidence notes.', 1)",
                [],
            )
            .expect("insert message b");
            conn.execute_batch(
                "UPDATE messages SET created_at = datetime('now', '-1 hour') WHERE id = 'msg-b';
                 WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 81)
                 INSERT INTO messages(id, conversation_id, role, content, sort_order)
                 SELECT 'noise-' || i, 'conv-a', 'user', 'Decision: unrelated project', i+1 FROM n;",
            ).unwrap();
        }

        let configured = crate::app_settings::DreamingConfig {
            project_ids: vec![project_b.id.clone()],
            ..Default::default()
        };
        for requested in [
            json!({ "projectIds": [project_a.id.clone()] }),
            json!({ "projectId": project_a.id.clone() }),
        ] {
            let merged =
                crate::dreaming_scope::merge_configured_dream_scope(&configured, requested);
            let parsed = DreamScope::from_json(&merged);
            assert!(parsed.project_limited() && parsed.project_ids.is_empty());
            let rejected = db
                .start_dream_run(StartDreamInput {
                    scope_json: Some(merged),
                    ..Default::default()
                })
                .expect("empty project intersection stays restricted");
            assert_eq!(rejected.stats_json["projectMemoryArtifacts"], 0);
        }
        let mixed = crate::dreaming_scope::merge_configured_dream_scope(
            &configured,
            json!({ "projectId": project_a.id, "projectIds": [project_b.id] }),
        );
        let parsed = DreamScope::from_json(&mixed);
        assert_eq!(parsed.project_ids, [project_b.id.as_str()]);
        let unrestricted = crate::dreaming_scope::merge_configured_dream_scope(
            &crate::app_settings::DreamingConfig::default(),
            json!({}),
        );
        assert!(!DreamScope::from_json(&unrestricted).project_limited());

        let run = db
            .start_dream_run(StartDreamInput {
                trigger_kind: None,
                scope_json: Some(json!({ "projectIds": [project_b.id.clone()] })),
                max_artifacts: None,
            })
            .expect("start scoped dream run");
        assert_eq!(run.stats_json["projectMemoryArtifacts"], 1);
        assert_eq!(run.stats_json["projectScopeCount"], 1);

        let artifacts = db
            .list_dream_artifacts(Some("pending"), Some("project_memory_candidate"), 10)
            .expect("list project candidates");
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].payload_json["projectId"], project_b.id);
        assert_eq!(artifacts[0].evidence_json[0]["messageId"], "msg-b");
    }

    #[test]
    fn dream_run_does_not_recreate_edited_and_applied_project_memory_candidate() {
        let db = Database::open_memory().expect("open memory db");
        db.conn().execute_batch(
            "INSERT INTO projects(id,name) VALUES('product','Product'),('docs','Docs');
             INSERT INTO conversations(id,provider,model,project_id) VALUES('conv-1','openai','gpt-test','product');
             INSERT INTO messages(id,conversation_id,role,content,sort_order)
             VALUES('msg-1','conv-1','user','Constraint: keep all generated reports in Markdown.',1);"
        ).unwrap();

        db.start_dream_run(StartDreamInput::default())
            .expect("start first dream run");
        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("project_memory_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        db.update_dream_artifact(
            &artifact.id,
            UpdateDreamArtifactInput {
                payload_json: Some(
                    json!({"projectId": "product", "content": "Publish reports as Markdown."}),
                ),
                evidence_json: Some(json!([])),
                ..Default::default()
            },
        )
        .expect("review the original suggestion");
        db.apply_dream_artifact(&artifact.id)
            .expect("apply project memory");

        db.conn()
            .execute(
                "UPDATE messages SET content = content WHERE id = 'msg-1'",
                [],
            )
            .unwrap();
        let second = db
            .start_dream_run(StartDreamInput::default())
            .expect("start second dream run");
        assert_eq!(second.stats_json["projectMemoryArtifacts"], 0);
        assert_eq!(
            db.list_dream_artifacts(None, Some("project_memory_candidate"), 10)
                .expect("list all project memory artifacts")
                .len(),
            1
        );
        db.conn()
            .execute(
                "UPDATE messages SET content = 'Decision: publish as PDF' WHERE id = 'msg-1'",
                [],
            )
            .unwrap();
        let stale = db
            .find_project_memory_candidates(&DreamScope::default(), 1)
            .unwrap()
            .pop()
            .unwrap();
        db.conn()
            .execute(
                "UPDATE messages SET content = 'Decision: publish as HTML' WHERE id = 'msg-1'",
                [],
            )
            .unwrap();
        assert!(!db.insert_dream_artifact(&second.id, stale).unwrap());
        let revised = db.start_dream_run(StartDreamInput::default()).unwrap();
        assert_eq!(revised.stats_json["projectMemoryArtifacts"], 1);
        let pending = db
            .list_dream_artifacts(Some("pending"), Some("project_memory_candidate"), 10)
            .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].evidence_json[0]["messageRevision"], 2);
        assert_eq!(pending[0].payload_json["content"], "publish as HTML");
        db.move_conversation_to_project("conv-1", "docs").unwrap();
        assert!(db.apply_dream_artifact(&pending[0].id).is_err());
        let moved = db
            .start_dream_run(StartDreamInput {
                scope_json: Some(json!({"projectId": "docs"})),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(moved.stats_json["projectMemoryArtifacts"], 1);
    }

    #[test]
    fn competing_dream_reviews_commit_one_decision_and_one_side_effect() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.sqlite");
        let db = Database::new(&path).unwrap();
        let other = Database::new(&path).unwrap();
        let run = db.start_dream_run(StartDreamInput::default()).unwrap();
        for (id, race_rejection) in [("both-apply", false), ("apply-reject", true)] {
            db.conn().execute(
                "INSERT INTO dream_artifacts(id,run_id,kind,status,title,summary,payload_json,evidence_json,confidence)
                 VALUES(?1,?2,'user_memory_candidate','pending','','',json_object('content',?1),'[]',0.8)",
                params![id, run.id],
            ).unwrap();
            let barrier = std::sync::Barrier::new(2);
            let (first, second) = std::thread::scope(|scope| {
                let contender = scope.spawn(|| {
                    barrier.wait();
                    if race_rejection {
                        other.reject_dream_artifact(id)
                    } else {
                        other.apply_dream_artifact(id)
                    }
                });
                barrier.wait();
                (db.apply_dream_artifact(id), contender.join().unwrap())
            });
            assert_ne!(first.is_ok(), second.is_ok());
            let applied = db.get_dream_artifact(id).unwrap().status == "applied";
            let matches: usize = db
                .conn()
                .query_row(
                    "SELECT count(*) FROM user_memories WHERE content=?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(matches, usize::from(applied));
            let events = db.list_dream_run_events(&run.id).unwrap();
            assert_eq!(
                events
                    .iter()
                    .filter(|event| event.payload_json["artifactId"] == id)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn dream_review_rolls_back_the_target_when_recording_the_decision_fails() {
        let db = Database::open_memory().unwrap();
        let run = db.start_dream_run(StartDreamInput::default()).unwrap();
        db.conn().execute(
            "INSERT INTO dream_artifacts(id,run_id,kind,status,title,summary,payload_json,evidence_json,confidence)
             VALUES('review',?1,'user_memory_candidate','pending','','','{\"content\":\"fixture\"}','[]',0.8)", [&run.id],
        ).unwrap();
        db.conn()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_receipt BEFORE INSERT ON dream_run_events
            WHEN NEW.status='applied' BEGIN SELECT RAISE(ABORT,'test receipt failure'); END;",
            )
            .unwrap();
        assert!(db.apply_dream_artifact("review").is_err());
        assert!(db.list_user_memories().unwrap().is_empty());
        assert_eq!(db.get_dream_artifact("review").unwrap().status, "pending");
        db.conn()
            .execute_batch("DROP TRIGGER fail_receipt")
            .unwrap();
        assert_eq!(db.apply_dream_artifact("review").unwrap().status, "applied");
        assert_eq!(db.list_user_memories().unwrap().len(), 1);
    }

    #[test]
    fn dream_artifact_review_flow_is_explicit() {
        let db = Database::open_memory().expect("open memory db");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "health_fix".to_string(),
                title: "Review orphan document".to_string(),
                summary: "Document needs compilation.".to_string(),
                payload_json: json!({ "source": "test" }),
                evidence_json: json!([]),
                confidence: 0.7,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), None, 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply artifact");
        assert_eq!(applied.status, "applied");

        let err = db
            .reject_dream_artifact(&artifact.id)
            .expect_err("already-applied artifact cannot be rejected");
        assert!(err.to_string().contains("already applied"));
    }

    #[test]
    fn pending_dream_artifact_can_be_edited_before_apply() {
        let db = Database::open_memory().expect("open memory db");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "user_memory_candidate".to_string(),
                title: "Remember preference".to_string(),
                summary: "User prefers short answers.".to_string(),
                payload_json: json!({ "content": "Prefers short answers." }),
                evidence_json: json!([{"kind": "conversation_excerpt", "excerpt": "short please"}]),
                confidence: 0.7,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("user_memory_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let edited = db
            .update_dream_artifact(
                &artifact.id,
                UpdateDreamArtifactInput {
                    title: Some("Remember concise Chinese answers".to_string()),
                    summary: Some("User prefers concise answers in Chinese.".to_string()),
                    payload_json: Some(json!({ "content": "Prefers concise answers in Chinese." })),
                    evidence_json: None,
                    confidence: Some(0.92),
                },
            )
            .expect("edit pending artifact");
        assert_eq!(edited.title, "Remember concise Chinese answers");
        assert_eq!(
            edited.payload_json["content"],
            "Prefers concise answers in Chinese."
        );
        assert_eq!(edited.confidence, 0.92);

        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply edited artifact");
        assert_eq!(applied.application_json["target"], "user_memory");
        let memories = db.list_user_memories().expect("list memories");
        assert_eq!(memories[0].content, "Prefers concise answers in Chinese.");
    }

    #[test]
    fn dream_run_generates_graph_relation_candidates_from_document_cooccurrence() {
        let db = Database::open_memory().expect("open memory db");
        let (doc_id, entity_a, entity_b) = {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, root_path) VALUES ('source-1', 'C:/knowledge')",
                [],
            )
            .expect("insert source");
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES ('doc-1', 'source-1', 'C:/knowledge/a.md', 'A', 'text/markdown', 10, datetime('now'), 'hash-1')",
                [],
            )
            .expect("insert document");
            drop(conn);
            let a = db
                .upsert_entity("Aster", &EntityType::Concept, "A concept", "doc-1")
                .expect("entity a");
            let b = db
                .upsert_entity("Beacon", &EntityType::Concept, "Another concept", "doc-1")
                .expect("entity b");
            db.link_document_entity("doc-1", &a.id, 0.9, "Aster describes the routing rule.")
                .expect("link a");
            db.link_document_entity(
                "doc-1",
                &b.id,
                0.8,
                "Beacon shares the same routing context.",
            )
            .expect("link b");
            ("doc-1".to_string(), a, b)
        };

        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        assert_eq!(run.stats_json["graphRelationArtifacts"], 1);
        let artifacts = db
            .list_dream_artifacts(Some("pending"), Some("graph_relation_candidate"), 10)
            .expect("list graph candidates");
        assert_eq!(artifacts.len(), 1);
        let source_entity_id = artifacts[0].payload_json["sourceEntityId"]
            .as_str()
            .expect("source entity id");
        let target_entity_id = artifacts[0].payload_json["targetEntityId"]
            .as_str()
            .expect("target entity id");
        assert_ne!(source_entity_id, target_entity_id);
        assert!([source_entity_id, target_entity_id].contains(&entity_a.id.as_str()));
        assert!([source_entity_id, target_entity_id].contains(&entity_b.id.as_str()));
        assert_eq!(artifacts[0].payload_json["evidenceDocId"], doc_id);
        assert_eq!(artifacts[0].payload_json["relationType"], "related_to");
    }

    #[test]
    fn dream_run_respects_source_scope_for_graph_relation_candidates() {
        let db = Database::open_memory().expect("open memory db");
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, root_path) VALUES ('source-1', 'C:/knowledge/a')",
                [],
            )
            .expect("insert source 1");
            conn.execute(
                "INSERT INTO sources (id, root_path) VALUES ('source-2', 'C:/knowledge/b')",
                [],
            )
            .expect("insert source 2");
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES ('doc-1', 'source-1', 'C:/knowledge/a/a.md', 'A', 'text/markdown', 10, datetime('now'), 'hash-1')",
                [],
            )
            .expect("insert doc 1");
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES ('doc-2', 'source-2', 'C:/knowledge/b/b.md', 'B', 'text/markdown', 10, datetime('now'), 'hash-2')",
                [],
            )
            .expect("insert doc 2");
            drop(conn);

            let a1 = db
                .upsert_entity("Atlas", &EntityType::Concept, "Source one concept", "doc-1")
                .expect("source one entity a");
            let b1 = db
                .upsert_entity(
                    "Bridge",
                    &EntityType::Concept,
                    "Source one related concept",
                    "doc-1",
                )
                .expect("source one entity b");
            db.link_document_entity("doc-1", &a1.id, 0.9, "Atlas appears with Bridge.")
                .expect("link source one a");
            db.link_document_entity("doc-1", &b1.id, 0.9, "Bridge appears with Atlas.")
                .expect("link source one b");

            let a2 = db
                .upsert_entity(
                    "Cipher",
                    &EntityType::Concept,
                    "Source two concept",
                    "doc-2",
                )
                .expect("source two entity a");
            let b2 = db
                .upsert_entity(
                    "Delta",
                    &EntityType::Concept,
                    "Source two related concept",
                    "doc-2",
                )
                .expect("source two entity b");
            db.link_document_entity("doc-2", &a2.id, 0.9, "Cipher appears with Delta.")
                .expect("link source two a");
            db.link_document_entity("doc-2", &b2.id, 0.9, "Delta appears with Cipher.")
                .expect("link source two b");
            db.conn().execute_batch(
                "UPDATE documents SET modified_at = datetime('now', '-1 hour') WHERE id = 'doc-2';
                 WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 10)
                 INSERT INTO entities(id, name, entity_type, first_seen_doc)
                 SELECT 'noise-' || i, 'Noise ' || i, 'concept', 'doc-1' FROM n;
                 INSERT INTO document_entities(document_id, entity_id)
                 SELECT 'doc-1', id FROM entities WHERE id LIKE 'noise-%';",
            ).unwrap();
        }

        let configured = crate::app_settings::DreamingConfig {
            source_ids: vec!["source-2".into()],
            ..Default::default()
        };
        for requested in [
            json!({ "sourceIds": ["source-1"] }),
            json!({ "sourceId": "source-1" }),
        ] {
            let merged =
                crate::dreaming_scope::merge_configured_dream_scope(&configured, requested);
            let parsed = DreamScope::from_json(&merged);
            assert!(!parsed.includes_source("source-1"));
            assert!(!parsed.includes_source("source-2"));
            let rejected = db
                .start_dream_run(StartDreamInput {
                    scope_json: Some(merged),
                    ..Default::default()
                })
                .expect("empty source intersection stays restricted");
            assert_eq!(rejected.stats_json["graphRelationArtifacts"], 0);
        }
        let mixed = crate::dreaming_scope::merge_configured_dream_scope(
            &configured,
            json!({ "sourceId": "source-1", "sourceIds": ["source-2"] }),
        );
        let parsed = DreamScope::from_json(&mixed);
        assert!(!parsed.includes_source("source-1"));
        assert!(parsed.includes_source("source-2"));
        let unrestricted = crate::dreaming_scope::merge_configured_dream_scope(
            &crate::app_settings::DreamingConfig::default(),
            json!({}),
        );
        assert!(DreamScope::from_json(&unrestricted).includes_source("source-1"));

        let run = db
            .start_dream_run(StartDreamInput {
                trigger_kind: None,
                scope_json: Some(json!({ "sourceIds": ["source-2"] })),
                max_artifacts: None,
            })
            .expect("start scoped dream run");
        assert_eq!(run.stats_json["graphRelationArtifacts"], 1);
        assert_eq!(run.stats_json["sourceScopeCount"], 1);

        let artifacts = db
            .list_dream_artifacts(Some("pending"), Some("graph_relation_candidate"), 10)
            .expect("list graph candidates");
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].payload_json["sourceId"], "source-2");
        assert_eq!(artifacts[0].payload_json["evidenceDocId"], "doc-2");
    }

    #[test]
    fn entity_merge_candidate_applies_and_undoes_same_as_marker() {
        let db = Database::open_memory().expect("open memory db");
        let (canonical, duplicate_id) = {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, root_path) VALUES ('source-1', 'C:/knowledge')",
                [],
            )
            .expect("insert source");
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES ('doc-1', 'source-1', 'C:/knowledge/a.md', 'A', 'text/markdown', 10, datetime('now'), 'hash-1')",
                [],
            )
            .expect("insert document");
            drop(conn);

            let canonical = db
                .upsert_entity("Aster", &EntityType::Concept, "Primary concept", "doc-1")
                .expect("canonical entity");
            db.upsert_entity(
                "Aster",
                &EntityType::Concept,
                "Primary concept with another mention",
                "doc-1",
            )
            .expect("increment canonical mention count");
            let duplicate_id = "legacy-duplicate-aster".to_string();
            db.conn()
                .execute(
                    "INSERT INTO entities (id, name, entity_type, description, first_seen_doc, mention_count)
                     VALUES (?1, 'aster', 'concept', 'Lowercase duplicate', 'doc-1', 1)",
                    params![&duplicate_id],
                )
                .expect("insert legacy duplicate entity");
            (canonical, duplicate_id)
        };

        db.conn().execute_batch(
            "INSERT INTO sources(id, root_path) VALUES ('outside', 'C:/outside');
             INSERT INTO documents(id, source_id, path, mime_type, file_size, modified_at, content_hash)
             VALUES ('outside-doc', 'outside', 'other.md', 'text/markdown', 1, datetime('now'), 'h');
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 11)
             INSERT INTO entities(id, name, entity_type, first_seen_doc, mention_count)
             SELECT 'outside-' || i, 'Aster' || printf('%*s', i, ''), 'concept', 'outside-doc', 100 FROM n;",
        ).unwrap();
        let run = db
            .start_dream_run(StartDreamInput {
                scope_json: Some(json!({"sourceIds": ["source-1"]})),
                ..Default::default()
            })
            .expect("start scoped dream run");
        assert_eq!(run.stats_json["entityMergeArtifacts"], 1);

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("entity_merge_candidate"), 10)
            .expect("list entity merge candidates")
            .pop()
            .expect("entity merge candidate");
        assert_eq!(artifact.payload_json["canonicalEntityId"], canonical.id);
        assert_eq!(artifact.payload_json["duplicateEntityId"], duplicate_id);
        assert_eq!(artifact.payload_json["relationType"], "same_as");

        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply entity merge marker");
        assert_eq!(applied.application_json["target"], "entity_merge");
        assert_eq!(applied.application_json["undoable"], true);
        assert!(
            Database::find_entity_link_on(&db.conn(), &canonical.id, &duplicate_id, "same_as")
                .expect("find applied same_as link")
                .is_some()
        );

        db.undo_dream_artifact(&artifact.id)
            .expect("undo entity merge marker");
        assert!(
            Database::find_entity_link_on(&db.conn(), &canonical.id, &duplicate_id, "same_as")
                .expect("find link after undo")
                .is_none()
        );
    }

    #[test]
    fn edited_dream_memory_and_negative_retention_instructions_are_protected() {
        for text in [
            "不要记住这件事",
            "Example: we decided to migrate",
            "“记住这个决定”",
        ] {
            assert!(classify_project_memory_candidate(text).is_none(), "{text}");
        }
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch("INSERT INTO projects(id,name) VALUES ('p','Test');
            INSERT INTO conversations(id,provider,model,project_id) VALUES ('a','local','test','p'),('b','local','test','p');
            INSERT INTO messages(id,conversation_id,role,content) VALUES ('a1','a','user','Decision: keep A'),('b1','b','user','Decision: keep B');").unwrap();
        let run = db
            .start_dream_run(StartDreamInput {
                scope_json: Some(json!({"conversationId":"a"})),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(run.stats_json["artifactsCreated"], 1);
        let item = db
            .list_dream_artifacts(Some("pending"), None, 10)
            .unwrap()
            .remove(0);
        assert_eq!(item.payload_json["messageId"], "a1");
        db.apply_dream_artifact(&item.id).unwrap();
        db.conn()
            .execute("UPDATE project_memories SET content='manual revision'", [])
            .unwrap();
        assert!(db.undo_dream_artifact(&item.id).is_err());
        assert_eq!(
            db.list_project_memories("p").unwrap()[0].content,
            "manual revision"
        );
        db.conn()
            .execute("DELETE FROM conversations WHERE id='a'", [])
            .unwrap();
        assert!(db.get_dream_artifact(&item.id).is_err());
        db.upsert_agent_scratchpad("a", "late after deletion")
            .unwrap();
        assert!(db.get_agent_scratchpad("a").unwrap().is_none());
    }

    #[test]
    fn project_memory_candidate_applies_and_undoes_through_review_layer() {
        let db = Database::open_memory().expect("open memory db");
        let project = db
            .create_project(&CreateProjectInput {
                workspace_roots: None,
                name: "Novel".to_string(),
                description: None,
                icon: None,
                color: None,
                system_prompt: None,
                source_scope: None,
            })
            .expect("create project");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "project_memory_candidate".to_string(),
                title: "Remember decision".to_string(),
                summary: "Project uses first person narration.".to_string(),
                payload_json: json!({
                    "projectId": project.id.clone(),
                    "kind": "decision",
                    "title": "Narration",
                    "content": "Use first person narration for draft scenes.",
                    "conflictStatus": "clear"
                }),
                evidence_json: json!([{"kind": "conversation_excerpt", "excerpt": "We decided first person."}]),
                confidence: 0.84,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("project_memory_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply project memory");
        assert_eq!(applied.status, "applied");
        assert_eq!(applied.application_json["target"], "project_memory");

        let memories = db
            .list_project_memories(&project.id)
            .expect("list memories");
        assert_eq!(memories.len(), 1);
        assert_eq!(memories[0].source, "dream");
        assert_eq!(memories[0].kind, "decision");

        let undone = db
            .undo_dream_artifact(&artifact.id)
            .expect("undo project memory");
        assert_eq!(undone.status, "undone");
        let counts = db.get_dream_run(&undone.run_id).unwrap().stats_json;
        assert_eq!(counts["byKind"][0]["created"], 1);
        assert_eq!(counts["byKind"][0]["applied"], 1);
        assert_eq!(counts["byKind"][0]["undone"], 1);
        assert!(db
            .list_project_memories(&project.id)
            .expect("list after undo")
            .is_empty());
    }

    #[test]
    fn user_memory_candidate_applies_with_dream_source() {
        let db = Database::open_memory().expect("open memory db");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "user_memory_candidate".to_string(),
                title: "Remember answer preference".to_string(),
                summary: "User prefers concise answers.".to_string(),
                payload_json: json!({
                    "content": "Prefers concise answers in Chinese."
                }),
                evidence_json: json!([{"kind": "conversation_excerpt", "excerpt": "请简洁回答。"}]),
                confidence: 0.9,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("user_memory_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply user memory");
        assert_eq!(applied.application_json["target"], "user_memory");

        let memories = db.list_user_memories().expect("list user memories");
        assert_eq!(memories.len(), 1);
        assert_eq!(memories[0].source, MemorySource::Dream);
    }

    #[test]
    fn graph_relation_candidate_applies_and_undoes_new_edge() {
        let db = Database::open_memory().expect("open memory db");
        let (doc_id, entity_a, entity_b) = {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, root_path) VALUES ('source-1', 'C:/knowledge')",
                [],
            )
            .expect("insert source");
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES ('doc-1', 'source-1', 'C:/knowledge/a.md', 'A', 'text/markdown', 10, datetime('now'), 'hash-1')",
                [],
            )
            .expect("insert document");
            drop(conn);
            let a = db
                .upsert_entity("Aster", &EntityType::Concept, "A concept", "doc-1")
                .expect("entity a");
            let b = db
                .upsert_entity("Beacon", &EntityType::Concept, "Another concept", "doc-1")
                .expect("entity b");
            ("doc-1".to_string(), a, b)
        };

        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "graph_relation_candidate".to_string(),
                title: "Connect concepts".to_string(),
                summary: "Aster supports Beacon in the source document.".to_string(),
                payload_json: json!({
                    "sourceEntityId": entity_a.id.clone(),
                    "targetEntityId": entity_b.id.clone(),
                    "relationType": "supports",
                    "strength": 0.8,
                    "evidenceDocId": doc_id
                }),
                evidence_json: json!([{"kind": "document", "documentId": "doc-1"}]),
                confidence: 0.8,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("graph_relation_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply relation");
        assert_eq!(applied.application_json["target"], "knowledge_graph");
        assert_eq!(applied.application_json["undoable"], true);
        assert!(
            Database::find_entity_link_on(&db.conn(), &entity_a.id, &entity_b.id, "supports")
                .expect("find applied link")
                .is_some()
        );

        db.undo_dream_artifact(&artifact.id).expect("undo relation");
        assert!(
            Database::find_entity_link_on(&db.conn(), &entity_a.id, &entity_b.id, "supports")
                .expect("find after undo")
                .is_none()
        );
    }

    #[test]
    fn procedural_memory_candidate_applies_and_undoes() {
        let db = Database::open_memory().expect("open memory db");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "procedural_memory_candidate".to_string(),
                title: "Prefer evidence-first checks".to_string(),
                summary: "A reusable workflow lesson from repeated trace review.".to_string(),
                payload_json: json!({
                    "title": "Evidence-first verification",
                    "content": "Before marking work complete, verify each requirement against authoritative current-state evidence.",
                    "tags": ["verification", "workflow"]
                }),
                evidence_json: json!([{"kind": "trace_pattern", "traceId": "trace-1"}]),
                confidence: 0.86,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("procedural_memory_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply procedural memory");
        assert_eq!(
            applied.application_json["target"],
            "agent_procedural_memory"
        );

        let memories = db
            .list_agent_procedural_memories(10)
            .expect("list agent memories");
        assert_eq!(memories.len(), 1);
        assert_eq!(memories[0].source, "dream");

        db.undo_dream_artifact(&artifact.id)
            .expect("undo procedural memory");
        assert!(db
            .list_agent_procedural_memories(10)
            .expect("list after undo")
            .is_empty());
    }

    #[test]
    fn skill_proposal_candidate_creates_pending_review_and_undo_rejects_it() {
        let db = Database::open_memory().expect("open memory db");
        let run = db
            .start_dream_run(StartDreamInput::default())
            .expect("start dream run");
        db.insert_dream_artifact(
            &run.id,
            NewDreamArtifact {
                kind: "skill_proposal_candidate".to_string(),
                title: "Create verification skill".to_string(),
                summary: "Capture a repeatable verification workflow as a reviewed skill proposal."
                    .to_string(),
                payload_json: json!({
                    "action": "create",
                    "name": "Evidence-first Verification",
                    "description": "Verify implementation work against explicit requirements.",
                    "content": "Always enumerate requirements, inspect implementation evidence, and run focused checks before reporting completion.",
                    "rationale": "Repeated successful traces used this workflow."
                }),
                evidence_json: json!([{"kind": "trace_pattern", "traceId": "trace-1"}]),
                confidence: 0.84,
                review_required: true,
            },
        )
        .expect("insert artifact");

        let artifact = db
            .list_dream_artifacts(Some("pending"), Some("skill_proposal_candidate"), 10)
            .expect("list pending")
            .pop()
            .expect("artifact");
        let applied = db
            .apply_dream_artifact(&artifact.id)
            .expect("apply skill proposal candidate");
        assert_eq!(applied.application_json["target"], "skill_change_proposal");

        let proposals = db
            .list_skill_change_proposals(Some(SkillProposalStatus::Pending), 10)
            .expect("list pending proposals");
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].source, "dream");

        db.undo_dream_artifact(&artifact.id)
            .expect("undo skill proposal candidate");
        let rejected = db
            .list_skill_change_proposals(Some(SkillProposalStatus::Rejected), 10)
            .expect("list rejected proposals");
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].id, proposals[0].id);
    }
}
