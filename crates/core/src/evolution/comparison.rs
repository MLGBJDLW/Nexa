//! On-demand, observational comparisons. Only aggregate counters leave SQLite.
use crate::{db::Database, error::CoreError};
use rusqlite::OptionalExtension;
use serde::Serialize;

pub(crate) fn skill_revision(id: &str, body: &str) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(id.as_bytes())
        .update(&[0])
        .update(body.as_bytes());
    hash.finalize().to_hex()[..24].to_owned()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcomes {
    with_skill: bool,
    sessions: u32,
    completed: u32,
    mean_tools: f64,
    mean_tokens: f64,
    mean_seconds: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillComparison {
    rows: Vec<Outcomes>,
    approved_text: Option<String>,
}

impl Database {
    /// Compare only model/route/project groups with both observations. Ignore
    /// legacy, cached and mixed-skill traces and the original training turn.
    pub fn compare_skill_runs(&self, id: &str) -> Result<SkillComparison, CoreError> {
        let conn = self.conn();
        let (content, created): (String, String) = conn.query_row(
            "SELECT content,created_at FROM skills WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let revision = skill_revision(id, &content);
        let approved_text = conn
            .query_row(
                "SELECT content FROM skill_change_proposals
             WHERE skill_id=?1 AND status='applied' AND source='auto_trace_review'
             ORDER BY applied_at DESC,rowid DESC LIMIT 1",
                [id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .filter(|saved| saved != &content);
        let mut statement=conn.prepare_cached(
            "WITH recent AS MATERIALIZED (
              SELECT t.model_id,c.project_id,t.outcome,t.total_tool_calls,
                t.total_input_tokens+t.total_output_tokens AS tokens,
                (julianday(t.finished_at)-julianday(t.started_at))*86400 AS seconds,
                json_extract(nexa_read_history(t.conversation_id,t.id,'trace.trace_json',t.trace_json),'$.route_kind') AS route,
                json_extract(nexa_read_history(t.conversation_id,t.id,'trace.trace_json',t.trace_json),'$.loaded_skill_revisions') AS revisions
              FROM agent_traces t JOIN conversations c ON c.id=t.conversation_id
              WHERE c.archived_at IS NULL AND c.parent_conversation_id IS NULL
                AND t.cache_hit=0 AND t.finished_at IS NOT NULL AND t.outcome<>'cancelled'
                AND json_valid(nexa_read_history(t.conversation_id,t.id,'trace.trace_json',t.trace_json)) AND julianday(t.started_at)>julianday(?1)
              ORDER BY t.created_at DESC,t.rowid DESC LIMIT 256
            ), comparable AS (
              SELECT *,revisions<>'[]' AS active,
                min(revisions) OVER cohort AS first_set,max(revisions) OVER cohort AS last_set
              FROM recent WHERE route IS NOT NULL AND revisions IN ('[]',json_array(?2))
              WINDOW cohort AS (PARTITION BY project_id,model_id,route)
            )
            SELECT active,count(*),sum(outcome='success'),avg(total_tool_calls),avg(tokens),avg(seconds)
              FROM comparable WHERE first_set<>last_set GROUP BY active ORDER BY active DESC"
        )?;
        let rows = statement
            .query_map(rusqlite::params![created, revision], |r| {
                Ok(Outcomes {
                    with_skill: r.get(0)?,
                    sessions: r.get(1)?,
                    completed: r.get(2)?,
                    mean_tools: r.get(3)?,
                    mean_tokens: r.get(4)?,
                    mean_seconds: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(SkillComparison {
            rows,
            approved_text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_requires_matching_tasks_and_the_current_skill_text() {
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch("INSERT INTO skills(id,name,content,created_at) VALUES('s','Example','instructions','2025-01-01');
            INSERT INTO conversations(id,provider,model) VALUES('c','local','test');").unwrap();
        let key = skill_revision("s", "instructions");
        for (id, model, revisions, calls) in [
            ("a", "test", vec![key.clone()], 2),
            ("b", "test", vec![], 4),
            ("other", "different", vec![], 89),
            ("mixed", "test", vec![key, "another".into()], 99),
        ] {
            db.conn().execute("INSERT INTO agent_traces(id,conversation_id,model_id,started_at,finished_at,total_tool_calls,trace_json)
                VALUES(?1,'c',?2,'2025-01-02T00:00:00Z','2025-01-02T00:00:09Z',?3,?4)",
                rusqlite::params![id,model,calls,serde_json::json!({"route_kind":"lookup","loaded_skill_revisions":revisions}).to_string()]).unwrap();
        }
        let comparison = db.compare_skill_runs("s").unwrap();
        assert_eq!(comparison.rows.len(), 2);
        assert_eq!(comparison.rows[0].mean_tools, 2.);
        assert_eq!(comparison.rows[1].mean_tools, 4.);
        db.conn()
            .execute("UPDATE skills SET content='changed' WHERE id='s'", [])
            .unwrap();
        assert!(db.compare_skill_runs("s").unwrap().rows.is_empty());
    }
}
