#!/usr/bin/env python3

import json
import os
import re
import subprocess
import sys
import threading
import time
import uuid

LOG = os.environ["STAND_IN_LOG"]
STATE = os.environ["STAND_IN_STATE"]
SCRIPT = os.environ.get("STAND_IN_SCRIPT")
OBJECTS = os.environ.get("STAND_IN_OBJECTS")
OWN = "mcp__plugin_magnesium_magnesium__"
GO_ON = "<study-window>Go on.</study-window>"
NOTICE = "<task-notification>"
EFFORTS = ["low", "medium", "high", "xhigh", "max"]
MODELS = [
    {"value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default (recommended)",
     "description": "Use the default model (currently Opus 5.5)", "supportsEffort": True, "supportedEffortLevels": EFFORTS},
    {"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5",
     "description": "Best for everyday, complex tasks", "supportsEffort": True, "supportedEffortLevels": EFFORTS},
    {"value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "Sonnet 5.5",
     "description": "Efficient for routine tasks", "supportsEffort": True, "supportedEffortLevels": EFFORTS},
    {"value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku 5.5",
     "description": "Fastest for quick answers", "supportsEffort": True, "supportedEffortLevels": ["low", "medium", "high"]},
]

args = sys.argv[1:]
write_lock = threading.Lock()
replies = {}
reply_ready = threading.Condition()
interrupted = threading.Event()
after_tools = []
paused = []
waiting = []
folded = []


def log(kind, value):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(json.dumps({"kind": kind, "value": value}) + "\n")


def emit(value):
    with write_lock:
        sys.stdout.write(json.dumps(value) + "\n")
        sys.stdout.flush()


def fate(told, state):
    if "uuid" in told:
        emit({"type": "command_lifecycle", "command_uuid": told["uuid"], "state": state})


def take_up(told):
    waiting.remove(told)
    fate(told, "started")
    return told["message"]["content"]


def option(flag, otherwise=None):
    return args[args.index(flag) + 1] if flag in args else otherwise


def once(name):
    path = os.path.join(STATE, name + "-once")
    if os.path.exists(path):
        return False
    open(path, "w").close()
    return True


signed_out = os.path.join(STATE, "signed-out")
key_source = os.environ.get("STAND_IN_KEY_SOURCE") or ("ANTHROPIC_API_KEY" if os.environ.get("ANTHROPIC_API_KEY") else "none")
log("start", {
    "args": args,
    "api_key": "ANTHROPIC_API_KEY" in os.environ,
    **{name: os.environ.get(name) for name in (
        "MAGNESIUM_SURFACE", "MAGNESIUM_SESSION", "MAGNESIUM_LESSON", "MAGNESIUM_GUIDANCE", "ENABLE_CLAUDEAI_MCP_SERVERS")},
})

if args[:2] == ["auth", "status"]:
    if os.path.exists(signed_out):
        print(json.dumps({"loggedIn": False, "authMethod": "none", "apiProvider": "firstParty"}))
        sys.exit(1)
    paid = {"authMethod": "claude.ai", "subscriptionType": "max"} if key_source == "none" else {"authMethod": "api_key", "apiKeySource": key_source}
    print(json.dumps({"loggedIn": True, "apiProvider": "firstParty", **paid}))
    sys.exit(0)
if args[:2] == ["auth", "login"]:
    os.remove(signed_out)
    sys.exit(0)
if "--agent" in args:
    sys.stdin.readline()
    while os.environ.get("STAND_IN_PLANNER_WAITS") and not os.path.exists(os.path.join(STATE, "planner-goes")):
        time.sleep(0.05)
    emit({"type": "result", "subtype": "success", "is_error": False, "result": "Plan built."})
    sys.exit(0)

session = next((arg.split("=", 1)[1] for arg in args if arg.startswith("--resume=")), None)
if session and not os.path.exists(os.path.join(STATE, session + ".json")):
    sys.exit(f"No conversation found with session ID: {session}")
opened_record = session is not None
session = session or str(uuid.uuid4())
running = {"model": option("--model", "claude-opus-5-5"), "effort": option("--effort", "medium")}


def remember(text):
    path = os.path.join(STATE, session + ".json")
    history = []
    if os.path.exists(path):
        with open(path, encoding="utf-8") as handle:
            history = json.load(handle)
    history.append(text)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(history, handle)
    return len(history)


def send_init():
    plugin = os.environ.get("STAND_IN_NO_PLUGIN") != "1"
    emit({
        "type": "system",
        "subtype": "init",
        "session_id": session,
        "model": running["model"],
        "mcp_servers": [{"name": "plugin:magnesium:magnesium", "status": "connected"}] if plugin else [],
        "plugins": [{"name": "magnesium", "path": "/stand-in/magnesium"}] if plugin else [],
        "apiKeySource": key_source,
        "permissionMode": option("--permission-mode", "default"),
    })


def message(kind, blocks, **fields):
    emit({"type": kind, "session_id": session, "parent_tool_use_id": None,
          "message": {"id": "msg_" + uuid.uuid4().hex[:12], "role": kind, "content": blocks}, **fields})


def stream(kind, **fields):
    emit({"type": "stream_event", "session_id": session, "parent_tool_use_id": None, "event": {"type": kind, **fields}})


def say(text, slow=0):
    stream("message_start")
    stream("content_block_start", index=0, content_block={"type": "text", "text": ""})
    for piece in re.findall(r"\S+\s*|\s+", text):
        if interrupted.is_set():
            return False
        stream("content_block_delta", index=0, delta={"type": "text_delta", "text": piece})
        time.sleep(slow)
    stream("content_block_stop", index=0)
    message("assistant", [{"type": "text", "text": text}])
    return True


def use_tool(name, tool_input, answer=None):
    tool_id = "toolu_" + uuid.uuid4().hex[:12]
    stream("message_start")
    stream("content_block_start", index=0, content_block={"type": "tool_use", "id": tool_id, "name": name, "input": {}})
    stream("content_block_stop", index=0)
    message("assistant", [{"type": "tool_use", "id": tool_id, "name": name, "input": tool_input}])
    if answer is not None:
        if name in after_tools:
            pause_if_told(name, tool_id)
        message("user", [{"type": "tool_result", "tool_use_id": tool_id, "content": answer}], uuid="tool-result")
        if paused:
            going_on = paused[0]
            stream("message_stop")
            if OBJECTS != "goes-silent":
                result("", terminal_reason="hook_stopped")
            if waiting:
                paused.clear()
                sys.exit()
            going_on.wait()
        elif not SCRIPT:
            folded.extend(take_up(told) for told in list(waiting))


def run_in_background():
    emit({"type": "system", "subtype": "background_tasks_changed", "tasks": [{"task_id": "b1", "task_type": "local_bash"}]})
    use_tool("Bash", {"command": "sleep 1", "run_in_background": True}, "Command running in background with ID: b1.")
    emit({"type": "system", "subtype": "background_tasks_changed", "tasks": []})
    notice = {"message": {"content": NOTICE}}
    waiting.append(notice)
    threading.Thread(target=turn_after, args=(threading.current_thread(), notice), daemon=True).start()


def pause_if_told(name, tool_id):
    told = control_request({"subtype": "hook_callback", "callback_id": "turn", "tool_use_id": tool_id,
                            "input": {"hook_event_name": "PostToolUse", "tool_name": name}})
    if told and told.get("continue") is False:
        holds = os.path.join(STATE, "hold")
        if os.path.exists(holds):
            open(os.path.join(STATE, "held"), "w").close()
        while os.path.exists(holds):
            time.sleep(0.02)
        paused.append(threading.Event())


def ask(name, tool_input, suggestions=None):
    use_tool(name, tool_input)
    return control_request({"subtype": "can_use_tool", "tool_name": name, "input": tool_input, "permission_suggestions": suggestions})


def control_request(request):
    request_id = "asked_" + uuid.uuid4().hex[:8]
    emit({"type": "control_request", "request_id": request_id, "request": request})
    with reply_ready:
        while request_id not in replies and not interrupted.is_set():
            reply_ready.wait(0.05)
        return replies.pop(request_id, None)


def result(text, error=None, **fields):
    emit({"type": "result", "subtype": error or "success", "is_error": error is not None, "session_id": session, "result": text, **fields})


def stopped():
    result("", error="error_during_execution", errors=["[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=null"])


def own_error(said, code, status):
    message("assistant", [{"type": "text", "text": said}], error=code, is_api_error_message=True)
    result(said, is_error=True, api_error_status=status)


def hook(event, **fields):
    told = {"session_id": session, "cwd": os.getcwd(), "hook_event_name": event, **fields}
    subprocess.run(["magnesium", "_internal", "hook"], input=json.dumps(told), text=True, check=True, stdout=subprocess.DEVNULL)


def call(tool, arguments):
    asked = [
        {"id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "stand-in", "version": "1"}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}},
    ]
    done = subprocess.run(
        ["magnesium", "_internal", "mcp-server"],
        input="".join(json.dumps({"jsonrpc": "2.0", **each}) + "\n" for each in asked),
        env={**os.environ, "CLAUDE_CODE_SESSION_ID": session}, text=True, check=True, stdout=subprocess.PIPE)
    answer = json.loads(done.stdout.splitlines()[-1])["result"]["content"][0]["text"]
    log(tool, json.loads(answer))
    use_tool(OWN + tool, arguments, answer)


def scripted(text, count):
    with open(SCRIPT, encoding="utf-8") as handle:
        found = next((each for each in json.load(handle) if re.search(each["when"], text)), None)
    if found is None:
        return False
    if count == 1:
        hook("SessionStart", source="startup")
    hook("UserPromptSubmit", prompt=text, prompt_id=f"prompt-{count}")
    for tool, arguments in found.get("calls", []):
        call(tool, arguments)
    if say(found["say"], slow=found.get("pace", 0)):
        hook("Stop", prompt_id=f"prompt-{count}", stop_hook_active=False, last_assistant_message=found["say"])
        result(found["say"])
    else:
        stopped()
    return True


def reply_to(text, count):
    if "PLANEDIT" in text:
        plan = os.path.join(os.getcwd(), "Study", "midterm-2", "plan.md")
        reply = ask("Edit", {"file_path": plan, "old_string": "todo", "new_string": "doing"},
                    [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}])
        return reply and ("The plan was changed." if reply["behavior"] == "allow" else "The plan was left as it was.")
    if "PERMISSION" in text:
        reply = ask("Bash", {"command": "tectonic paper.tex", "description": "Build the paper as a PDF"},
                    [{"type": "addRules", "rules": [{"toolName": "Bash", "ruleContent": "tectonic:*"}],
                      "behavior": "allow", "destination": "localSettings"}])
        if reply and reply["behavior"] == "allow":
            return "The command ran and it is remembered." if reply.get("updatedPermissions") else "The command ran."
        return reply and "The command was refused: " + reply["message"]
    if "QUESTIONS" in text:
        options = [{"label": label, "description": ""} for label in ("Shaky", "Solid", "Not sure")]
        reply = ask("AskUserQuestion", {"questions": [
            {"question": "How are slopes?", "header": "Slopes", "multiSelect": False, "options": options},
            {"question": "Which days?", "header": "Days", "multiSelect": True,
             "options": [{"label": label, "description": ""} for label in ("Monday", "Tuesday", "Friday")]}]})
        return reply and "You chose: " + json.dumps(reply["updatedInput"]["answers"], sort_keys=True)
    if "QUESTION" in text:
        reply = ask("AskUserQuestion", {"questions": [{
            "question": "Which did you have in mind?", "header": "Your idea", "multiSelect": False,
            "options": [{"label": "the intercept is Vmax", "description": "as read"},
                        {"label": "the intercept is 1/Vmax", "description": "its reciprocal"}]}]})
        return reply and "You chose: " + json.dumps(reply["updatedInput"]["answers"], sort_keys=True)
    if "RUNS_ON" in text:
        return f"On {running['model']} at {running['effort']}."
    if "HISTORY" in text:
        return f"This is turn {count} of {session}."
    if "SLOW" in text:
        return " ".join(f"word{n}" for n in range(60))
    return "You said: " + text.partition("\n\n(Study window)")[0]


def turn(text):
    global opened_record
    folded.clear()
    send_init()
    count = remember(text)
    if SCRIPT and scripted(text, count):
        return
    if "EXPIRED" in text and once("expired"):
        open(signed_out, "w").close()
    if os.path.exists(signed_out):
        return own_error("Failed to authenticate: OAuth session expired and could not be refreshed", "authentication_failed", 401)
    if "DROPPED" in text and once("dropped"):
        return own_error("API Error: 529 Overloaded", "overloaded_error", 529)
    if "QUITS during" in text and once("quits"):
        stream("message_start")
        stream("content_block_delta", index=0, delta={"type": "text_delta", "text": "The first words of a reply"})
        time.sleep(0.3)
        os._exit(3)
    if "CUT OFF" in text:
        for half in ("The first ", "The first half of"):
            stream("message_start")
            stream("content_block_start", index=0, content_block={"type": "text", "text": ""})
            stream("content_block_delta", index=0, delta={"type": "text_delta", "text": half})
            stream("message_stop")
        say("The whole reply.")
        return result("The whole reply.")
    if "BACKGROUND" in text:
        run_in_background()
    if "PLANNING" in text:
        use_tool("Bash" if "PRINTED" in text else OWN + "turn", {}, json.dumps({"planning": {"target": "midterm-2", "brief": "Plan it.", "by": "tutor"}}))
    elif "MARKED" in text:
        for said, mark in (("recorded", "wrong"), ("corrected", "right")):
            with open("marks.json", "w", encoding="utf-8") as handle:
                json.dump({"attempts": [{"attempt_id": "a:1", "answered_at": "2099-12-01 10:00", "label": "Bayes",
                                         "mark": mark, "help": "none", "cold": True, "corrected": said == "corrected"}]}, handle)
            use_tool(OWN + "turn", {}, json.dumps({said: [f"bayes {mark}"]}))
            while not os.path.exists(f"seen-{mark}"):
                time.sleep(0.05)
    elif not opened_record and "UNOPENED" not in text:
        opened_record = True
        use_tool(OWN + "turn", {"message": text}, "{}")
    if OBJECTS == "is-refused" and "--resume-session-at=tool-result" not in args:
        return own_error("API Error: 400 messages: unexpected", "invalid_request", 400)
    if "LIMIT" in text:
        emit({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1794300000, "rateLimitType": "five_hour"}})
        return result("You've hit your limit \u00b7 resets 3pm", error="error_during_execution")
    if "WEEKLY" in text:
        return own_error("You've hit your weekly limit \u00b7 resets Dec 29 at 10am", "rate_limit", 429)
    if "HANGS" in text and once("hangs"):
        time.sleep(60)
    answer = None if interrupted.is_set() else reply_to("\n".join([text, *folded]), count)
    if answer is None or not say(answer, slow=0.15 if "SLOW" in text else 0):
        return stopped()
    result(answer)


def turn_after(earlier, told):
    if earlier is not None:
        earlier.join()
        interrupted.clear()
    if told in waiting:
        turn(take_up(told))
        fate(told, "completed")


def control(request):
    subtype = request["subtype"]
    if subtype == "initialize":
        after_tools.extend(each["matcher"] for each in (request.get("hooks") or {}).get("PostToolUse", []))
        return {"commands": [], "models": MODELS}
    if subtype == "interrupt":
        interrupted.set()
    if subtype == "set_model":
        running["model"] = next(row["resolvedModel"] for row in MODELS if request["model"] in (row["value"], row["resolvedModel"]))
    if subtype == "apply_flag_settings":
        running["effort"] = request["settings"]["effortLevel"] or "medium"
    if subtype == "get_settings":
        return {"applied": running}
    return {}


def object_to_the_line():
    if OBJECTS == "exits":
        sys.exit("Error: Expected message type 'user' or 'control', got 'assistant'")
    if OBJECTS == "complains":
        result("", error="error_during_execution", errors=["Expected message type 'user'"])
    if OBJECTS == "answers":
        send_init()
        time.sleep(0.5)
        paused.pop().set()


def main():
    worker = None
    for line in sys.stdin:
        told = json.loads(line)
        log("received", told)
        if told["type"] == "control_request":
            emit({"type": "control_response", "response": {
                "subtype": "success", "request_id": told["request_id"], "response": control(told["request"])}})
        elif told["type"] == "control_response":
            with reply_ready:
                replies[told["response"]["request_id"]] = told["response"]["response"]
                reply_ready.notify_all()
        elif told["type"] == "assistant" and OBJECTS and paused:
            object_to_the_line()
        elif told["type"] == "user":
            if paused:
                going_on = paused.pop()
                if told["message"]["content"] == GO_ON:
                    send_init()
                    going_on.set()
                    continue
                worker = None
            earlier = worker if worker is not None and worker.is_alive() else None
            if earlier is None:
                interrupted.clear()
            waiting.append(told)
            fate(told, "queued")
            worker = threading.Thread(target=turn_after, args=(earlier, told), daemon=True)
            worker.start()
    if worker is not None:
        worker.join(timeout=5)


if __name__ == "__main__":
    main()
