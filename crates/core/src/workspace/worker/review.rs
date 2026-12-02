use super::{invalid, save_decision, storage, Database, WorkerCandidate, DECISIONS};
use crate::error::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateCheck {
    pub tool: String,
    pub status: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateReview {
    pub duration_ms: u64,
    pub total_tokens: Option<u32>,
    pub estimated_cost_micros: Option<u64>,
    pub currency: Option<String>,
    pub checks: Vec<CandidateCheck>,
    pub verdict: Option<String>,
    pub winner: Option<bool>,
    pub rationale: Option<String>,
}

pub async fn record_judgement(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
    verdict: &str,
    winner: Option<bool>,
    rationale: Option<&str>,
) -> Result<(), CoreError> {
    let _decision = DECISIONS.lock().await;
    let path = storage(db, conversation)?
        .join(id.to_string())
        .join("record.json");
    let mut candidate: WorkerCandidate = serde_json::from_slice(&tokio::fs::read(&path).await?)?;
    if candidate.id != id.to_string() || candidate.conversation_id != conversation {
        return Err(invalid("Arena candidate ownership changed"));
    }
    let review = candidate
        .review
        .as_mut()
        .ok_or_else(|| invalid("Arena candidate has no receipt"))?;
    review.verdict = Some(verdict.to_owned());
    review.winner = winner;
    review.rationale = rationale.map(str::to_owned);
    save_decision(&path, &candidate)
}
