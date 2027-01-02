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
OWN = "mcp__plugin_magnesium_magnesium__"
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
hooks = {}
reply_ready = threading.Condition()
interrupted = threading.Event()


def log(kind, value):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(json.dumps({"kind": kind, "value": value}) + "\n")


def emit(value):
    with write_lock:
        sys.stdout.write(json.dumps(value) + "\n")
        sys.stdout.flush()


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
    "pid": os.getpid(),
    "api_key": "ANTHROPIC_API_KEY" in os.environ,
    **{name: os.environ.get(name) for name in (
        "MAGNESIUM_SURFACE", "MAGNESIUM_LESSON", "MAGNESIUM_GUIDANCE", "ENABLE_CLAUDEAI_MCP_SERVERS")},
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


def over(prompt, *calls):
    request_id = "step_" + uuid.uuid4().hex[:8]
    told = {"session_id": session, "cwd": os.getcwd(), "prompt_id": prompt, "hook_event_name": "PostToolBatch", "tool_calls": [
        {"tool_name": OWN + tool, "tool_input": given, "tool_response": answer} for tool, given, answer in calls]}
    emit({"type": "control_request", "request_id": request_id, "request": {
        "subtype": "hook_callback", "callback_id": hooks["PostToolBatch"][0]["hookCallbackIds"][0], "input": told}})
    with reply_ready:
        reply_ready.wait_for(lambda: request_id in replies)
        return replies.pop(request_id).get("continue") is False


def write_reply(text, slow=0, answer='{"shown":true}'):
    tool_id = "toolu_" + uuid.uuid4().hex[:12]
    stream("message_start")
    stream("content_block_start", index=0, content_block={"type": "tool_use", "id": tool_id, "name": OWN + "say", "input": {}})
    for piece in re.findall(r"\S+\s*|\s+", json.dumps({"reply": text})):
        if interrupted.is_set():
            return False
        stream("content_block_delta", index=0, delta={"type": "input_json_delta", "partial_json": piece})
        time.sleep(slow)
    stream("content_block_stop", index=0)
    message("assistant", [{"type": "tool_use", "id": tool_id, "name": OWN + "say", "input": {"reply": text}}])
    message("user", [{"type": "tool_result", "tool_use_id": tool_id, "content": answer, "is_error": answer[0] != "{"}])
    return "say", {"reply": text}, answer


def use_tool(name, tool_input, answer=None):
    tool_id = "toolu_" + uuid.uuid4().hex[:12]
    stream("message_start")
    stream("content_block_start", index=0, content_block={"type": "tool_use", "id": tool_id, "name": name, "input": {}})
    stream("content_block_stop", index=0)
    message("assistant", [{"type": "tool_use", "id": tool_id, "name": name, "input": tool_input}])
    if answer is not None:
        message("user", [{"type": "tool_result", "tool_use_id": tool_id, "content": answer}])


def wait_for(path):
    while not os.path.exists(path):
        if os.getppid() == 1:
            sys.exit()
        time.sleep(0.05)


def save_plan(tool, *blocks):
    with open(".magnesium/home.json", "w", encoding="utf-8") as handle:
        json.dump({"active": True, "plans": [{"target": "midterm-2", "days_left": 5, "blocks": [{"title": title, "done": False, "solutions_given": 0} for title in blocks]}]}, handle)
    use_tool(tool, {"action": "write"}, "{}")


if "--agent" in args:
    sys.stdin.readline()
    if os.environ.get("STAND_IN_PLANNER_WAITS"):
        wait_for(os.path.join(STATE, "planner-saves"))
        save_plan("mcp__magnesium__course_map", "Lines")
    if os.environ.get("STAND_IN_PLANNER_WAITS"):
        wait_for(os.path.join(STATE, "planner-goes"))
    emit({"type": "result", "subtype": "success", "is_error": False, "result": os.environ.get("STAND_IN_REPORT", "Plan built.")})
    sys.exit(0)


def ask(name, tool_input, suggestions=None):
    use_tool(name, tool_input)
    request_id = "perm_" + uuid.uuid4().hex[:8]
    emit({"type": "control_request", "request_id": request_id, "request": {
        "subtype": "can_use_tool", "tool_name": name, "input": tool_input, "permission_suggestions": suggestions}})
    with reply_ready:
        while request_id not in replies and not interrupted.is_set():
            reply_ready.wait(0.05)
        return replies.pop(request_id, None)


def result(text, error=None, **fields):
    emit({"type": "result", "subtype": error or "success", "is_error": error is not None, "session_id": session, "result": text, **fields})


def stopped():
    message("user", [{"type": "text", "text": "[Request interrupted by user]"}])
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
    said = write_reply(found["say"], slow=found.get("pace", 0))
    if said and over(f"prompt-{count}", said):
        result("")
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
    global opened_record, session
    if "STALLS" in text and once("stalls"):
        time.sleep(60)
    if text == "/clear":
        session = str(uuid.uuid4())
        send_init()
        return result("")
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
    if "HALVES" in text:
        stream("message_start")
        stream("content_block_start", index=0, content_block={"type": "tool_use", "id": "toolu_half", "name": OWN + "say", "input": {}})
        stream("content_block_delta", index=0, delta={"type": "input_json_delta", "partial_json": '{"reply": "Because $y$\\nri'})
        if "STOPS" in text:
            interrupted.wait(10)
            return stopped()
        ended = "REFUSED" in text and over("p", write_reply("Because of", answer="Magnesium crashed in this call"))
        early = "EARLY" in text
        ended = ended or over("p", write_reply("Because $y$\nrises.", answer='{"shown":true,"next":"Call turn."}' if early else '{"shown":true}'))
        if ended == early or (early and not over("p", ("turn", {}, "{}"))):
            say("Stray.")
        return result("")
    if "PLANNING" in text:
        use_tool("Bash" if "PRINTED" in text else OWN + "turn", {}, json.dumps({"planning": {"target": "midterm-2", "brief": "Plan it.", "by": "tutor"}}))
    elif "MAPPED" in text:
        save_plan(OWN + "course_map", "Lines", "Practice")
        wait_for(os.path.join(STATE, "seen-plan"))
    elif os.path.exists(os.path.join(STATE, "marks.json")):
        opened_record = True
        os.replace(os.path.join(STATE, "marks.json"), ".magnesium/attempts.json")
        use_tool(OWN + "turn", {}, json.dumps({"recorded": []}))
        if "WAITS" in text:
            wait_for(os.path.join(STATE, "seen-mark"))
    elif not opened_record and "UNOPENED" not in text:
        opened_record = True
        use_tool(OWN + "turn", {"message": text}, "{}")
    if "LIMIT" in text:
        emit({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1794300000, "rateLimitType": "five_hour"}})
        return result("You've hit your limit \u00b7 resets 3pm", error="error_during_execution")
    if "WEEKLY" in text:
        return own_error("You've hit your weekly limit \u00b7 resets Dec 29 at 10am", "rate_limit", 429)
    if "HANGS" in text and once("hangs"):
        time.sleep(60)
    answer = None if interrupted.is_set() else reply_to(text, count)
    if answer is None or not say(answer, slow=0.15 if "SLOW" in text else 0):
        return stopped()
    result(answer)


def turn_after(earlier, text):
    if earlier is not None:
        earlier.join()
        if interrupted.is_set():
            return
    turn(text)


def control(request):
    subtype = request["subtype"]
    if subtype == "initialize":
        hooks.update(request["hooks"] or {})
        return {"commands": [], "models": MODELS}
    if subtype == "interrupt":
        interrupted.set()
    if subtype == "set_model":
        running["model"] = next(row["resolvedModel"] for row in MODELS if request["model"] in (row["value"], row["resolvedModel"]))
    if subtype == "apply_flag_settings":
        running["effort"] = request["settings"]["effortLevel"] or "medium"
    return {}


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
        elif told["type"] == "user":
            earlier = worker if worker is not None and worker.is_alive() else None
            if earlier is None:
                interrupted.clear()
            worker = threading.Thread(target=turn_after, args=(earlier, told["message"]["content"]), daemon=True)
            worker.start()
    if worker is not None:
        worker.join(timeout=5)


if __name__ == "__main__":
    main()
