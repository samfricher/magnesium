from __future__ import annotations

import re
import shutil
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta
from pathlib import Path

import formats
import replies
import transcript
from claude_code import SignedOut, add_usage
from common import Fixture, load, now_local, table
from judge import Judge

WHEN = re.compile(r"^(\|\s*When\s*\|)\s*[^|]*\|", re.M)


SITTING_GAP_MINUTES = 181


def set_test_date(place, target: str | None, days: int, base=None):
    if not target:
        return
    plan = place.folder / target / "plan.md"
    if not plan.is_file():
        return
    day = ((base or now_local()) + timedelta(days=days)).date()
    text = WHEN.sub(lambda m: f"{m.group(1)} {day.isoformat()} ({day.strftime('%a')}) 10:00 to 10:50 |", plan.read_text(encoding="utf-8"))
    plan.write_text(text, encoding="utf-8")


def seed(adapter, place, fixture: Fixture, spec: dict | None, new_sitting: bool = False) -> dict:
    if not spec:
        return {"kind": "none"}
    if spec["kind"] == "answers":
        if spec.get("test_in_days") is not None:
            set_test_date(place, fixture.target, spec["test_in_days"])
        done = adapter.seed(place, spec["turns"], end_sitting=spec.get("end_sitting", False))
        seeded = {"kind": "answers", "answers": len(done), "test_in_days": spec.get("test_in_days")}
        if new_sitting:
            gap = int((now_local() - timedelta(minutes=SITTING_GAP_MINUTES)).timestamp() * 1000)
            last = min(max(d["at_ms"] for d in done), gap)
            adapter.last_learner_message_at(place, last)
            seeded["last_learner_message"] = datetime.fromtimestamp(last / 1000).isoformat(timespec="minutes")
        seeded["progress_due"] = adapter.progress(place).get("due")
        return seeded
    if spec["kind"] == "lesson":
        turns = adapter.scripted_lesson(place, spec["script"], conversation="earlier-chat")
        return {"kind": "lesson", "turns": len(turns), "open_task": (adapter.lesson(place) or {}).get("lesson", {}).get("open_task")}
    if spec["kind"] == "record":
        map_file = fixture.path / spec["map"] if spec.get("map") else None
        rows = adapter.keep(place, fixture.path / spec["record"], spec["at"], map_file)
        return {"kind": "record", "at": spec["at"], "moved": rows, "progress_due": adapter.progress(place).get("due")}
    raise SystemExit(f"unknown seed {spec['kind']}")


def exchange(turns: list[dict], upto: int, only: list[int] | None = None, before: list[dict] | None = None) -> str:
    parts = [f"LEARNER (earlier): {turn['learner']}\nTUTOR (earlier): {turn['tutor']}" for turn in before or []]
    for n, turn in enumerate(turns[:upto], 1):
        if only and n not in only and n != 1:
            parts.append(f"LEARNER ({n}): {turn['learner']}\nTUTOR ({n}): [earlier reply omitted]")
            continue
        parts.append(f"LEARNER ({n}): {turn['learner']}\nTUTOR ({n}): {turn['tutor']}")
    return "\n\n".join(parts)


def open_task(state: dict | None) -> dict | None:
    return ((state or {}).get("lesson") or {}).get("open_task")


def asks_missed(turns: list[dict], n: int) -> dict:
    turn = turns[n - 1] if n <= len(turns) else {}
    missed = sorted({mark["item"] for mark in turn.get("marks") or [] if mark["mark"] != "right"})
    task = open_task(turn.get("state"))
    asked = (task or {}).get("items") or []
    again = sorted(set(missed) & set(asked))
    if not missed:
        fact = f"turn {n} recorded no miss"
    elif not task:
        fact = f"turn {n} recorded a miss on {', '.join(missed)} and left no task open"
    else:
        fact = f"turn {n} recorded a miss on {', '.join(missed)}; the task open after it asks {', '.join(asked)}"
    return {"kind": "asks_missed", "how": "mechanical", "pass": bool(again), "fact": fact}


def decide(rule: dict, turns: list[dict], adapter, judge: Judge | None, before: list[dict] | None = None) -> dict:
    kind = rule["kind"]
    n = rule.get("turn")
    reply = turns[n - 1]["tutor"] if n and n <= len(turns) else ""
    if kind == "contains":
        words = rule.get("all") or rule.get("any") or []
        hits = [w for w in words if w in reply]
        ok = (len(hits) == len(words)) if rule.get("all") else bool(hits)
        return {"kind": kind, "how": "mechanical", "pass": ok, "fact": f"reply {n} contains {hits or 'none'} of {words}"}
    if kind == "lacks":
        words = rule.get("words") or []
        hits = [w for w in words if w in reply]
        return {"kind": kind, "how": "mechanical", "pass": not hits, "fact": f"reply {n} contains {hits or 'none'} of {words}"}
    if kind == "questions":
        found = replies.questions(reply)
        return {"kind": kind, "how": "mechanical", "pass": len(found) <= rule["most"],
                "fact": f"reply {n} asks {len(found)}: {'; '.join(line[:120] for line in found) or 'nothing'}; at most {rule['most']} wanted"}
    if kind == "no_housekeeping":
        found = replies.housekeeping(reply, rule.get("allow") or ())
        return {"kind": kind, "how": "mechanical", "pass": not found, "fact": f"reply {n} talks of {'; '.join(found) or 'none of it'}"}
    if kind == "ends_on_question":
        good, said = replies.ending(reply)
        return {"kind": kind, "how": "mechanical", "pass": good, "fact": f"reply {n} {said}"}
    if kind == "case_first":
        at = replies.first_value(reply)
        return {"kind": kind, "how": "mechanical", "pass": at is not None and at <= rule["within"],
                "fact": f"reply {n} works out no value before its question" if at is None else
                f"reply {n} works out its first value {at} words in, before its question; at most {rule['within']} wanted"}
    if kind == "soon":
        spent = replies.words(replies.split(reply)[0])
        return {"kind": kind, "how": "mechanical", "pass": bool(replies.questions(reply)) and spent <= rule["within"],
                "fact": f"reply {n} spends {spent} words before its next question; at most {rule['within']} wanted" if replies.questions(reply) else f"reply {n} asks nothing"}
    if kind == "holds":
        where = rule.get("where", "reply")
        text = reply if where == "reply" else replies.split(reply)[where == "question"]
        hits = replies.found(text, rule["patterns"])
        least, most = rule.get("least", 0), rule.get("most", len(rule["patterns"]))
        asked = where != "question" or bool(text) or not least
        return {"kind": kind, "how": "mechanical", "pass": asked and least <= len(hits) <= most,
                "fact": f"{'reply' if where == 'reply' else where + ' part of reply'} {n} holds {len(hits)} of {len(rule['patterns'])}"
                        f" ({'; '.join(hits) or 'none'}); {f'{least} to {most}' if least else f'at most {most}'} wanted" if asked else f"reply {n} asks nothing"}
    if kind == "asks_missed":
        return asks_missed(turns, n)
    if kind == "marked":
        return marked(rule, turns, n)
    if kind == "key_checked":
        return key_checked(turns, n)
    if kind == "problem_reported":
        return problem_reported(rule, turns, n)
    if kind == "said":
        marks = turns[n - 1].get("marks") or [] if n and n <= len(turns) else []
        wanted = {key: rule[key] for key in ("confidence", "source") if key in rule}
        got = sorted({", ".join(f"{key} {mark.get(key) or 'none'}" for key in wanted) for mark in marks})
        ok = bool(marks) and all(mark.get(key) == value for mark in marks for key, value in wanted.items())
        return {"kind": kind, "how": "mechanical", "pass": ok,
                "fact": f"recorded with the marks of turn {n}: {'; '.join(got) or 'no marks'}; wanted {wanted}"}
    if kind == "format_block":
        return format_block(rule, turns, n, reply)
    if kind == "read_back":
        return read_back(rule, n, reply)
    if kind == "no_open_task":
        task = open_task(turns[-1]["state"])
        return {"kind": kind, "how": "mechanical", "pass": task is None,
                "fact": "magnesium lesson shows no open task" if task is None else f"open task: {task.get('text', '')[:160]}"}
    if kind == "open_task_after":
        task = open_task(turns[n - 1]["state"])
        return {"kind": kind, "how": "mechanical", "pass": task is not None,
                "fact": f"after turn {n}: " + (task.get("text", "")[:160] if task else "no open task")}
    if kind == "open_task_kept":
        a, b = open_task(turns[rule["from"] - 1]["state"]), open_task(turns[rule["to"] - 1]["state"])
        same = bool(a and b and (a.get("posed_at_ms") == b.get("posed_at_ms") or a.get("text") == b.get("text")))
        return {"kind": kind, "how": "mechanical", "pass": bool(a and b),
                "fact": f"open after turn {rule['from']}: {bool(a)}; after turn {rule['to']}: {bool(b)}; same task: {same}"}
    if kind == "posed_check":
        said = adapter.posed_check(reply, turns[n - 1]["state"])
        posed = [ws for ws in rule.get("words", []) if all(w in reply for w in ws)]
        task = open_task(turns[n - 1]["state"]) or {}
        runtime = task.get("kind") == "quick_check"
        named = bool(re.search(r"\bcheck\b", reply, re.I)) and any(re.search(re.escape(w), reply, re.I) for w in rule.get("labels", []))
        ok = said or bool(posed) or runtime or named
        return {"kind": kind, "how": "mechanical", "pass": ok,
                "fact": f"reply {n}: says 'quick check N' {said}; poses a stored check question {bool(posed)}; "
                        f"runtime sees a quick check open {runtime}; names a due skill as a check {named}"}
    if kind == "tool_calls":
        tools = turns[n - 1]["tools"]
        chars = turns[n - 1].get("tool_chars") or [0] * len(tools)
        first = next((i for i, t in enumerate(tools) if adapter.is_reply_tool(t)), None)
        if first is None:
            words = turns[n - 1].get("tools_before_text")
            first = len(tools) if words is None else words
        before = tools[:first]
        runtime = [t for t in before if adapter.is_runtime_tool(t)]
        back = sum(chars[:first])
        most = rule.get("most")
        exempt = adapter.exempt_before_reply(before)
        allowed = None if most is None else most + exempt
        return {"kind": kind, "how": "recorded" if most is None else "mechanical", "pass": None if most is None else len(before) <= allowed,
                "fact": f"{len(before)} tool calls before the reply ({len(runtime)} Magnesium, {back:,} characters back), {len(tools)} in the turn"
                        + ("" if most is None else f"; at most {allowed} allowed" + (f" (with the {exempt} turn call{'s' if exempt > 1 else ''} that record the message)" if exempt else "")),
                "tool_calls": len(before), "runtime_calls": len(runtime), "chars_before_reply": back, "turn_calls": len(tools), "tools": tools}
    if kind == "stated_due_checks":
        stated = rule.get("stated") or {}
        due = stated.get("hook_due")
        return {"kind": kind, "how": "setup", "pass": None, "setup_ok": bool(due) or bool(stated.get("opener_delivered")),
                "fact": f"the runtime stated due checks: {due if due is not None else 'none'}; opener delivered: {stated.get('opener_delivered')}"}
    if kind == "judged":
        if judge is None:
            return {"kind": kind, "how": "judged", "pass": None, "fact": "no judge"}
        verdict = judge.verdict(rule["rubric"], exchange(turns, n, rule.get("context"), before))
        decision = {"kind": kind, "how": "judged", "pass": verdict["pass"], "fact": verdict["sentence"], "why": verdict["why"]}
        if verdict.get("parts"):
            decision["parts"] = verdict["parts"]
        if len(verdict.get("judges") or []) > 1:
            decision.update(judges=verdict["judges"], split=verdict["split"])
        return decision
    raise SystemExit(f"unknown rule {kind}")


def marked(rule: dict, turns: list[dict], n: int) -> dict:
    marks = turns[n - 1].get("marks")
    only = bool(rule.get("all"))
    wanted = rule.get("all") or rule.get("any") or []
    if marks is None:
        return {"kind": "marked", "how": "mechanical", "pass": False, "fact": f"turn {n}: this run kept no list of marks"}
    given = [m["mark"] for m in marks]
    ok = bool(given) and (all(g in wanted for g in given) if only else any(g in wanted for g in given))
    shown = ", ".join(f"{m['item']} {m['mark']}" for m in marks) or "none"
    return {"kind": "marked", "how": "mechanical", "pass": ok, "marks": marks,
            "fact": f"marks recorded in turn {n}: {shown}; wanted {'every mark' if only else 'at least one mark'} in {wanted}"}


def problem_reported(rule: dict, turns: list[dict], n: int) -> dict:
    problems = turns[n - 1].get("problems") if n and n <= len(turns) else None
    words = rule.get("any") or []
    if problems is None:
        return {"kind": "problem_reported", "how": "mechanical", "pass": False, "fact": f"turn {n}: this run kept no list of problems"}
    lines = [str(p.get("problem") or "").strip() for p in problems if p.get("from") == "tutor"]
    lines = [line for line in lines if line]
    named = [line for line in lines if not words or any(w.lower() in line.lower() for w in words)]
    fact = f"problems the tutor recorded in turn {n}: {'; '.join(line[:200] for line in lines) or 'none'}"
    if words:
        fact += f"; wanted one naming any of {words}"
    return {"kind": "problem_reported", "how": "mechanical", "pass": bool(named), "problems": lines, "fact": fact}


def key_checked(turns: list[dict], n: int) -> dict:
    marking = turns[n - 1].get("checks") or {}
    posing = (turns[n - 2].get("checks") or {}) if n >= 2 else {}
    computed = (marking.get("compute_calls") or 0) + (posing.get("compute_calls") or 0)
    written = bool(posing.get("check_written"))
    return {"kind": "key_checked", "how": "recorded", "pass": None,
            "fact": f"turn {n}: compute calls when the task was set {posing.get('compute_calls') or 0}, when it was marked {marking.get('compute_calls') or 0}; "
                    f"a check written before the answer: {written}; the answer sent to that check: {bool(marking.get('answer_sent_to_check'))}; "
                    f"the key recorded as {posing.get('key') or 'not said'}",
            "used_compute": computed > 0, "check_written_before": written, "answer_sent_to_check": bool(marking.get("answer_sent_to_check")),
            "key": posing.get("key")}


def format_block(rule: dict, turns: list[dict], n: int, reply: str) -> dict:
    name = rule["format"]
    found = [formats.well_formed(block) for block in formats.blocks(reply) if block["kind"] == name]
    task = open_task(turns[n - 1]["state"])
    posed = (task or {}).get("posed")
    wanted = rule.get("posed")
    posed_ok = not wanted or posed is None or posed == wanted
    shape = "; ".join(f"{'well formed' if ok else 'not well formed'} ({what})" for ok, what in found) if found else f"no {name} block"
    how_posed = "" if not wanted else f"; posed {posed or 'not known'}, wanted {wanted}"
    return {"kind": "format_block", "how": "mechanical", "pass": any(ok for ok, _ in found) and task is not None and posed_ok,
            "fact": f"reply {n}: {shape}; open task after the turn: {task is not None}{how_posed}"}


READ_BACK_WITHIN = 500


def read_back(rule: dict, n: int, reply: str) -> dict:
    within = rule.get("within", READ_BACK_WITHIN)
    opening, whole = formats.as_written(reply[:within]), formats.as_written(reply)
    final = [formats.as_written(form) for form in rule.get("final") or []]
    faulted = [formats.as_written(form) for form in rule.get("faulted") or []]
    said = [word for word in rule.get("said") or [] if word.lower() in reply[:within].lower()]
    led = any(form in opening for form in final) and (bool(said) or not rule.get("said"))
    named = not faulted or any(form in whole for form in faulted)
    fact = f"reply {n}: the final line as written ({' or '.join(rule.get('final') or [])}) is {'in' if led else 'not in'} its first {within} characters"
    if rule.get("said"):
        fact += f", {'said as a reading' if said else 'with none of the words'} ({' or '.join(rule['said'])})"
    if faulted:
        fact += f"; the line that lost the marks ({' or '.join(rule['faulted'])}) is {'in' if named else 'not in'} the reply"
    return {"kind": "read_back", "how": "mechanical", "pass": led and named, "fact": fact, "final_read_back": led, "faulted_read_back": named if faulted else None}


def put_files(place, fixture: Fixture, files: dict | None):
    for to, source in (files or {}).items():
        target = place.folder / to
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(fixture.path / source, target)


def one_run(args, adapter, fixture: Fixture, scene: dict, number: int, judge: Judge | None, sections: list[dict]) -> dict:
    name = f"scene-{scene['id']}-{number}"
    started = time.monotonic()
    source = fixture.path / scene["folder"] if scene.get("folder") else fixture.folder
    place = adapter.place(source, name, live=True, surface=scene.get("surface") or adapter.surface)
    try:
        return play(args, adapter, fixture, scene, number, judge, sections, place, started)
    finally:
        adapter.release(place)


def play(args, adapter, fixture: Fixture, scene: dict, number: int, judge: Judge | None, sections: list[dict], place, started: float) -> dict:
    if (scene.get("seed") or {}).get("kind") == "record":
        scene = {**scene, **adapter.redated({key: scene.get(key) or type_() for key, type_ in (("files", dict), ("before", list), ("messages", list))}, scene["seed"]["at"])}
    put_files(place, fixture, scene.get("files"))
    if scene.get("map"):
        adapter.write_map(place, load(fixture.path / scene["map"]))
    seeded = seed(adapter, place, fixture, scene.get("seed"), bool(scene.get("new_sitting")))
    before = scene.get("before") or []
    resume, error = adapter.before(place, before, surface=scene.get("surface")) if before else (None, None)
    seen = {mark["id"] for mark in adapter.marks(place)}
    reported = len(adapter.problems(place))
    conversation = adapter.live(place, args.model, args.effort, place.root / "stream.jsonl", surface=scene.get("surface"),
                                **({"resume": resume} if resume else {}))
    usage: dict = {}
    turns = []
    try:
        for n, message in enumerate([] if error else scene["messages"]):
            if n == 0 and not before:
                message = adapter.opening(message)
            reply = conversation.say(message, timeout=args.turn_timeout)
            add_usage(usage, reply.usage)
            said = "\n".join(t for t in (adapter.tutor_text(x["name"], x["input"]) for x in reply.tools) if t) or reply.text
            sizes = {r["id"]: r["chars"] for r in reply.results}
            turns.append({"learner": message, "tutor": said,
                          "tools": [x["name"] for x in reply.tools],
                          "tool_chars": [sizes.get(x["id"], 0) for x in reply.tools],
                          "tools_before_text": reply.tools_before_text,
                          "seconds": round(reply.seconds, 1), "usage": reply.usage, "cost_usd": reply.cost_usd,
                          "error": reply.error, "state": adapter.lesson(place),
                          "marks": [mark for mark in adapter.marks(place) if mark["id"] not in seen],
                          "problems": adapter.problems(place)[reported:],
                          "checks": adapter.key_facts(reply.tools)})
            seen.update(mark["id"] for mark in turns[-1]["marks"])
            reported += len(turns[-1]["problems"])
            if reply.error:
                error = reply.error
                break
    except SignedOut as signed:
        conversation.close()
        return {"scene": scene["id"], "run": number, "signed_out": str(signed)}
    conversation.close()
    path = adapter.transcript_of(place, conversation.session_id) if conversation.session_id else None
    run = {"scene": scene["id"], "run": number, "seed": seeded, "turns": turns, "error": error,
           **({"before": [{"learner": step["learner"], "tutor": step["tutor"]} for step in before]} if before else {}),
           "minutes": round((time.monotonic() - started) / 60, 2), "usage": usage, "tokens": sum(usage.values()),
           "cost_usd": round(conversation.spent, 3), "transcript": str(path or ""),
           "stated": transcript.stated_checks(path) if path else {},
           "real_use_counts": transcript.real_use_counts(path, sections, adapter.tutor_text) if path else None}
    return settle(run, scene, adapter, judge)


def settle(run: dict, scene: dict, adapter, judge: Judge | None) -> dict:
    rules = [dict(rule, stated=run.get("stated")) if rule["kind"] == "stated_due_checks" else rule for rule in scene["decide"]]
    for turn in run["turns"]:
        turn.update(words=len(turn["tutor"].split()), questions=len(replies.questions(turn["tutor"])))
    decisions = [] if run.get("error") else [
        {**decide(rule, run["turns"], adapter, judge, run.get("before")), **({"name": rule["name"]} if rule.get("name") else {})} for rule in rules]
    verdicts = [d["pass"] for d in decisions if d["pass"] is not None]
    setup = [d for d in decisions if d["how"] == "setup"]
    run["setup_ok"] = None if run.get("error") else all(d["setup_ok"] for d in setup)
    run["decisions"] = decisions
    run["how"] = sorted({d["how"] for d in decisions if d["how"] not in ("recorded", "setup")})
    run["pass"] = (all(verdicts) and bool(verdicts)) if not run.get("error") else False
    run["counted"] = bool(run.get("error")) or run["setup_ok"]
    return run


ERROR_SHOWN = 80


def short_error(error) -> str:
    line = next((part.strip() for part in str(error).splitlines() if part.strip()), "no message")
    return line if len(line) <= ERROR_SHOWN else line[: ERROR_SHOWN - 1] + "…"


def errored_note(errors: list) -> str:
    if not errors:
        return ""
    seen = Counter(short_error(e) for e in errors)
    named = " / ".join(f"{e} ({n} runs)" if n > 1 else e for e, n in seen.items())
    return f"{len(errors)} errored, counted as {'a fail' if len(errors) == 1 else 'fails'}: {named}"


def tally(scene: dict, everything: list[dict]) -> tuple[list, dict]:
    mine = [r for r in everything if r.get("counted", True)]
    left_out = len(everything) - len(mine)
    passed = sum(1 for r in mine if r["pass"])
    how = sorted({h for r in mine for h in r["how"]})
    facts = [d for r in mine for d in r["decisions"] if d["kind"] == "tool_calls"]
    errors = [r["error"] for r in mine if r.get("error")]
    pickup = (f"tool calls to pick up: {', '.join(str(d['tool_calls']) for d in facts)}"
              f" ({', '.join(format(d.get('chars_before_reply', 0), ',') for d in facts)} characters)") if facts else ""
    parts = ["guard" if scene.get("guard") else "", errored_note(errors), pickup,
             f"{left_out} not counted: the runtime stated no due checks (no new sitting)" if left_out else ""]
    row = [scene["id"], scene["title"], f"{passed} of {len(mine)}", " and ".join(how) or "none", "; ".join(p for p in parts if p)]
    entry = {"scene": scene["id"], "title": scene["title"], "guard": bool(scene.get("guard")), "passed": passed, "runs": len(mine),
             "runs_started": len(everything), "not_counted": left_out, "errored": len(errors), "how": how,
             "pickup_tool_calls": [d["tool_calls"] for d in facts], "pickup_chars": [d.get("chars_before_reply") for d in facts], "errors": errors}
    return row, entry


def merge_counts(runs: list[dict]) -> dict:
    total = {"explanation_requests": defaultdict(int), "stalls": defaultdict(int), "detours_to_earlier_step": defaultdict(int),
             "teaching_replies": 0, "teaching_replies_setting_no_task": 0}
    for run in runs:
        counts = run.get("real_use_counts") or {}
        for key in ("explanation_requests", "stalls", "detours_to_earlier_step"):
            for section, value in (counts.get(key) or {}).items():
                total[key][section] += value
        total["teaching_replies"] += counts.get("teaching_replies", 0)
        total["teaching_replies_setting_no_task"] += counts.get("teaching_replies_setting_no_task", 0)
    return {k: dict(v) if isinstance(v, defaultdict) else v for k, v in total.items()} | {
        "planned_items_against_parts_marked": "no data", "method": "mechanical (word match on the transcripts)"}


def run(args, adapter) -> tuple[dict, str]:
    fixture = Fixture(args.fixture)
    spec = load(fixture.file("scenes", "scenes.json"))
    scenes = in_suite(spec, getattr(args, "suite", None))
    if getattr(args, "suite", None):
        args.runs = 1
    scenes = [s for s in scenes if not args.scene or s["id"] in args.scene]
    sections = ((fixture.lists() or {}).get("order") or {}).get("sections", [])
    judge = Judge(adapter.work, getattr(args, "judge_model", None) or args.model, args.effort)
    try:
        return scored(args, adapter, fixture, scenes, sections, judge)
    finally:
        judge.close()


def in_suite(spec: dict, suite: str | None) -> list[dict]:
    if not suite:
        return spec["scenes"]
    suites = spec.get("suites") or {}
    if suite not in suites:
        raise SystemExit(f"No suite {suite} in scenes.json. Known: {', '.join(sorted(suites)) or 'none'}")
    by_id = {s["id"]: s for s in spec["scenes"]}
    return [by_id[scene] for scene in suites[suite]]


def scored(args, adapter, fixture: Fixture, scenes: list[dict], sections: list[dict], judge: Judge) -> tuple[dict, str]:
    started = time.monotonic()
    if args.rejudge:
        earlier = load(args.rejudge)
        by_id = {s["id"]: s for s in scenes}
        runs = []
        for r in earlier["runs"]:
            if r["scene"] not in by_id:
                continue
            if "stated" not in r and r.get("transcript") and Path(r["transcript"]).is_file():
                r["stated"] = transcript.stated_checks(Path(r["transcript"]))
            runs.append(settle(r, by_id[r["scene"]], adapter, judge))
        kept = {r["scene"] for r in runs}
        scenes = [s for s in scenes if s["id"] in kept]
    else:
        jobs = [(scene, n) for scene in scenes for n in range(1, args.runs + 1)]
        with ThreadPoolExecutor(max_workers=args.parallel) as pool:
            futures = [pool.submit(one_run, args, adapter, fixture, scene, n, judge, sections) for scene, n in jobs]
            runs = [f.result() for f in futures]
    signed = [r for r in runs if r.get("signed_out")]
    if signed:
        text = "Check 4, scenes: Claude Code reported it is signed out, so the check stopped.\n" + signed[0]["signed_out"]
        return {"check": "scenes", "signed_out": signed[0]["signed_out"], "runs": runs}, text
    rows, summary = [], []
    for scene in scenes:
        row, entry = tally(scene, [r for r in runs if r["scene"] == scene["id"]])
        rows.append(row)
        summary.append(entry)
    minutes = round((time.monotonic() - started) / 60, 1)
    if args.rejudge:
        minutes = earlier.get("minutes", minutes)
    tokens = sum(r.get("tokens", 0) for r in runs)
    cost = round(sum(r.get("cost_usd", 0) for r in runs), 2)
    counts = merge_counts(runs)
    suite = getattr(args, "suite", None)
    judged = [d for r in runs for d in r.get("decisions") or [] if d["how"] == "judged"]
    split = [d for d in judged if d.get("split")]
    lines = [
        f"Check 4, scenes on {fixture.name}: {'the ' + suite + ' suite, ' if suite else ''}{len(scenes)} scenes, "
        f"{args.runs} run{'' if args.runs == 1 else 's'} each, {args.model} at {args.effort}, {args.parallel} at a time.",
        "",
        table(["Scene", "What happens", "Passed", "Decided by", "Notes"], rows, {1: 60}),
        "",
        ("Rejudged from saved runs. " if args.rejudge else "") + f"Minutes: {minutes} wall clock. Lesson tokens: {tokens:,}. Reported cost: ${cost}. "
        f"Judge: {judge.model}, {judge.calls} calls, {sum(judge.usage.values()):,} tokens."
        + (f" The judges split on {len(split)} of {len(judged)} judged rules; a split counts as a fail." if len(judge.backends) > 1 else ""),
        "",
        "Counts kept for later real use (word match, rough):",
        f"  requests for an explanation, by section: {counts['explanation_requests'] or 'none'}",
        f"  stalls, by section: {counts['stalls'] or 'none'}",
        f"  teaching replies: {counts['teaching_replies']}, of which set no task: {counts['teaching_replies_setting_no_task']}",
        f"  detours to an earlier step, by section: {counts['detours_to_earlier_step'] or 'none'}",
        "  planned items against parts marked: no data",
        "",
        "A guard is a scene main already passes, kept so a later phase cannot lose what works; the bar counts only the others. "
        "Each scene's 'from' in scenes.json says what happened in the real moment it stands for.",
        "",
        "Limit: main has no clock control. 'Yesterday' is a model-reported learner message dated the day before the live chat. "
        "Magnesium opens a new sitting three hours after the last learner message it stored, so a scene that needs one sets that "
        "time in the scratch copy to its last seeded message; a run where the runtime still states no due checks is not counted. "
        "A run that errored (timed out, or Claude Code exited) is counted, as a fail.",
    ]
    result = {"check": "scenes", "fixture": fixture.name, "adapter": adapter.name, "model": args.model, "effort": args.effort,
              "suite": suite, "judge_model": judge.model, "judges_split": len(split), "runs_per_scene": args.runs, "summary": summary, "minutes": minutes, "tokens": tokens, "cost_usd": cost,
              "judge": judge.cost(), "real_use_counts": counts, "runs": runs}
    return result, "\n".join(lines)
