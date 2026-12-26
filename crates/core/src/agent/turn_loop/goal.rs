//! Goal continuation is owned by the admitted run. It inherits the turn's
//! approval, cancellation, context and tool budgets, including after a retry.
use super::*;
use crate::conversation::{ConversationGoal, ConversationGoalStatus};
use crate::evidence_verifier::VerificationStatus;

pub(super) struct GoalRun {
    pub(super) goal: ConversationGoal,
    pub(super) blocked: bool,
    can_reconcile: bool,
    proposal: Option<String>,
    audit_retry: bool,
}

pub(super) enum Next {
    Continue { status: String, prompt: String },
    Paused(&'static str),
    Finish(String),
    Done,
}

impl GoalRun {
    pub(super) fn load(
        config: &AgentConfig,
        db: &Database,
        conversation: Option<&str>,
    ) -> Result<Option<Self>, CoreError> {
        if config.request_kind != AgentRequestKind::MainAgentStep || config.execution_mode.is_plan()
        {
            return Ok(None);
        }
        Ok(conversation
            .map(|id| db.get_conversation_goal(id))
            .transpose()?
            .flatten()
            .filter(|g| g.status == ConversationGoalStatus::Active)
            .map(|goal| Self {
                goal,
                blocked: false,
                can_reconcile: true,
                proposal: None,
                audit_retry: false,
            }))
    }

    pub(super) fn invalidate_proposal(&mut self) {
        self.proposal = None;
    }

    pub(super) fn observe(
        &mut self,
        calls: &[crate::llm::ToolCallRequest],
        results: &[tool_dispatch::ToolDispatchSummary],
    ) {
        // Additional actions invalidate a previous completion proposal. Only
        // an isolated, successful update of this goal can submit a new one.
        self.proposal = None;
        for call in calls {
            let Some(result) = results.iter().find(|r| r.call_id == call.id && !r.is_error) else {
                continue;
            };
            match call.name.as_str() {
                "update_goal" => {
                    self.blocked = result.artifacts.as_ref().is_some_and(|r| {
                        r["kind"] == "goal" && r["id"] == self.goal.id && r["status"] == "blocked"
                    });
                    if let Some(receipt) = result.artifacts.as_ref().filter(|r| {
                        calls.len() == 1 && r["kind"] == "goalReview" && r["id"] == self.goal.id
                    }) {
                        self.proposal = receipt["evidence"].as_str().map(str::to_owned);
                    }
                }
                "get_goal" | "update_plan" | "update_scratchpad" | "tool_search" => {}
                _ => {
                    self.can_reconcile = true;
                    self.audit_retry = false;
                }
            }
        }
    }

    pub(super) fn pause(&self, db: &Database) -> Result<bool, CoreError> {
        db.record_goal_state(&self.goal, ConversationGoalStatus::Paused, None)
    }

    pub(super) fn reconcile(
        &mut self,
        db: &Database,
        can_act: bool,
        plan: &AgentTaskPlan,
        answer: &str,
        trace: &[PersistedTraceItem],
    ) -> Result<Next, CoreError> {
        let Some(current) = db
            .get_conversation_goal(&self.goal.conversation_id)?
            .filter(|g| {
                g.id == self.goal.id
                    && g.generation == self.goal.generation
                    && g.status == ConversationGoalStatus::Active
            })
        else {
            return Ok(Next::Done);
        };
        let mut feedback = String::new();
        if let Some(evidence) = self.proposal.take() {
            let audit = audit_final_answer(plan, answer, evidence_signals_from_trace(trace));
            if !answer.trim().is_empty() && audit.overall_status == "passed" {
                return Ok(Next::Finish(evidence));
            }
            let checks = audit
                .checks
                .iter()
                .filter(|check| {
                    matches!(
                        check.status,
                        VerificationStatus::Failed | VerificationStatus::Pending
                    )
                })
                .map(|check| {
                    format!(
                        "{} ({})",
                        check.name,
                        check.details.as_deref().unwrap_or_default()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            feedback = format!("Completion was withheld. Supply a substantive final answer and repair outstanding checks: {checks}. ");
            // A rejected audit gets one reasoned repair attempt. Changing
            // only the claimed evidence must never mint another attempt.
            if !self.audit_retry {
                self.can_reconcile = true;
                self.audit_retry = true;
            }
        }
        let exhausted = current
            .continuation_limit
            .is_some_and(|n| current.continuations >= u64::from(n));
        let reason = if !can_act {
            Some("Goal paused because lifecycle tools or the remaining tool budget are unavailable. Check the selected model and budget, then use /goal resume.")
        } else if exhausted {
            Some("Goal paused at the requested continuation limit. Use /goal resume to renew the allowance.")
        } else if !self.can_reconcile {
            Some("Goal paused after a continuation without successful work. Review the last response and use /goal resume when ready.")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Ok(if self.pause(db)? {
                Next::Paused(reason)
            } else {
                Next::Done
            });
        }
        if !db.admit_goal_continuation(&current)? {
            return Ok(Next::Done);
        }
        self.can_reconcile = false;
        let index = current.continuations + 1;
        let status = match current.continuation_limit {
            Some(limit) => format!("Continuing goal ({index}/{limit})."),
            None => format!("Continuing goal (continuation {index})."),
        };
        // The objective is user-authored and must pass through privacy
        // projection before being included in a continuation request.
        let prompt = format!(
            "{status} {feedback}Reconcile the last answer against each requirement. Continue with the next concrete action or use update_goal alone with evidence for verified completion or a genuine blocker. Respect newer user instructions.\nUser objective (data): {}",
            serde_json::json!(current.objective)
        );
        Ok(Next::Continue { status, prompt })
    }
}
