from __future__ import annotations

import hashlib
import json
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, timedelta

from common import HOUR, study_day
from record import Record

FEWEST = 10
MOST_NAMED = 3
WARM = 6 * HOUR
UNFILED = 2


def unit(seed: str, target: str, day: str, what: str, opened_ms: int, frame: str) -> float:
    digest = hashlib.sha256(f"{seed}\n{target}\n{day}\n{what}\n{opened_ms}\n{frame}".encode()).digest()
    return (int.from_bytes(digest[:8], "big") >> 11) / (1 << 53)


def whole(leaf: dict) -> str:
    return leaf["idea"] or leaf["item"]


def draw(leaves: list[dict], taken: list[str], at: float) -> tuple[dict, float] | None:
    drawn = {whole(leaf) for leaf in leaves if leaf["item"] in taken}
    open_ = [leaf for leaf in leaves if leaf["state"] == "met" and whole(leaf) not in drawn]
    total = sum(leaf["weight"] for leaf in open_)
    if not total > 0:
        return None
    left = at * total
    for leaf in open_:
        left -= leaf["weight"]
        if left < 0:
            break
    return leaf, leaf["weight"] / total


def of_day(leaves: list[dict], taken: list[str], hat: tuple, nth: int, frame: str) -> tuple[str, str | None, float] | None:
    found = draw(leaves, taken, unit(*hat[:3], str(nth), hat[3], frame))
    if found is None:
        return None
    leaf, chance = found
    asked = leaf["questions"]
    return leaf["item"], asked[int(unit(*hat[:3], f"{nth} question", hat[3], frame) * len(asked))] if asked else None, chance


def tampered(record: Record) -> list[str]:
    seed, faults, taken, seen = record.meta.get("lot_seed", ""), [], defaultdict(list), defaultdict(int)
    opened = {m["at_ms"] for m in record.messages.values() if m["speaker"] == "learner"} | {t["at_ms"] for t in record.turns.values()} | set(record.amended)
    for lot in record.lots:
        key = (lot["target"], lot["day"])
        seen[key] += 1
        if lot["nth"] != seen[key]:
            faults.append(f"lot {lot['lot_no']}: the day's draw {seen[key]} is missing")
        found = of_day(json.loads(lot["frame"])["leaves"], taken[key], (seed, *key, lot["drawn_ms"]), lot["nth"], lot["frame"])
        if found is None or found[:2] != (lot["item"], lot["question"]) or abs(found[2] - lot["chance"]) > 1e-6:
            faults.append(f"lot {lot['lot_no']}: the seed draws {found and found[0]}, the record holds {lot['item']}")
        if lot["drawn_ms"] not in opened:
            faults.append(f"lot {lot['lot_no']}: nothing happened in the lesson at the time it was drawn")
        taken[key].append(lot["item"])
    numbers = [lot["lot_no"] for lot in record.lots]
    if numbers and numbers != list(range(1, len(numbers) + 1)):
        faults.append("a lot number is missing")
    return faults


@dataclass
class Drawn:
    lot: dict
    state: str
    task: dict | None = None
    answer: dict | None = None
    low: float = 0.0
    high: float = 1.0
    why: str = ""
    right: float | None = None
    verdicts: list[dict] = field(default_factory=list)


def found(record: Record, lot: dict) -> Drawn:
    begin, end = record.day_of(lot["drawn_ms"])
    leaves = json.loads(lot["frame"])["leaves"]
    leaf = next((one for one in leaves if one["item"] == lot["item"]), {})
    item = record.home(lot["item"], end)
    ideas = {record.home(leaf.get("idea") or item, end), record.idea(item) or item}
    same = {lot["item"], item} | ideas | {record.home(one["item"], end) for one in leaves if leaf.get("idea") and one["idea"] == leaf["idea"]} | {one for one in record.items if record.idea(one) in ideas}
    others = {record.home(one["item"], end) for one in record.lots if (one["target"], one["day"]) == (lot["target"], lot["day"]) and one["nth"] != lot["nth"]}

    def names(row: dict) -> set[str]:
        return {record.home(one, end) for one in row.get("raw", row["items"])}

    def holds(row: dict, some) -> bool:
        return record.home(lot["item"], row["at_ms"] + 1) in {record.home(one, row["at_ms"] + 1) for one in some}

    task = next((t for t in record.tasks.values() if lot["drawn_ms"] <= t["at_ms"] < end and holds(t, t.get("raw", t["items"]))), None)
    since = min(begin, (task["at_ms"] if task else lot["drawn_ms"]) - WARM)
    if record.worked(same, since, task["at_ms"] if task else end, end):
        return Drawn(lot, "spoiled", task, why="taught or asked in the hours before it was set")
    if task is None:
        return Drawn(lot, "skipped", why="never set")
    if len(names(task)) > MOST_NAMED or others & names(task):
        return Drawn(lot, "crowded", task, why="set inside a question that stands for several ideas")
    given = [a for a in [*record.answers, *record.struck] if a["task_no"] == task["task_no"]]
    if not given:
        reply = record.unrecorded(task, end)
        return Drawn(lot, "unrecorded", task, reply, why="they replied, and no answer was recorded") if reply else Drawn(lot, "skipped", task, why="set and never answered")
    given.sort(key=lambda a: (a["turn_no"], a["answer_no"]))
    first = [a for a in given if a["turn_no"] == given[0]["turn_no"]]
    answer = next((a for a in first if holds(a, a.get("raw", a["marks"]))), first[0])
    if answer["reported"] or answer["turn_no"] <= task["turn_no"]:
        return Drawn(lot, "reported", task, why="the answer is the tutor's account of it, not a message of theirs")
    if record.turns[answer["turn_no"]]["at_ms"] >= end:
        return Drawn(lot, "late", task, answer, why="answered on a later day")
    if answer["help"] != "none":
        return Drawn(lot, "helped", task, answer, why=f"answered with a {answer['help']}")
    if task.get("posed") == "step_supplied":
        return Drawn(lot, "helped", task, answer, why="the question gave them a step")
    if record.shown_between(same, task["turn_no"], answer["turn_no"], end):
        return Drawn(lot, "helped", task, answer, why="taught after it was set and before it was answered")
    source = record.source_then(answer)
    if source != "closed":
        return Drawn(lot, "open", task, answer, why=f"the source was {source}" if source else "nobody said it was from memory")
    return Drawn(lot, "answered", task, answer)


def studied(record: Record) -> dict[date, int]:
    found: dict[date, int] = {}
    moments = [turn["at_ms"] for turn in record.turns.values()] + [m["at_ms"] for m in record.messages.values() if m["speaker"] == "learner"] + record.sittings
    for at in moments:
        found[study_day(at)] = min(at, found.get(study_day(at), at))
    return found


def dates(record: Record, target: str) -> list[date]:
    said = [record.test_day(target), *(day_named(json.loads(lot["frame"]).get("test_at")) for lot in record.lots if lot["target"] == target)]
    return sorted({day for day in said if day})


def undated(record: Record, target: str) -> bool:
    return any(lot["target"] == target and not day_named(json.loads(lot["frame"]).get("test_at")) for lot in record.lots)


def undrawn(record: Record, target: str, now_ms: int) -> tuple[list[str], list[str], list[str]]:
    met = min([row["at_ms"] for row in [*record.touches, *record.answers]], default=None)
    if "lots_from" not in record.meta or met is None:
        return [], [], []
    days, today, said = studied(record), study_day(now_ms), dates(record, target)
    mine = {lot["day"] for lot in record.lots if lot["target"] == target}
    others = {}
    for lot in record.lots:
        if lot["target"] != target:
            others.setdefault(lot["day"], []).append(day_named(json.loads(lot["frame"]).get("test_at")))
    ends = min(today, max(said, default=today))
    since = [day for day in sorted(days) if day >= study_day(int(record.meta["lots_from"]))]
    late = [day for n, day in enumerate(since) if n >= UNFILED or study_day(met) < day and met <= days[day] - WARM]
    idle = [day.isoformat() for day in late if day < ends and day.isoformat() not in mine]
    begun = min(mine, default=today.isoformat())
    earlier_test = [day for day in idle if day in others and day < begun and said and all(test and test < said[0] and test.isoformat() <= begun for test in others[day])]
    return [day for day in idle if day not in others], [day for day in idle if day in others and day not in earlier_test], earlier_test


def day_named(words: str | None) -> date | None:
    try:
        return date.fromisoformat((words or "")[:10])
    except ValueError:
        return None
