#!/usr/bin/env python3

import datetime
import hashlib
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
    "MAGNESIUM_SURFACE", "MAGNESIUM_SESSION", "MAGNESIUM_LESSON", "CLAUDE_CODE_SESSION_ID")}})

if args[:2] == ["auth", "status"]:
    print(json.dumps({"loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty", "subscriptionType": "max"}))
    sys.exit(0)


def streamed_line():
    line = sys.stdin.readline()
    if not line:
        return None
    return json.loads(line)["message"]["content"]


def helper_run():
    streamed = "--input-format" in args
    prompt = streamed_line() if streamed else sys.stdin.read()
    agents = json.loads(flag_value("--agents") or "{}")
    system = agents.get(flag_value("--agent"), {}).get("prompt", "")
    role = "planner" if system.startswith("You are Magnesium's planning run") else "other"
    log("helper", {"role": role, "prompt": prompt, "args": args, "cwd": os.getcwd()})
    if role == "planner":
        target = re.search(r"Target: (\S+)", prompt)
        if "STUCKPLAN" in prompt and target:
            drills = os.path.join("Study", target.group(1), "drills.md")
            os.makedirs(os.path.dirname(drills), exist_ok=True)
            with open(drills, "w", encoding="utf-8") as handle:
                handle.write("# Drills\n\n1. A first drill.\n")
            time.sleep(600)
        if "SLOWPLAN" in prompt and target:
            warned = streamed_line() if streamed else None
            log("helper_warned", warned)
            said = f"Saved what I had for {target.group(1)}. Left: blocks 3 to 5."
            print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": said}))
            sys.stdout.flush()
            sys.exit(0)
        said = f"Plan built for {target.group(1) if target else 'the test'}. Ask: how many hours a day can you study?"
    else:
        said = "Done."
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": said}))
    sys.exit(0)


def flag_value(name):
    if name in args:
        at = args.index(name)
        if at + 1 < len(args):
            return args[at + 1]
    return ""


if "-p" in args and ("--input-format" not in args or flag_value("--agent") == "planner"):
    helper_run()

session = None
for arg in args:
    for flag in ("--resume=", "--session-id="):
        if arg.startswith(flag):
            session = arg.split("=", 1)[1]
if session is None or "--system-prompt" not in args:
    sys.stderr.write("stand-in model: a session id and a system prompt are needed\n")
    sys.exit(2)

if os.path.exists(os.environ.get("STAND_IN_LOST", "")) and f"--resume={session}" in args:
    time.sleep(0.6)
    sys.stderr.write(f"No conversation found with session ID: {session}\n")
    emit({"type": "result", "subtype": "error_during_execution", "is_error": True, "num_turns": 0, "session_id": session})
    sys.exit(1)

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


def say_some(text):
    stream({"type": "message_start", "message": {"id": "msg_cut"}})
    stream({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})
    stream({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})


def result(text, subtype="success"):
    emit({"type": "result", "subtype": subtype, "is_error": subtype != "success", "result": text,
          "session_id": session})



def rule_matches(rule, tool, path):
    found = re.fullmatch(r"(\w+)\((.*)\)", rule.strip())
    if not found or found.group(1) != tool:
        return False
    pattern = found.group(2)
    if not pattern.startswith("//"):
        return False
    pattern = pattern[1:]
    regex = ""
    at = 0
    while at < len(pattern):
        if pattern.startswith("**", at):
            regex += ".*"
            at += 2
        elif pattern[at] == "*":
            regex += "[^/]*"
            at += 1
        else:
            regex += re.escape(pattern[at])
            at += 1
    return re.fullmatch(regex, path) is not None


def split_rules(text):
    rules, depth, current = [], 0, ""
    for c in text:
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        if c == "," and depth == 0:
            rules.append(current)
            current = ""
        else:
            current += c
    if current:
        rules.append(current)
    return rules


def may_edit(path):
    tools = flag_value("--tools").replace(" ", ",").split(",")
    if "Edit" not in tools:
        return False
    allowed = split_rules(flag_value("--allowedTools"))
    denied = split_rules(flag_value("--disallowedTools"))
    if any(rule_matches(rule, "Edit", path) for rule in denied):
        return False
    return any(rule_matches(rule, "Edit", path) for rule in allowed)


def study_root():
    for rule in split_rules(flag_value("--allowedTools")):
        found = re.fullmatch(r"Read\(/(/.*)/\*\*\)", rule.strip())
        if found:
            return found.group(1)
    return os.getcwd()


def tool_call(name, tool_input):
    tool_id = "toolu_" + uuid.uuid4().hex[:12]
    message_id = "msg_" + uuid.uuid4().hex[:12]
    stream({"type": "message_start", "message": {"id": message_id}})
    stream({"type": "content_block_start", "index": 0,
            "content_block": {"type": "tool_use", "id": tool_id, "name": name, "input": {}}})
    stream({"type": "content_block_stop", "index": 0})
    emit({"type": "assistant", "message": {"id": message_id, "content": [
        {"type": "tool_use", "id": tool_id, "name": name, "input": tool_input}]},
        "parent_tool_use_id": None, "session_id": session})
    emit({"type": "user", "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": tool_id, "content": "ok"}]},
        "parent_tool_use_id": None, "session_id": session})


def change_plan():
    if not plan_path[0]:
        return None
    path = os.path.join(study_root(), plan_path[0])
    if not os.path.isfile(path) or not may_edit(os.path.realpath(path)) and not may_edit(path):
        return None
    with open(path, encoding="utf-8") as handle:
        text = handle.read()
    tool_call("Read", {"file_path": path})
    lines = text.split("\n")
    moved_to = None
    for at, line in enumerate(lines):
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) >= 2 and cells[0].lower() == "when":
            found = re.search(r"\d{4}-\d{2}-\d{2}", line)
            if found:
                day = datetime.date.fromisoformat(found.group(0)) + datetime.timedelta(days=7)
                moved_to = day
                rest = line[found.end():]
                rest = re.sub(r"^ \((Mon|Tue|Wed|Thu|Fri|Sat|Sun)\)", " (" + day.strftime("%a") + ")", rest)
                lines[at] = line[:found.start()] + day.isoformat() + rest
            break
    swapped = None
    in_blocks = False
    header = None
    rows = []
    for at, line in enumerate(lines):
        if line.startswith("## "):
            in_blocks = "blocks" in line.lower()
            continue
        if in_blocks and line.strip().startswith("|"):
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if header is None:
                header = [c.lower() for c in cells]
            elif not all(set(c) <= set("-: ") for c in cells):
                rows.append((at, cells))
    if header and "block" in header:
        status_at = header.index("status") if "status" in header else None
        open_rows = [(at, cells) for at, cells in rows
                     if status_at is None or "done" not in cells[status_at].lower()]
        if len(open_rows) >= 3:
            open_rows = open_rows[1:]
        if len(open_rows) >= 2:
            (first_at, first), (second_at, second) = open_rows[0], open_rows[1]
            number_at = header.index("#") if "#" in header else None
            if number_at is not None:
                first[number_at], second[number_at] = second[number_at], first[number_at]
            day_at = header.index("day") if "day" in header else None
            if day_at is not None:
                first[day_at], second[day_at] = second[day_at], first[day_at]
            lines[first_at] = "| " + " | ".join(second) + " |"
            lines[second_at] = "| " + " | ".join(first) + " |"
            name_at = header.index("block")
            swapped = (first[name_at], second[name_at])
    today = datetime.date.today().isoformat()
    change = f"- {today}: exam moved a week later and two items swapped, because the learner skipped days and the midterm moved."
    if lines and lines[-1] == "":
        lines.insert(len(lines) - 1, change)
    else:
        lines.append(change)
    new_text = "\n".join(lines)
    tool_call("Edit", {"file_path": path, "old_string": text, "new_string": new_text})
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(new_text)
    said = "Done:"
    if moved_to:
        said += f" the exam is now on {moved_to.strftime('%a')} {moved_to.day} {moved_to.strftime('%b')}"
    if swapped:
        said += f", and {swapped[1]} comes before {swapped[0]}"
    return said + ". Nothing is lost by the days off: we go on from where you are."


STATS_FIRST = "A sample of 25 students has mean study time 52 minutes and s = 10 minutes. What is the standard error of the mean?"
STATS_SECOND = ("A sample of 25 students has s = 10 minutes, so the standard error of the mean is 2 minutes. "
                "With t* = 2.064 for 24 degrees of freedom, what is the margin of error of a 95% interval for the mean?")
STATS_STEPS = [{"step": "The standard error", "status": "doing"}, {"step": "A 95% interval", "status": "todo"},
               {"step": "A test of the mean", "status": "todo"}]
STATS_DONE = [{"step": "The standard error", "status": "done"}, {"step": "A 95% interval", "status": "doing"},
              {"step": "A test of the mean", "status": "todo"}]

STATS_TEST = [{"step": "The standard error", "status": "done"}, {"step": "A 95% interval", "status": "done"},
              {"step": "A test of the mean", "status": "doing"}]

STEPS = [{"step": "Read a, b, c", "status": "doing"}, {"step": "Use the formula", "status": "todo"}]
DONE = [{"step": "Read a, b, c", "status": "done"}, {"step": "Use the formula", "status": "doing"}]
FIRST = "What is b in x² − 5x + 6 = 0?"
SECOND = "What is b in x² + 3x − 4 = 0?"
THIRD = "Solve x² − 5x + 6 = 0 with the formula."
STEPS_TASK = "Fill in the missing step."
COMPARE_TASK = "Which interval does each case need, and what tells them apart?"
PREDICT_TASK = "Predict what happens to the interval."
STEPS_REPLY = ("Here is a worked solution with one step left for you.\n\n**Task:** " + STEPS_TASK + "\n\n```steps\n"
               "A sample of 36 bags has mean 1003 g and $s = 12$ g. Is a mean of 1000 g plausible?\n"
               "1. The standard error is $s/\\sqrt{n} = 12/\\sqrt{36} = 2$ g.\n"
               "2. ?\n"
               "3. $|t| = 1.5 < t^* = 2.03$, so a mean of 1000 g is plausible at the 5% level.\n```")
COMPARE_REPLY = ("Two cases that look alike.\n\n**Task:** " + COMPARE_TASK + "\n\n```compare\n"
                 "## Case A\nTwenty students, mean study time 42 minutes, $s = 9$. A 95% interval for the mean.\n"
                 "## Case B\nTwenty students timed before and after a course; the mean change is 4 minutes, with $s_d = 6$. "
                 "A 95% interval for the change.\n```")
PREDICT_REPLY = ("**Task:** " + PREDICT_TASK + "\n\n```predict\nA 95% interval for a mean from $n = 25$ is 47.9 to 56.1 minutes. "
                 "With $n = 100$, and the same mean and $s$, what happens to the interval, and by about how much?\n```")


def redo_question(number):
    return f"A Lineweaver-Burk plot crosses the x axis at −{number / 2}: what is Km?"


NEXT_REDO = {"question": "A Lineweaver-Burk plot crosses the x axis at −0.25: what is Km?", "key": "4"}
redos_listed = []
repairs_listed = []


WINDOW_SAYS = "(Study window)"


def with_the_windows_lines(text):
    words, found, lines = text.rpartition("\n\n" + WINDOW_SAYS)
    if not found or (lines and not lines.startswith("\n")):
        return text
    return words + ("\n" + lines if lines.strip() else "")
SCRIPT = os.environ.get("STAND_IN_SCRIPT")
KNOWN = {
    STEPS_TASK: ("t-steps", ["t-test-for-a-mean"], "step_supplied"),
    COMPARE_TASK: ("t-compare", ["paired-or-one-sample"], "as_source"),
    PREDICT_TASK: ("t-predict", ["width-and-n"], "as_source"),
    FIRST: ("t-first", ["sign-of-b"], "as_source"),
    SECOND: ("t-second", ["sign-of-b"], "new_setting"),
    THIRD: ("t-formula", ["quadratic-formula"], "as_source"),
    STATS_FIRST: ("t-standard-error", ["standard-error-of-a-mean"], "as_source"),
    STATS_SECOND: ("t-margin", ["margin-of-error"], "as_source"),
}
REF_TEXT = {ref: text for text, (ref, _, _) in KNOWN.items()}
MARKS = {"right": "right", "wrong": "wrong", "partly": "partly", "declined": "blank"}
just_posed = [None]
just_answered = [None]


def slug(words):
    return re.sub(r"[^a-z0-9]+", "-", words.lower()).strip("-") or "general"


def task_of(text, skill=""):
    if text in KNOWN:
        ref, items, posed = KNOWN[text]
    else:
        ref = "t-" + hashlib.sha1(text.encode("utf-8")).hexdigest()[:8]
        items = [slug(skill)] if skill else ["general"]
        posed = "as_source"
    REF_TEXT[ref] = text
    return {"ref": ref, "items": items, "posed": posed}


def open_items(skill):
    if open_task[0] in KNOWN:
        return KNOWN[open_task[0]][1]
    return [slug(skill)] if skill else ["general"]


def fence(request):
    return "\n\n```turn\n" + json.dumps(request, ensure_ascii=False) + "\n```"


def block(**record):
    request = {"message": "talk"}
    answer = record.get("answer")
    skill = record.get("skill") or ""
    if answer:
        request["message"] = "answer"
        items = []
        for item in open_items(skill):
            entry = {"item": item, "mark": MARKS.get(answer, "wrong")}
            if answer != "right" and record.get("note"):
                entry["note"] = record["note"]
            items.append(entry)
        request["answers"] = [{"items": items, "help": "none"}]
    elif record.get("help") == "hint":
        request["message"] = "question"
        request["reply"] = {"hinted": open_items(skill)}
    if record.get("task"):
        reply = request.setdefault("reply", {})
        reply.setdefault("explained", [])
        reply["task"] = task_of(record["task"], skill)
    if record.get("sitting_ends"):
        request["end_sitting"] = True
    just_posed[0] = record.get("task")
    just_answered[0] = answer
    return fence(request)


quitting = [None]


def quits(when):
    once = f"{SCRIPT}.quits-{when}"
    if quitting[0] != when or os.path.exists(once):
        return False
    open(once, "w").close()
    return True


def scripted(learner):
    with open(SCRIPT, encoding="utf-8") as handle:
        steps = json.load(handle)
    for step in steps:
        if step.get("learner") == learner or ("starts" in step and learner.startswith(step["starts"])):
            quitting[0] = step.get("quits")
            return step["tutor"] + fence(step["turn"]), step.get("slow", False)
    quitting[0] = None
    return "Go on." + fence({"message": "talk"}), False


def reply_for(learner, state):
    listed = re.findall(r'^(\d+)\. Tag "', state, re.M)
    if listed:
        redos_listed[:] = [int(number) for number in listed]
    for number in re.findall(r'^Repair (\d+)\. Tag "', state, re.M):
        if int(number) not in repairs_listed:
            repairs_listed.append(int(number))
    if not learner and "Write only the corrected turn block" in state:
        if "NEVERBLOCK" in last_learner[0]:
            return "I cannot.", False
        if "SLOWFIX" in last_learner[0]:
            time.sleep(float(os.environ.get("STAND_IN_FIX_DELAY", "0")))
        if "BADBLOCK" in last_learner[0]:
            return fence({"message": "talk"}).strip(), False
        return json.dumps({"message": "talk", "reply": {"explained": [], "task": task_of(FIRST)}}), False
    last_learner[0] = learner
    if learner.startswith("<agent-message"):
        return "Your plan is ready. How many hours a day can you study?", False
    if SCRIPT:
        return scripted(learner)
    found = re.search(r"^Mark disputed: ([^:\s]+):(\S+)$", learner, re.M)
    if found:
        if "STANDS" in learner:
            return "I looked again and the mark stands." + fence({"message": "talk"}), False
        return "You are right, and I marked it wrongly. I have corrected the mark." + fence({
            "message": "talk", "correct": [{"answer": found.group(1), "item": found.group(2), "mark": "right"}]}), False
    for found in re.findall(r"- (m\d+): ", state):
        memory_ids.append(found)
    found = re.search(r"^Study plan: (Study/[^:\n]+/plan\.md): ", state, re.M)
    if found:
        plan_path[0] = found.group(1)
    if re.search(r"^Study plan: Study/[^:\n]+/plan\.md: Midterm 2,", state, re.M):
        course[0] = "stats"
    if plan_path[0] is None:
        study = os.path.join(study_root(), "Study")
        for name in sorted(os.listdir(study)) if os.path.isdir(study) else []:
            path = os.path.join(study, name, "plan.md")
            if os.path.isfile(path):
                plan_path[0] = f"Study/{name}/plan.md"
                with open(path, encoding="utf-8") as handle:
                    if re.search(r"^\| *Target *\| *Midterm 2 *\|", handle.read(), re.M):
                        course[0] = "stats"
                break
    found = re.search(r"^Open task: (\S+)", state, re.M)
    if found and found.group(1).rstrip(".,") in REF_TEXT:
        open_task[0] = REF_TEXT[found.group(1).rstrip(".,")]
    lower = learner.lower()
    if "PLAN" in learner:
        return "I am building your plan for the midterm now. Meanwhile: " + FIRST + fence({
            "message": "talk",
            "plan": {"target": "midterm-1", "brief": "Midterm 1 on Monday, 50 minutes, no aids. Hours: none given."},
            "reply": {"explained": [], "task": task_of(FIRST)}}), False
    if "BADBLOCK" in learner:
        return "A reply with a block the record refuses." + fence({
            "message": "talk", "plan": {"target": "Not A Slug", "brief": "x"},
            "reply": {"explained": [], "task": task_of(FIRST)}}), False
    if "change the plan" in lower:
        said = change_plan()
        if said is None:
            return "I can't change the plan file from here." + block(note="Asked to change the plan."), False
        return said + block(note="Changed the plan."), 0.03
    if learner.startswith("NEW GOAL "):
        goal = learner[len("NEW GOAL "):].strip()
        return f"From now on: {goal}." + block(note="A new goal.", goal=goal, steps=STATS_STEPS), False
    if "by the way" in lower:
        return ("Good question, and not on the plan, so nothing here is marked. Dividing by n − 1 makes "
                "s² an unbiased estimate of σ²: the deviations are measured from x̄, which sits closer to "
                "the data than μ does. Say when you want to go back to the task."
                + block(note="An off-plan question.")), False
    if "back to" in lower:
        if open_task[0]:
            return f"Back to it. {open_task[0]}" + block(note="Back to the task.", task=open_task[0]), False
        return "Back to the plan." + block(note="Back to the plan."), False
    if learner.startswith("MEMORY "):
        cleared = learner.startswith("MEMORY cleared ")
        text = learner.split(" ", 2)[2]
        note = {"id": memory_ids[-1] if memory_ids else None, "skill": "sign of b", "text": text, "cleared": cleared}
        return "Noted." + block(note="A misunderstanding.", memory=note), False
    if "done for today" in lower:
        return "Good place to stop." + block(note="Stopping for today.", sitting_ends=True), False
    asks_help = learner == "I'm lost" or "hint" in learner.lower()
    if asks_help and due_open[0] and not warned[0]:
        warned[0] = True
        last_kind[0] = "warn"
        return "A hint on this question means it earns no pass today. Ask again if you want one." + block(
            note="Warned before a hint."), False
    if learner == "I'm lost":
        last_kind[0] = "help"
        return "What do you see in front of the 5?" + block(note="Lost: asked what they see."), False
    if "NEVERBLOCK" in learner or "NOBLOCK" in learner:
        return "A reply with no notes.", False
    if "ENDREPAIR" in learner:
        number = repairs_listed.pop(0) if repairs_listed else 1
        return "That finishes the repair, and a good place to stop." + block(sitting_ends=True, repair={
            "number": number, "done": "taught the step", "next": NEXT_REDO}), False
    if "CHECK AGAIN" in learner:
        return "Quick check 1: What is b in 2x² − 7x − 4 = 0?" + block(task="What is b in 2x² − 7x − 4 = 0?"), False
    if "RIGHTCHECK" in learner:
        return f"Right. {THIRD}" + block(answer="right", skill="reading coefficients", cold=True,
                                         note="Read b with its sign.", task=THIRD), False
    if "BADREPAIR" in learner:
        return "That finishes the repair." + block(repair={"done": "taught the step"}), False
    if "REPAIRED" in learner or re.search(r"REPAIR \d+", learner):
        named = re.search(r"REPAIR (\d+)", learner)
        number = int(named.group(1)) if named else (repairs_listed[0] if repairs_listed else 1)
        if number in repairs_listed:
            repairs_listed.remove(number)
        return "Right: that is the step that was missing. That finishes the repair." + block(
            note="The last check of the repair.",
            repair={"number": number, "done": "taught reading Km off the x intercept; three checks",
                    "next": {"question": "A plot crosses the x axis at −0.2: what is Km?", "key": "5"}}), False
    if "NAMEDSTEP" in learner:
        return STEPS_REPLY.replace("2. ?\n", "2. ? $t = $ ?\n") + block(task=STEPS_TASK), False
    if "STEPS" in learner:
        return STEPS_REPLY + block(task=STEPS_TASK), False
    if "COMPARE" in learner:
        return COMPARE_REPLY + block(task=COMPARE_TASK), False
    if "PREDICT" in learner:
        return PREDICT_REPLY + block(task=PREDICT_TASK), False
    if "SLIDES" in learner:
        return ("Read [Week 6 slides, p. 3](Study/materials/week6-slides.pdf#page=3) first.") + block(), False
    if "CITEWORDS" in learner:
        return ("The slides say it: [Week 6 slides, p. 3](Study/materials/week6-slides.pdf#page=3&q=a+larger+SE+(more+spread). "
                "The page before has the formula: [Week 6 slides, p. 1](Study/materials/week6-slides.pdf#page=1&q=the+spread+of+x-bar).") + block(), False
    if "CITETASK" in learner:
        return ("Take [Midterm 2023, p. 3](Study/midterm-2/papers/Midterm%202023.pdf#page=3) as it is, and read "
                "[Week 6 slides, p. 3](Study/materials/week6-slides.pdf#page=3) after. "
                "**Task:** What makes a confidence interval wider?") + block(task="What makes a confidence interval wider?"), False
    if "CITE" in learner:
        return ("The past paper asks it: [Midterm 2023, p. 2](Study/midterm-2/papers/Midterm%202023.pdf#page=2). "
                "The practice paper is `Study/midterm-2/papers/Practice midterm #2.pdf`, and the past paper's key is "
                "[the answers](Study/midterm-2/papers/Midterm%202023%20key.pdf).") + block(), False
    if os.environ.get("STAND_IN_SLOW_CHECKS") and "Just the quick checks." in learner:
        question = os.environ.get("STAND_IN_CHECK_QUESTION") or (
            "Two samples of 10 students have variances $s_1^2 = 4$ and $s_2^2 = 9$. What is their pooled variance?")
        return f"Quick check 1: {question}" + block(task=question), 0.45
    if "ANSWERSONLY" in learner:
        return ("Answers only from here, until you stop for today. The standard error of a mean is s/√n: "
                "with s = 10 and n = 25 it is 2.") + fence({"message": "explain", "answers_only": True}), False
    if "VERYSLOW" in learner:
        return "Ten seconds of careful words, written one small piece at a time, so that it takes a while to finish." + block(), 0.5
    if "SLOW" in learner:
        return "Let me think about that slowly, one small word after another, for a while." + block(), True
    if "LONGSTEP" in learner:
        paragraph = ("A test of the mean asks whether a sample mean this far from a claimed value is likely by chance. "
                     "The test statistic is the distance between them, counted in standard errors.")
        return "\n\n".join([paragraph] * 6 + ["What is t when the sample mean is 52, the claimed mean 50 and the standard error 2?"]) + block(
            note="On to the test.", task="What is t when the sample mean is 52, the claimed mean 50 and the standard error 2?",
            steps=STATS_TEST), (0.03 if "PACED" in learner else False)
    if "TEACH" in learner:
        return f"Let's start. {FIRST}" + block(note="Lesson start.", task=FIRST, steps=STEPS), False
    if ("BACK" in learner or learner.startswith("I'm back")) and "Quick check" not in learner:
        if re.search(r'1\. Skill "([^"]+)"', state) or "Quick check 1 is still due" in state:
            return "Quick check 1: What is b in 2x² − 7x − 4 = 0?" + block(task="What is b in 2x² − 7x − 4 = 0?"), False
        if redos_listed:
            number = redos_listed.pop(0)
            return f"Paper redo {number}: {redo_question(number)}" + block(task=redo_question(number)), False
        if "BACK" in learner:
            return "Welcome back. " + THIRD + block(task=THIRD), False
    if "PARTLY" in learner and open_task[0]:
        return f"Partly: the method is right, the arithmetic is not. Next: {FIRST}" + block(
            answer="partly", skill="arithmetic", note="Right method, slipped in the arithmetic.", task=FIRST), False
    if "DECLINE" in learner and open_task[0]:
        return f"We can leave that one for another day. Next: {SECOND}" + block(
            answer="declined", skill="sign of b", note="Left for another day.", task=SECOND), False
    if course[0] == "stats":
        if open_task[0] == STATS_FIRST:
            if re.search(r"(?<![\d.])2(?:\.0+)?(?![\d.])", learner):
                return f"Right: s/√n = 10/5 = 2 minutes. Next step. {STATS_SECOND}" + block(
                    answer="right", skill="standard error of a mean", note="Divided s by the root of n.",
                    task=STATS_SECOND, steps=STATS_DONE, cold=True), False
            if re.search(r"\d", learner):
                return f"Not quite: the standard error is s/√n, here 10/√25 = 2. Try it once more. {STATS_FIRST}" + block(
                    answer="wrong", skill="standard error of a mean", note="Did not divide by the root of n.",
                    task=STATS_FIRST), False
        if open_task[0] == STATS_SECOND and re.search(r"4\.1", learner):
            return "Right: 2.064 × 2 ≈ 4.13 minutes, so the interval is 47.9 to 56.1." + block(
                answer="right", skill="margin of error", note="Multiplied t* by the standard error.", cold=True), False
        if open_task[0] is None and (learner.startswith("/magnesium:") or "Open task: none" in state
                                     or not re.search(r"\d", learner)):
            return f"Let's start with the standard error. {STATS_FIRST}" + block(
                note="Lesson start.", task=STATS_FIRST, steps=STATS_STEPS), False
    if "Km = 2" in learner:
        marked = dict(answer="right", skill="reading Km from a plot", note="Read Km off the x intercept.",
                      slow="OVERTIME" in learner, next=NEXT_REDO, cold="TAUGHT" not in learner)
        if redos_listed:
            number = redos_listed.pop(0)
            return f"Right: Km is 2. Paper redo {number}: {redo_question(number)}" + block(
                task=redo_question(number), **marked), False
        return f"Right: Km is 2. {THIRD}" + block(task=THIRD, **marked), False
    if "REWORD" in learner:
        return "Paper redo 1: Read Km off a Lineweaver-Burk plot that crosses the x axis at −0.5." + block(
            task="Read Km off a Lineweaver-Burk plot that crosses the x axis at −0.5."), False
    if "MENTION" in learner:
        return f"First a warm-up, then paper redo 2. {FIRST}" + block(task=FIRST), False
    if "Km = 0.5" in learner:
        return "Not quite: Km is minus one over the intercept. This one comes back after a repair." + block(
            answer="wrong", skill="reading Km from a plot", note="Took the intercept itself as Km."), False
    if "hint" in learner.lower():
        last_kind[0] = "help"
        return "Look at the sign in front of the 5." + block(help="hint"), False
    if "b = -5" in learner or "b = −5" in learner:
        return f"Right: the sign goes with the number. {THIRD}" + block(
            answer="right", skill="sign of b", note="Kept the sign.", task=THIRD, steps=DONE,
            cold="COLD" in learner), False
    if "b = 5" in learner:
        return f"Not quite: b keeps its minus sign, so b = −5. Try this one: {SECOND}" + block(
            answer="wrong", skill="sign of b", kind="reading coefficients", note="Dropped the sign of b.",
            task=SECOND, memory={"skill": "sign of b", "text": "Drops the minus sign of b."}), False
    if learner.startswith("/magnesium:"):
        return f"Let's start. {FIRST}" + block(task=FIRST), False
    return "Go on." + block(note="A comment."), False


last_learner = [""]
plan_path = [None]
course = [None]
open_task = [None]
due_open = [False]
warned = [False]
last_kind = [None]
memory_ids = []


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
    last_kind[0] = None
    just_posed[0] = None
    just_answered[0] = None
    asked_again = not learner and "Write only the corrected turn block" in state
    reply, slow = reply_for(with_the_windows_lines(learner), state)
    if not asked_again:
        if just_posed[0]:
            open_task[0] = just_posed[0]
        elif just_answered[0] and just_answered[0] != "declined":
            open_task[0] = None
    if last_kind[0] is None and not asked_again:
        due_open[0] = bool(re.search(r"(Quick check|Paper redo) \d+:", reply))
        warned[0] = False
    if quits("before"):
        os._exit(3)
    if quits("during"):
        say_some(reply[:24])
        time.sleep(0.3)
        os._exit(3)
    mode = next((m for m in ("RESTART", "CUTSHORT") if m in learner), None)
    if not say(reply, slow, mode):
        emit({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user]"}]}})
        result(None, "error_during_execution")
        return
    result(reply)
    if quits("after"):
        time.sleep(0.3)
        os._exit(3)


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
    running = {"model": flag_value("--model") or "default", "effort": flag_value("--effort") or None}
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
            if subtype == "set_model":
                running["model"] = message["request"].get("model")
            elif subtype == "apply_flag_settings":
                running["effort"] = message["request"].get("settings", {}).get("effortLevel")
            elif subtype == "get_settings":
                response = {"applied": {"model": running["model"], "effort": running["effort"]}}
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
