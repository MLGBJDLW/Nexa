-- A continuation has its own run and grants. It shares only the original
-- turn's notebook. Check the projected ID against the sealed note on use.
ALTER TABLE control_resume_notes ADD COLUMN task_id TEXT;
ALTER TABLE control_resume_notes ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;
UPDATE control_resume_notes SET task_id=turn_id;
CREATE INDEX control_task_owner ON control_resume_notes(conversation_id,task_id);

DROP VIEW control_task_progress;
CREATE VIEW control_task_progress AS
SELECT r.id AS run_id,n.turn_id,n.conversation_id,n.resumed,n.task_id,
       CASE WHEN n.paused=1 THEN 'paused'
            WHEN r.status='queued' THEN 'queued'
            WHEN r.finished_at IS NULL AND r.status IN ('running','waiting_approval') THEN 'active'
            WHEN r.finished_at IS NOT NULL AND r.status='completed' AND n.pending=0 THEN 'done'
            ELSE 'paused' END AS state
FROM control_resume_notes n JOIN agent_task_runs r ON r.turn_id=n.turn_id AND r.conversation_id=n.conversation_id;
