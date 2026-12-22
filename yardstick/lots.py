from __future__ import annotations

import hashlib
import json
import math
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, timedelta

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
    opened = {m["at_ms"] for m in record.messages.values() if m["speaker"] == "learner"} | {t["at_ms"] for t in record.turns.values()}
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
    verdicts: list[dict] = field(default_factory=list)


def found(record: Record, lot: dict) -> Drawn:
    begin, end = record.day_of(lot["drawn_ms"])
    leaf = next((one for one in json.loads(lot["frame"])["leaves"] if one["item"] == lot["item"]), {})
    item = record.home(lot["item"], end)
    same = {lot["item"], item, record.home(leaf.get("idea") or item, end), record.idea(item) or item}
    others = {record.home(one["item"], end) for one in record.lots if (one["target"], one["day"]) == (lot["target"], lot["day"]) and one["nth"] != lot["nth"]}

    def names(row: dict) -> set[str]:
        return {record.home(one, end) for one in row.get("raw", row["items"])}

    task = next((t for t in record.tasks.values() if lot["drawn_ms"] <= t["at_ms"] < end and item in names(t)), None)
    since = min(begin, (task["at_ms"] if task else lot["drawn_ms"]) - WARM)
    if record.worked(same, since, task["at_ms"] if task else end, end):
        return Drawn(lot, "spoiled", task, why="taught or asked in the hours before it was set")
    if task is None:
        return Drawn(lot, "skipped", why="never set")
    if len(names(task)) > MOST_NAMED or others & names(task):
        return Drawn(lot, "crowded", task, why="set inside a question that stands for several ideas")
    given = [a for a in record.answers if a["task_no"] == task["task_no"]]
    if not given:
        return Drawn(lot, "skipped", task, why="set and never answered")
    given.sort(key=lambda a: (a["turn_no"], a["answer_no"]))
    first = [a for a in given if a["turn_no"] == given[0]["turn_no"]]
    answer = next((a for a in first if item in {record.home(one, end) for one in a.get("raw", a["marks"])}), first[0])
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


def undrawn(record: Record, target: str, now_ms: int) -> list[str]:
    if "lots_from" not in record.meta:
        return []
    filed = defaultdict(set)
    for turn in record.turns.values():
        filed[study_day(turn["at_ms"])].add(turn["target"])
    for message in record.messages.values():
        if message["speaker"] == "learner":
            filed.setdefault(study_day(message["at_ms"]), {None})
    worked = sorted(day for day, targets in filed.items() if targets & {target, None})
    if not worked:
        return []
    mine, test, today = [lot["day"] for lot in record.lots if lot["target"] == target], record.test_day(target), study_day(now_ms)
    ends = min(today, max([test or today, *(date.fromisoformat(day) + timedelta(days=1) for day in mine)]))
    first = max(study_day(int(record.meta["lots_from"])), worked[0] + timedelta(days=1))
    return [day.isoformat() for day in worked if first <= day < ends and day.isoformat() not in mine]


def left_out(record: Record, target: str) -> tuple[int, int]:
    mine = [lot["day"] for lot in record.lots if lot["target"] == target]
    others = [lot["day"] for lot in record.lots if lot["target"] != target]
    return len(others), sum(min(mine) <= day <= max(mine) for day in others) if mine else 0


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
    paper: Paper
    asked: tuple[float, float] = (0.0, 1.0)
    held: float = 0.0
    top: float = 1.0
    guess: float | None = None
    give: float = 1.0
    allowed: float = estimate.FALSE_PASS
    met: float | None = None
    never: float | None = None
    cut: float | None = None
    unnamed: float = 0.0
    lacks: float = 0.0
    gained: list[float] = field(default_factory=list)
    lost: list[float] = field(default_factory=list)
    not_shown: list[float] = field(default_factory=list)


ASKED, SIDE, FRESH = range(3)


def shares(record: Record, leaves: list[dict], gone: list[dict], paper: Paper) -> tuple[dict[str, list[float]], float, float]:
    weight, under = defaultdict(float), defaultdict(set)
    for leaf in leaves + gone:
        name = record.home(leaf["item"])
        weight[name] += leaf["weight"]
        under[record.home(whole(leaf))].add(name)
    found, unnamed, lacks = defaultdict(lambda: [0.0, 0.0, 0.0]), 0.0, 0.0

    def spread(names, share: float, kind: int) -> float:
        total = sum(weight[name] for name in names)
        for name in names if total > 0 else ():
            found[name][kind] += share * weight[name] / total
        return 0.0 if total > 0 else share

    for entry, share in paper.forms.items():
        idea, share = record.key(entry), (1 - paper.new_form) * share
        if entry in weight or idea in weight:
            spread([entry if entry in weight else idea], share, ASKED)
        elif entry in under:
            lacks += share
    for idea, share in paper.ideas.items():
        if idea in under:
            unnamed += spread([name for name in under[idea] if name not in paper.forms and name != idea], (paper.new_form - paper.new_idea) * share, SIDE)
    unnamed += spread([name for idea, names in under.items() if idea not in paper.ideas for name in names], paper.new_idea, FRESH)
    return {leaf["item"]: [one * leaf["weight"] / weight[record.home(leaf["item"])] if weight[record.home(leaf["item"])] else 0.0 for one in found[record.home(leaf["item"])]] for leaf in leaves}, unnamed, lacks


def of_a_day(ones: list[Drawn], leaves: list[dict], share: dict[str, list[float]]) -> tuple[list[float], list[float]]:
    by_name, group = {leaf["item"]: leaf for leaf in leaves}, defaultdict(float)
    for leaf in leaves:
        if leaf["state"] == "met":
            group[whole(leaf)] += leaf["weight"]
    totals = []
    for value in (lambda one: one.low, lambda one: 1 - one.high):
        had, sums = [0.0] * 3, [0.0] * 3
        for one in ones:
            leaf = by_name[one.lot["item"]]
            for kind in range(3):
                worth = share[one.lot["item"]][kind] * value(one)
                sums[kind] += (had[kind] + worth / one.lot["chance"]) / len(ones)
                had[kind] += worth * group[whole(leaf)] / leaf["weight"]
        totals.append(sums)
    return totals[0], totals[1]


def guessed(sums: list[float], paper: Paper, unnamed: float) -> float:
    days, could, seen, held = sums[0], sums[1:4], sums[4:7], sums[7:10]
    asked, side, fresh = (right / tried * share / days if tried > 1e-12 else 0.0 for right, tried, share in zip(held, seen, could))
    rate = asked / (1 - paper.new_form)
    return asked + min(rate * (paper.new_form - paper.new_idea), side) + min(rate * paper.new_idea, fresh) + rate * unnamed


def few(tried: float, right: float, squares: float) -> float:
    carried = tried * tried / squares if squares else 0.0
    share = ((right / tried if tried else 0.0) * carried + 2) / (carried + 4)
    return 2 * math.sqrt(share * (1 - share) / (carried + 4))


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    days, before = defaultdict(list), {}
    for one in drawn:
        days[one.lot["day"]].append(one)
    if paper is None:
        entries = {record.home(leaf["item"]): leaf["weight"] for one in drawn for leaf in json.loads(one.lot["frame"])["leaves"]}
        paper = Paper({name: weight / sum(entries.values()) for name, weight in entries.items()}, {})
    found, known = Score(target, drawn, list(empty_days), paper), 1 - paper.new_form
    sums, squares = [], 0.0
    for _, ones in sorted(days.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        here = {record.home(leaf["item"]) for leaf in leaves} | {record.home(whole(leaf)) for leaf in leaves}
        gone = [leaf for name, leaf in before.items() if record.home(name) not in here and record.home(whole(leaf)) not in {record.home(one["item"]) for one in leaves}]
        before.update({leaf["item"]: leaf for leaf in leaves})
        share, found.unnamed, found.lacks = shares(record, leaves, gone, paper)
        gained, lost = of_a_day(ones, leaves, share)
        state = {name: sum(sum(share[leaf["item"]]) for leaf in leaves if leaf["state"] in states) for name, states in (("open", ("met",)), ("met", ("met", "today")), ("never", ("never",)), ("cut", ("cut",)))}
        found.met, found.never, found.cut = state["met"], state["never"], state["cut"]
        pulls = [[share[one.lot["item"]][kind] / one.lot["chance"] for one in ones] for kind in range(3)]
        squares += sum(pull * pull for pull in pulls[ASKED])
        sums.append([1.0, *(sum(share[leaf["item"]][kind] for leaf in leaves if leaf["state"] == "met") for kind in range(3)),
                     *(sum(pull) for pull in pulls), *(sum(pull * one.low for pull, one in zip(pull, ones)) for pull in pulls)])
        found.gained.append(gained[ASKED])
        found.lost.append(lost[ASKED])
        found.not_shown.append(sum(lost) + max(0.0, 1 - state["open"] - found.unnamed - found.lacks))
    if drawn and known > 0:
        every = [sum(column) for column in zip(*sums)]
        found.guess, n = guessed(every, paper, found.unnamed), len(sums)
        if n > 1:
            others = [guessed([whole - part for whole, part in zip(every, day)], paper, found.unnamed) for day in sums]
            swing = 2 * math.sqrt((n - 1) / n * sum((one - sum(others) / n) ** 2 for one in others))
            found.give = min(1.0, max(swing, few(every[4 + ASKED], every[7 + ASKED], squares) * every[1 + ASKED] / n / known))
        for per_day in (found.gained, found.lost, found.not_shown):
            per_day += [0.0] * len(found.empty_days)
        found.allowed += estimate.SLIPS * sum(one.state == "void" for one in drawn) / len(drawn)
        low = max(0.0, estimate.at_least([one / known for one in found.gained], sure) - found.allowed)
        high = max(low, 1 - estimate.at_least([one / known for one in found.lost], sure))
        found.asked, found.held, found.top = (low, high), known * low, 1 - known * (1 - high)
    return found
