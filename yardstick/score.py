from __future__ import annotations

import json
import math
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from datetime import date, timedelta

import estimate
import lots
from common import study_day
from lots import Drawn, whole
from record import Record

BLOCK = estimate.FOUR_WEEKS
ASKED, NEW = range(2)


def block(record: Record, target: str, today: date) -> date:
    tests, first = lots.dates(record, target), study_day(int(record.meta.get("lots_from", 0)))
    starts = [test - timedelta(days=max(1, math.ceil((test - today).days / BLOCK)) * BLOCK) for test in tests]
    if not tests or lots.undated(record, target):
        starts.append(first + timedelta(days=max(0, (today - first).days) // BLOCK * BLOCK))
    return min(starts)


def stretch(record: Record, target: str, today: date) -> str:
    since = block(record, target, today)
    few_yet = sum(lot["target"] == target and lot["day"] >= since.isoformat() for lot in record.lots) < lots.FEWEST
    return (since - timedelta(days=BLOCK * few_yet)).isoformat()


@dataclass
class Paper:
    parts: dict[str, float]
    stands: dict[str, set[str]]
    links: dict[str, list[str]]
    new: float = 0.0
    new_parts: frozenset[str] = frozenset()
    once: float = 0.0
    split: dict[tuple[str, frozenset[str]], dict[str, float]] = field(default_factory=dict)
    pairs: tuple[frozenset[str], ...] = ()

    @property
    def one_link(self) -> frozenset[str]:
        return frozenset().union(*self.pairs)

    def portion(self, question: str, entry: str, among: frozenset[str]) -> float:
        return self.split.get((question, among), {}).get(entry, 1 / len(among))

    @property
    def returning(self) -> float:
        return max(0.0, 1 - self.new - self.once)

    def again(self) -> dict[str, float]:
        back = {part: share for part, share in self.parts.items() if part not in self.new_parts}
        total = sum(back.values())
        return {part: share / total for part, share in back.items()} if total > 0 else {}

    def expected(self) -> dict[str, float]:
        single = sum(share for part, share in self.parts.items() if part in self.new_parts)
        again = self.again()
        if not again:
            return self.parts
        return {part: self.returning * again[part] if part in again else self.once * share / single for part, share in self.parts.items()}


@dataclass
class Score:
    target: str
    drawn: list[Drawn]
    empty_days: list[str]
    paper: Paper | None
    asked: tuple[float, float] = (0.0, 1.0)
    most_of_met: float = 1.0
    allowed: tuple[float, float] = (estimate.FALSE_PASS, 0.0)
    denied: tuple[float, float] = (estimate.FALSE_FAIL, 0.0)
    never: float = 0.0
    cut_from: dict[str, float] = field(default_factory=dict)
    lacks: float = 0.0
    once_linked: float = 0.0
    gained: list[float] = field(default_factory=list)
    lost: list[float] = field(default_factory=list)
    unopened: float = 0.0


@dataclass
class Laid:
    worth: tuple[dict[tuple[str, str], dict[str, float]], dict[tuple[str, str], dict[str, float]]]
    lacks: float
    one_link: frozenset[str] = frozenset()
    gone: tuple[dict[str, float], ...] = ()

    def share(self, leaves: list[dict], states: tuple[str, ...], kind: int, but: frozenset[str] = frozenset()) -> float:
        names = {leaf["item"] for leaf in leaves if leaf["state"] in states}
        return sum(share for (item, _), parts in self.worth[kind].items() if item in names for part, share in parts.items() if part not in but)

    def unopened(self, leaves: list[dict]) -> float:
        return self.share(leaves, ("never",), ASKED, self.one_link)


def entry(leaf: dict) -> str:
    return leaf.get("under") or leaf["item"]


def listings(leaves: list[dict]) -> dict[str, frozenset[str]]:
    under = defaultdict(set)
    for leaf in leaves:
        for question in leaf["questions"]:
            under[question].add(entry(leaf))
    return {question: frozenset(entries) for question, entries in under.items()}


def laid(leaves: list[dict], paper: Paper) -> Laid:
    under, stands, hosts, back = listings(leaves), defaultdict(set), defaultdict(dict), paper.again() or paper.parts
    forms, untraced = Counter((question, entry(leaf)) for leaf in leaves for question in set(leaf["questions"])), sum(question not in paper.stands for question in under)
    for question in under:
        for part in paper.stands.get(question, ()):
            stands[part].add(question)
    for leaf in leaves:
        for question in sorted(set(leaf["questions"])):
            for part in paper.stands.get(question, ()):
                hosts[part][leaf["item"], question] = paper.portion(question, entry(leaf), under[question]) / forms[question, entry(leaf)] / (len(stands[part]) + untraced)
    singles = {part: paper.parts[part] for part in sorted(paper.new_parts)}
    worth = tuple(defaultdict(dict) for _ in (ASKED, NEW))
    for kind, shares in ((ASKED, back), (NEW, {part: paper.once * share / sum(singles.values()) for part, share in singles.items()})):
        for part, places in hosts.items():
            for place, share in places.items() if shares.get(part) else ():
                worth[kind][place][part] = shares[part] * share
    return Laid(worth, sum(share * (1 - sum(hosts.get(part, {}).values())) for part, share in back.items()), paper.one_link,
                tuple({part: share * untraced / (len(stands[part]) + untraced)} for part, share in back.items()) if untraced else ())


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


def pull(one: Drawn, leaves: list[dict], found: Laid, but: frozenset[str] = frozenset()) -> float:
    item, question = one.lot["item"], one.lot["question"]
    listed = next(leaf["questions"] for leaf in leaves if leaf["item"] == item)
    return sum(share for part, share in found.worth[ASKED][item, question].items() if part not in but) * len(listed) / listed.count(question) if (item, question) in found.worth[ASKED] else 0.0


@dataclass
class Day:
    got: float
    sure: float
    lost: float
    unopened: float
    held: list[dict[str, float]]


def of_a_day(ones: list[Drawn], leaves: list[dict], found: Laid) -> Day:
    def each(value, but: frozenset[str] = frozenset()) -> float:
        return averaged(ones, leaves, [pull(one, leaves, found, but) * value(one) for one in ones])

    met = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}
    return Day(each(lambda one: one.low), each(lambda one: one.low, found.one_link), each(lambda one: 1 - one.high), found.unopened(leaves), [*found.gone, *(parts for (item, _), parts in found.worth[ASKED].items() if item in met)])


def of_kinds(reached: dict[frozenset[str], float]) -> tuple[float, ...]:
    kinds = []
    for parts, share in reached.items():
        near = [kind for kind in kinds if kind[0] & parts]
        kinds = [kind for kind in kinds if not kind[0] & parts] + [(parts.union(*(kind[0] for kind in near)), share + sum(kind[1] for kind in near))]
    return tuple(sorted(round(share, 9) for _, share in kinds))


def kinds_of(days: list[Day]) -> tuple[float, ...]:
    together = defaultdict(float)
    for parts in (parts for day in days for parts in day.held):
        together[frozenset(parts)] += sum(parts.values()) / len(days)
    return of_kinds(together)


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    found = Score(target, drawn, list(empty_days), paper)
    if not drawn or paper is None:
        return found
    by_day, days, known = defaultdict(list), [], paper.returning
    for one in drawn:
        by_day[one.lot["day"]].append(one)
    for _, ones in sorted(by_day.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        plan = laid(leaves, paper)
        days.append(of_a_day(ones, leaves, plan))
        found.lacks += plan.lacks
        found.once_linked += plan.share(leaves, ("met",), ASKED) - plan.share(leaves, ("met",), ASKED, plan.one_link)
        found.never += (known * plan.share(leaves, ("never",), ASKED) + plan.share(leaves, ("never",), NEW)) / len(by_day)
        for leaf in leaves:
            if leaf["state"] == "cut":
                found.cut_from[leaf["item"]] = found.cut_from.get(leaf["item"], 0.0) + (known * plan.share([leaf], ("cut",), ASKED) + plan.share([leaf], ("cut",), NEW)) / len(by_day) / max(1e-9, known + paper.once)
    found.lacks, found.once_linked, kinds = found.lacks / len(days), found.once_linked / len(days), kinds_of(days)
    again = paper.again()
    pairs = tuple(sum(again.get(part, 0.0) for part in pair) for pair in paper.pairs)
    wrong, some = estimate.mistaken(pairs, estimate.FALSE_PAIRS, estimate.SURE), estimate.FALSE_PAIRS * sum(pairs)
    found.gained, found.lost = [day.got for day in days], [day.lost for day in days]
    if wrong >= found.once_linked:
        found.gained, wrong, some = [day.sure for day in days], 0.0, 0.0
    else:
        found.once_linked = 0.0
    for per_day in (found.gained, found.lost):
        per_day += [0.0] * len(found.empty_days)
    found.unopened = sum(day.unopened for day in days) / len(found.gained)
    found.allowed = estimate.allowance(estimate.FALSE_PASS, kinds, estimate.SLIPS * sum(one.state == "void" for one in drawn) / len(drawn))
    found.allowed = found.allowed[0] + some, math.hypot(found.allowed[1], max(0.0, wrong - some))
    found.denied = estimate.allowance(estimate.FALSE_FAIL, kinds)
    if again:
        low, lost = estimate.surely(found.gained, found.allowed, sure), estimate.surely(found.lost, found.denied, sure)
        found.asked, found.most_of_met = (low, max(low, 1 - lost)), max(low, 1 - lost - found.unopened)
    return found


def verdict(found: Score, since: str, tampered: list[str], elsewhere: int = 0, test: date | None = None) -> str:
    if tampered:
        return "void: the draw does not match its seed"
    if test and any(one.lot["day"] >= test.isoformat() for one in found.drawn):
        return f"no verdict: the record now says the test was on {test}, and questions were still being drawn for it on that day or later"
    if len(found.drawn) < lots.FEWEST:
        return f"no verdict: {len(found.drawn)} of at least {lots.FEWEST} draws since {since}"
    if found.paper is None:
        return "no verdict: no real paper to weigh it by"
    if elsewhere > len(found.gained) / 3:
        return f"no verdict: since the first draw, on {elsewhere} of {len(found.gained)} study days questions were drawn for another test of this course only"
    if found.asked == (0.0, 1.0) and not found.paper.again():
        return "no verdict: no two real papers here ask the same kind of question, so nothing shows what a new paper would ask again"
    if found.lacks > 1 - 1e-9:
        return "no verdict: the plan holds none of the real questions that keep coming back, so nothing drawn from it can stand for them"
    return "a verdict"
