-- A run remains the single owner of the lifecycle. An interrupted run
-- cannot become done merely because the last model reply looked final.
ALTER TABLE control_resume_notes ADD COLUMN pending INTEGER NOT NULL DEFAULT 1;
ALTER TABLE control_resume_notes ADD COLUMN resumed INTEGER NOT NULL DEFAULT 0;
CREATE VIEW control_task_progress AS
SELECT r.id AS run_id, n.turn_id,n.conversation_id,n.resumed,
       CASE WHEN r.status='queued' THEN 'queued'
            WHEN r.finished_at IS NULL AND r.status IN ('running','waiting_approval') THEN 'active'
            WHEN r.finished_at IS NOT NULL AND r.status='completed' AND n.pending=0 THEN 'done'
            ELSE 'paused' END AS state
FROM control_resume_notes n JOIN agent_task_runs r ON r.turn_id=n.turn_id AND r.conversation_id=n.conversation_id;
