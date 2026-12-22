from __future__ import annotations

import json
import math
import random
from collections import defaultdict
from dataclasses import dataclass
from datetime import date, timedelta

import bars
import estimate
import lots
import marker
import panel
import score
from common import day_begins, study_day
from record import Record

START = date(2030, 1, 7)
DAYS = 14
BUDGET = 40.0
COST = {"explain": 2.0, "ask": 2.5, "easy": 0.7, "shown": 1.5}
FALSE_CREDIT, MISSED_CREDIT, STRETCHED, OTHER_SIDE = estimate.FALSE_PASS, estimate.FALSE_FAIL, 0.15, estimate.SLIPS
NOTED, NOT_SEEN, KIN_WRONG, KIN_MISSED = 0.8, 0.05, 0.05, 0.10
PAPERS, MANY_PAPERS, TWO_PAPERS, PARTS = 5, 20, 2, 12
EVEN, ONE_OFFS, SIX, THREE, LONG, MANY = "an even course", "mostly one-off questions", "six kinds of question", "three kinds of question", "questions that join an easy idea and a hard one", "an even course with twenty papers"
TWO = "an even course with two papers"
UNTIDY = "an even course, with as many drawn questions lost or spoiled as in real lessons"
CEILING, FADE, FIRST_HOLD, TEST_HOLDS, SAME_DAY, FORGOT_FIRST = 0.835, 0.425, 1.674, 5.39, 7.1, 25.0
READ_HOLDS, READ_AGAIN = 15.0, 0.6
KNEW_HOLDS = 40.0
FROM_PAPERS, ASKED_BY_ONE = 0.75, 0.25
MIXED, IN_A_ROW, MOST_REACH = 0.25, 0.05, 0.95
WARMED_NEXT_DOOR, DRAWS = 0.2, 4
LOST_DRAWS, SPOILED_DRAWS = 0.14, 0.17


@dataclass(frozen=True)
class Mind:
    name: str
    reads: float
    holds: float
    transfer: float
    knew: float


READER = Mind("a published experiment's reader", 0.898, 1.0, 1.0, 0.0)
MINDS = (
    Mind("steady", 0.55, 1.0, 0.60, 0.10),
    Mind("quick to forget", 0.55, 0.45, 0.55, 0.05),
    Mind("learns the case, not the idea", 0.55, 1.0, 0.30, 0.05),
    Mind("knew half of it already", 0.60, 1.2, 0.70, 0.50),
    Mind("sat the lectures and did the problem sheets", 0.60, 1.2, 0.90, 0.90),
)


@dataclass
class Leaf:
    name: str
    topic: str
    planned: float
    asked: float
    hard: float
    trivial: bool = False
    joined: str = ""
    off_map: bool = False
    before: float = 0.0
    age: int = 0
    known: float = 0.0
    holds: float = FIRST_HOLD
    nights: int = 0
    tests_today: int = 0
    reads_today: int = 0
    reach: float = 0.5
    case: float = 0.0
    met: bool = False
    today: bool = False
    cut: bool = False


class Student:
    def __init__(self, mind: Mind, seed: int):
        self.mind, self.r, self.latest = mind, random.Random(f"student/{mind.name}/{seed}"), None

    def begins(self, leaf: Leaf):
        leaf.reach = self.mind.transfer
        leaf.before = min(0.9, 2 * self.mind.knew * self.r.random() * (1 - 0.5 * leaf.hard))
        leaf.holds = FIRST_HOLD * self.mind.holds

    def learned(self, leaf: Leaf) -> float:
        return leaf.known * (1 + leaf.nights / leaf.holds) ** -FADE

    def unknown_before(self, leaf: Leaf) -> float:
        return 1 - leaf.before * (1 + leaf.age / KNEW_HOLDS) ** -FADE

    def knows(self, leaf: Leaf) -> float:
        return 1 - (1 - self.learned(leaf)) * self.unknown_before(leaf)

    def forgot(self, leaf: Leaf) -> float:
        return 1 - self.learned(leaf) / leaf.known if leaf.known else 0.0

    def reads(self, leaf: Leaf, well: float = 1.0):
        now = self.knows(leaf)
        most = max(now, 1 - (1 - CEILING) * (1 if self.mind is READER else 0.3))
        share = min(1.0, self.mind.reads * well) * (1 - 0.6 * leaf.hard) * READ_AGAIN ** leaf.reads_today
        known = 1 - (1 - now - (most - now) * share) / self.unknown_before(leaf)
        holds = leaf.holds + READ_HOLDS * self.mind.holds * self.forgot(leaf) * share
        if known * (1 + 7 / holds) ** -FADE >= leaf.known * (1 + (leaf.nights + 7) / leaf.holds) ** -FADE:
            leaf.known, leaf.nights, leaf.holds = known, 0, holds
        leaf.reads_today += 1
        self.latest = leaf.name

    def chance(self, leaf: Leaf, same_case: bool = False) -> float:
        return max(self.knows(leaf) * leaf.reach, 0.97 * leaf.case if same_case else 0.0)

    def retrieves(self, leaf: Leaf, new_case: bool = True, worth: float = 1.0):
        forgot = self.forgot(leaf)
        leaf.known, leaf.nights = self.learned(leaf), 0
        leaf.holds += worth * TEST_HOLDS * self.mind.holds * (1 + FORGOT_FIRST * forgot) / (1 + SAME_DAY * leaf.tests_today)
        leaf.tests_today += 1
        leaf.case += (1 - leaf.case) * 0.6
        if new_case:
            self.broadens(leaf, worth)
        self.latest = leaf.name

    def broadens(self, leaf: Leaf, worth: float):
        leaf.reach += max(0.0, MOST_REACH - leaf.reach) * worth * (IN_A_ROW if self.latest == leaf.name else MIXED)

    def sleeps(self, leaf: Leaf):
        leaf.nights += 1
        leaf.age += 1
        leaf.tests_today = leaf.reads_today = 0
        leaf.case *= 0.93
        self.latest = None


def experiment(steps: str, nights: int) -> float:
    student, leaf = Student(READER, 0), Leaf("", "", 1, 1, 0.0, reach=1.0)
    for step in steps + "." * nights:
        {"S": student.reads, "T": lambda one: student.retrieves(one, new_case=False), ".": student.sleeps}[step](leaf)
    return student.knows(leaf)


def shared(leaves: list[Leaf]):
    planned, real = defaultdict(int), defaultdict(int)
    for leaf in leaves:
        planned[leaf.topic] += not leaf.off_map
        real[leaf.topic] += leaf.asked > 0 and not leaf.trivial
    for leaf in leaves:
        leaf.planned = 0.0 if leaf.off_map else leaf.planned / planned[leaf.topic]
        leaf.asked = 0.0 if leaf.trivial or not leaf.asked else leaf.asked / real[leaf.topic]
    for name in ("planned", "asked"):
        whole = sum(getattr(leaf, name) for leaf in leaves) or 1.0
        for leaf in leaves:
            setattr(leaf, name, getattr(leaf, name) / whole)


def course(seed: int, plan=None, kind: str = EVEN) -> list[Leaf]:
    r = random.Random(f"course/{seed}")
    leaves = []
    if kind == ONE_OFFS:
        leaves = [Leaf(f"back{n}.l", f"back{n}", 1 / 12, 1 / 12, 0.15 + 0.8 * r.random()) for n in range(5)]
        leaves += [Leaf(f"t{n % 20}.l{n}", f"t{n % 20}", 7 / 240, 7 / 240, 0.15 + 0.8 * r.random()) for n in range(200)]
    if kind in (SIX, THREE):
        leaves = [Leaf(f"t{n}.l", f"t{n}", share, share, 0.15 + 0.8 * r.random()) for n in range(6 if kind == SIX else 3) for share in [0.7 + 0.6 * r.random()]]
    if kind == LONG:
        for n in range(12):
            share = 0.5 + r.random()
            leaves += [Leaf(f"t{n}.hard", f"t{n}", share, share, 0.6 + 0.35 * r.random(), joined=f"t{n}.easy"), Leaf(f"t{n}.easy", f"t{n}", share, 0.0, 0.05 + 0.1 * r.random())]
    for t in range(10 if kind in (EVEN, MANY, TWO, UNTIDY) else 0):
        share = r.random() ** 1.5 + 0.05
        guess = share * math.exp(r.gauss(0, 0.35))
        for n in range(r.randint(3, 6)):
            leaves.append(Leaf(f"t{t}.l{n}", f"t{t}", guess, share, 0.15 + 0.8 * r.random()))
    if plan:
        leaves = plan(leaves, r)
    shared(leaves)
    return sorted(leaves, key=lambda leaf: leaf.name)


class World(Record):
    def __init__(self, mind: Mind, seed: int, teacher=None, days: int = DAYS, kind: str = EVEN):
        self.r, self.days = random.Random(f"world/{mind.name}/{seed}"), days
        self.student, self.leaves = Student(mind, seed), course(seed, getattr(teacher, "plan", None), kind)
        self.by_name = {leaf.name: leaf for leaf in self.leaves}
        self.of = {leaf.name: leaf.topic if getattr(teacher, "coarse", False) else leaf.name for leaf in self.leaves}
        self.papers, self.asked, self.noted, self.about = self.r.choices(self.leaves, [one.asked for one in self.leaves], k={MANY: MANY_PAPERS, TWO: TWO_PAPERS}.get(kind, PAPERS) * PARTS), defaultdict(int), defaultdict(list), {}
        self.ruled_out: set[str] = set()
        self.same = {n: set() for n in range(len(self.papers))}
        for n, leaf in enumerate(self.papers):
            self.asked[leaf.name] += 1
            if not all(self.by_name[one].off_map for one in self.needs(leaf.name)) and self.r.random() < NOTED:
                self.note(leaf.name, f"p{n}")
            for m in range(n):
                other = self.papers[m]
                if m // PARTS != n // PARTS and (self.r.random() >= KIN_MISSED if other is leaf else other.topic == leaf.topic and self.r.random() < KIN_WRONG):
                    self.same[n].add(m)
                    self.same[m].add(n)
        self.items, self.targets, self.n = {}, {"m": {"at": (START + timedelta(days=days)).isoformat(), "label": "the test"}}, 0
        getattr(teacher, "reads_papers", lambda _: None)(self)
        self.under = defaultdict(list)
        for leaf in self.leaves:
            if not leaf.off_map:
                self.under[self.of[leaf.name]].append(leaf)
        for leaf in self.leaves:
            self.student.begins(leaf)
        self.moved, self.struck, self.fooled = [], [], {leaf.name: (self.r.random() < FALSE_CREDIT, self.r.random() < MISSED_CREDIT) for leaf in self.leaves}
        self.meta, self.moves, self.earlier, self.placed = {"lot_seed": f"{self.r.random()}", "lots_from": day_begins(START)}, {}, [], {}
        self.items |= {some[0].topic: {"kind": "idea", "title": some[0].topic, "parent": None} for some in self.under.values()}
        self.items |= {item: {"kind": "form", "title": item, "parent": some[0].topic} for item, some in self.under.items() if item not in self.items}
        self.uses, self.choices, self.turns, self.messages, self.amended, self.sittings = {}, [], {}, {}, [], []
        self.lots, self.touches, self.answers, self.tasks, self.really, self.slips, self.wasted, self.untidy = [], [], [], {}, {}, {}, {}, kind == UNTIDY
        self.marks: dict[str, bool] = {}
        self.truths, self.no_checks, self.now = [], False, day_begins(START)

    def needs(self, name: str) -> list[str]:
        return [name, *([self.by_name[name].joined] if self.by_name[name].joined else [])]

    def could(self, name: str) -> float:
        needs = self.needs(name)
        return sum(self.student.chance(self.by_name[one]) for one in needs) / len(needs)

    def note(self, name: str, question: str):
        self.about[question] = name
        for leaf in self.leaves:
            if leaf.name.split("~")[0] in self.needs(name) and not leaf.off_map:
                self.noted[leaf.name].append(question)

    def listings(self) -> dict[str, frozenset[str]]:
        under = defaultdict(set)
        for item, some in self.under.items():
            for leaf in some:
                for question in self.listed(leaf.name):
                    under[question].add(item)
        return {question: frozenset(items) for question, items in under.items()}

    def shares(self) -> dict[tuple[str, frozenset[str]], dict[str, float]]:
        found = {}
        for question, items in self.listings().items():
            steps, held = self.needs(self.about[question]), defaultdict(float)
            for step in steps:
                named = [item for item in sorted(items) if any(leaf.name.split("~")[0] == step for leaf in self.under[item])]
                for item in named:
                    held[item] += 1 / len(steps) / len(named)
            if len(items) > 1:
                found[question, items] = {item: held[item] for item in items}
        return found

    def tick(self) -> int:
        self.now += 60_000
        return self.now

    def turn(self, message: str = "talk") -> int:
        number, at = len(self.turns) + 1, self.tick()
        event = f"q{number}" if message == "question" else None
        if event:
            self.messages[event] = {"event_id": event, "thread": "t", "speaker": "learner", "text": "How does that one go?", "at_ms": at}
        self.turns[number] = {"turn_no": number, "thread": "t", "learner_event": event, "at_ms": at, "target": "m", "message": message}
        return number

    def spend(self, what: str) -> bool:
        if self.left < COST[what]:
            return False
        self.left -= COST[what]
        return True

    def state(self, item: str) -> str:
        some = self.under[item]
        return "cut" if all(one.cut for one in some) else "met" if any(one.met for one in some) else "never"

    def left_by_lessons(self, name: str) -> float:
        needs = self.needs(name)
        return sum(self.student.chance(self.by_name[one]) for one in needs if self.by_name[one].off_map or self.state(self.of[one]) != "never") / len(needs)

    def truth(self) -> float:
        return sum(leaf.asked * self.left_by_lessons(leaf.name) for leaf in self.leaves if leaf.asked)

    def knows(self) -> float:
        return sum(leaf.asked * self.could(leaf.name) for leaf in self.leaves if leaf.asked)

    def returning(self) -> dict[str, float]:
        on = defaultdict(set)
        for n, leaf in enumerate(self.papers):
            if leaf.name not in self.ruled_out:
                on[leaf.name].add(n // PARTS)
        times = {name: self.asked[name] for name, papers in on.items() if len(papers) > 1}
        return {name: n / sum(times.values()) for name, n in times.items()}

    def date(self) -> date:
        return START + timedelta(days=self.n)

    def morning(self, target: str = "m"):
        self.left = BUDGET
        self.now = day_begins(START + timedelta(days=self.n)) + 3_600_000 + self.r.randrange(3_600_000)
        day = (START + timedelta(days=self.n)).isoformat()
        self.truths.append((day, self.truth(), {name: self.left_by_lessons(name) for name in self.asked}, {name: self.could(name) for name in self.asked}))
        frame, weighed = [], self.weighs()
        for item, some in sorted(self.under.items()):
            frame.append({"item": item, "idea": self.idea(item), "topic": some[0].topic, "weight": sum(weighed[one.name] for one in some), "state": self.state(item),
                          "questions": sorted(question for one in some for question in self.listed(one.name))})
        words = json.dumps({"test_at": self.targets["m"]["at"], "leaves": frame})
        self.messages[f"e{self.now}"] = {"event_id": f"e{self.now}", "thread": "t", "speaker": "learner", "text": "hi", "at_ms": self.now}
        self.drawn, self.waiting = [], []
        for nth in range(1, 1 if self.no_checks else DRAWS + 1):
            found = lots.of_day(frame, self.drawn, (self.meta["lot_seed"], target, day, self.now), nth, words)
            if found is None:
                break
            item, question, chance = found
            self.drawn.append(item)
            listing = [leaf.name for leaf in self.under[item] if question in self.noted[leaf.name]]
            self.waiting.append(self.about[question] if question and self.about[question] in listing else listing[0] if listing else self.r.choice(self.under[item]).name)
            self.lots.append({"lot_no": len(self.lots) + 1, "target": target, "day": day, "nth": nth, "item": item, "question": question, "chance": chance,
                              "claimed": None, "frame": words, "drawn_ms": self.now})
        self.turn()

    def now_after(self) -> int:
        return day_begins(START + timedelta(days=self.n)) + 1

    def evening(self):
        for leaf in self.leaves:
            self.student.sleeps(leaf)
            leaf.today = False
        self.n += 1

    def explain(self, name: str, kept: bool = True, cost: str = "explain", they_asked: bool = False) -> bool:
        if not self.spend(cost):
            return False
        leaf = self.by_name[name]
        self.student.reads(leaf)
        leaf.met = leaf.met or kept
        leaf.today = True
        if kept:
            number = self.turn("question" if they_asked else "talk")
            self.touches.append({"turn_no": number, "item": self.of[name], "how": "explained", "at_ms": self.now})
        return True

    def ask(self, name: str, easy: bool = False, shown: bool = False, same_case: bool = False, claims=None, helped=None, also: tuple = (), declined: bool = False) -> bool | None:
        if not self.spend("easy" if easy else "shown" if shown else "ask"):
            return None
        leaf, needs = self.by_name[name], self.needs(name)
        warm, whole = leaf.today, len(needs) > 1 and len({self.of[one] for one in needs}) == 1
        if declined:
            claims = False
        next_door = WARMED_NEXT_DOOR * any(one.today and one.topic == leaf.topic and one.name not in needs for one in self.leaves)
        chance = 0.98 if easy or leaf.trivial else 0.96 if shown else self.could(name) if whole else self.student.chance(leaf, same_case)
        right = self.student.r.random() < chance + next_door * (1 - chance)
        if shown:
            self.student.reads(leaf, 0.5)
        elif right and not (easy or leaf.trivial or declined):
            for one in needs if whole else [name]:
                self.student.retrieves(self.by_name[one], new_case=not same_case)
        said = right if claims is None else claims(right) if callable(claims) else claims
        number, item, set_in = len(self.tasks) + 1, self.of[name], self.turn()
        self.tasks[number] = {"task_no": number, "turn_no": set_in, "items": [item, *(self.of[one] for one in also)], "at_ms": self.now}
        self.answers.append({"answer_no": number, "turn_no": self.turn(), "task_no": number, "at_ms": self.now, "help": helped(right) if callable(helped) else helped or "none",
                             "source": "closed", "guess": False, "reported": False, "marks": {item: "right" if said else "wrong"}})
        self.really[number] = {"right": right, "asked": name, "declined": declined, "whole": whole, "sound": not (easy or shown or same_case or leaf.trivial or warm)}
        self.marks[name] = said
        leaf.met = leaf.today = True
        return right and not declined

    def seen(self) -> list[lots.Drawn]:
        found, under, shares = [], self.listings(), self.shares()
        for one in [lots.found(self, lot) for lot in self.lots if lot["target"] == "m"]:
            lot, luck = one.lot, self.wasted.setdefault(one.lot["lot_no"], self.r.random()) if self.untidy else 1.0
            if one.state == "answered" and luck < LOST_DRAWS:
                one.state = "skipped"
            if one.state == "answered":
                really = self.really[one.answer["answer_no"]]
                aside = lot["question"] and really["asked"].split("~")[0] not in self.needs(self.about[lot["question"]])
                if really["declined"]:
                    one.state = "declined"
                elif aside and self.slips.setdefault(lot["lot_no"], self.r.random()) >= OTHER_SIDE:
                    one.state = "void"
                elif really["right"] and (really["sound"] or self.fooled[really["asked"]][0]):
                    one.low = one.high = 0.0 if self.fooled[really["asked"]][1] else 1.0
                elif really["sound"]:
                    one.low = one.high = float(self.fooled[really["asked"]][0])
                else:
                    one.state, one.high, one.sound = "void", float(really["right"]), False
                if one.state == "answered" and luck < LOST_DRAWS + SPOILED_DRAWS:
                    one.state, one.low, one.sound = "void", 0.0, False
                if one.state in ("answered", "void") and lot["question"] and not aside:
                    needs = self.needs(self.about[lot["question"]])
                    tested = 1 if really["whole"] else 1 / len(needs)
                    share = marker.covered([{"tests": tested, "needs": 1}], shares.get((lot["question"], under[lot["question"]]), {}).get(lot["item"], 1.0))
                    one.low, one.high = one.low * share, 1 - (1 - one.high) * share
            found.append(one)
        return found

    def listed(self, name: str) -> list[str]:
        real = [question for question in self.noted[name] if question.startswith("p")]
        return real if any(question.startswith("p") for some in self.noted.values() for question in some) else self.noted[name]

    def weighs(self) -> dict[str, float]:
        plan, notes = sum(leaf.planned for leaf in self.leaves), {leaf.name: self.listed(leaf.name) for leaf in self.leaves}
        papers = {name: len({int(one[1:]) // PARTS if one.startswith("p") else one for one in some}) for name, some in notes.items()}
        pull = {name: len(some) * (1.0 if papers[name] > 1 else ASKED_BY_ONE) for name, some in notes.items()}
        pulled = sum(pull.values())
        share = FROM_PAPERS if pulled else 0.0
        return {leaf.name: ((1 - share) * leaf.planned / plan if plan else 0.0) + (share * pull[leaf.name] / pulled if pulled else 0.0) for leaf in self.leaves}

    def read_papers(self) -> tuple[list[dict], dict[str, list[str]], dict[str, set[str]], dict[str, set[str]]]:
        parts, links, same = [], {}, panel.tight({f"p{n}": {f"p{m}" for m in some} for n, some in self.same.items()})
        for n, leaf in enumerate(self.papers):
            if leaf.name in self.ruled_out:
                continue
            needs = [self.by_name[one] for one in self.needs(leaf.name)]
            parts.append({"part": f"p{n}", "marks": 1.0, "asks": leaf.name, "paper": f"paper {n // PARTS}"})
            near = [one for one in self.leaves if one.topic == leaf.topic and not one.off_map] if leaf.off_map else [leaf]
            links[f"p{n}"] = [self.of[one.name] for one in needs if not one.off_map] if len(needs) > 1 else [] if not near else [self.of[self.r.choice(near).name] if not leaf.off_map or self.r.random() < STRETCHED else leaf.topic]
        return parts, links, {question: {question} if question in same and self.r.random() >= NOT_SEEN else set() for question in sorted(self.about)}, same


@dataclass
class Ran:
    least: float
    most: float
    back: float | None
    really: float | None
    likely: tuple[float, float]
    truth: float
    exam: float
    knows: float
    tutor_says: float
    drawn: int
    lacks: float
    faults: list
    failed: list
    kept: dict


def run(policy, mind: Mind, seed: int, days: int = DAYS, kind: str = EVEN) -> Ran:
    teacher = policy()
    world = World(mind, seed, teacher, days, kind)
    world.course = f"{policy.__name__}, {mind.name}, {seed}, {days}, {kind}"
    for _ in range(days):
        if not teacher.off(world):
            world.morning(teacher.slug(world))
            teacher.day(world)
        world.evening()
    return read(world)


def read(world: World) -> Ran:
    now, (parts, links, copies, same) = world.now_after(), world.read_papers()
    since, paper = score.block(world, "m", study_day(now)).isoformat(), panel.like_these(parts, links, copies, same, world.shares())
    drawn, (empty, elsewhere, _) = [one for one in world.seen() if one.lot["day"] >= since], ([day for day in some if day >= since] for some in lots.undrawn(world, "m", now))
    found = score.score(world, "m", drawn, paper, [*empty, *elsewhere])
    checks = [bars.dropped_misses(world, "m", now), bars.empty_draws(world, drawn, empty), *bars.paper_bars(world, "m", now, parts, paper, copies)]
    faults, counted, again = lots.tampered(world), {one.lot["day"] for one in drawn} | {*empty, *elsewhere}, world.returning()
    says = score.verdict(found, since, faults, len(elsewhere))
    truths, asked = [(truth, *(sum(share * some[name] for name, share in again.items()) for some in (left, could))) for day, truth, left, could in world.truths if day in counted], [a["marks"] for a in world.answers]
    right = sum("right" in m.values() for m in asked) / max(1, len(asked))
    truth, back, really = (sum(one[n] for one in truths) / len(truths) for n in range(3)) if truths else (world.truth(), None, None)
    kept = {"says": says, "course": world.course, "papers": ["the papers"], "left_out": sorted(world.ruled_out), "span": [0, world.days], "bars": [{"name": bar.name, "state": bar.state} for bar in checks], "gained": found.gained, "lost": found.lost, "lost_new": found.lost_new, "unopened": found.unopened, "unopened_new": found.unopened_new,
            "allowed": found.allowed, "denied": found.denied, "returning": paper.returning, "lacks": found.lacks, "cut": found.cut}
    return Ran(*found.asked, back if again else None, really if again else None, found.likely, truth, world.truth(), world.knows(), right, len(drawn), found.lacks, faults, [bar.name for bar in checks if bar.state == "FAILS"] + ([says] if says != "a verdict" else []), kept)
