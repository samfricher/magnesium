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

BLOCK, LATE = estimate.FOUR_WEEKS, 10
FEW_TOLD, FEW_ASIDE, BOTH_ENDS = 0.02, 3, 0.975
ASKED, NEW = range(2)


def block(record: Record, target: str, today: date) -> date:
    tests, first = lots.dates(record, target), study_day(int(record.meta.get("lots_from", 0)))
    if not tests:
        return first + timedelta(days=max(0, (today - first).days) // BLOCK * BLOCK)
    return min(test - timedelta(days=max(1, math.ceil((test - today).days / BLOCK)) * BLOCK) for test in tests)


def stretch(record: Record, target: str, today: date) -> tuple[str, str]:
    since, after = block(record, target, today), date.max
    before = since - timedelta(days=BLOCK)

    def draws(start: date, end: date) -> int:
        return sum(lot["target"] == target and start.isoformat() <= lot["day"] < end.isoformat() for lot in record.lots)

    return (before.isoformat(), since.isoformat()) if draws(since, after) < lots.FEWEST <= draws(before, since) else (since.isoformat(), after.isoformat())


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
    luck: float = 1 / 12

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
    likely: tuple[float, float] = (0.0, 1.0)
    mark: tuple[float, float] = (0.0, 1.0)
    allowed: tuple[float, float] = (estimate.FALSE_PASS, 0.0)
    denied: tuple[float, float] = (estimate.FALSE_FAIL, 0.0)
    met: float | None = None
    never: float | None = None
    cut: float | None = None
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

    def share(self, leaves: list[dict], states: tuple[str, ...], kind: int, but: frozenset[str] = frozenset()) -> float:
        names = {leaf["item"] for leaf in leaves if leaf["state"] in states}
        return sum(share for (item, _), parts in self.worth[kind].items() if item in names for part, share in parts.items() if part not in but)

    def unopened(self, leaves: list[dict], kind: int) -> float:
        return self.share(leaves, ("never",), kind, self.one_link)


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


def pull(one: Drawn, leaves: list[dict], found: Laid, kind: int, but: frozenset[str] = frozenset()) -> float:
    item, question = one.lot["item"], one.lot["question"]
    listed = next(leaf["questions"] for leaf in leaves if leaf["item"] == item)
    return sum(share for part, share in found.worth[kind][item, question].items() if part not in but) * len(listed) / listed.count(question) if (item, question) in found.worth[kind] else 0.0


@dataclass
class Day:
    got: list[float]
    lost: list[float]
    tried: list[float]
    could: list[float]
    unopened: list[float]
    squares: float
    sure: float
    aside: list[float]
    held: list[dict[str, float]]


def of_a_day(ones: list[Drawn], leaves: list[dict], found: Laid) -> Day:
    def each(value) -> list[float]:
        return [averaged(ones, leaves, [pull(one, leaves, found, kind) * value(one) for one in ones]) for kind in (ASKED, NEW)]

    def told(one: Drawn) -> float:
        return (one.low + 1 - one.high) * (one.sound and one.state == "answered")
    met = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}
    return Day(each(lambda one: one.low), each(lambda one: 1 - one.high), each(told), [found.share(leaves, ("met",), kind) for kind in (ASKED, NEW)], [found.unopened(leaves, kind) for kind in (ASKED, NEW)],
               sum((pull(one, leaves, found, ASKED) * told(one) / one.lot["chance"] / len(ones)) ** 2 for one in ones), averaged(ones, leaves, [pull(one, leaves, found, ASKED, found.one_link) * one.low for one in ones]),
               [one.high for one in ones if one.sound and one.state == "answered" and not any(pull(one, leaves, found, kind) for kind in (ASKED, NEW))],
               [parts for (item, _), parts in found.worth[ASKED].items() if item in met])


def of_kinds(reached: dict[frozenset[str], float]) -> tuple[float, ...]:
    kinds = []
    for parts, share in reached.items():
        near = [kind for kind in kinds if kind[0] & parts]
        kinds = [kind for kind in kinds if not kind[0] & parts] + [(parts.union(*(kind[0] for kind in near)), share + sum(kind[1] for kind in near))]
    return tuple(sorted(share for _, share in kinds))


def mean(days: list[Day], field: str, kind: int) -> float:
    return sum(getattr(day, field)[kind] for day in days) / len(days)


def rated(days: list[Day]) -> tuple[float, float]:
    tried, got = mean(days, "tried", ASKED), mean(days, "got", ASKED)
    rate, squares = min(1.0, got / tried) if tried > 1e-12 else 0.0, sum(day.squares for day in days)
    return rate, few(tried * len(days), min(got, tried) * len(days), squares)


def kinds_of(days: list[Day]) -> tuple[float, ...]:
    together = defaultdict(float)
    for parts in (parts for day in days for parts in day.held):
        together[frozenset(parts)] += sum(parts.values()) / len(days)
    return of_kinds(together)


def guessed(days: list[Day], known: float, unopened: bool) -> tuple[float, float]:
    rate, doubt = rated(days)
    low, high, some, aside = 0.0, 0.0, mean(days, "tried", ASKED) > FEW_TOLD, [one for day in days for one in day.aside]
    apart_from = sum(aside) / len(aside) if len(aside) >= FEW_ASIDE else 0.0
    for kind, share, whole in ((ASKED, known, 1.0), (NEW, 1.0, 1 - known)):
        tried, whole = min(mean(days, "tried", kind), mean(days, "could", kind)), max(0.0, whole - (mean(days, "unopened", kind) if unopened else 0.0))
        here = mean(days, "got", kind) / mean(days, "tried", kind) if tried > 1e-12 else rate
        low += share * min(rate, here) * tried
        high += share * (min(1.0, max(rate, here)) * tried + min(1.0, max(rate, here, apart_from if kind == NEW else 0.0) + doubt) * max(0.0, whole - tried)) if some else share * whole
    return low, high


def apart(shares: dict[str, float], values: dict[str, float]) -> tuple[float, float]:
    middle = sum(share * values.get(part, 0.0) for part, share in shares.items())
    return middle, sum((share * (values.get(part, 0.0) - middle)) ** 2 for part, share in shares.items())


def sampled(paper: Paper, reached: dict[str, float], rate: float) -> float:
    back = paper.again() or paper.parts
    middle, spread = apart(back, {part: got / back[part] for part, got in reached.items() if back[part]})
    _, novel = apart(paper.parts, dict.fromkeys(paper.new_parts, 1.0))
    return 2 * rate * math.sqrt(paper.returning ** 2 * spread + middle ** 2 * novel)


def misread(kinds: tuple[float, ...], met: float, rate: float) -> tuple[float, float]:
    if not kinds or not met:
        return 0.0, 0.0
    n = max(1, round(sum(kinds) ** 2 / sum(share ** 2 for share in kinds)))

    def room(share: float, held: float) -> float:
        most, some = estimate.most_of(share, n, BOTH_ENDS), min(n, max(1, round(n * held / (1 - share))))
        hidden = held * (n / (n - most) - 1 / (1 - share)) if most < n else 1.0
        return max(estimate.mistaken(kinds, share, BOTH_ENDS) - share, met * min(1.0, max(hidden, (estimate.most_of(share, some, BOTH_ENDS) - some * share) / n)))
    return room(estimate.FALSE_PASS, 1 - rate), room(estimate.FALSE_FAIL, rate)


def likely(days: list[Day], empty: int, paper: Paper, unopened: bool = True) -> tuple[float, float]:
    n, known, reached = len(days), paper.returning, defaultdict(float)
    if n < 2:
        return 0.0, 1.0
    for part, share in (one for day in days for parts in day.held for one in parts.items()):
        reached[part] += share / n
    rate, thin = rated(days)
    others, ends = [guessed(days[:one] + days[one + 1:], known, unopened) for one in range(n)], guessed(days, known, unopened)
    doubt, marked = sampled(paper, reached, rate), misread(kinds_of(days), mean(days, "could", ASKED), rate)
    swings = [2 * math.sqrt((n - 1) / n * sum((one[end] - sum(some[end] for some in others) / n) ** 2 for one in others)) for end in (0, 1)]
    wide = [math.hypot(doubt, known * mistakes, max(swing, thin * (known * mean(days, "could", ASKED) + mean(days, "could", NEW)))) for swing, mistakes in zip(swings, marked)]
    low, high = max(0.0, ends[0] - known * (1 - rate) * estimate.FALSE_PASS - wide[0]), min(1.0, ends[1] + known * rate * estimate.FALSE_FAIL + wide[1])
    return low * n / (n + empty), (high * n + empty) / (n + empty)


def one_mark(days: dict[str, Day], empty: list[str], paper: Paper) -> tuple[float, float]:
    since = (date.fromisoformat(max([*days, *empty])) - timedelta(days=LATE - 1)).isoformat()
    low, high = likely([day for name, day in sorted(days.items()) if name >= since], sum(day >= since for day in empty), paper, unopened=False)
    middle = min(0.95, max(0.05, (low + high) / 2))
    luck, half = 1.96 * math.sqrt(max(0.02, middle * (1 - middle)) * paper.luck), (high - low) / 2
    return max(0.0, low + half - math.hypot(half, luck)), min(1.0, high - half + math.hypot(half, luck))


def few(tried: float, right: float, squares: float) -> float:
    carried = tried * tried / squares if squares else 0.0
    share = ((right / tried if tried else 0.0) * carried + 2) / (carried + 4)
    return 2 * math.sqrt(share * (1 - share) / (carried + 4))


def score(record: Record, target: str, drawn: list[Drawn], paper: Paper | None = None, empty_days: list[str] = (), sure: float = estimate.SURE) -> Score:
    found = Score(target, drawn, list(empty_days), paper)
    if not drawn or paper is None:
        return found
    by_day, by_name, known = defaultdict(list), {}, paper.returning
    for one in drawn:
        by_day[one.lot["day"]].append(one)
    for name, ones in sorted(by_day.items()):
        leaves = json.loads(ones[0].lot["frame"])["leaves"]
        plan = laid(leaves, paper)
        day = by_name[name] = of_a_day(ones, leaves, plan)
        found.lacks += plan.lacks
        found.once_linked += plan.share(leaves, ("met",), ASKED) - plan.share(leaves, ("met",), ASKED, plan.one_link)
        found.met, found.never, found.cut = (known * plan.share(leaves, states, ASKED) + plan.share(leaves, states, NEW) for states in (("met", "today"), ("never",), ("cut",)))
        found.gained.append(day.got[ASKED])
        found.lost.append(day.lost[ASKED])
        for leaf in leaves:
            if leaf["state"] == "cut":
                found.cut_from[leaf["item"]] = found.cut_from.get(leaf["item"], 0.0) + (known * plan.share([leaf], ("cut",), ASKED) + plan.share([leaf], ("cut",), NEW)) / len(by_day) / max(1e-9, known + paper.once)
    days = list(by_name.values())
    found.lacks, found.once_linked, kinds = found.lacks / len(days), found.once_linked / len(days), kinds_of(days)
    found.likely, found.mark = likely(days, len(found.empty_days), paper), one_mark(by_name, found.empty_days, paper)
    again = paper.again()
    pairs = tuple(sum(again.get(part, 0.0) for part in pair) for pair in paper.pairs)
    wrong, some = estimate.mistaken(pairs, estimate.FALSE_PAIRS, estimate.SURE), estimate.FALSE_PAIRS * sum(pairs)
    if wrong >= found.once_linked:
        found.gained, wrong, some = [day.sure for day in days], 0.0, 0.0
    else:
        found.once_linked = 0.0
    for per_day in (found.gained, found.lost):
        per_day += [0.0] * len(found.empty_days)
    found.unopened = sum(day.unopened[ASKED] for day in days) / len(found.gained)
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
