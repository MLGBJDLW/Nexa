-- Private controls are never a history search source. Keep their payload
-- (including ciphertext and pre-upgrade plaintext) out of the shared FTS.
DROP TRIGGER IF EXISTS messages_fts_ai;
DROP TRIGGER IF EXISTS messages_fts_au;
CREATE TRIGGER messages_fts_ai AFTER INSERT ON messages BEGIN
    DELETE FROM fts_messages WHERE message_id=NEW.id;
    INSERT INTO fts_messages(content,conversation_id,message_id,role)
        SELECT nexa_chat_terms_v1(content),conversation_id,id,role FROM messages WHERE id=NEW.id
          AND conversation_id NOT GLOB 'fast-control-*'
          AND role IN ('user','assistant') AND content!='';
END;
CREATE TRIGGER messages_fts_au AFTER UPDATE OF content,conversation_id ON messages BEGIN
    DELETE FROM fts_messages WHERE message_id=NEW.id;
    INSERT INTO fts_messages(content,conversation_id,message_id,role)
        SELECT nexa_chat_terms_v1(content),conversation_id,id,role FROM messages WHERE id=NEW.id
          AND conversation_id NOT GLOB 'fast-control-*'
          AND role IN ('user','assistant') AND content!='';
END;
DELETE FROM fts_messages WHERE conversation_id GLOB 'fast-control-*';
