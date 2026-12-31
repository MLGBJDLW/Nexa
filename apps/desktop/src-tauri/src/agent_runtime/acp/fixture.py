"""Local protocol peer. No credentials, external agents or network required."""
import json
import sys
import time
import subprocess
import os

mode = sys.argv[1]
session = "会话-Δ"
if mode == "tree":
    receipts = sys.argv[2] + ".jsonl"
    fresh_retry = os.path.exists(receipts)
    session += "-" + os.urandom(8).hex()
config = [{"id": "model-id", "category": "model", "type": "select", "name": "Model", "currentValue": "first", "options": [{"value": "first", "name": "First"}, {"value": "vendor/模型", "name": "Model"}]}]
if mode in ("opaque_effort", "opaque_record", "readable_low", "opaque_low"):
    config.append({"id":"custom-effort" if mode == "opaque_record" else "reasoning_effort","category":"thought_level","type":"select","name":"Reasoning","currentValue":"balanced","options":[{"value":value,"name":value} for value in ["eco","balanced","deep"]]})
if mode in ("readable_low", "opaque_low"):
    config[1].update(currentValue="high", options=[{"value":level,"name":level} for level in ["low","medium","high"]])
if mode == "opaque_effort":
    config[1]["options"].append({"value":"none","name":"Off"})
if mode == "opaque_record":
    config.append({"id":"effort","category":"model_config","type":"select","name":"Other configuration","currentValue":"default","options":[{"value":value,"name":value} for value in ["default","fast"]]})
if mode == "dependent":
    config = [
        {"id": "provider", "type": "select", "name": "Provider", "currentValue": "A", "options": [{"value": "A", "name": "A"}, {"value": "B", "name": "B"}]},
        {"id": "model", "category": "model", "type": "select", "name": "Model", "currentValue": "A1", "options": [{"value": "A1", "name": "A1"}]},
        {"id": "reasoning_effort", "type": "select", "name": "Reasoning", "currentValue": "low", "options": [{"value": "low", "name": "Low"}]},
    ]

def emit(value):
    # Deliberately split multibyte UTF-8 across writes.
    data = (json.dumps({"jsonrpc": "2.0", **value}, ensure_ascii=False) + "\n").encode()
    for offset in range(0, len(data), 7):
        sys.stdout.buffer.write(data[offset:offset + 7])
        sys.stdout.buffer.flush()

def reply(message, result):
    emit({"id": message["id"], "result": result})

def update(value):
    emit({"method": "session/update", "params": {"sessionId": session, "update": value}})

pending = None
prompt_count = 0
authenticated = False
last_token = None
closed = True
auth_methods = [
    {"id":"oauth","name":"Browser sign-in"},
    {"id":"terminal","name":"Terminal sign-in","type":"terminal","args":["--terminal-login"],"env":{"ACP_LOGIN":"1"}}
] if mode in ("auth_methods", "auth_revoked", "auth_disconnected", "auth_pending", "setup_error") else []
if mode in ("auth_revoked", "auth_disconnected", "auth_pending"):
    auth_methods.insert(1, {"id":"replacement","name":"Another account"})
if mode == "cursor_catalog":
    auth_methods = [{"id":"cursor_login","name":"Cursor"}]
if mode.startswith("options_"):
    config.append({"id":"depth","category":"thought_level","type":"select","currentValue":"low","options":[{"value":"low"},{"value":"high"}]})
    config.append({"id":"context","category":"model_config","type":"select","currentValue":"short","options":[{"value":"short"},{"value":"long"}]})
    if mode == "options_empty":
        config[0].update(currentValue="",options=[])
    if mode == "options_login":
        auth_methods = [{"id":"oauth","name":"Sign in"}]
for line in sys.stdin:
    message = json.loads(line)
    method = message.get("method")
    if (mode in ("record", "record_system") or mode.startswith("options_")) and method:
        with open(sys.argv[2], "a", encoding="utf-8") as log:
            # Never log the bridge token or endpoint.
            log.write(json.dumps({"method":method} if mode == "options_reuse" else message, ensure_ascii=False) + "\n")
    if method == "initialize":
        assert message["params"]["clientCapabilities"]["_meta"]["parameterizedModelPicker"]
        native_services = message["params"]["clientCapabilities"]["terminal"]
        assert isinstance(native_services, bool)
        assert message["params"]["clientCapabilities"]["fs"] == {"readTextFile": native_services, "writeTextFile": native_services}
        if mode == "discovery":
            assert native_services is False
        capabilities = {"promptCapabilities": {"image": False}}
        if mode == "record_system":
            capabilities["sessionCapabilities"] = {"systemPrompt": {}}
        if mode.startswith("options_"):
            capabilities["sessionCapabilities"] = {"options": {}}
        if mode == "options_reuse":
            capabilities["sessionCapabilities"]["close"] = {}
        reply(message, {"protocolVersion": 9 if mode == "bad_version" else 1, "agentCapabilities": capabilities, "authMethods": auth_methods, "_meta":{"steering":{"supported": mode in ("steer_live", "steer_race")}}})
    elif method == "session/options":
        assert mode.startswith("options_")
        assert list(message["params"]) == ["cwd"] and os.path.isabs(message["params"]["cwd"])
        if mode == "options_login" and not authenticated:
            emit({"id":message["id"], "error":{"code":-32000,"message":"Authentication required"}})
        else:
            reply(message, {"configOptions":config})
    elif method == "session/close":
        assert mode == "options_reuse" and not closed and message["params"]["sessionId"] == session
        closed = True
        reply(message, {})
    elif method == "session/new":
        if mode == "options_reuse":
            assert closed
            closed = False
            session = os.urandom(8).hex()
            server = next(s for s in message["params"]["mcpServers"] if s["name"] == "nexa-host")
            bridge = {entry["name"]: entry["value"] for entry in server["env"]}
            assert bridge["NEXA_MCP_BRIDGE_TOKEN"] != last_token
            last_token = bridge["NEXA_MCP_BRIDGE_TOKEN"]
        if mode.startswith("options_"):
            if mode == "options_probe":
                emit({"id":message["id"], "error":{"code":-32000,"message":"Authentication required"}})
                continue
            for value in message["params"].get("configOptions", []):
                assert set(value) == {"configId","type","value"} and value["type"] == "id"
                if mode == "options_ignore":
                    continue
                entry = next(o for o in config if o["id"] == value["configId"])
                assert any(option["value"] == value["value"] for option in entry["options"])
                entry["currentValue"] = value["value"]
                if entry["id"] == "model-id":
                    config[1].update(currentValue="medium",options=[{"value":"medium"},{"value":"deep"}])
            reply(message, {"sessionId":session,"configOptions":config})
            continue
        if mode != "record_system":
            assert "systemPrompt" not in message["params"]
        if mode == "host_question":
            server = next(s for s in message["params"]["mcpServers"] if s["name"] == "nexa-host")
            bridge = {entry["name"]: entry["value"] for entry in server["env"]}
        if mode == "setup_error":
            emit({"id": message["id"], "error": {"code": -32603, "message": "No provider configured; complete native setup"}})
            continue
        if mode == "launch":
            with open(sys.argv[2], "w", encoding="utf-8") as log:
                json.dump({"argument":sys.argv[3],"environment":os.environ["NEXA_ACP_TEST"]}, log)
        if mode == "cwd":
            assert os.path.samefile(os.getcwd(), message["params"]["cwd"])
            with open(sys.argv[2], "w", encoding="utf-8") as log:
                json.dump({"processCwd": os.getcwd(), "sessionCwd": message["params"]["cwd"]}, log)
        if mode == "auth" or (mode in ("auth_methods", "auth_revoked", "auth_disconnected", "auth_pending") and not authenticated):
            emit({"id": message["id"], "error": {"code": -32000, "message": "credential-secret-must-not-escape"}})
        elif mode in ("implicit_thought", "legacy_thought"):
            result = {"sessionId": session, "configOptions": [{"id":"depth","category":"thought_level","type":"select","currentValue":"low","options":[{"value":"low"},{"value":"high"}]}]}
            if mode == "legacy_thought":
                result["models"] = {"currentModelId":"first","availableModels":[{"modelId":"first"},{"modelId":"other"}]}
            reply(message, result)
        elif mode == "legacy":
            reply(message, {"sessionId": session, "models": {"currentModelId": "first", "availableModels": [{"modelId": "first", "name": "First"}, {"modelId": "vendor/模型", "name": "Model"}]}})
        else:
            reply(message, {"sessionId": session, "configOptions": config})
    elif method == "cursor/list_available_models" and mode == "cursor_catalog":
        reply(message, {"models":[{"value":config[0]["options"][1]["value"],"configOptions":[{"id":"effort","type":"select","category":"thought_level","currentValue":"low","options":[{"value":"low"},{"value":"high"}]}]}]})
    elif method == "authenticate":
        selected = message["params"]["methodId"]
        if mode == "options_login":
            assert selected == "oauth"
            authenticated = True
            reply(message, {})
            continue
        if mode == "auth_pending":
            with open(sys.argv[2], "a", encoding="utf-8") as log:
                log.write(selected + "\n")
            reply(message, {})
            continue
        if mode == "auth_disconnected" and selected == "oauth":
            sys.exit(23)
        if mode == "auth_revoked" and selected == "oauth":
            emit({"id": message["id"], "error": {"code": -32000, "message": "credential-secret-must-not-escape"}})
            continue
        assert (mode == "auth_methods" and selected == "oauth") or (mode in ("auth_revoked", "auth_disconnected") and selected == "replacement"), "terminal methods must never reach authenticate"
        authenticated = True
        reply(message, {})
    elif method == "session/set_model":
        assert mode == "legacy" and message["params"]["modelId"] == "vendor/模型"
        reply(message, {})
    elif method == "session/set_config_option":
        if mode in ("opaque_effort", "opaque_record", "readable_low", "opaque_low") or mode.startswith("options_"):
            option = next(option for option in config if option["id"] == message["params"]["configId"])
            value = message["params"]["value"]
            assert any(choice["value"] == value for choice in option["options"])
            option["currentValue"] = value
            reply(message, {"configOptions":config})
            continue
        if mode == "dependent":
            ident, value = message["params"]["configId"], message["params"]["value"]
            option = next(option for option in config if option["id"] == ident)
            assert any(choice["value"] == value for choice in option["options"])
            option["currentValue"] = value
            if ident == "provider":
                assert value == "B"
                config[1].update(currentValue="B1", options=[{"value": name, "name": name} for name in ["B1", "B2"]])
            if ident == "model":
                assert value == "B2" and config[0]["currentValue"] == "B"
                config[2].update(currentValue="high", options=[{"value": "high", "name": "High"}, {"value":"default", "name":"Default"}])
            if ident == "reasoning_effort" and value == "default":
                option["currentValue"] = "high"
            reply(message, {"configOptions": config})
            continue
        if mode != "unconfirmed":
            config[0]["currentValue"] = message["params"]["value"]
        reply(message, {"configOptions": config})
    elif method == "_session/steering":
        assert message["params"]["_meta"]["steering"]["idleBehavior"] == "promptRequired"
        assert message["params"]["prompt"][0]["text"] == "corrected"
        if mode == "steer_race":
            reply(pending, {"stopReason":"end_turn"})
            reply(message, {"outcome":"promptRequired", "reason":"noRunningTurn"})
        else:
            assert mode == "steer_live"
            # The old prompt races the steering receipt. Neither a file
            # service nor a fresh approval can slip through in this window.
            for request_id, service in (("late-write", "fs/write_text_file"), ("late-terminal", "terminal/create"), ("late-permission", "session/request_permission")):
                emit({"id":request_id, "method":service, "params":{"sessionId":session}})
                rejected = json.loads(sys.stdin.readline())
                assert rejected["id"] == request_id
                if service == "session/request_permission":
                    assert rejected["result"]["outcome"]["outcome"] == "cancelled"
                else:
                    assert rejected["error"]["code"] == -32800
            reply(message, {"outcome":"injected"})
            update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":" corrected answer"}})
            reply(pending, {"stopReason":"end_turn","usage":{"inputTokens":2,"outputTokens":3,"totalTokens":5}})
    elif method == "session/prompt":
        if mode == "steer_review":
            text = message["params"]["prompt"][0]["text"]
            assert "Call read_test_nonce" in text and text.count("corrected") == 1
            update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"corrected answer"}})
            reply(message, {"stopReason":"end_turn"})
            continue
        if mode == "cursor_payment":
            update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"\n\nAdd a payment method to continue"}})
            reply(message, {"stopReason":"end_turn"})
            continue
        if mode.startswith("steer_"):
            pending = message
            prompt_count += 1
            time.sleep(0.01)
            if prompt_count == 1:
                if mode == "steer_baseline":
                    update({"sessionUpdate":"tool_call","toolCallId":"pending-read","title":"Long read","kind":"read","status":"in_progress"})
                update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"working"}})
            else:
                assert prompt_count == 2 and mode != "steer_live" and message["params"]["prompt"][0]["text"] == "corrected"
                update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"corrected answer"}})
                reply(pending, {"stopReason":"end_turn","usage":{"inputTokens":2,"outputTokens":3,"totalTokens":5}})
            continue
        if mode in ("host_question", "options_reuse"):
            from urllib.error import HTTPError
            from urllib.request import Request, urlopen
            def call(call_id, name, arguments):
                body = {"jsonrpc": "2.0", "id": call_id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}
                headers = {"Authorization": "Bearer " + bridge["NEXA_MCP_BRIDGE_TOKEN"], "Content-Type": "application/json"}
                try:
                    with urlopen(Request(bridge["NEXA_MCP_BRIDGE_URL"], json.dumps(body).encode(), headers), timeout=5) as response:
                        return json.load(response)
                except HTTPError:
                    return None
            if mode == "options_reuse":
                assert not closed and message["params"]["sessionId"] == session
                result = call(1, "read_test_nonce", {})["result"]
                assert not result["isError"]
                # The host appends a tool-budget notice after the nonce.
                # The simulated model returns only the requested first line.
                nonce = result["content"][0]["text"].splitlines()[0]
                update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":nonce}})
                reply(message, {"stopReason":"end_turn"})
                continue
            call(1, "request_user_input", {"questions": [{"id": "scope", "header": "Scope", "question": "Which scope?", "type": "single_choice", "options": [{"label": "App", "description": "Only this app"}, {"label": "Repo", "description": "Entire repository"}]}]})
            # A peer that treats every MCP error as repairable must not execute a
            # second effect or finish the turn while the host question is pending.
            call(2, "read_test_nonce", {})
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "stale final after question"}})
            reply(message, {"stopReason": "end_turn"})
            continue
        if mode in ("readable_low", "opaque_low"):
            assert config[1]["currentValue"] == "low", "the selected effort must not be raised to obtain summaries"
        if mode == "opaque_effort":
            assert config[1]["currentValue"] in ("none", "deep"), "opaque chat effort was lost before prompt"
        if mode == "opaque_record":
            assert config[2]["currentValue"] == "fast", "same-named non-thinking preference was lost"
            with open(sys.argv[2], "a", encoding="utf-8") as log:
                log.write(config[1]["currentValue"] + "\n")
        pending = message
        if mode == "tree":
            assert message["params"]["sessionId"] == session
            with open(receipts, "a", encoding="utf-8") as log:
                log.write(json.dumps({"session":session, "prompt":message["params"]["prompt"]}, ensure_ascii=False) + "\n")
            if fresh_retry:
                update({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Fresh answer ✓"}})
                reply(message, {"stopReason":"end_turn"})
                continue
            subprocess.Popen([sys.executable, "-c", "import time,pathlib,sys;time.sleep(1);pathlib.Path(sys.argv[1]).write_text('orphan')", sys.argv[2]], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "child started"}})
            continue
        if mode == "eof":
            sys.exit(0)
        if mode == "hang":
            continue
        if mode == "wrong_session":
            emit({"method": "session/update", "params": {"sessionId": "wrong", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "bad"}}}})
            continue
        if mode != "opaque_low":
            update({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "thinking-私密"}})
        update({"sessionUpdate": "tool_call", "toolCallId": "call-1", "title": "Native read", "kind": "read", "status": "pending"})
        emit({"id": "permission-1", "method": "session/request_permission", "params": {"sessionId": session, "toolCall": {"toolCallId": "call-1", "title": "Native read", "rawInput": {"path": "safe-fixture"}}, "options": [{"optionId": "permanent", "kind": "allow_always", "name": "Always"}, {"optionId": "once", "kind": "allow_once", "name": "Once"}, {"optionId": "deny", "kind": "reject_once", "name": "Deny"}]}})
    elif message.get("id") == "late-steering-permission":
        assert message["result"]["outcome"]["outcome"] == "cancelled"
        reply(pending, {"stopReason":"cancelled"})
    elif method == "session/cancel":
        if mode == "steer_baseline":
            emit({"id":"late-steering-permission", "method":"session/request_permission", "params":{"sessionId":session}})
            continue
        if pending:
            reply(pending, {"stopReason": "cancelled"})
        if mode == "tree":
            # Stay alive until our owner tears down the interrupted process.
            continue
        sys.exit(0)
    elif message.get("id") == "permission-1":
        selected = message["result"]["outcome"].get("optionId")
        assert selected != "permanent"
        if mode != "unfinished":
            update({"sessionUpdate": "tool_call_update", "toolCallId": "call-1", "status": "completed" if selected == "once" else "failed", "content": [{"type": "content", "content": {"type": "text", "text": "native receipt"}}]})
        update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "结果 ✓ 日本語 العربية"}})
        reply(pending, {"stopReason": "max_tokens" if mode == "partial" else "end_turn"})
