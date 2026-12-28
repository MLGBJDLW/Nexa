//! Verified progress belongs to the task. Gestures, arguments and grants
//! belong to one request only. Never reconstruct input from this checklist.
use super::*;

pub(crate) fn request_body(words: &str) -> &str {
    words
        .split_once("\n\nComputer Use preferences from the user\n")
        .map_or(words, |(request, _)| request)
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Open,
    Click,
    Type,
    Scroll,
    Drag,
    Move,
    Field,
}

/// These are progress hints for an explicit sequence, never a command parser.
fn requested(words: &str) -> Vec<Operation> {
    use crate::tools::verified_sequence::{explicit_assignments, explicit_chain, ChainAction};
    if words.len() > 4096
        || crate::nexa_mode::restrict_gestures(words)
        || crate::nexa_mode::observation_only(words)
        || crate::nexa_mode::guidance_only(words)
    {
        return Vec::new();
    }
    let words = request_body(words);
    if let Some(fields) = explicit_assignments(words) {
        return vec![Operation::Field; fields.len()];
    }
    if let Some(actions) = explicit_chain(words) {
        return actions
            .into_iter()
            .map(|action| match action {
                ChainAction::Click(_) => Operation::Click,
                ChainAction::Type(_) => Operation::Type,
            })
            .collect();
    }
    let text = words.to_lowercase();
    if text.contains(['"', '「', '」', '\n', '\r', '?', '？', '`'])
        || [
            "不要", "如果", "取消", "禁止", "除非", "请勿", "don't", "do not", "if ", "unless ",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return Vec::new();
    }
    let text = text.replace("然后", ";").replace(" then ", ";");
    let steps: Option<Vec<_>> = text
        .split([';', '；'])
        .map(|part| {
            let part = part
                .trim()
                .trim_matches(['，', ','])
                .trim()
                .trim_start_matches('请')
                .trim_start_matches("please ")
                .trim_start();
            [
                ("打开", Operation::Open),
                ("open ", Operation::Open),
                ("切换到", Operation::Open),
                ("switch to ", Operation::Open),
                ("点击", Operation::Click),
                ("click ", Operation::Click),
                ("滚动", Operation::Scroll),
                ("scroll ", Operation::Scroll),
                ("拖动", Operation::Drag),
                ("drag ", Operation::Drag),
                ("移动到", Operation::Move),
                ("move to ", Operation::Move),
                ("输入", Operation::Type),
                ("type ", Operation::Type),
            ]
            .into_iter()
            .find_map(|(verb, op)| {
                part.strip_prefix(verb)
                    .filter(|s| !s.trim().is_empty())
                    .map(|_| op)
            })
        })
        .collect();
    steps.filter(|s| s.len() > 1).unwrap_or_default()
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub(crate) struct Checklist {
    steps: Vec<Operation>,
    verified: usize,
    pub(super) paused: bool,
    pub(crate) resumed: bool,
}

impl Checklist {
    pub(crate) fn start(words: &str) -> Self {
        Self {
            steps: requested(words),
            ..Default::default()
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.verified < self.steps.len()
    }

    pub(crate) fn can_continue(&self) -> bool {
        self.pending() && !self.paused && self.verified > 0
    }

    pub(crate) fn position(&self) -> usize {
        self.verified
    }
    pub(crate) fn remaining(&self) -> usize {
        self.steps.len().saturating_sub(self.verified)
    }

    fn accept(&mut self, operation: Operation) {
        if self.steps.get(self.verified) == Some(&operation) {
            self.verified += 1;
        }
    }

    pub(crate) fn observe(&mut self, args: &Value, artifacts: &Value, error: bool) {
        if !self.pending() || self.paused {
            return;
        }
        if let Some(batch) = artifacts.get("sequence") {
            let Some(summary) = BatchProgress::read(batch) else {
                self.paused = true;
                return;
            };
            for row in batch["steps"]
                .as_array()
                .unwrap()
                .iter()
                .take(summary.verified as usize)
            {
                match row["action"].as_str() {
                    Some("set_text") => self.accept(Operation::Field),
                    Some("click") => self.accept(Operation::Click),
                    Some("type") => self.accept(Operation::Type),
                    Some("move") => self.accept(Operation::Move),
                    // Android verifies a direction-specific accessibility
                    // action. Its optional final screenshot is a read only.
                    Some("scroll" | "scroll_forward" | "scroll_backward") => {
                        self.accept(Operation::Scroll)
                    }
                    _ => {}
                }
            }
            self.paused = error || summary.unverified > 0 || summary.withheld > 0;
            return;
        }
        if artifacts["kind"] == "phoneObservation" {
            let result = &artifacts["result"];
            if error || result["actionOutcomeUnknown"] == true {
                self.paused = true;
                return;
            }
            if result["actionAccepted"] == true
                && result["actionPerformed"] == true
                && result["actionOutcomeUnknown"] == false
                && result["screenChanged"] == true
                && result["inputMethod"] == "accessibility_scroll"
                && result["observationId"]
                    .as_str()
                    .is_some_and(|v| !v.is_empty() && args["observationId"] != v)
                && matches!(
                    args["action"].as_str(),
                    Some("scroll_forward" | "scroll_backward")
                )
            {
                self.accept(Operation::Scroll);
            }
            return;
        }
        let data = &artifacts["data"];
        let evidence = &data["evidence"];
        if error || evidence["uncertain"] == true || artifacts["actionOutcomeUnknown"] == true {
            self.paused = true;
            return;
        }
        if evidence["delivery"] != "delivered"
            || evidence["uncertain"] != false
            || data["inputEpochMatched"] != true
            || data["status"] == "hover_withheld"
            || matches!(
                evidence["viewCheck"].as_str(),
                Some("no_visible_change" | "unconfirmed_receiver")
            )
        {
            return;
        }
        let verified = evidence["effectVerified"] == true;
        let changed_target =
            evidence["effectObserved"] == true && data["targetRegionChanged"] == true;
        let transition = evidence["effectObserved"] == true
            && matches!(
                evidence["viewCheck"].as_str(),
                Some(
                    "selection_changed"
                        | "menu"
                        | "menu_closed"
                        | "popup"
                        | "popup_closed"
                        | "menu_changed"
                        | "focus_changed"
                        | "foreground"
                        | "shell_transition"
                )
            );
        match args["action"].as_str() {
            Some("open_app" | "switch_app" | "activate_installed")
                if verified && data["foregroundVerified"] == true =>
            {
                self.accept(Operation::Open)
            }
            Some("click") if verified || transition || changed_target => {
                self.accept(Operation::Click);
                if data["status"] == "field_filled" && verified {
                    self.accept(Operation::Type);
                }
            }
            Some("type") if verified => self.accept(Operation::Type),
            Some("scroll") if changed_target => self.accept(Operation::Scroll),
            Some("drag") if verified || changed_target => self.accept(Operation::Drag),
            Some("move") if verified => self.accept(Operation::Move),
            _ => {}
        }
    }

    pub(crate) fn prompt(&self) -> String {
        let remaining = self.steps.get(self.verified..).unwrap_or_default();
        format!("The host matched {} of {} requested operations. Remaining operation classes in order: {remaining:?}. Reconcile with the current request and a fresh observation. Continue only the outstanding authorized work. Never replay an earlier effect. If blocked or the evidence is inconclusive, report the blocker.", self.verified, self.steps.len())
    }
}

impl Database {
    /// The immediately preceding control request must match the same host,
    /// account, model and target. Never skip backwards over a newer request.
    pub(crate) fn previous_control_progress(
        &self,
        chat: &str,
        turn: &str,
        words: &str,
    ) -> Result<Option<Note>, CoreError> {
        if !chat.starts_with("fast-control-")
            || !matches!(
                request_body(words).trim().to_lowercase().as_str(),
                "继续"
                    | "继续上次任务"
                    | "继续之前的任务"
                    | "继续未完成的步骤"
                    | "繼續"
                    | "繼續上次任務"
                    | "continue"
                    | "continue the previous task"
                    | "resume the previous task"
                    | "resume"
            )
        {
            return Ok(None);
        }
        let db = self.conn();
        let prior: Option<String> = db.query_row(
            "SELECT p.turn_id FROM agent_task_runs c JOIN messages m ON m.id=c.user_message_id
             JOIN messages u ON u.id=(SELECT id FROM messages WHERE conversation_id=?1 AND role='user'
               AND sort_order<m.sort_order ORDER BY sort_order DESC,rowid DESC LIMIT 1)
             JOIN agent_task_runs p ON p.user_message_id=u.id AND p.conversation_id=c.conversation_id
             WHERE c.conversation_id=?1 AND c.turn_id=?2 AND m.conversation_id=?1
             AND m.display_artifact_kind='fastComputerUse' AND u.display_artifact_kind='fastComputerUse'
             AND p.finished_at IS NOT NULL AND c.model IS p.model AND c.provider IS p.provider
             AND p.privacy_revision=c.privacy_revision
             AND json_extract(m.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')
              IS json_extract(u.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')
             ORDER BY p.rowid DESC LIMIT 1",
            params![chat,turn],|r| r.get(0)).optional()?;
        let Some(prior) = prior else { return Ok(None) };
        let Some(mut note) =
            read_note(&db, chat, &prior)?.filter(|n| n.task.pending() || n.uncertain)
        else {
            return Ok(None);
        };
        note.task.resumed = true;
        // An uncertain action remains fenced until the user clarifies it.
        note.task.paused = note.uncertain;
        Ok(Some(note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn phone_batch(action: &str, second: &str) -> Value {
        let complete = second == "verified";
        let mut steps =
            vec![json!({"action":action,"status":"verified","check":"same_pane_scrolled"})];
        if complete {
            steps.push(steps[0].clone());
            steps.push(
                json!({"action":"screenshot","status":"verified","check":"fresh_screenshot"}),
            );
        } else {
            steps.push(json!({"action":action,"status":second}));
            steps.push(json!({"action":"screenshot","status":"not_started"}));
        }
        json!({"sequence":{"kind":"navigation","steps":steps,"total":3,"completed":if complete {3} else {1},"replay":false}})
    }

    #[test]
    fn control_task_phone_scroll_counts_only_verified_inputs_in_order() {
        for (request, action) in [
            ("scroll down; scroll down", "scroll_forward"),
            ("scroll up; scroll up", "scroll_backward"),
        ] {
            let receipt = phone_batch(action, "verified");
            let mut task = Checklist::start(request);
            task.observe(&Value::Null, &receipt, false);
            assert_eq!((task.position(), task.remaining()), (2, 0));
            assert!(!task.pending() && !task.can_continue());

            let mut longer = Checklist::start(&format!("{request}; scroll further"));
            longer.observe(&Value::Null, &receipt, false);
            assert_eq!((longer.position(), longer.remaining()), (2, 1));
            assert!(
                longer.can_continue(),
                "the screenshot is not a third scroll"
            );

            for failure in ["withheld", "unverified"] {
                let mut interrupted = Checklist::start(request);
                interrupted.observe(&Value::Null, &phone_batch(action, failure), true);
                assert_eq!((interrupted.position(), interrupted.remaining()), (1, 1));
                assert!(interrupted.pending() && !interrupted.can_continue());
                interrupted.observe(&Value::Null, &receipt, false);
                assert_eq!(
                    interrupted.position(),
                    1,
                    "late results cannot reopen a paused batch"
                );
            }
        }
    }

    #[cfg(windows)]
    fn control_fixture() -> (Database, &'static str) {
        let db = Database::open_memory().unwrap();
        let chat = "fast-control-progress";
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-progress','p','model');
            INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order) VALUES
            ('m1','fast-control-progress','user','first','{\"kind\":\"fastComputerUse\"}',1),
            ('m2','fast-control-progress','user','second','{\"kind\":\"fastComputerUse\"}',2);
            INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES
            ('t1','fast-control-progress','m1'),('t2','fast-control-progress','m2');
            INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status) VALUES
            ('r1','t1','fast-control-progress','m1','model','p','running'),
            ('r2','t2','fast-control-progress','m2','model','p','queued');").unwrap();
        (db, chat)
    }

    #[test]
    #[cfg(windows)]
    fn control_task_phone_scroll_persists_done_only_for_the_full_requested_prefix() {
        for (second, state) in [
            ("verified", "done"),
            ("withheld", "paused"),
            ("unverified", "paused"),
        ] {
            let (db, chat) = control_fixture();
            let mut note = Note {
                task: Checklist::start("scroll down; scroll down"),
                ..Default::default()
            };
            let mut receipt = phone_batch("scroll_forward", second);
            receipt["sideEffect"] = json!("may_have_occurred");
            let failed = second != "verified";
            note.record("computer_use", failed, Some(&receipt));
            note.task.observe(&Value::Null, &receipt, failed);
            db.save_control_note(chat, "t1", &note).unwrap();
            db.finish_agent_task_run("r1", "completed", None, None, None)
                .unwrap();
            let stored: String = db
                .conn()
                .query_row(
                    "SELECT state FROM control_task_progress WHERE run_id='r1'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(stored, state);
            let resumed = db
                .previous_control_progress(chat, "t2", "continue")
                .unwrap();
            assert_eq!(
                resumed.as_ref().map(|n| n.task.remaining()),
                failed.then_some(1)
            );
        }
    }

    #[test]
    #[cfg(windows)]
    fn control_task_resume_is_explicit_and_never_crosses_an_account_or_completed_turn() {
        let (db, chat) = control_fixture();
        let mut note = Note {
            task: Checklist::start("open calculator; click History"),
            ..Default::default()
        };
        note.task.accept(Operation::Open);
        db.save_control_note(chat, "t1", &note).unwrap();
        let state = || {
            db.conn()
                .query_row(
                    "SELECT state FROM control_task_progress WHERE run_id='r1'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .unwrap()
        };
        assert_eq!(state(), "active");
        assert!(db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .is_none());
        db.finish_agent_task_run("r1", "completed", None, None, None)
            .unwrap();
        assert_eq!(state(), "paused");
        assert!(db
            .previous_control_progress(chat, "t2", "show the weather")
            .unwrap()
            .is_none());
        let resumed = db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .unwrap();
        assert!(resumed.task.resumed);
        assert_eq!(resumed.task.remaining(), 1);
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET provider='other' WHERE id='r2'",
                [],
            )
            .unwrap();
        assert!(db
            .previous_control_progress(chat, "t2", "continue")
            .unwrap()
            .is_none());
        db.conn()
            .execute("UPDATE agent_task_runs SET provider='p' WHERE id='r2'", [])
            .unwrap();
        note.task.accept(Operation::Click);
        db.save_control_note(chat, "t1", &note).unwrap();
        assert_eq!(state(), "done");
        assert!(db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .is_none());
    }
    #[test]
    fn control_task_only_progresses_from_matching_verified_receipts() {
        let mut task = Checklist::start("打开日历；点击周视图；滚动到下周");
        assert!(task.pending());
        let receipt = json!({"data":{"inputEpochMatched":true,"foregroundVerified":true,
            "evidence":{"delivery":"delivered","effectVerified":true,"uncertain":false}}});
        task.observe(&json!({"action":"click"}), &receipt, false);
        assert_eq!(task.position(), 0);
        task.observe(&json!({"action":"switch_app"}), &receipt, false);
        assert!(task.can_continue());
        let mut stale = receipt.clone();
        stale["data"]["evidence"]["viewCheck"] = json!("no_visible_change");
        task.observe(&json!({"action":"click"}), &stale, false);
        assert_eq!(task.position(), 1);
        task.observe(&json!({"action":"click"}), &receipt, false);
        assert_eq!(task.position(), 2);
        let mut uncertain = receipt.clone();
        uncertain["data"]["evidence"]["uncertain"] = json!(true);
        task.observe(&json!({"action":"scroll"}), &uncertain, false);
        assert!(task.pending() && !task.can_continue());
        assert!(!task.prompt().contains("日历"));
        for words in [
            "继续",
            "请勿点击；输入标题",
            "如果看到窗口；点击按钮",
            "type \"a; click b\"",
        ] {
            assert!(!Checklist::start(words).pending());
        }
    }
}
