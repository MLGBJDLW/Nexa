-- Editing and resending a user message reuses its ID. A changed message is
-- fresh evidence even when a reviewer already handled the earlier version.
ALTER TABLE messages ADD COLUMN dream_content_revision INTEGER NOT NULL DEFAULT 0;
-- NULL is unexamined, an empty string is ordinary chat, and a nonempty value
-- is the memory kind determined by the planner for this revision.
ALTER TABLE messages ADD COLUMN dream_memory_kind TEXT;
CREATE TRIGGER dream_user_message_changed AFTER UPDATE OF content ON messages
WHEN NEW.role = 'user' AND NEW.content IS NOT OLD.content
BEGIN
    UPDATE messages SET dream_content_revision = OLD.dream_content_revision + 1, dream_memory_kind = NULL WHERE id = NEW.id;
END;
CREATE INDEX idx_dream_message_scan ON messages(created_at DESC, id, conversation_id)
WHERE role = 'user' AND (dream_memory_kind IS NULL OR dream_memory_kind <> '');

-- A reviewer can edit both a suggestion and its evidence. Pin its initial
-- identity on the first edit so later runs still recognize the source.
ALTER TABLE dream_artifacts ADD COLUMN pinned_origin_key TEXT;
ALTER TABLE dream_artifacts ADD COLUMN origin_key TEXT GENERATED ALWAYS AS (
    coalesce(
        pinned_origin_key,
        CASE WHEN json_valid(evidence_json) THEN
            CASE evidence_json ->> '$[0].kind'
                WHEN 'conversation_excerpt' THEN
                    CASE WHEN kind = 'project_memory_candidate' AND json_type(evidence_json, '$[0].messageId') = 'text'
                        THEN json_array('conversation', coalesce(evidence_json ->> '$[0].projectId',
                                            CASE WHEN json_valid(payload_json) THEN payload_json ->> 'projectId' END),
                                        evidence_json ->> '$[0].messageId',
                                        coalesce(evidence_json ->> '$[0].messageRevision', 0)) END
                WHEN 'health_check' THEN
                    CASE WHEN json_type(evidence_json, '$[0].healthCheckId') = 'text'
                        THEN json_array('health_check', evidence_json ->> '$[0].healthCheckId') END
                WHEN 'query_pattern' THEN
                    CASE WHEN json_type(evidence_json, '$[0].topic') = 'text'
                        THEN json_array('query_logs', lower(evidence_json ->> '$[0].topic')) END
            END
        END,
        CASE WHEN json_valid(payload_json) THEN
            CASE payload_json ->> 'source'
                WHEN 'conversation' THEN
                    CASE WHEN kind = 'project_memory_candidate' AND json_type(payload_json, '$.messageId') = 'text'
                        THEN json_array('conversation', payload_json ->> 'projectId', payload_json ->> 'messageId',
                                        coalesce(payload_json ->> 'messageRevision', 0)) END
                WHEN 'health_check' THEN
                    CASE WHEN json_type(payload_json, '$.healthCheckId') = 'text'
                        THEN json_array('health_check', payload_json ->> 'healthCheckId') END
                WHEN 'query_logs' THEN
                    CASE WHEN json_type(payload_json, '$.topic') = 'text'
                        THEN json_array('query_logs', lower(payload_json ->> 'topic')) END
                WHEN 'document_cooccurrence' THEN
                    CASE WHEN json_type(payload_json, '$.evidenceDocId') = 'text'
                              AND json_type(payload_json, '$.sourceEntityId') = 'text'
                              AND json_type(payload_json, '$.targetEntityId') = 'text'
                        THEN json_array('document_cooccurrence', payload_json ->> 'evidenceDocId',
                                        payload_json ->> 'sourceEntityId', payload_json ->> 'targetEntityId') END
                WHEN 'entity_name_match' THEN
                    CASE WHEN json_type(payload_json, '$.canonicalEntityId') = 'text'
                              AND json_type(payload_json, '$.duplicateEntityId') = 'text'
                        THEN json_array('entity_name_match',
                                        min(payload_json ->> 'canonicalEntityId', payload_json ->> 'duplicateEntityId'),
                                        max(payload_json ->> 'canonicalEntityId', payload_json ->> 'duplicateEntityId')) END
            END
        END,
        json_array('payload', payload_json)
    )
) VIRTUAL;

-- Keep every historical review and application receipt. The first row for an
-- origin suppresses future proposals; earlier versions could produce several.
WITH ranked AS MATERIALIZED (
    SELECT rowid AS artifact_row, row_number() OVER (PARTITION BY kind, origin_key ORDER BY rowid) AS ordinal
    FROM dream_artifacts
)
UPDATE dream_artifacts SET pinned_origin_key = json_array('legacy', rowid)
WHERE rowid IN (SELECT artifact_row FROM ranked WHERE ordinal > 1);

CREATE UNIQUE INDEX idx_dream_artifact_origin ON dream_artifacts(kind, origin_key);
CREATE INDEX idx_dream_entity_name ON entities(entity_type, lower(trim(name)), id);
