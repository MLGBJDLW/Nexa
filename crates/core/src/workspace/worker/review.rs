use super::{invalid, save_decision, storage, Database, WorkerCandidate, DECISIONS};
use crate::error::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateCheck {
    pub tool: String,
    #[serde(default)]
    pub gates: Vec<String>,
    pub status: String,
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateReview {
    pub duration_ms: u64,
    pub total_tokens: Option<u32>,
    pub estimated_cost_micros: Option<u64>,
    pub currency: Option<String>,
    pub checks: Vec<CandidateCheck>,
    #[serde(default)]
    pub required_checks: Vec<String>,
    pub verdict: Option<String>,
    pub winner: Option<bool>,
    pub rationale: Option<String>,
}

impl CandidateReview {
    pub(super) fn verify_required_checks(&self) -> Result<(), CoreError> {
        for required in &self.required_checks {
            if self
                .checks
                .iter()
                .rev()
                .find(|check| check.gates.contains(required))
                .is_none_or(|check| check.status != "completed")
            {
                return Err(invalid(format!(
                    "Candidate requires a passing {required} receipt on its final checkout"
                )));
            }
        }
        Ok(())
    }
}

pub async fn record_judgement(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
    verdict: &str,
    winner: Option<bool>,
    rationale: Option<&str>,
) -> Result<(), CoreError> {
    let _decision = DECISIONS.write().await;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn promotion_requires_the_latest_passing_receipt_for_each_declared_check() {
        let mut review = CandidateReview {
            required_checks: vec!["tests".into()],
            ..Default::default()
        };
        assert!(review.verify_required_checks().is_err());
        for status in ["completed", "stale", "failed", "completed"] {
            review.checks.push(CandidateCheck {
                tool: "run_shell".into(),
                gates: vec!["tests".into()],
                status: status.into(),
                duration_ms: None,
                detail: None,
            });
            assert_eq!(
                review.verify_required_checks().is_ok(),
                status == "completed"
            );
        }
        review.required_checks.push("lint".into());
        assert!(review.verify_required_checks().is_err());
    }
}
