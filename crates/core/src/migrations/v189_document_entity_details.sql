-- The same entity can have different local names, roles and descriptions
-- across documents. Older mentions have no evidence for these fields.
ALTER TABLE document_entities ADD COLUMN entity_subtype TEXT NOT NULL DEFAULT '';
ALTER TABLE document_entities ADD COLUMN scoped_aliases_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE document_entities ADD COLUMN scoped_description TEXT NOT NULL DEFAULT '';
CREATE INDEX IF NOT EXISTS idx_document_entities_entity_document
    ON document_entities(entity_id, document_id);
CREATE INDEX IF NOT EXISTS idx_entity_link_support_document ON entity_link_support(document_id, revision);

-- Revision changes remove the mention even when the document still exists.
-- Do not let first_seen_doc recreate the withdrawn association.
CREATE TRIGGER detach_first_entity_document AFTER DELETE ON document_entities BEGIN
    UPDATE entities SET first_seen_doc = (
        SELECT document_id FROM document_entities
        WHERE entity_id = OLD.entity_id ORDER BY document_id LIMIT 1
    ) WHERE id = OLD.entity_id AND first_seen_doc = OLD.document_id;
END;

CREATE TRIGGER attach_first_entity_document AFTER INSERT ON document_entities BEGIN
    UPDATE entities SET first_seen_doc = NEW.document_id
    WHERE id = NEW.entity_id AND first_seen_doc IS NULL;
END;
