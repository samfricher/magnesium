from __future__ import annotations

import hashlib
import json
import random
import sqlite3
import statistics
from contextlib import closing
from dataclasses import dataclass, replace
from pathlib import Path

import model
import reader
from common import load, save

CREDIT = {"same": 1.0, "method": 0.6, "piece": 0.2}
SLOW = {"same": 0.35, "method": 0.2, "piece": 0.05}
LESSON, QUICKEST = 1.4, 3.0
FADES, STRONGER = 4.0, 2.5
PACE, THINNEST = 2.0, 1 / 3
MOST_AT_ONCE = 8
BATCH, SHUFFLES = 12, 200
VERSION = 1

LINK = """A learner practised some questions and then sat a test. Below are the parts of the test and what each practised question made the learner do. For every practised question, name the test parts it was practice for.

- "same": doing the practised question is doing this test part, up to changed numbers, names or wording.
- "method": the practised question is decided by the same method or argument as the part, on a different case. Someone who could do it alone has what the part turns on.
- "piece": it gives one step or fact the part needs, and what decides the part is still missing.

Practice is doing. When a practised question only has the learner state, name, list or outline how something is done, it is at most a "piece" of a test part where it has to be carried out.

Judge by what has to be done, never by shared words or a shared topic. Two questions on the same topic with different methods are not linked. Most practised questions match no part or one part, and an empty list is a common, useful answer. Be as strict with a long question as with a short one.

# Test parts
{parts}

# Practised questions
{asked}"""

SHAPE = model.shape(questions=model.rows(n={"type": "integer"}, parts=model.rows(id={"type": "string"}, how=model.one_of(*CREDIT))))


@dataclass(frozen=True)
class Step:
    id: str
    title: str
    minutes: float
    links: dict
    found: bool
    block: int
    worth: float = 1.0
    day: int = 0


def blocks_in(map_file: Path) -> list[dict]:
    with closing(sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)) as db:
        rows = db.execute("SELECT n, title, tasks, minutes FROM blocks ORDER BY n").fetchall()
    return [{"n": n, "title": title, "minutes": minutes, "tasks": [t["id"] if isinstance(t, dict) else t for t in json.loads(tasks or "[]")]} for n, title, tasks, minutes in rows]


def digest(does: str, exam: dict) -> str:
    return hashlib.sha256(json.dumps([VERSION, LINK, does, [(p["id"], p["asks"]) for p in exam["parts"]]], ensure_ascii=False).encode()).hexdigest()[:20]


def link(texts: list[str], exam: dict, kept: Path, name: str = model.SONNET) -> dict[str, dict]:
    kept = kept / name
    out, todo = {}, []
    for does in dict.fromkeys(t for t in texts if t):
        path = kept / f"{digest(does, exam)}.json"
        if path.is_file():
            out[does] = load(path)
        else:
            todo.append(does)
    random.Random(f"{exam['name']} {kept.parent.name}").shuffle(todo)
    known = {p["id"] for p in exam["parts"]}
    parts = "\n".join(f"{p['id']}: {p['asks']}" for p in exam["parts"])

    def judge(batch: list[str]) -> dict[str, dict]:
        asked = "\n".join(f"{n}. {does}" for n, does in enumerate(batch, 1))
        told = {row["n"]: row["parts"] for row in model.ask(LINK.replace("{parts}", parts).replace("{asked}", asked), SHAPE, name)["questions"]}
        found = {}
        for n, does in enumerate(batch, 1):
            if n in told:
                found[does] = {row["id"]: row["how"] for row in told[n] if row["id"] in known}
                save(kept / f"{digest(does, exam)}.json", found[does])
        return found

    for answers in model.ask_all(judge, [todo[i:i + BATCH] for i in range(0, len(todo), BATCH)]):
        out |= answers
    return out


def worth(minutes: float, links: dict, exam: dict) -> float:
    asked = [part for part, how in links.items() if how != "piece"]
    if not asked:
        return 1.0
    if exam.get("ideas"):
        return min(1.0, minutes / len(asked), MOST_AT_ONCE / len(asked))
    marks = {p["id"]: p["marks"] for p in exam["parts"]}
    pace = exam.get("minutes", PACE * sum(marks.values())) / sum(marks.values())
    return min(1.0, minutes / (THINNEST * pace * sum(marks[part] for part in asked)))


def steps(blocks: list[dict], tasks: list[reader.Task], read: dict[str, dict], links: dict[str, dict], exam: dict) -> list[Step]:
    named = {t.id: t for t in tasks}
    usual = statistics.median([r["minutes"] for r in read.values() if r["found"]] or [15])
    out, seen = [], set()
    for block in blocks:
        for ref in block["tasks"]:
            if ref in seen or ref not in named:
                continue
            seen.add(ref)
            row = read[ref]
            asked = links.get(row["does"], {}) if row["found"] and (row.get("sound", True) or named[ref].kind != "task") else {}
            if not row.get("whole", True) or exam.get("ideas") and row.get("brief"):
                asked = dict.fromkeys(asked, "piece")
            out.append(Step(ref, named[ref].title, max(QUICKEST, LESSON * (row["minutes"] if row["found"] else usual)), asked, row["found"], block["n"], worth(row["minutes"], asked, exam)))
    return out


class Ready:
    def __init__(self, exam: dict, credit: dict):
        self.marks, self.credit = {p["id"]: p["marks"] for p in exam["parts"]}, credit
        self.whole = sum(self.marks.values())
        self.left = dict.fromkeys(self.marks, 1.0)
        self.pieces: set[str] = set()

    def lacks(self, part: str) -> float:
        return self.left[part] * (1 - self.credit["piece"] * (part in self.pieces))

    def after(self, part: str, how: str, worth: float) -> float:
        if how == "piece":
            return self.left[part] * (1 - self.credit["piece"])
        return self.lacks(part) * (1 - self.credit[how] * worth)

    def gain(self, step: Step) -> float:
        return sum(self.marks[part] * (self.lacks(part) - self.after(part, how, step.worth)) for part, how in step.links.items())

    def take(self, step: Step):
        for part, how in step.links.items():
            if how == "piece":
                self.pieces.add(part)
            else:
                self.left[part] *= 1 - self.credit[how] * step.worth

    @property
    def share(self) -> float:
        return 100 * sum(marks * (1 - self.lacks(part)) for part, marks in self.marks.items()) / self.whole


def curve(walk: list[Step], exam: dict, credit: dict = CREDIT) -> list[tuple[float, float]]:
    so_far, at, points = Ready(exam, credit), 0.0, [(0.0, 0.0)]
    for step in walk:
        at += step.minutes
        so_far.take(step)
        points.append((at, so_far.share))
    return points


def reached(points: list[tuple[float, float]], minutes: float) -> float:
    return max((mark for at, mark in points if at <= minutes), default=0.0)


def best_order(pool: list[Step], exam: dict, minutes: float, credit: dict = CREDIT) -> list[Step]:
    so_far, rest, out, at = Ready(exam, credit), list(pool), [], 0.0
    while rest and at < minutes:
        step = max(rest, key=lambda s: so_far.gain(s) / s.minutes)
        if so_far.gain(step) <= 0:
            break
        rest.remove(step)
        out.append(step)
        at += step.minutes
        so_far.take(step)
    return out


def ready(walk: list[Step], exam: dict, minutes: float, credit: dict = CREDIT) -> tuple[float, float]:
    points = curve(walk, exam, credit)
    return reached(points, minutes / 2), reached(points, minutes)


def as_served(order: list[dict], walk: list[Step], exam: dict) -> list[Step]:
    known, out = {step.id: step for step in walk}, []
    for row in order:
        if row["why"] != "check" and row["ref"] in known:
            out.append(replace(known[row["ref"]], minutes=row["minutes"], block=row["sitting"], day=row.get("day", 0)))
            continue
        again = known.get(row.get("like"))
        links = {part: "piece" if how == "piece" else "method" for part, how in again.links.items()} if again else {}
        out.append(Step(row["ref"], row["ref"], row["minutes"], links, True, row["sitting"], worth(row["minutes"] / LESSON, links, exam), row.get("day", 0)))
    return out


def remembered(walk: list[Step], exam: dict, minutes: float, test_day: int, credit: dict = CREDIT) -> float:
    left, on, pieces, at = {p["id"]: 1.0 for p in exam["parts"]}, {}, set(), 0.0
    for step in walk:
        at += step.minutes
        if at > minutes:
            break
        for part, how in step.links.items():
            if how == "piece" and part in pieces:
                continue
            days = on.setdefault(part, set())
            lasts = FADES * STRONGER ** len(days - {step.day})
            still = (1 + max(0, test_day - step.day) / lasts) ** -0.5
            left[part] *= 1 - credit[how] * (1.0 if how == "piece" else step.worth) * still
            pieces |= {part} if how == "piece" else set()
            days |= set() if how == "piece" else {step.day}
    marks = {p["id"]: p["marks"] for p in exam["parts"]}
    return 100 * sum(marks[part] * (1 - rest) for part, rest in left.items()) / sum(marks.values())


def score(walk: list[Step], exam: dict, minutes: float, pool: list[Step] | None = None, credit: dict = CREDIT) -> dict:
    pool = pool or walk
    half, end = ready(walk, exam, minutes, credit)
    dice, mixed = random.Random(0), []
    for _ in range(SHUFFLES):
        order = list(pool)
        dice.shuffle(order)
        mixed.append(ready(order, exam, minutes, credit))
    inside, at = [], 0.0
    for step in walk:
        at += step.minutes
        if at <= minutes:
            inside.append(step)
    spent = sum(s.minutes for s in inside) or 1.0
    best = ready(best_order(pool, exam, minutes, credit), exam, minutes, credit)
    best = (best[0], max(best[1], end))
    met = {p for s in inside for p, how in s.links.items() if how != "piece"}
    planned = {p for s in pool for p, how in s.links.items() if how != "piece"}
    marks = sum(p["marks"] for p in exam["parts"])
    whole = max(curve(pool, exam, credit)[-1][1], best[1])
    never = 100 * sum(p["marks"] * (1 - credit["piece"] * any(p["id"] in s.links for s in pool)) for p in exam["parts"] if p["id"] not in planned) / marks
    lost = {"never": never, "thin": 100 - whole - never, "hours": whole - best[1], "order": best[1] - end}
    return {"exam": exam["name"], "end": round(end, 1), "slow_end": round(ready(walk, exam, minutes, SLOW)[1], 1), "half": round(half, 1), "mixed_end": round(statistics.mean(m[1] for m in mixed), 1), "mixed_half": round(statistics.mean(m[0] for m in mixed), 1),
            "best_end": round(best[1], 1), "best_half": round(best[0], 1), "whole_plan": round(whole, 1), "lost": {k: round(v, 1) for k, v in lost.items()},
            "plan_minutes": round(sum(s.minutes for s in pool)), "minutes": round(minutes), "tasks": len(pool), "done": len(inside),
            "off_test": round(100 * sum(s.minutes for s in inside if not s.links) / spent), "unread": sum(not s.found for s in pool),
            "missed": [p["id"] for p in exam["parts"] if p["id"] not in met], "unplanned": [p["id"] for p in exam["parts"] if p["id"] not in planned]}
