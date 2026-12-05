use super::*;
use crate::conversation::{ConversationMessage, ProviderTurnPersistenceScope};
use crate::llm::{
    provider_turn::{ProviderTurnEnvelope, RouteSnapshot},
    reasoning_profile::ReasoningReplayPolicy,
    Role, ToolCallRequest,
};
use serde_json::json;
use std::fs;

fn round(db: &Database, chat: &str, order: i64, calls: &[(&str, &str)]) {
    let tools: Vec<_> = calls
        .iter()
        .map(|(id, name)| ToolCallRequest {
            id: id.to_string(),
            name: name.to_string(),
            arguments: "{}".into(),
            thought_signature: None,
        })
        .collect();
    let envelope = ProviderTurnEnvelope::capture(
        new_id(),
        new_id(),
        RouteSnapshot::unknown("fixture", "model", ReasoningReplayPolicy::NotRequired),
        "",
        None,
        None,
        tools.clone(),
        true,
    );
    let message = ConversationMessage {
        id: format!("round-{order}"),
        conversation_id: chat.into(),
        role: Role::Assistant,
        content: String::new(),
        tool_call_id: None,
        tool_calls: tools,
        artifacts: super::super::merge_provider_turn_envelope_artifact(None, &envelope),
        token_count: 1,
        created_at: String::new(),
        sort_order: order,
        thinking: None,
        image_attachments: None,
    };
    db.persist_provider_turn(
        Some(&message),
        &envelope,
        ProviderTurnPersistenceScope {
            scope_id: "turn",
            conversation_id: Some(chat),
            conversation_turn_id: Some("turn"),
            run_id: None,
            subtask_run_id: None,
        },
    )
    .unwrap();
}

struct Fixture {
    db: Database,
    dir: tempfile::TempDir,
    step: ToolStep,
}
impl Fixture {
    fn new() -> Self {
        let db = Database::open_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({"name":"Rewind","workspaceRoots":[dir.path()]}))
                    .unwrap(),
            )
            .unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(
                    json!({"provider":"open_ai","model":"model","projectId":project.id}),
                )
                .unwrap(),
            )
            .unwrap();
        crate::turn_file_changes::seed_file_change_turn(&db, &chat.id, "turn");
        db.conn()
            .execute(
                "UPDATE conversation_turns SET status='completed' WHERE id='turn'",
                [],
            )
            .unwrap();
        Self {
            db,
            dir,
            step: ToolStep {
                conversation_id: chat.id,
                turn_id: "turn".into(),
                call_id: "second".into(),
            },
        }
    }

    async fn edit(&self, id: &str, from: &str, to: &str) {
        use crate::tools::{edit_file_tool::EditFileTool, ToolExecutionContext, ToolRegistry};
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EditFileTool));
        let path = self.dir.path().join("file.txt");
        let args = json!({"path":path,"old_str":from,"new_str":to}).to_string();
        let mut context = ToolExecutionContext::new(id, &args, &self.db, &[]);
        let workspace = self
            .db
            .conversation_workspace(&self.step.conversation_id)
            .unwrap()
            .unwrap();
        context.workspace = Some(&workspace);
        context.conversation_id = Some(&self.step.conversation_id);
        context.turn_id = Some("turn");
        let receipt = registry.execute("edit_file", context).await.unwrap();
        assert!(!receipt.is_error, "{}", receipt.content);
        self.db
            .conn()
            .execute(
                "INSERT INTO messages(id,conversation_id,role,content,sort_order,tool_call_id)
            SELECT ?1,?2,'tool',?3,max(sort_order)+1,?4 FROM messages WHERE conversation_id=?2",
                params![new_id(), self.step.conversation_id, receipt.content, id],
            )
            .unwrap();
    }
}

#[tokio::test]
async fn real_edits_rewind_whole_batch_preserve_history_and_allow_an_earlier_rewind() {
    let f = Fixture::new();
    let db = &f.db;
    let chat = &f.step.conversation_id;
    let path = f.dir.path().join("file.txt");
    fs::write(&path, "zero").unwrap();
    round(db, chat, 1, &[("first", "edit_file")]);
    f.edit("first", "zero", "one").await;
    round(
        db,
        chat,
        3,
        &[("second", "edit_file"), ("parallel", "read_file")],
    );
    f.edit("second", "one", "two").await;
    round(db, chat, 5, &[("third", "edit_file")]);
    f.edit("third", "two", "three").await;
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert_eq!(preview.tools, ["edit_file", "read_file"]);
    assert_eq!(preview.files.len(), 1);
    assert!(preview.issues.is_empty(), "{:?}", preview.issues);
    assert_eq!(fs::read_to_string(&path).unwrap(), "three");
    let id = new_id();
    let branch = db
        .rewind_tool_step(&f.step, &preview.revision, &id, true)
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "one");
    assert_eq!(db.get_messages(chat).unwrap().len(), 7);
    let history = db.get_messages(&branch.id).unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[2].tool_call_id.as_deref(), Some("first"));
    assert_eq!(
        branch.project_id,
        db.get_conversation(chat).unwrap().project_id
    );
    assert_eq!(
        db.rewind_tool_step(&f.step, &preview.revision, &id, true)
            .unwrap()
            .id,
        id
    );
    let turns = db.get_conversation_turns(&branch.id).unwrap();
    let summaries = db
        .conversation_file_changes_for_turns(&branch.id, Some(&[turns[0].id.clone()]))
        .unwrap();
    assert_eq!(summaries[0].files.len(), 1);
    let kept = &summaries[0].files[0];
    assert_eq!(
        (
            kept.operation.as_str(),
            kept.additions,
            kept.deletions,
            kept.revision
        ),
        ("edit", Some(1), Some(1), 1)
    );
    let diff = db
        .turn_file_diff(&branch.id, &turns[0].id, &kept.absolute_path)
        .unwrap()
        .to_string();
    assert!(diff.contains("zero") && diff.contains("one"));
    assert!(!diff.contains("three"));
    let earlier = ToolStep {
        conversation_id: id,
        turn_id: turns[0].id.clone(),
        call_id: "first".into(),
    };
    let before = db.preview_tool_step(&earlier).unwrap();
    db.rewind_tool_step(&earlier, &before.revision, &new_id(), true)
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "zero");
}

#[tokio::test]
async fn later_manual_edits_block_disk_restore_and_chat_only_does_not_touch_them() {
    let f = Fixture::new();
    let db = &f.db;
    let chat = &f.step.conversation_id;
    let path = f.dir.path().join("file.txt");
    fs::write(&path, "old").unwrap();
    round(db, chat, 1, &[("second", "edit_file")]);
    f.edit("second", "old", "new").await;
    let preview = db.preview_tool_step(&f.step).unwrap();
    fs::write(&path, "my manual edit").unwrap();
    let id = new_id();
    assert!(db
        .rewind_tool_step(&f.step, &preview.revision, &id, true)
        .is_err());
    assert!(db.get_conversation(&id).is_err());
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert_eq!(preview.issues.len(), 1);
    db.rewind_tool_step(&f.step, &preview.revision, &id, false)
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "my manual edit");
}

#[tokio::test]
async fn old_messages_without_watermarks_use_call_receipts_and_reject_ambiguous_ids() {
    let f = Fixture::new();
    let db = &f.db;
    let chat = &f.step.conversation_id;
    let path = f.dir.path().join("file.txt");
    fs::write(&path, "zero").unwrap();
    round(db, chat, 1, &[("first", "edit_file")]);
    f.edit("first", "zero", "one").await;
    round(db, chat, 3, &[("second", "edit_file")]);
    f.edit("second", "one", "two").await;
    db.conn()
        .execute("DELETE FROM tool_step_boundaries", [])
        .unwrap();
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert!(preview.issues.is_empty());
    round(db, chat, 5, &[("second", "other")]);
    assert!(db.preview_tool_step(&f.step).is_err());
    assert!(db
        .rewind_tool_step(&f.step, &preview.revision, &new_id(), true)
        .is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "two");
}

#[test]
fn trace_only_branch_keeps_earlier_receipts_and_accepts_the_next_user_turn() {
    let f = Fixture::new();
    let db = &f.db;
    let trace = json!({"kind":"turnTrace","items":[
        {"kind":"tool","toolCall":{"callId":"previous","toolName":"read_file","status":"done","content":"prior result"}},
        {"kind":"tool","toolCall":{"callId":"second","toolName":"browse","status":"done","content":"future result"}},
        {"kind":"reply","text":"future answer"}]});
    db.conn()
        .execute(
            "UPDATE conversation_turns SET trace_json=?1 WHERE id='turn'",
            [trace.to_string()],
        )
        .unwrap();
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert!(preview.recorded_trace);
    let branch = db
        .rewind_tool_step(&f.step, &preview.revision, &new_id(), false)
        .unwrap();
    let history = db.get_messages(&branch.id).unwrap();
    assert_eq!(history.len(), 2);
    let replay = crate::conversation::conversation_message_llm_context_content(&history[1]);
    assert!(replay.contains("prior result"));
    assert!(!replay.contains("future"));
    assert!(history[1].content.is_empty());
    let mut next = history[0].clone();
    next.id = new_id();
    next.content = "Use the previous result differently".into();
    next.sort_order = 2;
    db.create_agent_turn_and_run(&next, "Continue", None, None, "rewind-followup")
        .unwrap();
    assert_eq!(
        db.get_messages(&branch.id).unwrap().last().unwrap().content,
        next.content
    );
    assert_eq!(db.get_messages(&f.step.conversation_id).unwrap().len(), 1);
}

#[test]
fn rewind_across_turns_removes_created_files_restores_deleted_bytes_and_validates_every_path_first()
{
    let f = Fixture::new();
    let db = &f.db;
    let chat = &f.step.conversation_id;
    round(db, chat, 1, &[("second", "read_file")]);
    let root = fs::canonicalize(f.dir.path()).unwrap();
    let added = root.join("added");
    let removed = root.join("deleted");
    fs::write(&added, "added by tool").unwrap();
    let hash = |data: &[u8]| blake3::hash(data).to_hex().to_string();
    db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES('later-user',?1,'user','Later',7)",[chat]).unwrap();
    db.conn().execute("INSERT INTO conversation_turns(id,conversation_id,user_message_id,status) VALUES('later-turn',?1,'later-user','completed')",[chat]).unwrap();
    db.conn().execute("INSERT INTO turn_file_change_events(conversation_id,turn_id,mutation_id,absolute_path,after_hash) VALUES(?1,'turn','creation',?2,?3)",
        params![chat,added.to_str(),hash(b"added by tool")]).unwrap();
    db.conn().execute("INSERT INTO turn_file_change_events(conversation_id,turn_id,mutation_id,absolute_path,before_hash,rewind_before) VALUES(?1,'later-turn','deletion',?2,?3,?4)",
        params![chat,removed.to_str(),hash(b"old\0bytes"),b"old\0bytes"]).unwrap();
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert_eq!(preview.files.len(), 2);
    assert!(preview.issues.is_empty());
    fs::write(&removed, "manual").unwrap();
    assert!(db
        .rewind_tool_step(&f.step, &preview.revision, &new_id(), true)
        .is_err());
    assert_eq!(fs::read(&added).unwrap(), b"added by tool");
    fs::remove_file(&removed).unwrap();
    db.rewind_tool_step(&f.step, &preview.revision, &new_id(), true)
        .unwrap();
    assert!(!added.exists());
    assert_eq!(fs::read(removed).unwrap(), b"old\0bytes");
}

#[cfg(unix)]
#[test]
fn rewind_restores_the_checkpointed_execute_and_access_bits_after_deletion() {
    use crate::file_checkpoint::CreateFileCheckpointInput;
    use crate::turn_file_changes::{FileChangeContent, FileChangeScope};
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let chat = &f.step.conversation_id;
    round(&f.db, chat, 1, &[("second", "delete")]);
    let path = fs::canonicalize(f.dir.path()).unwrap().join("start.sh");
    fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o751)).unwrap();
    let cp =
        f.db.create_file_checkpoint(CreateFileCheckpointInput {
            conversation_id: Some(chat),
            tool_call_id: "second",
            tool_name: "delete",
            operation: "delete",
            path: "start.sh",
            absolute_path: &path,
        })
        .unwrap();
    fs::remove_file(&path).unwrap();
    let ctx = crate::tools::ToolExecutionContext::new("second", "{}", &f.db, &[])
        .with_conversation_id(Some(chat))
        .with_turn_id(Some("turn"));
    FileChangeScope::from_context(&ctx)
        .unwrap()
        .record(
            &cp.id,
            path.to_str().unwrap(),
            "start.sh",
            FileChangeContent {
                hash: cp.hash_before.as_deref(),
                bytes: Some(b"#!/bin/sh\nexit 0\n"),
            },
            FileChangeContent {
                hash: None,
                bytes: None,
            },
        )
        .unwrap();
    let preview = f.db.preview_tool_step(&f.step).unwrap();
    assert!(preview.issues.is_empty());
    f.db.rewind_tool_step(&f.step, &preview.revision, &new_id(), true)
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o751
    );
    assert_eq!(fs::read(path).unwrap(), b"#!/bin/sh\nexit 0\n");
}

#[test]
fn a_busy_source_can_branch_chat_only_and_a_newer_message_invalidates_the_preview() {
    let f = Fixture::new();
    let db = &f.db;
    let chat = &f.step.conversation_id;
    round(db, chat, 1, &[("second", "read_file")]);
    db.conn().execute("INSERT INTO agent_task_runs(id,conversation_id,turn_id,user_message_id,status) VALUES ('busy',?1,'turn','turn-user','running')",[chat]).unwrap();
    let preview = db.preview_tool_step(&f.step).unwrap();
    assert!(!preview.issues.is_empty());
    assert!(db
        .rewind_tool_step(&f.step, &preview.revision, &new_id(), true)
        .is_err());
    db.rewind_tool_step(&f.step, &preview.revision, &new_id(), false)
        .unwrap();
    db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES('late',?1,'assistant','newer',2)",[chat]).unwrap();
    assert!(db
        .rewind_tool_step(&f.step, &preview.revision, &new_id(), false)
        .is_err());
}
