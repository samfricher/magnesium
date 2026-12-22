from __future__ import annotations

import hashlib
import json
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import timedelta

import estimate
from common import HOUR, study_day
from record import Record

FEWEST = 10
MOST_NAMED = 3
WARM = 6 * HOUR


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
    opened = {m["at_ms"] for m in record.messages.values() if m["speaker"] == "learner"}
    for lot in record.lots:
        key = (lot["target"], lot["day"])
        seen[key] += 1
        if lot["nth"] != seen[key]:
            faults.append(f"lot {lot['lot_no']}: the day's draw {seen[key]} is missing")
        found = of_day(json.loads(lot["frame"])["leaves"], taken[key], (seed, *key, lot["drawn_ms"]), lot["nth"], lot["frame"])
        if found is None or found[:2] != (lot["item"], lot["question"]) or abs(found[2] - lot["chance"]) > 1e-6:
            faults.append(f"lot {lot['lot_no']}: the seed draws {found and found[0]}, the record holds {lot['item']}")
        if lot["drawn_ms"] not in opened:
            faults.append(f"lot {lot['lot_no']}: no message of theirs came at the time it was drawn")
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
    verdicts: list[dict] = field(default_factory=list)


def found(record: Record, lot: dict) -> Drawn:
    item, (begin, end) = record.home(lot["item"]), record.day_of(lot["drawn_ms"])
    others = {record.home(one["item"]) for one in record.lots if (one["target"], one["day"]) == (lot["target"], lot["day"]) and one["nth"] != lot["nth"]}
    task = next((t for t in record.tasks.values() if lot["drawn_ms"] <= t["at_ms"] < end and item in t["items"]), None)
    set_at = task["at_ms"] if task else end
    if record.worked(item, min(begin, (task["at_ms"] if task else lot["drawn_ms"]) - WARM), set_at):
        return Drawn(lot, "spoiled", task, why="taught or asked in the hours before it was set")
    if task is None:
        return Drawn(lot, "skipped", why="never set")
    if len(task["items"]) > MOST_NAMED or others & set(task["items"]):
        return Drawn(lot, "crowded", task, why="set inside a question that stands for several ideas")
    given = [a for a in record.answers if a["task_no"] == task["task_no"]]
    if not given:
        return Drawn(lot, "skipped", task, why="set and never answered")
    first = [a for a in given if a["turn_no"] == given[0]["turn_no"]]
    answer = next((a for a in first if item in a["marks"]), first[0])
    if answer["reported"] or answer["turn_no"] <= task["turn_no"]:
        return Drawn(lot, "reported", task, why="the answer is the tutor's account of it, not a message of theirs")
    if answer["at_ms"] >= end:
        return Drawn(lot, "late", task, answer, why="answered on a later day")
    if answer["help"] != "none":
        return Drawn(lot, "helped", task, answer, why=f"answered with a {answer['help']}")
    if record.shown_between(item, task["turn_no"], answer["turn_no"]):
        return Drawn(lot, "helped", task, answer, why="taught after it was set and before it was answered")
    if answer["source"] != "closed":
        return Drawn(lot, "open", task, answer, why=f"the source was {answer['source']}" if answer["source"] else "nobody said it was from memory")
    return Drawn(lot, "answered", task, answer)


def undrawn(record: Record, target: str, now_ms: int) -> list[str]:
    met = [row["at_ms"] for row in record.touches + record.answers]
    if "lots_from" not in record.meta or not met:
        return []
    test, held = record.test_day(target), {lot["day"] for lot in record.lots if lot["target"] == target}
    first, last = max(study_day(int(record.meta["lots_from"])), study_day(min(met)) + timedelta(days=1)), study_day(now_ms)
    worked = {study_day(t["at_ms"]) for t in record.turns.values() if t["target"] in (target, None)}
    return [day.isoformat() for day in sorted(worked) if first <= day < min(last, test or last) and day.isoformat() not in held]


@dataclass
class Paper:
    forms: dict[str, float]
    ideas: dict[str, float]
    new_form: float = 0.0
    new_idea: float = 0.0


@dataclass
class Score:
    target: str
    drawn: list[Drawn]
    empty_days: list[str]
    held: float = 0.0
    top: float = 1.0
    guess: float | None = None
    met: float | None = None
    never: float | None = None
    cut: float | None = None
    gained: list[float] = field(default_factory=list)
    lost: list[float] = field(default_factory=list)
    not_shown: list[float] = field(default_factory=list)


def leans(record: Record, leaves: list[dict], gone: list[dict], paper: Paper | None) -> dict[str, float]:
    weight, under = defaultdict(float), defaultdict(dict)
    for leaf in leaves + gone:
        name = record.home(leaf["item"])
        weight[name] += leaf["weight"]
        under[record.home(whole(leaf))][name] = weight[name]
    if paper is None:
        every = sum(weight.values())
        return {leaf["item"]: 1 / every for leaf in leaves}
    found = defaultdict(float)

    def spread(names, share: float):
        total = sum(weight[name] for name in names)
        for name in names:
            found[name] += share / total

    asked = {entry for entry in paper.forms if entry in weight}
    for entry, share in paper.forms.items():
        idea = entry if entry in under else record.key(entry)
        spread([entry] if entry in weight else list(under[idea]) if idea in under else [], (1 - paper.new_form) * share)
    for idea, share in paper.ideas.items():
        if idea in under:
            spread([name for name in under[idea] if name not in asked] or list(under[idea]), (paper.new_form - paper.new_idea) * share)
    spread([name for idea, names in under.items() if idea not in paper.ideas for name in names], paper.new_idea)
    return {leaf["item"]: found[record.home(leaf["item"])] for leaf in leaves}


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    days, before = defaultdict(list), {}
    for one in drawn:
        days[one.lot["day"]].append(one)
    found = Score(target, drawn, list(empty_days))
    for day, ones in sorted(days.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        here = {record.home(leaf["item"]) for leaf in leaves} | {record.home(whole(leaf)) for leaf in leaves}
        gone = [leaf for name, leaf in before.items() if record.home(name) not in here and record.home(whole(leaf)) not in {record.home(one["item"]) for one in leaves}]
        before.update({leaf["item"]: leaf for leaf in leaves})
        lean = leans(record, leaves, gone, paper)
        by_name = {leaf["item"]: leaf for leaf in leaves}
        share = {state: sum(leaf["weight"] * lean[leaf["item"]] for leaf in leaves if leaf["state"] in states)
                 for state, states in (("open", ("met",)), ("met", ("met", "today")), ("never", ("never",)), ("cut", ("cut",)))}
        gained, lost, had, missed = [], [], 0.0, 0.0
        for one in ones:
            worth = by_name[one.lot["item"]]["weight"] * lean[one.lot["item"]]
            gained.append(had + worth / one.lot["chance"] * one.low)
            lost.append(missed + worth / one.lot["chance"] * (1 - one.high))
            had, missed = had + worth * one.low, missed + worth * (1 - one.high)
        found.gained.append(sum(gained) / len(gained))
        found.lost.append(sum(lost) / len(lost))
        found.met, found.never, found.cut = share["met"], share["never"], share["cut"]
        found.not_shown.append(found.lost[-1] + max(0.0, 1 - share["open"]))
    if drawn:
        found.guess = sum(found.gained) / len(found.gained)
        for per_day in (found.gained, found.lost, found.not_shown):
            per_day += [0.0] * len(found.empty_days)
        found.held = max(0.0, estimate.at_least(found.gained, sure) - estimate.FALSE_PASS)
        found.top = max(found.held, 1 - estimate.at_least(found.lost, sure))
    return found
