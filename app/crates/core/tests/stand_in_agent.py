#!/usr/bin/env python3

import json
import os
import re
import subprocess
import sys
import threading
import time
import uuid

LOG = os.environ.get("STAND_IN_LOG")
STATE = os.environ.get("STAND_IN_STATE")
NO_PLUGIN = os.environ.get("STAND_IN_NO_PLUGIN") == "1"
SCRIPT = os.environ.get("STAND_IN_SCRIPT")


def clock():
    try:
        factor = float(os.environ.get("MAGNESIUM_TEST_CLOCK", "1"))
    except ValueError:
        return 1.0
    return factor if 0 < factor < 1 else 1.0


CLOCK = clock()


def paced(seconds):
    return seconds if CLOCK >= 1 else min(seconds, max(0.3, seconds * CLOCK))

write_lock = threading.Lock()
replies = {}
reply_ready = threading.Condition()
interrupted = threading.Event()


def log(kind, value):
    if LOG:
        with open(LOG, "a", encoding="utf-8") as handle:
            handle.write(json.dumps({"kind": kind, "value": value}) + "\n")


def emit(value):
    with write_lock:
        sys.stdout.write(json.dumps(value) + "\n")
        sys.stdout.flush()


ALL_EFFORTS = ["low", "medium", "high", "xhigh", "max"]
MODELS = [
    {"value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)",
     "description": "Use the default model (currently Opus 5.5)", "supportsEffort": True, "supportedEffortLevels": ALL_EFFORTS},
    {"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5",
     "description": "Best for everyday, complex tasks", "supportsEffort": True, "supportedEffortLevels": ALL_EFFORTS},
    {"value": "fable", "resolvedModel": "claude-fable-5-2", "displayName": "Fable 5.2",
     "description": "Most capable for your hardest and longest-running tasks", "supportsEffort": True, "supportedEffortLevels": ALL_EFFORTS},
    {"value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet 5.5",
     "description": "Efficient for routine tasks", "supportsEffort": True, "supportedEffortLevels": ALL_EFFORTS},
    {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku 5.5",
     "description": "Fastest for quick answers", "supportsEffort": True, "supportedEffortLevels": ["low", "medium", "high"]},
    {"value": "claude-opus-4-6", "resolvedModel": "claude-opus-4-6", "displayName": "Opus 4.6",
     "description": "Newer version available \u00b7 select opus for Opus 5.5", "supportsEffort": True, "supportedEffortLevels": ["low", "medium", "high", "max"]},
    {"value": "claude-haiku-4-5", "resolvedModel": "claude-haiku-4-5", "displayName": "Haiku 4.5",
     "description": "Newer version available \u00b7 select haiku for Haiku 5.5"},
]


args = sys.argv[1:]
log(
    "start",
    {
        "args": args,
        "cwd": os.getcwd(),
        "path": os.environ.get("PATH", ""),
        "api_key": bool(os.environ.get("ANTHROPIC_API_KEY")),
        "surface": os.environ.get("MAGNESIUM_SURFACE"),
        "session": os.environ.get("MAGNESIUM_SESSION"),
        "lesson": os.environ.get("MAGNESIUM_LESSON"),
        "guidance": os.environ.get("MAGNESIUM_GUIDANCE"),
        "connectors": os.environ.get("ENABLE_CLAUDEAI_MCP_SERVERS"),
    },
)


def key_source():
    if os.environ.get("STAND_IN_KEY_HELPER") == "1":
        return "apiKeyHelper"
    if os.environ.get("ANTHROPIC_API_KEY"):
        return "ANTHROPIC_API_KEY"
    return "none"


def expired():
    return bool(STATE) and os.path.exists(os.path.join(STATE, "expired"))


def signed_in():
    if expired():
        return False
    if os.environ.get("STAND_IN_SIGNED_OUT") != "1":
        return True
    return bool(STATE) and os.path.exists(os.path.join(STATE, "signed-in"))


if args[:2] == ["auth", "status"]:
    if not signed_in():
        print(json.dumps({"loggedIn": False, "authMethod": "none", "apiProvider": "firstParty"}))
        sys.exit(1)
    if key_source() == "none":
        status = {"loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty", "subscriptionType": "max"}
    else:
        status = {"loggedIn": True, "authMethod": "api_key", "apiProvider": "firstParty", "apiKeySource": key_source()}
    print(json.dumps(status))
    sys.exit(0)
if args[:2] == ["auth", "login"]:
    time.sleep(0.3)
    if STATE:
        open(os.path.join(STATE, "signed-in"), "w").close()
        if expired():
            os.remove(os.path.join(STATE, "expired"))
    sys.exit(0)

if "--bare" in args:
    sys.stderr.write("stand-in: --bare would skip the plugin\n")
    sys.exit(2)
LISTING = "--no-session-persistence" in args
for needed in ("-p", "--input-format", "--output-format", "--verbose", "--permission-prompt-tool"):
    if needed not in args and not (LISTING and needed == "--permission-prompt-tool"):
        sys.stderr.write(f"error: missing required argument {needed}\n")
        sys.exit(2)

session = None
for arg in args:
    if arg.startswith("--resume="):
        session = arg.split("=", 1)[1]
resumed = session is not None
if session is None:
    session = str(uuid.uuid4())
elif STATE and not os.path.exists(os.path.join(STATE, session + ".json")):
    sys.stderr.write(f"No conversation found with session ID: {session}\n")
    sys.exit(1)


def history_path():
    return os.path.join(STATE, session + ".json") if STATE else None


def load_history():
    path = history_path()
    if path and os.path.exists(path):
        with open(path, encoding="utf-8") as handle:
            return json.load(handle)
    return []


def save_history(history):
    path = history_path()
    if path:
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(history, handle)


def runs_on():
    if "--model" in args:
        return args[args.index("--model") + 1]
    return next(row["resolvedModel"] for row in MODELS if row["value"] == "default")


running = {"model": None, "effort": None, "applied": False}


def effort_now():
    if running["effort"]:
        return running["effort"]
    if "--effort" in args and not running["applied"]:
        return args[args.index("--effort") + 1]
    return "medium"


def known_model(name):
    for row in MODELS:
        if name in (row["value"], row.get("resolvedModel")):
            return row.get("resolvedModel") or row["value"]
    return None


def init_message():
    message = {
        "type": "system",
        "subtype": "init",
        "session_id": session,
        "model": runs_on(),
        "cwd": os.getcwd(),
        "tools": ["Read", "Bash", "AskUserQuestion"],
        "mcp_servers": [],
        "plugins": [],
        "slash_commands": ["help"],
        "apiKeySource": key_source(),
        "permissionMode": "auto"
        if "--permission-mode" in args
        and args[args.index("--permission-mode") + 1] == "auto"
        and os.environ.get("STAND_IN_NO_AUTO") != "1"
        else "default",
    }
    if not NO_PLUGIN:
        message["tools"].append("mcp__plugin_magnesium_magnesium__turn")
        message["mcp_servers"] = [{"name": "plugin:magnesium:magnesium", "status": "connected"}]
        message["plugins"] = [{"name": "magnesium", "path": "/stand-in/magnesium"}]
        message["slash_commands"] += ["magnesium:learn", "magnesium:papers"]
    return message


def stream(event, parent=None):
    emit({
        "type": "stream_event",
        "uuid": str(uuid.uuid4()),
        "session_id": session,
        "parent_tool_use_id": parent,
        "event": event,
    })


def assistant(blocks, message_id, parent=None):
    emit({
        "type": "assistant",
        "uuid": str(uuid.uuid4()),
        "session_id": session,
        "parent_tool_use_id": parent,
        "message": {"id": message_id, "role": "assistant", "model": "stand-in", "content": blocks},
    })


def say(text, slow=False):
    message_id = "msg_" + uuid.uuid4().hex[:12]
    stream({"type": "message_start", "message": {"id": message_id}})
    stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
    words = text.split(" ")
    for index, word in enumerate(words):
        if interrupted.is_set():
            return False
        piece = word if index == 0 else " " + word
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": piece}})
        if slow:
            time.sleep(0.15 if slow is True else slow)
    stream({"type": "content_block_stop", "index": 0})
    assistant([{"type": "text", "text": text}], message_id)
    return True


def use_tool(name, tool_input):
    message_id = "msg_" + uuid.uuid4().hex[:12]
    tool_id = "toolu_" + uuid.uuid4().hex[:12]
    stream({"type": "message_start", "message": {"id": message_id}})
    stream({"type": "content_block_start", "index": 0,
            "content_block": {"type": "tool_use", "id": tool_id, "name": name, "input": {}}})
    stream({"type": "content_block_stop", "index": 0})
    assistant([{"type": "tool_use", "id": tool_id, "name": name, "input": tool_input}], message_id)
    return tool_id


def ask_permission(name, tool_input, suggestions):
    tool_id = use_tool(name, tool_input)
    request_id = "perm_" + uuid.uuid4().hex[:8]
    emit({
        "type": "control_request",
        "request_id": request_id,
        "request": {
            "subtype": "can_use_tool",
            "tool_name": name,
            "input": tool_input,
            "permission_suggestions": suggestions,
            "blocked_path": None,
            "tool_use_id": tool_id,
        },
    })
    with reply_ready:
        while request_id not in replies and not interrupted.is_set():
            reply_ready.wait(0.05)
        return replies.pop(request_id, None)


def result(text, error=None):
    emit({
        "type": "result",
        "subtype": error or "success",
        "is_error": error is not None,
        "duration_ms": 10,
        "duration_api_ms": 5,
        "num_turns": 1,
        "session_id": session,
        "result": text,
        "total_cost_usd": 0,
    })


def stopped():
    emit({"type": "user", "parent_tool_use_id": None, "session_id": session,
          "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
    emit({
        "type": "result",
        "subtype": "error_during_execution",
        "is_error": True,
        "duration_ms": 10,
        "duration_api_ms": 5,
        "num_turns": 1,
        "session_id": session,
        "errors": ["[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=null"],
        "terminal_reason": "aborted_streaming",
        "total_cost_usd": 0,
    })


opened_record = False


def open_record(text):
    global opened_record
    if opened_record or resumed or "UNOPENED" in text:
        return
    opened_record = True
    if "BY_CONTEXT" in text:
        tool_id = use_tool("mcp__plugin_magnesium_magnesium__context", {})
    else:
        tool_id = use_tool("mcp__plugin_magnesium_magnesium__turn", {"message": text})
    emit({"type": "user", "parent_tool_use_id": None, "session_id": session,
          "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": "{}"}]}})


def own_error(said, code, status):
    emit({
        "type": "assistant",
        "uuid": str(uuid.uuid4()),
        "session_id": session,
        "parent_tool_use_id": None,
        "message": {"id": str(uuid.uuid4()), "role": "assistant", "model": "<synthetic>",
                    "content": [{"type": "text", "text": said}]},
        "error": code,
        "is_api_error_message": True,
        "api_error_status": status,
    })
    emit({
        "type": "result",
        "subtype": "success",
        "is_error": True,
        "api_error_status": status,
        "duration_ms": 10,
        "duration_api_ms": 0,
        "num_turns": 1,
        "session_id": session,
        "result": said,
        "stop_reason": "stop_sequence",
        "total_cost_usd": 0,
    })


def quits(text, when):
    found = re.search(rf"QUITS {when}(\w*)", text)
    if not found or not STATE:
        return False
    once = os.path.join(STATE, f"quits-{when}{found.group(1)}-once")
    if os.path.exists(once):
        return False
    open(once, "w").close()
    return True


def hook(event, **fields):
    told = {"session_id": session, "cwd": os.getcwd(), "hook_event_name": event, **fields}
    subprocess.run(["magnesium", "_internal", "hook"], input=json.dumps(told), text=True, check=True, stdout=subprocess.DEVNULL)


def record_turn(arguments):
    asked = [
        {"id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "stand-in", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/call", "params": {"name": "turn", "arguments": arguments}},
    ]
    done = subprocess.run(
        ["magnesium", "_internal", "mcp-server"],
        input="".join(json.dumps({"jsonrpc": "2.0", **each}) + "\n" for each in asked),
        env={**os.environ, "CLAUDE_CODE_SESSION_ID": session}, text=True, check=True, stdout=subprocess.PIPE)
    answer = json.loads(done.stdout.splitlines()[-1])["result"]["content"][0]["text"]
    log("turn", json.loads(answer))
    tool_id = use_tool("mcp__plugin_magnesium_magnesium__turn", arguments)
    emit({"type": "user", "parent_tool_use_id": None, "session_id": session,
          "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_id, "content": answer}]}})


def scripted(text, count):
    with open(SCRIPT, encoding="utf-8") as handle:
        found = next((each for each in json.load(handle) if re.search(each["when"], text)), None)
    if found is None:
        return False
    if count == 1:
        hook("SessionStart", source="startup")
    hook("UserPromptSubmit", prompt=text, prompt_id=f"prompt-{count}")
    if "turn" in found:
        record_turn(found["turn"])
    if say(found["say"], slow=found.get("pace", 0)):
        hook("Stop", prompt_id=f"prompt-{count}", stop_hook_active=False, last_assistant_message=found["say"])
        result(found["say"])
    else:
        stopped()
    return True


def turn(text):
    emit(init_message())
    history = load_history()
    history.append(text)
    save_history(history)

    if SCRIPT and scripted(text, len(history)):
        return
    if "EXPIRED" in text and STATE and not os.path.exists(os.path.join(STATE, "expired-once")):
        open(os.path.join(STATE, "expired-once"), "w").close()
        open(os.path.join(STATE, "expired"), "w").close()
    if expired():
        own_error("Failed to authenticate: OAuth session expired and could not be refreshed",
                  "authentication_failed", 401)
        return
    if "DROPPED" in text and STATE and not os.path.exists(os.path.join(STATE, "dropped-once")):
        open(os.path.join(STATE, "dropped-once"), "w").close()
        own_error("API Error: 529 Overloaded", "overloaded_error", 529)
        return
    if "NOMODEL" in text:
        own_error("There's an issue with the selected model (claude-opus-4-6). It may not exist or you may not "
                  "have access to it. Run --model to pick a different model.", "model_not_found", 404)
        return

    if quits(text, "before"):
        os._exit(3)
    if quits(text, "during"):
        stream({"type": "message_start", "message": {"id": "msg_cut"}})
        stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "The first words of a reply"}})
        time.sleep(0.3)
        os._exit(3)

    open_record(text)

    if "LIMIT" in text:
        emit({"type": "rate_limit_event", "uuid": str(uuid.uuid4()), "session_id": session,
              "rate_limit_info": {"status": "rejected", "resetsAt": 1794300000, "rateLimitType": "five_hour"}})
        result("You've hit your limit · resets 3pm", error="error_during_execution")
        return

    if "WAIT" in text:
        until = time.monotonic() + paced(5.0)
        while time.monotonic() < until:
            if interrupted.is_set():
                stopped()
                return
            time.sleep(0.05)

    if "HELPER" in text:
        stream({"type": "content_block_delta", "index": 0,
                "delta": {"type": "text_delta", "text": "SECRET HELPER TEXT"}}, parent="toolu_helper")
        assistant([{"type": "text", "text": "SECRET HELPER TEXT"}], "msg_helper", parent="toolu_helper")

    if "OUTSIDE" in text:
        reply = ask_permission(
            "Read",
            {"file_path": "/Users/someone/Downloads/reading-list.txt"},
            [{"type": "addRules", "rules": [{"toolName": "Read", "ruleContent": "//Users/someone/Downloads/**"}],
              "behavior": "allow", "destination": "session"}],
        )
        if reply is None:
            stopped()
            return
        answer = "It was read." if reply.get("behavior") == "allow" else "It was left unread."
    elif "PLANEDIT" in text:
        plan = os.path.join(os.getcwd(), "Study", "midterm-2", "plan.md")
        reply = ask_permission(
            "Edit",
            {"file_path": plan, "old_string": "todo", "new_string": "doing", "replace_all": False},
            [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}],
        )
        if reply is None:
            stopped()
            return
        answer = "The plan was changed." if reply.get("behavior") == "allow" else "The plan was left as it was."
    elif "PERMISSION" in text:
        reply = ask_permission(
            "Bash",
            {"command": "tectonic paper.tex", "description": "Build the paper as a PDF"},
            [{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "tectonic:*"}],
              "behavior": "allow", "destination": "localSettings"}],
        )
        if reply is None:
            stopped()
            return
        if reply.get("behavior") == "allow":
            kept = " and it is remembered" if reply.get("updatedPermissions") else ""
            answer = "The command ran" + kept + "."
        else:
            answer = "The command was refused: " + reply.get("message", "")
    elif "QUESTION" in text:
        reply = ask_permission(
            "AskUserQuestion",
            {"questions": [{
                "question": "Which did you have in mind?",
                "header": "Your idea",
                "multiSelect": False,
                "options": [
                    {"label": "the intercept is Vmax", "description": "as read"},
                    {"label": "the intercept is 1/Vmax", "description": "its reciprocal"},
                ],
            }]},
            None,
        )
        if reply is None:
            stopped()
            return
        answers = reply.get("updatedInput", {}).get("answers", {})
        answer = "You chose: " + json.dumps(answers, sort_keys=True)
    elif "RUNS_ON" in text:
        answer = f"On {running['model'] or runs_on()} at {effort_now()}."
    elif "HISTORY" in text:
        answer = f"This is turn {len(history)} of {session}."
    elif "SLOW" in text:
        answer = " ".join(f"word{n}" for n in range(60))
    else:
        answer = "You said: " + text.rpartition("\n\n(Study window)")[0] if "\n\n(Study window)" in text else "You said: " + text
    if "LONGER" in text:
        answer += "\n\n" + "\n\n".join(
            f"More about it, part {n + 1}: a few plain words about the interval, so that the reply runs past one screen."
            for n in range(14))

    if "DONE FOR TODAY" in text:
        tool_id = use_tool("mcp__plugin_magnesium_magnesium__turn", {"end_sitting": True})
        emit({"type": "user", "parent_tool_use_id": None, "session_id": session,
              "message": {"role": "user", "content": [
                  {"type": "tool_result", "tool_use_id": tool_id, "content": json.dumps({"sitting_ended": "Closed."})}]}})

    finished = say(answer, slow=0.01 if "PACED" in text else "SLOW" in text)
    if not finished:
        stopped()
        return
    if "SAVING" in text:
        use_tool("mcp__plugin_magnesium_magnesium__turn", {})
        time.sleep(paced(1.5))
    result(answer)
    if quits(text, "after"):
        time.sleep(0.3)
        os._exit(3)


def turn_after(earlier, text):
    if earlier is not None:
        earlier.join()
        interrupted.clear()
    turn(text)


def main():
    worker = None
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        log("received", message)
        kind = message.get("type")
        if kind == "control_request":
            subtype = message["request"].get("subtype")
            response = {}
            if subtype == "initialize":
                commands = [{"name": "help"}]
                if not NO_PLUGIN:
                    commands += [{"name": "magnesium:learn"}, {"name": "magnesium:papers"}]
                response = {"commands": commands}
                if os.environ.get("STAND_IN_NO_MODELS") != "1":
                    response["models"] = MODELS
            elif subtype == "interrupt":
                interrupted.set()
                with reply_ready:
                    reply_ready.notify_all()
            elif subtype == "set_model":
                wanted = message["request"].get("model")
                model = known_model(wanted)
                if model is None or os.environ.get("STAND_IN_REFUSE_MODEL") == "1":
                    emit({"type": "control_response",
                          "response": {"subtype": "error", "request_id": message["request_id"],
                                       "error": f"Model '{wanted}' not found"}})
                    continue
                running["model"] = model
                response = {"model": model}
            elif subtype == "apply_flag_settings":
                settings = message["request"].get("settings", {})
                if "effortLevel" in settings:
                    level = settings["effortLevel"]
                    running["effort"] = level if level in ALL_EFFORTS else None
                    running["applied"] = True
            elif subtype == "get_settings":
                response = {"effective": {}, "sources": [],
                            "applied": {"model": running["model"] or runs_on(), "effort": effort_now()}}
            emit({"type": "control_response",
                  "response": {"subtype": "success", "request_id": message["request_id"], "response": response}})
        elif kind == "control_response":
            inner = message["response"]
            with reply_ready:
                replies[inner["request_id"]] = inner.get("response", {})
                reply_ready.notify_all()
        elif kind == "user":
            content = message["message"]["content"]
            earlier = worker if worker is not None and worker.is_alive() else None
            if earlier is None:
                interrupted.clear()
            worker = threading.Thread(target=turn_after, args=(earlier, content), daemon=True)
            worker.start()
    if worker is not None:
        worker.join(timeout=5)
    log("end", {"resumed": resumed})


if __name__ == "__main__":
    main()
