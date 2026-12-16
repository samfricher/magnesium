#!/usr/bin/env python3

import asyncio
import json
import os
import re
import sqlite3
import subprocess
import sys
import time
from datetime import date, datetime, timedelta
from pathlib import Path

APP = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(APP.parent))
from ci.native_mcp import NativeMcpClient, TransportLimits

HOST = ["--plugin-version", "0.2.0", "--adapter-protocol-version", "2", "--host-kind", "claude"]
TARGET = "midterm-2"
CARRY = os.environ.get("SCRATCH_CARRY") == "1"
CARRIER = "Exercise 6.18 on $t^*$" if CARRY else "Exercise 6.18"

LECTURES = {
    "week5-sampling.md": """# Week 5: Sampling distributions

## The sampling distribution of a mean

Draw many samples of size n and take each mean. Those means have a distribution of their own.

## Standard error of a mean

The spread of the sample means is the standard error, sigma over the square root of n, estimated by s/sqrt(n).

## The central limit theorem

For a large enough sample the mean is close to normal, whatever the population's shape.

## When x-bar is normal

Exactly normal for a normal population; close to normal for n of 30 or more otherwise.
""",
    "week6-intervals.md": """# Week 6: Confidence intervals

## A t interval for one mean

x-bar plus or minus t* times s/sqrt(n), with n - 1 degrees of freedom.

## Margin of error

Half the interval's width: t* times the standard error.

## What 95% means

The method catches the true mean in 95% of samples; one interval either holds it or not.

## Sample size and width

Four times the sample gives half the width.
""",
    "week7-tests.md": """# Week 7: Hypothesis tests

## Null and alternative hypotheses

The null names a value; the alternative says where else the mean may be.

## The t statistic and its degrees of freedom

t = (x-bar - mu0) / (s/sqrt(n)), with n - 1 degrees of freedom.

## P-values

The chance, if the null holds, of a statistic at least this far out.

## Type I and type II errors

Rejecting a true null, and keeping a false one.

## Tests and intervals agree

A two-sided test at 5% rejects exactly the values a 95% interval leaves out.
""",
    "week8-two-way-tables.md": """# Week 8: Two-way tables

## Conditional distributions

Each row's counts over its total.

## Simpson's paradox

A direction that reverses once a third variable is taken into account.
""",
    "exercises-week6.md": """# Week 6 exercises

## Exercise 6.12

A sample of 16 has mean 41 and s = 8. Give a 95% interval for the mean.

## CARRIER_TITLE

Why does a 99% interval come out wider than a 95% one from the same data?
""".replace("CARRIER_TITLE", CARRIER),
    "course-outline.md": """# Course outline

## Weeks and topics

Sampling, intervals, tests, tables, regression.

## Marking

Two midterms and a final.
""",
}

USES = {
    "Standard error of a mean": ["The sampling distribution of a mean"],
    "The central limit theorem": ["The sampling distribution of a mean"],
    "When x-bar is normal": ["The central limit theorem"],
    "A t interval for one mean": ["Standard error of a mean", "When x-bar is normal"],
    "Margin of error": ["A t interval for one mean"],
    "What 95% means": ["A t interval for one mean"],
    "Sample size and width": ["Margin of error", "Standard error of a mean"],
    "The t statistic and its degrees of freedom": ["Standard error of a mean", "Null and alternative hypotheses"],
    "P-values": ["The t statistic and its degrees of freedom"],
    "Type I and type II errors": ["P-values", "Null and alternative hypotheses"],
    "Tests and intervals agree": ["A t interval for one mean", "P-values"],
    "Exercise 6.12": ["A t interval for one mean"],
    CARRIER: ["Margin of error", "What 95% means"],
}

DAYS_AGO = {
    6: [("The sampling distribution of a mean", "explained"), ("Standard error of a mean", "worked")],
    5: [("Standard error of a mean", "right", "as_source", "none", "sure", None), ("The central limit theorem", "explained")],
    4: [("Standard error of a mean", "right", "new_setting", "none", "sure", None),
        ("The central limit theorem", "partly", "as_source", "hint", "unsure", "said the sample itself becomes normal"),
        ("When x-bar is normal", "explained")],
    3: [("A t interval for one mean", "worked"), ("Margin of error", "explained"),
        ("The central limit theorem", "right", "new_setting", "none", "unsure", None),
        ("Standard error of a mean", "wrong", "new_setting", "none", "sure", "divided 14 by 49, not by 7", "slip")],
    2: [("A t interval for one mean", "right", "as_source", "none", "sure", None),
        ("Margin of error", "wrong", "as_source", "none", "sure", "gave the whole width, not half", "gap"),
        ("What 95% means", "explained"),
        ("Exercise 6.12", "right", "as_source", "none", "unsure", None)],
    1: [("Margin of error", "right", "step_supplied", "step", "unsure", None),
        ("What 95% means", "partly", "as_source", "none", "guess", "read 95% as the chance this interval holds the mean", "gap"),
        ("A t interval for one mean", "partly", "new_setting", "none", "sure", "copied s as 1.4, not 14", "slip"),
        ("Null and alternative hypotheses", "explained"),
        ("When x-bar is normal", "right", "as_source", "none", "sure", None)],
}

CRAM = os.environ.get("SCRATCH_CRAM") == "1"
if CRAM:
    DAYS_AGO[1] += [("Null and alternative hypotheses", "wrong", "as_source", "none", "unsure", "swapped the two hypotheses"),
                    ("The sampling distribution of a mean", "partly", "as_source", "none", "unsure", "gave the spread of the data"),
                    (CARRIER, "wrong", "as_source", "none", "guess", None),
                    ("The t statistic and its degrees of freedom", "wrong", "as_source", "none", "unsure", "used n, not n minus 1"),
                    ("P-values", "partly", "as_source", "none", "unsure", "read it as the chance the null is true"),
                    ("Type I and type II errors", "wrong", "as_source", "none", "guess", None)]

if os.environ.get("SCRATCH_SURE") == "1":
    DAYS_AGO[9] = [(title, "right", "as_source", "none", "sure", None)
                   for title in ("The sampling distribution of a mean", "When x-bar is normal", "Null and alternative hypotheses", "P-values")]
    DAYS_AGO[8] = [("The sampling distribution of a mean", "right", "new_setting", "none", "unsure", None),
                   ("When x-bar is normal", "right", "new_setting", "none", "unsure", None),
                   ("Null and alternative hypotheses", "wrong", "as_source", "none", "unsure", "swapped the two hypotheses", "gap"),
                   ("P-values", "partly", "as_source", "none", "guess", "read it as the chance the null is true", "gap")]

if CARRY:
    moved = ("Margin of error", "What 95% means")
    DAYS_AGO[1] = [event for event in DAYS_AGO[1] if event[0] not in moved]
    DAYS_AGO[3] += [("What 95% means", "explained")]
    DAYS_AGO[2] = [event for event in DAYS_AGO[2] if event[0] != "What 95% means"]
    DAYS_AGO[2] += [("What 95% means", "partly", "as_source", "none", "guess", "read 95% as the chance this interval holds the mean", "gap")]

NOTICED = os.environ.get("SCRATCH_NOTICED") == "1"
LESSON = [
    (2, 40, "question", "What 95% means", "gap", "so there is a 95% chance the mean is inside this one?",
     "I get 37.7 to 46.3. So there is a 95% chance the mean is inside this one?",
     "nets and one fish: the fish stays put, 95 nets in 100 catch it",
     "Not quite: the mean does not move, the interval does.\n\nThink of **throwing nets at one fish that stays put**. Each sample throws a new net "
     "$\\bar{x} \\pm t^* \\cdot s/\\sqrt{n}$, and 95 nets in every 100 catch it. The net in your hand either has the fish or it does not.\n\n"
     "**Your turn.** In one sentence: what is the 95% a percentage of?"),
    (1, 30, "explain", "What 95% means", None, None,
     "I still say it as a chance about my interval. Can you show me another way?",
     "100 students, 100 samples: count how many of their intervals hold 50",
     "Give 100 students their own sample from a population whose mean is 50. Each works out an interval. Line the 100 intervals up: about 95 cross 50, "
     "and about 5 miss it.\n\nThat count is the 95%. It is a record of the **method**, so it was true before you drew your sample."),
]
LARGER = (1, 50, "Exercise 6.12", "What 95% means", "wrote \"95 of 100 samples give an interval that holds the mean\"",
          "41 ± 2.131 × 2 gives 36.7 to 45.3. 95 of 100 samples give an interval that holds the mean, so I would not call it a chance about this one.")

TEST = ("Quiz 2", 7, [("Standard error of a mean", "right", None, None),
                      ("The central limit theorem", "wrong", "used n instead of the square root of n", "gap"),
                      ("Margin of error", "partly", "right method, read t* from the wrong row", "slip")])


def environment(course: Path, conversation: str) -> dict:
    home = course.parent / "home"
    return {
        "PATH": "/usr/bin:/bin",
        "TMPDIR": os.environ.get("TMPDIR", "/tmp"),
        "HOME": str(home),
        "CLAUDE_CONFIG_DIR": str(home / ".claude"),
        "CLAUDE_CODE_SESSION_ID": conversation,
        "MAGNESIUM_SESSION": "on",
    }


async def call(client, tool: str, arguments: dict):
    result = await client.call(tool, arguments)
    if isinstance(result, dict) and "error" in result:
        raise SystemExit(f"scratch-map: {tool} refused: {json.dumps(result['error'])[:900]}")
    return result


async def build_map(course: Path, runtime: Path) -> dict:
    client = NativeMcpClient([str(runtime), "_internal", "mcp-server", *HOST], cwd=str(course), env=environment(course, "scratch-map"),
                             limits=TransportLimits(request_timeout=60.0))
    async with client:
        paths = [f"Study/materials/{name}" for name in LECTURES]
        deadline = time.time() + 60
        while True:
            listed = await call(client, "course_map", {"action": "inventory", "path_prefix": "Study/materials"})
            text = json.dumps(listed)
            if all(f'"{p}"' in text for p in paths) and re.search(r"\b(\d+) of \1\b", text) or time.time() > deadline:
                break
            await asyncio.sleep(0.5)
        await call(client, "course_map", {"action": "add_files", "files": [{"path": p} for p in paths]})
        ids = {}
        for p in paths:
            for item in (await call(client, "course_map", {"action": "read", "file": p})).get("items", []):
                ids[item["title"]] = item["id"]
        at = (date.today() + timedelta(days=1 if CRAM else 10)).isoformat() + " 10:00"
        blocks = [
            ("Sampling distributions", ["week5-sampling.1"], ["Standard error of a mean", "The central limit theorem"], 60, 2),
            ("Confidence intervals", ["week6-intervals.1", "exercises-week6.1"], ["Exercise 6.12", CARRIER], 75, None),
            ("Hypothesis tests", ["week7-tests.1"], [], 75, None),
            ("Practice midterm", [], [], 75, None),
        ]
        await call(client, "course_map", {
            "action": "write", "target": TARGET,
            "facts": {"label": "Midterm 2", "at": at, "length_minutes": 75, "aids": "one page of notes, a calculator",
                      "hours": 1 if CRAM else 9, "hours_said": "about an hour" if CRAM else "about nine hours"},
            "items": [{"id": ids["Exercise 6.12"], "kind": "exercise"}, {"id": ids[CARRIER], "kind": "exercise"},
                      {"kind": "task", "title": "Midterm 2023, timed", "ref": "midterm-2023"}]
                     + ([{"id": ids[title], "kind": "idea"} for title in dict.fromkeys([*USES, *(u for used in USES.values() for u in used)]) if not title.startswith("Exercise")] if NOTICED else []),
            "links": [{"item": ids[item], "uses": [ids[u] for u in uses]} for item, uses in USES.items()],
            "scope": [{"ref": "Study/materials/week5-sampling.md", "state": "in"},
                      {"ref": "Study/materials/week6-intervals.md", "state": "in"},
                      {"ref": "Study/materials/exercises-week6.md", "state": "in"},
                      {"ref": "Study/materials/week7-tests.md", "state": "in"},
                      {"ref": "Study/materials/week8-two-way-tables.md", "state": "cut", "reason": "not on this midterm: the outline lists weeks 5 to 7", "confirmed": True},
                      {"ref": ids["Sample size and width"], "state": "cut", "reason": "for time: the rule only, four times the sample halves the width"}],
        })
        await call(client, "course_map", {
            "action": "write", "target": TARGET,
            "blocks": [{"title": t, "sections": sec, "tasks": [ids.get(x, x) for x in tasks] + (["task.midterm-2023"] if t == "Practice midterm" else []),
                        "minutes": m, **({"done": (date.today() - timedelta(days=d)).isoformat(), "spent": 70} if d else {})}
                       for t, sec, tasks, m, d in blocks],
        })
        return ids


def local_ms(days_ago: int, minute: int) -> int:
    day = date.today() - timedelta(days=days_ago)
    return int(datetime(day.year, day.month, day.day, 19, 0).timestamp() * 1000) + minute * 60_000


def fill_past(course: Path, ids: dict):
    db = sqlite3.connect(course / ".magnesium" / "record.sqlite")
    serial = [0]

    def turn(thread, at, message):
        serial[0] += 1
        day = datetime.fromtimestamp(at / 1000).date().isoformat()
        db.execute("INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_reported, record_json) VALUES(?,?,?,?,?,?,1,'{}')",
                   (f"seed-{serial[0]}", thread, TARGET, at, day, message))
        return db.execute("SELECT last_insert_rowid()").fetchone()[0], day

    def answer(thread, at, kind, test, posed, help_given, sure, marks, task=None):
        no, day = turn(thread, at, "answer")
        db.execute("INSERT INTO answers(answer_id, turn_no, task_no, kind, test, posed, help, confidence, source, at_ms, day) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
                   (f"a-seed-{serial[0]}", no, task, kind, test, posed, help_given, sure, "closed" if kind == "practice" else None, at, day))
        answer_no = db.execute("SELECT last_insert_rowid()").fetchone()[0]
        for item, mark, outcome, why, note, error in marks:
            db.execute("INSERT INTO answer_items(answer_no, item, mark, outcome, why, error) VALUES(?,?,?,?,?,?)", (answer_no, item, mark, outcome, why, error))
            if note:
                db.execute("INSERT INTO notes(answer_no, item, text) VALUES(?,?,?)", (answer_no, item, note))

    name, ago, parts = TEST
    answer("seed-test", local_ms(ago, 0), "test", name, None, "none", None,
           [(ids[i], m, "test", f"{name}: {m}", note, error) for i, m, note, error in parts])
    shown = {}
    for ago in sorted(DAYS_AGO, reverse=True):
        thread = f"seed-day-{ago}"
        minute = 0
        for event in DAYS_AGO[ago]:
            item = ids[event[0]]
            minute += 6
            if len(event) == 2:
                no, _ = turn(thread, local_ms(ago, minute), "explain")
                db.execute("INSERT INTO touches(turn_no, item, how) VALUES(?,?,?)", (no, item, event[1]))
                shown[item] = ago
                continue
            _, mark, posed, help_given, sure, note = event[:6]
            error = event[6] if len(event) > 6 else None
            no, _ = turn(thread, local_ms(ago, minute), "talk")
            db.execute("INSERT INTO tasks(turn_no, thread, ref, posed, closed_turn) VALUES(?,?,?,?,?)", (no, thread, item, posed, no + 1))
            task = db.execute("SELECT last_insert_rowid()").fetchone()[0]
            db.execute("INSERT INTO task_items(task_no, item) VALUES(?,?)", (task, item))
            if help_given != "none":
                outcome, why = "helped", f"help given: {help_given}"
            elif mark != "right":
                outcome, why = "missed", mark
            elif shown.get(item) == ago:
                outcome, why = "practised", "shown earlier the same day"
            else:
                outcome, why = "pass", "unaided, last shown on an earlier day, both markings agree"
            answer(thread, local_ms(ago, minute + 3), "practice", None, posed, help_given, sure, [(item, mark, outcome, why, note, error)], task)
        end, _ = turn(thread, local_ms(ago, minute + 5), "talk")
        db.execute("INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?,?)", (end, local_ms(ago, minute + 5)))
    db.commit()
    db.close()


def fill_noticed(course: Path, ids: dict):
    db = sqlite3.connect(course / ".magnesium" / "record.sqlite")

    def said(ago, minute, speaker, text):
        at = local_ms(ago, minute)
        event = f"e-noticed-{ago}-{minute}-{speaker}"
        db.execute(
            "INSERT INTO messages(event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text, metadata,"
            " occurred_ms, captured_ms) VALUES(?,'claude','claude:noticed',?,?,'message','host_observed',?,'{}',?,?)",
            (event, event, speaker, text, at, at))
        return event, at

    def turn(event, reply, at, message):
        day = datetime.fromtimestamp(at / 1000).date().isoformat()
        db.execute("INSERT INTO turns(turn_id, thread, target, learner_event, reply_event, at_ms, day, message, learner_reported, record_json)"
                   " VALUES(?,'claude:noticed',?,?,?,?,?,?,0,'{}')", (f"noticed-{event}", TARGET, event, reply, at, day, message))
        return db.execute("SELECT last_insert_rowid()").fetchone()[0], day

    for ago, minute, message, title, saw, words, asked, form, reply in LESSON:
        event, at = said(ago, minute, "learner", asked)
        answered, _ = said(ago, minute + 1, "tutor", reply)
        no, _ = turn(event, answered, at, message)
        if saw:
            db.execute("INSERT INTO observations(turn_no, item, kind, text, at_ms) VALUES(?,?,?,?,?)", (no, ids[title], saw, words, at))
        db.execute("INSERT INTO touches(turn_no, item, how) VALUES(?,?,'explained')", (no, ids[title]))
        db.execute("INSERT INTO explained_as(turn_no, item, form) VALUES(?,?,?)", (no, ids[title], form))
    ago, minute, whole, step, words, text = LARGER
    event, at = said(ago, minute, "learner", text)
    no, day = turn(event, None, at, "answer")
    db.execute("INSERT INTO answers(answer_id, turn_no, kind, posed, help, confidence, source, at_ms, day) VALUES('a-noticed',?,'practice','as_source','none','sure','closed',?,?)",
               (no, at, day))
    answer_no = db.execute("SELECT last_insert_rowid()").fetchone()[0]
    db.execute("INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?,?,'right','pass','unaided, last shown on an earlier day')", (answer_no, ids[whole]))
    db.execute("INSERT INTO observations(turn_no, answer_no, item, kind, text, at_ms) VALUES(?,?,?,'used',?,?)", (no, answer_no, ids[step], words, at))
    event, at = said(3, 35, "learner", "is the t table the one with the degrees of freedom down the side?")
    no, _ = turn(event, None, at, "question")
    db.execute("INSERT INTO observations(turn_no, item, kind, text, at_ms) VALUES(?,'reading-the-t-table','gap',?,?)",
               (no, "not sure the t table is the one with the degrees of freedom down the side", at))
    db.commit()
    db.close()


def fill_earlier(course: Path):
    control = course / ".magnesium"
    folder = re.search(r'workspace_id = "([^"]+)"', (control / "config.toml").read_text()).group(1)
    db = sqlite3.connect(control / "state.sqlite")
    db.executescript((APP.parent / "tests" / "fixtures" / "learner_model" / "schema-5.sql").read_text())
    db.execute("INSERT INTO workspace_meta(singleton, workspace_id, storage_family, schema_version, created_at_ms) VALUES(1, ?, 'learner-model/v2', 5, ?)",
               (folder, local_ms(41, 0)))
    db.execute("INSERT INTO learning_sessions VALUES('s-earlier', 'Intro Statistics', 'active', '{}', 1, ?, ?)", (local_ms(41, 0), local_ms(37, 30)))
    rows = [
        (40, "Standard error of a mean", "A sample of 49 has s = 14. Find the standard error.", None, None, "right", "sure", 0),
        (39, "reading a p-value", "A test gives p = 0.03 at alpha = 0.05. What do you conclude?", None, None, "partly", "unsure", 0),
        (38, "interval width", "Why does a larger sample give a narrower interval?", "Quiz 2", "3", "wrong", "guess", 0),
        (37, "t stat", "A sample of 25 has mean 52 and s = 10. Test mu = 50: find t and its degrees of freedom.", None, None, "right", "sure", 1),
    ]
    for n, (ago, label, question, paper, paper_question, mark, sure, cold) in enumerate(rows, 1):
        at = local_ms(ago, 30)
        db.execute(
            "INSERT INTO learning_events(event_id, session_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text,"
            " metadata_json, occurred_at_ms, captured_at_ms, processing)"
            " VALUES(?,'s-earlier','claude','claude:earlier',?,'learner','message','host_observed','my answer','{}',?,?,'processed')",
            (f"e-earlier-{n}", f"earlier-{n}", at, at))
        db.execute(
            "INSERT INTO observations(observation_id, session_id, kind, description, source_refs_json, created_at_ms)"
            " VALUES(?,'s-earlier','learner_work','Answered.','[]',?)", (f"o-earlier-{n}", at))
        db.execute(
            "INSERT INTO attempts(attempt_id, observation_id, response_event_id, question, paper, paper_question, label, label_key,"
            " mark, help, confidence, cold, answered_at_ms, created_at_ms) VALUES(?,?,?,?,?,?,?,?,?,'none',?,?,?,?)",
            (f"a-earlier-{n}", f"o-earlier-{n}", f"e-earlier-{n}", question, paper, paper_question, label, label.lower(), mark, sure, cold, at, at))
    db.commit()
    db.close()


async def place_earlier(course: Path, runtime: Path, ids: dict):
    client = NativeMcpClient([str(runtime), "_internal", "mcp-server", *HOST], cwd=str(course), env=environment(course, "scratch-map"),
                             limits=TransportLimits(request_timeout=60.0))
    async with client:
        await call(client, "course_map", {"action": "place", "placements": [
            {"answer": "a-earlier-2", "item": ids["P-values"]},
            {"answer": "a-earlier-4", "item": ids["The t statistic and its degrees of freedom"]},
        ]})


def main(root: Path):
    course = root / "Intro-Statistics"
    runtime = root / "magnesium"
    for name, text in LECTURES.items():
        (course / "Study" / "materials" / name).write_text(text)
    ids = asyncio.run(build_map(course, runtime))
    fill_past(course, ids)
    if NOTICED:
        fill_noticed(course, ids)
    fill_earlier(course)
    asyncio.run(place_earlier(course, runtime, ids))
    print(course)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 scripts/scratch-map.py <dir>")
    main(Path(sys.argv[1]).resolve())
