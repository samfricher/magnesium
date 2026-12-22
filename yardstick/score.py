from __future__ import annotations

import json
import math
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, timedelta

import estimate
import lots
from common import study_day
from lots import Drawn, whole
from record import Record

BLOCK = 28
ASKED, NEW = range(2)


def block(record: Record, target: str, today: date) -> date:
    tests, first = lots.dates(record, target), study_day(int(record.meta.get("lots_from", 0)))
    if not tests:
        return first + timedelta(days=max(0, (today - first).days) // BLOCK * BLOCK)
    return min(test - timedelta(days=max(1, math.ceil((test - today).days / BLOCK)) * BLOCK) for test in tests)


@dataclass
class Paper:
    parts: dict[str, float]
    stands: dict[str, set[str]]
    links: dict[str, list[str]]
    new_form: float = 0.0
    new_idea: float = 0.0
    new_parts: frozenset[str] = frozenset()

    def again(self) -> dict[str, float]:
        back = {part: share for part, share in self.parts.items() if part not in self.new_parts}
        total = sum(back.values())
        return {part: share / total for part, share in back.items()} if total > 0 else {}


@dataclass
class Score:
    target: str
    drawn: list[Drawn]
    empty_days: list[str]
    paper: Paper | None
    asked: tuple[float, float] = (0.0, 1.0)
    guess: float | None = None
    give: float = 1.0
    allowed: float = estimate.FALSE_PASS
    denied: float = estimate.FALSE_FAIL
    known: float = 1.0
    met: float | None = None
    never: float | None = None
    cut: float | None = None
    lacks: float = 0.0
    unnamed: float = 0.0
    gained: list[float] = field(default_factory=list)
    lost: list[float] = field(default_factory=list)
    lost_new: list[float] = field(default_factory=list)

    @property
    def whole(self) -> tuple[list[float], list[float]]:
        return [self.known * one for one in self.gained], [self.known * one + new for one, new in zip(self.lost, self.lost_new)]


@dataclass
class Laid:
    worth: dict[tuple[str, str | None], dict[str, float]]
    fresh: dict[str, float]
    lacks: float
    unnamed: float

    def share(self, leaves: list[dict], states: tuple[str, ...], kind: int) -> float:
        names = {leaf["item"] for leaf in leaves if leaf["state"] in states}
        if kind == NEW:
            return sum(share for item, share in self.fresh.items() if item in names)
        return sum(sum(parts.values()) for (item, _), parts in self.worth.items() if item in names)


def laid(record: Record, leaves: list[dict], paper: Paper) -> Laid:
    hosts, worth, real, lacks, back = defaultdict(lambda: defaultdict(list)), defaultdict(dict), {}, 0.0, paper.again() or paper.parts
    for leaf in leaves:
        real[leaf["item"]] = sorted({question for question in leaf["questions"] if paper.stands.get(record.home(question))})
        for question in real[leaf["item"]]:
            for part in paper.stands[record.home(question)]:
                hosts[part][leaf["item"]].append(question)
    of = {part: {record.home(entry) for entry in entries} for part, entries in paper.links.items()}
    ideas = {part: {record.key(entry) for entry in entries} for part, entries in paper.links.items()}
    for part in paper.parts:
        if part not in hosts:
            for leaf in leaves:
                name, idea = record.home(leaf["item"]), record.home(whole(leaf))
                if not real[leaf["item"]] and ({name, idea} & of.get(part, set()) or name in ideas.get(part, ())):
                    hosts[part][leaf["item"]].append(None)
        places, share = hosts[part], back.get(part, 0.0)
        lacks += 0.0 if places else share
        for item, questions in places.items():
            for question in questions if share else ():
                worth[item, question][part] = share / len(places) / len(questions)
    linked = {entry for part in paper.parts for entry in of.get(part, ())}
    asked = {item for places in hosts.values() for item in places} | {leaf["item"] for leaf in leaves if record.home(leaf["item"]) in linked}
    fresh, unnamed = beyond(record, leaves, asked, paper, ideas)
    return Laid(worth, fresh, lacks, unnamed)


def beyond(record: Record, leaves: list[dict], asked: set[str], paper: Paper, ideas: dict[str, set[str]]) -> tuple[dict[str, float], float]:
    under, share, fresh, unnamed = defaultdict(list), defaultdict(float), {}, 0.0
    for leaf in leaves:
        if leaf["item"] not in asked:
            under[record.home(whole(leaf))].append(leaf)
    for part, worth in paper.parts.items():
        for idea in ideas.get(part) or {None}:
            share[idea] += worth / max(1, len(ideas.get(part, ())))
    others = [leaf for idea, some in under.items() if idea not in share for leaf in some]
    for mass, some in [((paper.new_form - paper.new_idea) * worth, under.get(idea, [])) for idea, worth in share.items()] + [(paper.new_idea, others)]:
        total = sum(leaf["weight"] for leaf in some)
        sides = total ** 2 / sum(leaf["weight"] ** 2 for leaf in some) if some else 0.0
        for leaf in some:
            fresh[leaf["item"]] = fresh.get(leaf["item"], 0.0) + mass * leaf["weight"] / total * sides / (sides + 1)
        unnamed += mass / (sides + 1)
    return fresh, unnamed


def averaged(ones: list[Drawn], leaves: list[dict], values: list[float]) -> float:
    by_name, group, had, total = {leaf["item"]: leaf for leaf in leaves}, defaultdict(float), 0.0, 0.0
    for leaf in leaves:
        if leaf["state"] == "met":
            group[whole(leaf)] += leaf["weight"]
    for one, value in zip(ones, values):
        leaf = by_name[one.lot["item"]]
        total += had + value / one.lot["chance"]
        had += value * group[whole(leaf)] / leaf["weight"]
    return total / len(ones)


def pull(one: Drawn, leaves: list[dict], found: Laid, kind: int, shown: bool) -> float:
    item, question = one.lot["item"], one.lot["question"]
    if kind == NEW:
        return found.fresh.get(item, 0.0)
    listed = next(leaf["questions"] for leaf in leaves if leaf["item"] == item)
    question = question if (item, question) in found.worth else None
    parts = found.worth.get((item, question), {})
    return sum(share for part, share in parts.items() if question or not shown or part in one.stands) / (listed.count(question) / len(listed) if question else 1.0)


@dataclass
class Day:
    got: list[float]
    lost: list[float]
    tried: list[float]
    could: list[float]
    squares: float
    kinds: float
    lacks: float
    unnamed: float


def of_a_day(ones: list[Drawn], leaves: list[dict], found: Laid) -> Day:
    def each(value, shown: bool) -> list[float]:
        return [averaged(ones, leaves, [pull(one, leaves, found, kind, shown) * value(one) for one in ones]) for kind in (ASKED, NEW)]
    return Day(each(lambda one: one.low, True), each(lambda one: 1 - one.high, True), each(lambda one: 1.0, False), [found.share(leaves, ("met",), kind) for kind in (ASKED, NEW)],
               sum((pull(one, leaves, found, ASKED, False) / one.lot["chance"] / len(ones)) ** 2 for one in ones), of_kinds(leaves, found), found.lacks, found.unnamed)


def of_kinds(leaves: list[dict], found: Laid) -> float:
    met, each = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}, defaultdict(float)
    for (item, question), parts in found.worth.items():
        if item in met:
            each[question or item] += sum(parts.values())
    return sum(share * share for share in each.values())


def guessed(days: list[Day], known: float) -> tuple[float, float]:
    def mean(field: str, kind: int) -> float:
        return sum(getattr(day, field)[kind] for day in days) / len(days)

    rate = mean("got", ASKED) / mean("tried", ASKED) if mean("tried", ASKED) > 1e-12 else 0.0
    seen, unseen = 0.0, rate * sum(known * day.lacks + day.unnamed for day in days) / len(days)
    for kind, share in ((ASKED, known), (NEW, 1.0)):
        tried, could = mean("tried", kind), mean("could", kind)
        here = min(rate, mean("got", kind) / tried) if tried > 1e-12 else rate
        seen += share * here * min(tried, could)
        unseen += share * here * max(0.0, could - tried)
    return seen + unseen / 2, unseen / 2


def apart(shares: dict[str, float], values: dict[str, float]) -> tuple[float, float]:
    middle = sum(share * values.get(part, 0.0) for part, share in shares.items())
    return middle, sum((share * (values.get(part, 0.0) - middle)) ** 2 for part, share in shares.items())


def sampled(paper: Paper, reached: dict[str, float], rate: float) -> float:
    back = paper.again() or paper.parts
    middle, spread = apart(back, {part: got / back[part] for part, got in reached.items() if back[part]})
    _, novel = apart(paper.parts, dict.fromkeys(paper.new_parts, 1.0))
    return 2 * rate * math.sqrt((1 - paper.new_form) ** 2 * spread + middle ** 2 * novel)


def misread(kinds: float, rate: float) -> float:
    wrong, denied = (share * (1 - share) for share in (estimate.FALSE_PASS, estimate.FALSE_FAIL))
    return 2 * math.sqrt(((1 - rate) * wrong + rate * denied) * kinds)


def few(tried: float, right: float, squares: float) -> float:
    carried = tried * tried / squares if squares else 0.0
    share = ((right / tried if tried else 0.0) * carried + 2) / (carried + 4)
    return 2 * math.sqrt(share * (1 - share) / (carried + 4))


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    found = Score(target, drawn, list(empty_days), paper)
    if not drawn or paper is None:
        return found
    by_day, days, reached = defaultdict(list), [], defaultdict(float)
    known = found.known = 1 - paper.new_form
    for one in drawn:
        by_day[one.lot["day"]].append(one)
    for _, ones in sorted(by_day.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        plan = laid(record, leaves, paper)
        day = of_a_day(ones, leaves, plan)
        days.append(day)
        found.met, found.never, found.cut = (known * plan.share(leaves, states, ASKED) + plan.share(leaves, states, NEW) for states in (("met", "today"), ("never",), ("cut",)))
        met = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}
        for (item, _), parts in plan.worth.items():
            for part, share in parts.items():
                reached[part] += share * (item in met)
        found.gained.append(day.got[ASKED])
        found.lost.append(day.lost[ASKED])
        found.lost_new.append(day.lost[NEW])
    found.guess, unseen = guessed(days, known)
    n = len(days)
    found.lacks, found.unnamed, kinds = (sum(getattr(day, name) for day in days) / n for name in ("lacks", "unnamed", "kinds"))
    if n > 1:
        others = [guessed(days[:one] + days[one + 1:], known)[0] for one in range(n)]
        swing = 2 * math.sqrt((n - 1) / n * sum((one - sum(others) / n) ** 2 for one in others))
        tried, got, could = (sum(getattr(day, name)[ASKED] for day in days) for name in ("tried", "got", "could"))
        rate = min(1.0, got / tried) if tried else 0.0
        swing = max(swing, few(tried, got, sum(day.squares for day in days)) * could / n)
        doubt = sampled(paper, {part: amount / n for part, amount in reached.items()}, rate)
        found.give = min(1.0, math.hypot(swing, doubt, known * misread(kinds, rate)) + unseen)
    for per_day in (found.gained, found.lost, found.lost_new):
        per_day += [0.0] * len(found.empty_days)
    found.allowed = estimate.allowance(estimate.FALSE_PASS, kinds) + estimate.SLIPS * sum(one.state == "void" for one in drawn) / len(drawn)
    found.denied = estimate.allowance(estimate.FALSE_FAIL, kinds)
    if paper.again():
        low = max(0.0, estimate.at_least(found.gained, sure) - found.allowed)
        found.asked = (low, max(low, 1 - max(0.0, estimate.at_least(found.lost, sure) - found.denied)))
    return found
