from __future__ import annotations

import hashlib
import json
import random
import sqlite3
import statistics
from contextlib import closing
from dataclasses import dataclass
from pathlib import Path

import model
import reader
from common import load, save

CREDIT = {"same": 1.0, "method": 0.6, "piece": 0.2}
LESSON = 1.4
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
    random.Random(exam["name"]).shuffle(todo)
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


def steps(blocks: list[dict], tasks: list[reader.Task], read: dict[str, dict], links: dict[str, dict]) -> list[Step]:
    named = {t.id: t for t in tasks}
    usual = statistics.median([r["minutes"] for r in read.values() if r["found"]] or [15])
    out, seen = [], set()
    for block in blocks:
        for ref in block["tasks"]:
            if ref in seen or ref not in named:
                continue
            seen.add(ref)
            row = read[ref]
            out.append(Step(ref, named[ref].title, LESSON * max(1.0, row["minutes"] if row["found"] else usual), links.get(row["does"], {}) if row["found"] else {}, row["found"], block["n"]))
    return out


class Ready:
    def __init__(self, exam: dict, credit: dict):
        self.marks, self.credit = {p["id"]: p["marks"] for p in exam["parts"]}, credit
        self.whole = sum(self.marks.values())
        self.left = dict.fromkeys(self.marks, 1.0)
        self.pieces: set[str] = set()

    def lacks(self, part: str) -> float:
        return self.left[part] * (1 - self.credit["piece"] * (part in self.pieces))

    def after(self, part: str, how: str) -> float:
        if how == "piece":
            return self.left[part] * (1 - self.credit["piece"])
        return self.lacks(part) * (1 - self.credit[how])

    def gain(self, step: Step) -> float:
        return sum(self.marks[part] * (self.lacks(part) - self.after(part, how)) for part, how in step.links.items())

    def take(self, step: Step):
        for part, how in step.links.items():
            if how == "piece":
                self.pieces.add(part)
            else:
                self.left[part] *= 1 - self.credit[how]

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


def score(walk: list[Step], exam: dict, minutes: float, pool: list[Step] | None = None, credit: dict = CREDIT) -> dict:
    half, end = ready(walk, exam, minutes, credit)
    dice, mixed = random.Random(0), []
    for _ in range(SHUFFLES):
        order = list(walk)
        dice.shuffle(order)
        mixed.append(ready(order, exam, minutes, credit))
    inside, at = [], 0.0
    for step in walk:
        at += step.minutes
        if at <= minutes:
            inside.append(step)
    spent = sum(s.minutes for s in inside) or 1.0
    best = ready(best_order(pool or walk, exam, minutes, credit), exam, minutes, credit)
    met = {p for s in inside for p, how in s.links.items() if how != "piece"}
    return {"exam": exam["name"], "end": round(end, 1), "half": round(half, 1), "mixed_end": round(statistics.mean(m[1] for m in mixed), 1), "mixed_half": round(statistics.mean(m[0] for m in mixed), 1),
            "best_end": round(best[1], 1), "best_half": round(best[0], 1), "whole_plan": round(curve(walk, exam, credit)[-1][1], 1),
            "plan_minutes": round(sum(s.minutes for s in walk)), "minutes": round(minutes), "tasks": len(walk), "done": len(inside),
            "off_test": round(100 * sum(s.minutes for s in inside if not s.links) / spent), "unread": sum(not s.found for s in walk),
            "missed": [p["id"] for p in exam["parts"] if p["id"] not in met]}
