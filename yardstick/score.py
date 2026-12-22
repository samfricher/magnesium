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

BLOCK = 28
FEW_TOLD, BOTH_ENDS = 0.02, 0.975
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
    new: float = 0.0
    new_parts: frozenset[str] = frozenset()
    once: float = 0.0
    split: dict[tuple[str, frozenset[str]], dict[str, float]] = field(default_factory=dict)
    one_link: frozenset[str] = frozenset()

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
    likely: tuple[float, float] = (0.0, 1.0)
    allowed: tuple[float, float] = (estimate.FALSE_PASS, 0.0)
    denied: tuple[float, float] = (estimate.FALSE_FAIL, 0.0)
    met: float | None = None
    never: float | None = None
    cut: float | None = None
    lacks: float = 0.0
    gained: list[float] = field(default_factory=list)
    lost: list[float] = field(default_factory=list)
    lost_new: list[float] = field(default_factory=list)
    unopened: float = 0.0
    unopened_new: float = 0.0


@dataclass
class Laid:
    worth: tuple[dict[tuple[str, str], dict[str, float]], dict[tuple[str, str], dict[str, float]]]
    lacks: float
    one_link: frozenset[str] = frozenset()

    def share(self, leaves: list[dict], states: tuple[str, ...], kind: int, but: frozenset[str] = frozenset()) -> float:
        names = {leaf["item"] for leaf in leaves if leaf["state"] in states}
        return sum(share for (item, _), parts in self.worth[kind].items() if item in names for part, share in parts.items() if part not in but)

    def unopened(self, leaves: list[dict], kind: int) -> float:
        return self.share(leaves, ("never", "cut"), kind, self.one_link)


def entry(record: Record, leaf: dict, question: str) -> str:
    noted, item = {record.home(one) for one in record.uses.get(question, ())}, record.home(leaf["item"])
    return item if not noted or item in noted else record.home(whole(leaf))


def listings(record: Record, leaves: list[dict]) -> dict[str, frozenset[str]]:
    under = defaultdict(set)
    for leaf in leaves:
        for question in leaf["questions"]:
            under[record.home(question)].add(entry(record, leaf, question))
    return {question: frozenset(entries) for question, entries in under.items()}


def laid(record: Record, leaves: list[dict], paper: Paper) -> Laid:
    under, stands, hosts, back = listings(record, leaves), defaultdict(set), defaultdict(dict), paper.again() or paper.parts
    forms = Counter((question, entry(record, leaf, question)) for leaf in leaves for question in set(leaf["questions"]))
    for question in under:
        for part in paper.stands.get(question, ()):
            stands[part].add(question)
    for leaf in leaves:
        for question in sorted(set(leaf["questions"])):
            home, noted = record.home(question), entry(record, leaf, question)
            for part in paper.stands.get(home, ()):
                hosts[part][leaf["item"], question] = paper.portion(home, noted, under[home]) / forms[question, noted] / len(stands[part])
    singles = {part: paper.parts[part] for part in sorted(paper.new_parts)}
    worth = tuple(defaultdict(dict) for _ in (ASKED, NEW))
    for kind, shares in ((ASKED, back), (NEW, {part: paper.once * share / sum(singles.values()) for part, share in singles.items()})):
        for part, places in hosts.items():
            for place, share in places.items() if shares.get(part) else ():
                worth[kind][place][part] = shares[part] * share
    return Laid(worth, sum(share * (1 - sum(hosts.get(part, {}).values())) for part, share in back.items()), paper.one_link)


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


def pull(one: Drawn, leaves: list[dict], found: Laid, kind: int) -> float:
    item, question = one.lot["item"], one.lot["question"]
    listed = next(leaf["questions"] for leaf in leaves if leaf["item"] == item)
    return sum(found.worth[kind][item, question].values()) * len(listed) / listed.count(question) if (item, question) in found.worth[kind] else 0.0


@dataclass
class Day:
    got: list[float]
    lost: list[float]
    tried: list[float]
    could: list[float]
    unopened: list[float]
    squares: float
    kinds: float
    lacks: float


def of_a_day(ones: list[Drawn], leaves: list[dict], found: Laid) -> Day:
    def each(value) -> list[float]:
        return [averaged(ones, leaves, [pull(one, leaves, found, kind) * value(one) for one in ones]) for kind in (ASKED, NEW)]

    def told(one: Drawn) -> float:
        return (one.low + 1 - one.high) * (one.sound and one.state == "answered")
    return Day(each(lambda one: one.low), each(lambda one: 1 - one.high), each(told), [found.share(leaves, ("met",), kind) for kind in (ASKED, NEW)], [found.unopened(leaves, kind) for kind in (ASKED, NEW)],
               sum((pull(one, leaves, found, ASKED) * told(one) / one.lot["chance"] / len(ones)) ** 2 for one in ones), of_kinds(leaves, found), found.lacks)


def of_kinds(leaves: list[dict], found: Laid) -> float:
    met, bit, each = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}, {}, defaultdict(float)
    for (item, question), parts in found.worth[ASKED].items():
        if item in met:
            each[question, sum(1 << bit.setdefault(part, len(bit)) for part in parts)] += sum(parts.values())
    shares = [(asks, share) for (_, asks), share in each.items()]
    return sum(share * sum(other for near, other in shares if asks & near) for asks, share in shares)


def mean(days: list[Day], field: str, kind: int) -> float:
    return sum(getattr(day, field)[kind] for day in days) / len(days)


def rated(days: list[Day]) -> tuple[float, float]:
    tried, got = mean(days, "tried", ASKED), mean(days, "got", ASKED)
    rate, squares = min(1.0, got / tried) if tried > 1e-12 else 0.0, sum(day.squares for day in days)
    return rate, few(tried * len(days), min(got, tried) * len(days), squares)


def guessed(days: list[Day], known: float) -> tuple[float, float]:
    rate, doubt = rated(days)
    low, high, some = 0.0, 0.0, mean(days, "tried", ASKED) > FEW_TOLD
    for kind, share, whole in ((ASKED, known, 1.0), (NEW, 1.0, 1 - known)):
        tried, whole = min(mean(days, "tried", kind), mean(days, "could", kind)), max(0.0, whole - mean(days, "unopened", kind))
        here = mean(days, "got", kind) / mean(days, "tried", kind) if tried > 1e-12 else rate
        low += share * min(rate, here) * tried
        high += share * (min(1.0, max(rate, here)) * tried + min(1.0, max(rate, here) + doubt) * max(0.0, whole - tried)) if some else share * whole
    return low, high


def apart(shares: dict[str, float], values: dict[str, float]) -> tuple[float, float]:
    middle = sum(share * values.get(part, 0.0) for part, share in shares.items())
    return middle, sum((share * (values.get(part, 0.0) - middle)) ** 2 for part, share in shares.items())


def sampled(paper: Paper, reached: dict[str, float], rate: float) -> float:
    back = paper.again() or paper.parts
    middle, spread = apart(back, {part: got / back[part] for part, got in reached.items() if back[part]})
    _, novel = apart(paper.parts, dict.fromkeys(paper.new_parts, 1.0))
    return 2 * rate * math.sqrt(paper.returning ** 2 * spread + middle ** 2 * novel)


def misread(kinds: float, met: float, rate: float) -> tuple[float, float]:
    if not kinds:
        return 0.0, 0.0
    n = max(1, round(met ** 2 / kinds))

    def room(share: float, held: float) -> float:
        most, some = estimate.most_of(share, n, BOTH_ENDS), min(n, max(1, round(n * held / (1 - share))))
        hidden = held * (n / (n - most) - 1 / (1 - share)) if most < n else 1.0
        return met * min(1.0, max(hidden, (estimate.most_of(share, some, BOTH_ENDS) - some * share) / n))
    return room(estimate.FALSE_PASS, 1 - rate), room(estimate.FALSE_FAIL, rate)


def few(tried: float, right: float, squares: float) -> float:
    carried = tried * tried / squares if squares else 0.0
    share = ((right / tried if tried else 0.0) * carried + 2) / (carried + 4)
    return 2 * math.sqrt(share * (1 - share) / (carried + 4))


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    found = Score(target, drawn, list(empty_days), paper)
    if not drawn or paper is None:
        return found
    by_day, days, reached = defaultdict(list), [], defaultdict(float)
    known = paper.returning
    for one in drawn:
        by_day[one.lot["day"]].append(one)
    for _, ones in sorted(by_day.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        plan = laid(record, leaves, paper)
        day = of_a_day(ones, leaves, plan)
        days.append(day)
        found.met, found.never, found.cut = (known * plan.share(leaves, states, ASKED) + plan.share(leaves, states, NEW) for states in (("met", "today"), ("never",), ("cut",)))
        met = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}
        for (item, _), parts in plan.worth[ASKED].items():
            for part, share in parts.items():
                reached[part] += share * (item in met)
        found.gained.append(day.got[ASKED])
        found.lost.append(day.lost[ASKED])
        found.lost_new.append(day.lost[NEW])
    n = len(days)
    found.lacks, kinds = (sum(getattr(day, name) for day in days) / n for name in ("lacks", "kinds"))
    if n > 1:
        rate, thin = rated(days)
        others, ends = [guessed(days[:one] + days[one + 1:], known) for one in range(n)], guessed(days, known)
        doubt, marked = sampled(paper, {part: amount / n for part, amount in reached.items()}, rate), misread(kinds, mean(days, "could", ASKED), rate)
        swings = [2 * math.sqrt((n - 1) / n * sum((one[end] - sum(some[end] for some in others) / n) ** 2 for one in others)) for end in (0, 1)]
        wide = [math.hypot(doubt, known * mistakes, max(swing, thin * (known * mean(days, "could", ASKED) + mean(days, "could", NEW)))) for swing, mistakes in zip(swings, marked)]
        low, high = max(0.0, ends[0] - known * (1 - rate) * estimate.FALSE_PASS - wide[0]), min(1.0, ends[1] + known * rate * estimate.FALSE_FAIL + wide[1])
        found.likely = low * n / (n + len(found.empty_days)), (high * n + len(found.empty_days)) / (n + len(found.empty_days))
    for per_day in (found.gained, found.lost, found.lost_new):
        per_day += [0.0] * len(found.empty_days)
    found.unopened, found.unopened_new = (sum(day.unopened[kind] for day in days) / len(found.gained) for kind in (ASKED, NEW))
    found.allowed = estimate.allowance(estimate.FALSE_PASS, kinds, estimate.SLIPS * sum(one.state == "void" for one in drawn) / len(drawn))
    found.denied = estimate.allowance(estimate.FALSE_FAIL, kinds)
    if paper.again():
        low, lost = estimate.surely(found.gained, found.allowed, sure), estimate.surely(found.lost, found.denied, sure)
        found.asked = (low, max(low, 1 - lost - found.unopened))
    return found


def verdict(found: Score, since: str, tampered: list[str], elsewhere: int = 0) -> str:
    if tampered:
        return "void: the draw does not match its seed"
    if len(found.drawn) < lots.FEWEST:
        return f"no verdict: {len(found.drawn)} of at least {lots.FEWEST} draws since {since}"
    if found.paper is None:
        return "no verdict: no real paper to weigh it by"
    if elsewhere > len(found.gained) / 3:
        return f"no verdict: since the first draw, on {elsewhere} of {len(found.gained)} study days questions were drawn for another test of this course only"
    if found.asked == (0.0, 1.0) and not found.paper.again():
        return "no verdict: no question on these papers was ever asked twice, so there is nothing to test a learner on that a new paper would ask"
    if found.lacks > 1 - 1e-9:
        return "no verdict: the plan holds none of the real questions that keep coming back, so nothing drawn from it can stand for them"
    return "a verdict"
