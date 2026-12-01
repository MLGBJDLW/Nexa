-- Classify the privacy-projected text before the snapshot is packed.
CASE WHEN snapshot.json IS NULL THEN NULL ELSE (
SELECT max(CASE WHEN json_extract(item.value, '$.kind') = 'thinking'
                       AND json_type(item.value, '$.text') = 'text'
                       AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                    THEN 1 ELSE 0 END)
         + 2 * max(CASE WHEN json_extract(item.value, '$.kind') = 'reply'
                           AND json_type(item.value, '$.text') = 'text'
                           AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                        THEN 1 ELSE 0 END)
    FROM json_each(CASE WHEN json_valid(snapshot.json) THEN
        CASE WHEN json_extract(snapshot.json, '$.kind') = 'turnTrace'
                   AND json_type(snapshot.json, '$.items') = 'array'
             THEN snapshot.json ELSE '{"items":[]}' END
        ELSE '{"items":[]}' END, '$.items') item
    WHERE CASE WHEN item.type = 'object' THEN
        CASE json_extract(item.value, '$.kind')
            WHEN 'thinking' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'reply' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'status' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'tool' THEN CASE
                WHEN json_type(item.value, '$.toolCall') = 'object' THEN
                    json_type(item.value, '$.toolCall.callId') = 'text'
                    AND json_type(item.value, '$.toolCall.toolName') = 'text'
                WHEN json_type(item.value, '$.tool_call') = 'object' THEN
                    json_type(item.value, '$.tool_call.callId') = 'text'
                    AND json_type(item.value, '$.tool_call.toolName') = 'text'
                ELSE 0 END
            WHEN 'skillSelection' THEN EXISTS (
                SELECT 1 FROM json_each(CASE
                    WHEN json_type(item.value, '$.skills') = 'array'
                    THEN json_extract(item.value, '$.skills') ELSE '[]' END) skill
                WHERE CASE WHEN skill.type = 'object' THEN
                    (json_type(skill.value, '$.id') = 'text'
                     AND trim(json_extract(skill.value, '$.id'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.name') = 'text'
                        AND trim(json_extract(skill.value, '$.name'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.displayName') = 'text'
                        AND trim(json_extract(skill.value, '$.displayName'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                ELSE 0 END
            )
            ELSE 0 END
        ELSE 0 END
) END
