#!/usr/bin/env python3

import datetime
import json
import os
import re
import sys
import threading
import time
import uuid

LOG = os.environ.get("STAND_IN_LOG")
write_lock = threading.Lock()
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



def listed_models():
    picked = args[args.index("--model") + 1] if "--model" in args else None
    if picked != "claude-fable-5-2":
        return MODELS
    return [dict(row, value=picked) if row["value"] == "fable" else row for row in MODELS]


args = sys.argv[1:]
log("start", {"args": args, "cwd": os.getcwd(), "env": {k: os.environ.get(k) for k in (
    "CLAUDE_CODE_DISABLE_CLAUDE_MDS", "CLAUDE_CODE_DISABLE_AUTO_MEMORY", "ENABLE_CLAUDEAI_MCP_SERVERS",
    "MAGNESIUM_SURFACE", "MAGNESIUM_SESSION", "CLAUDE_CODE_SESSION_ID")}})

if args[:2] == ["auth", "status"]:
    print(json.dumps({"loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty", "subscriptionType": "max"}))
    sys.exit(0)


def helper_run():
    prompt = sys.stdin.read()
    system = flag_value("--system-prompt")
    role = "marker" if system.startswith("You are Magnesium's second marker") else (
        "planner" if system.startswith("You are Magnesium's planning run") else "other")
    log("helper", {"role": role, "prompt": prompt, "args": args, "cwd": os.getcwd()})
    if role == "planner":
        target = re.search(r"Target: (\S+)", prompt)
        said = f"Plan built for {target.group(1) if target else 'the test'}. Ask: how many hours a day can you study?"
    else:
        said = "Second marking sent. It needs no message to the learner: end this turn without one."
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": said}))
    sys.exit(0)


def flag_value(name):
    if name in args:
        at = args.index(name)
        if at + 1 < len(args):
            return args[at + 1]
    return ""


if "-p" in args and "--input-format" not in args:
    helper_run()

session = None
for arg in args:
    for flag in ("--resume=", "--session-id="):
        if arg.startswith(flag):
            session = arg.split("=", 1)[1]
if session is None or "--system-prompt" not in args:
    sys.stderr.write("stand-in model: a session id and a system prompt are needed\n")
    sys.exit(2)

log("system", flag_value("--system-prompt"))

init_sent = False


def init():
    global init_sent
    if init_sent:
        return
    init_sent = True
    emit({"type": "system", "subtype": "init", "session_id": session, "model": args[args.index("--model") + 1] if "--model" in args else "claude-opus-5-5",
          "apiKeySource": "none",
          "tools": ["Read", "mcp__magnesium__search_sources", "mcp__magnesium__sources"],
          "mcp_servers": [{"name": "magnesium", "status": "connected"}], "plugins": [], "slash_commands": []})


def stream(event):
    emit({"type": "stream_event", "event": event, "parent_tool_use_id": None, "session_id": session})


def say(text, slow=False, mode=None):
    message_id = "msg_" + uuid.uuid4().hex[:12]
    stream({"type": "message_start", "message": {"id": message_id}})
    if mode == "RESTART":
        stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
        for at in range(0, 20, 5):
            stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text[at:at + 5]}})
        stream({"type": "message_start", "message": {"id": message_id}})
    if mode == "CUTSHORT":
        stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text[:12]}})
        stream({"type": "content_block_stop", "index": 0})
        emit({"type": "assistant", "message": {"id": message_id, "content": [{"type": "text", "text": text}]},
              "parent_tool_use_id": None, "session_id": session})
        return True
    stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
    for at in range(0, len(text), 5):
        if interrupted.is_set():
            return False
        stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text[at:at + 5]}})
        if slow:
            time.sleep(0.05 if slow is True else slow)
    stream({"type": "content_block_stop", "index": 0})
    emit({"type": "assistant", "message": {"id": message_id, "content": [{"type": "text", "text": text}]},
          "parent_tool_use_id": None, "session_id": session})
    return True


def result(text, subtype="success"):
    emit({"type": "result", "subtype": subtype, "is_error": subtype != "success", "result": text,
          "session_id": session})



TALK_LEAD = "(This is not an answer to the task, so please don't mark it.)"
FIRST = "What is b in x² − 5x + 6 = 0?"
SECOND = "What is b in x² + 3x − 4 = 0?"
THIRD = "Solve x² − 5x + 6 = 0 with the formula."
SCRIPT = os.environ.get("STAND_IN_SCRIPT")


def block(request):
    return "\n\n```turn\n" + json.dumps(request, ensure_ascii=False) + "\n```"


def task(ref, items, posed="as_source"):
    return {"ref": ref, "items": items, "posed": posed}


def scripted(learner):
    with open(SCRIPT, encoding="utf-8") as handle:
        steps = json.load(handle)
    for step in steps:
        if step["learner"] == learner:
            return step["tutor"] + block(step["turn"]), False
    return "Go on." + block({"message": "talk"}), False


def reply_for(learner, state):
    if not learner and "Write only the corrected turn block" in state:
        if "NEVERBLOCK" in last_learner[0]:
            return "I cannot.", False
        if "BADBLOCK" in last_learner[0]:
            return "```turn\n" + json.dumps({"message": "talk"}) + "\n```", False
        return json.dumps({"message": "talk", "reply": {"task": task("t-first", ["sign-of-b"])}}), False
    last_learner[0] = learner
    if learner.startswith("<agent-message"):
        return "Your plan is ready. How many hours a day can you study?", False
    if SCRIPT:
        return scripted(learner)
    talk = learner.startswith(TALK_LEAD)
    words = learner[len(TALK_LEAD):].strip() if talk else learner
    lower = words.lower()
    if "PLAN" in words:
        return "I am building your plan for the midterm now. Meanwhile: " + FIRST + block({
            "message": "talk",
            "plan": {"target": "midterm-1", "brief": "Midterm 1 on Monday, 50 minutes, no aids. Hours: none given."},
            "reply": {"task": task("t-first", ["sign-of-b"])}}), False
    if "done for today" in lower:
        return "Good place to stop." + block({"message": "talk", "end_sitting": True}), False
    if "NOBLOCK" in words or "NEVERBLOCK" in words:
        return "A reply with no notes.", False
    if "BADBLOCK" in words:
        return "A reply with a block the record refuses." + block({
            "message": "talk", "plan": {"target": "Not A Slug", "brief": "x"},
            "reply": {"task": task("t-first", ["sign-of-b"])}}), False
    if "VERYSLOW" in words:
        return "Ten seconds of careful words, written one small piece at a time, so that it takes a while to finish." + block({"message": "talk"}), 0.5
    if "SLOW" in words:
        return "Let me think about that slowly, one small word after another, for a while." + block({"message": "talk"}), True
    if "b = -5" in words or "b = −5" in words:
        return f"Right: the sign goes with the number. {THIRD}" + block({
            "message": "answer",
            "answer": {"items": [{"item": "sign-of-b", "mark": "right"}], "help": "none"},
            "reply": {"task": task("t-formula", ["quadratic-formula"])}}), False
    if "b = 5" in words:
        return f"Not quite: b keeps its minus sign, so b = −5. Try this one: {SECOND}" + block({
            "message": "answer",
            "answer": {"items": [{"item": "sign-of-b", "mark": "wrong", "note": "Dropped the sign of b."}], "help": "none"},
            "reply": {"task": task("t-second", ["sign-of-b"], "new_setting")}}), False
    if "hint" in lower:
        return "Look at the sign in front of the 5." + block({"message": "question", "reply": {"hinted": ["sign-of-b"]}}), False
    if words.startswith("/magnesium:"):
        return f"Let's start. {FIRST}" + block({"message": "talk", "reply": {"task": task("t-first", ["sign-of-b"])}}), False
    if talk:
        return "We can talk about that: nothing here is marked." + block({"message": "talk"}), False
    return "Go on." + block({"message": "talk"}), False


last_learner = [""]


def turn(content):
    text = content if isinstance(content, str) else "".join(c.get("text", "") for c in content)
    found = re.search(r"<learner>\n?(.*?)\n?</learner>", text, re.S)
    if found:
        learner = found.group(1)
    else:
        found = re.search(r"(<agent-message.*</agent-message>)", text, re.S)
        learner = found.group(1) if found else ""
    state = re.search(r"<lesson-state>\n?(.*?)\n?</lesson-state>", text, re.S)
    state = state.group(1) if state else ""
    log("message", {"learner": learner, "state": state})
    init()
    if "EXPIRED" in learner:
        said = "Failed to authenticate: OAuth session expired and could not be refreshed"
        emit({"type": "assistant", "session_id": session, "parent_tool_use_id": None,
              "message": {"id": "synthetic-1", "model": "<synthetic>", "content": [{"type": "text", "text": said}]},
              "error": "authentication_failed", "is_api_error_message": True, "api_error_status": 401})
        emit({"type": "result", "subtype": "success", "is_error": True, "api_error_status": 401, "result": said,
              "session_id": session})
        return
    if "NOMODEL" in learner:
        said = ("There's an issue with the selected model (claude-opus-4-6). It may not exist or you may not have "
                "access to it. Run --model to pick a different model.")
        emit({"type": "assistant", "session_id": session, "parent_tool_use_id": None,
              "message": {"id": "synthetic-1", "model": "<synthetic>", "content": [{"type": "text", "text": said}]},
              "error": "model_not_found", "is_api_error_message": True, "api_error_status": 404})
        emit({"type": "result", "subtype": "success", "is_error": True, "api_error_status": 404, "result": said,
              "session_id": session})
        return
    reply, slow = reply_for(learner, state)
    mode = next((m for m in ("RESTART", "CUTSHORT") if m in learner), None)
    if not say(reply, slow, mode):
        emit({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
        result(None, "error_during_execution")
        return
    result(reply)


def main():
    pending = []
    lock = threading.Condition()

    def worker():
        while True:
            with lock:
                while not pending:
                    lock.wait()
                content = pending.pop(0)
            if content is None:
                return
            interrupted.clear()
            turn(content)

    thread = threading.Thread(target=worker)
    thread.start()
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        if message.get("type") == "control_request":
            subtype = message["request"].get("subtype")
            if subtype == "interrupt":
                interrupted.set()
                with lock:
                    pending.clear()
            response = {"commands": [], "models": listed_models()} if subtype == "initialize" else {}
            emit({"type": "control_response",
                  "response": {"subtype": "success", "request_id": message["request_id"], "response": response}})
        elif message.get("type") == "user":
            with lock:
                pending.append(message["message"]["content"])
                lock.notify()
    with lock:
        pending.append(None)
        lock.notify()
    thread.join()


main()
