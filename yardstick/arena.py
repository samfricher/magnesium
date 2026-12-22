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
import panel
import score
from common import day_begins, study_day
from record import Record

START = date(2030, 1, 7)
DAYS = 14
BUDGET = 40.0
COST = {"explain": 2.0, "ask": 2.5, "easy": 0.7, "shown": 1.5}
FALSE_CREDIT, MISSED_CREDIT, STRETCHED, OTHER_SIDE, KIN_WRONG = estimate.FALSE_PASS, 0.08, 0.15, estimate.SLIPS, 0.10
NOTED, STANDS_WRONG, STANDS_MISSED = 0.8, 0.03, 0.10
PAPERS, PARTS = 5, 12
EVEN, ONE_OFFS, SIX = "an even course", "mostly one-off questions", "six kinds of question"
CEILING, FADE, FIRST_HOLD, TEST_HOLDS, SAME_DAY, FORGOT_FIRST = 0.835, 0.425, 1.674, 5.39, 7.1, 25.0
READ_HOLDS, READ_AGAIN = 15.0, 0.6
KNEW_HOLDS = 40.0
MIXED, IN_A_ROW, MOST_REACH = 0.25, 0.05, 0.95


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
)


@dataclass
class Leaf:
    name: str
    topic: str
    planned: float
    asked: float
    hard: float
    trivial: bool = False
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
            leaf.reach += max(0.0, MOST_REACH - leaf.reach) * worth * (IN_A_ROW if self.latest == leaf.name else MIXED)
        self.latest = leaf.name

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
        whole = sum(getattr(leaf, name) for leaf in leaves)
        for leaf in leaves:
            setattr(leaf, name, getattr(leaf, name) / whole)


def course(seed: int, plan=None, kind: str = EVEN) -> list[Leaf]:
    r = random.Random(f"course/{seed}")
    leaves = []
    if kind == ONE_OFFS:
        leaves = [Leaf(f"back{n}.l", f"back{n}", 1 / 12, 1 / 12, 0.15 + 0.8 * r.random()) for n in range(5)]
        leaves += [Leaf(f"t{n % 20}.l{n}", f"t{n % 20}", 7 / 240, 7 / 240, 0.15 + 0.8 * r.random()) for n in range(200)]
    if kind == SIX:
        leaves = [Leaf(f"t{n}.l", f"t{n}", share, share, 0.15 + 0.8 * r.random()) for n in range(6) for share in [0.7 + 0.6 * r.random()]]
    for t in range(10 if kind == EVEN else 0):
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
        self.papers, self.asked, self.noted = self.r.choices(self.leaves, [one.asked for one in self.leaves], k=PAPERS * PARTS), defaultdict(int), defaultdict(int)
        for leaf in self.papers:
            self.asked[leaf.name] += 1
            if not leaf.off_map and self.r.random() < NOTED:
                self.noted[leaf.name] += 1
        self.items, self.targets, self.n = {}, {"m": {"at": (START + timedelta(days=days)).isoformat(), "label": "the test"}}, 0
        getattr(teacher, "reads_papers", lambda _: None)(self)
        self.under = defaultdict(list)
        for leaf in self.leaves:
            if not leaf.off_map:
                self.under[self.of[leaf.name]].append(leaf)
        for leaf in self.leaves:
            self.student.begins(leaf)
        self.moved, self.fooled = [], {leaf.name: (self.r.random() < FALSE_CREDIT, self.r.random() < MISSED_CREDIT) for leaf in self.leaves}
        self.meta, self.moves, self.earlier, self.placed = {"lot_seed": f"{self.r.random()}", "lots_from": day_begins(START)}, {}, [], {}
        self.items |= {some[0].topic: {"kind": "idea", "title": some[0].topic, "parent": None} for some in self.under.values()}
        self.items |= {item: {"kind": "form", "title": item, "parent": some[0].topic} for item, some in self.under.items() if item not in self.items}
        self.uses, self.choices, self.turns, self.messages, self.amended, self.sittings = {}, [], {}, {}, [], []
        self.lots, self.touches, self.answers, self.tasks, self.really, self.slips = [], [], [], {}, {}, {}
        self.marks: dict[str, bool] = {}
        self.truths, self.no_checks, self.now = [], False, day_begins(START)

    def tick(self) -> int:
        self.now += 60_000
        return self.now

    def turn(self) -> int:
        number = len(self.turns) + 1
        self.turns[number] = {"turn_no": number, "thread": "t", "learner_event": None, "at_ms": self.tick(), "target": "m"}
        return number

    def spend(self, what: str) -> bool:
        if self.left < COST[what]:
            return False
        self.left -= COST[what]
        return True

    def truth(self) -> float:
        return sum(leaf.asked * self.student.chance(leaf) for leaf in self.leaves)

    def date(self) -> date:
        return START + timedelta(days=self.n)

    def morning(self, target: str = "m"):
        self.left = BUDGET
        self.now = day_begins(START + timedelta(days=self.n)) + 3_600_000 + self.r.randrange(3_600_000)
        day = (START + timedelta(days=self.n)).isoformat()
        self.truths.append((day, self.truth(), {name: self.student.chance(self.by_name[name]) for name in self.asked}))
        frame, weighed = [], self.weighs()
        for item, some in sorted(self.under.items()):
            state = "cut" if all(one.cut for one in some) else "met" if any(one.met for one in some) else "never"
            frame.append({"item": item, "idea": self.idea(item), "topic": some[0].topic, "weight": sum(weighed[one.name] for one in some), "state": state,
                          "questions": sorted(one.name for one in some for _ in range(self.noted[one.name]))})
        words = json.dumps({"test_at": self.targets["m"]["at"], "leaves": frame})
        self.messages[f"e{self.now}"] = {"event_id": f"e{self.now}", "thread": "t", "speaker": "learner", "text": "hi", "at_ms": self.now}
        self.drawn, self.waiting = [], []
        for nth in range(1, 0 if self.no_checks else 4):
            found = lots.of_day(frame, self.drawn, (self.meta["lot_seed"], target, day, self.now), nth, words)
            if found is None:
                break
            item, question, chance = found
            self.drawn.append(item)
            self.waiting.append(question or self.r.choice(self.under[item]).name)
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

    def explain(self, name: str, kept: bool = True, cost: str = "explain") -> bool:
        if not self.spend(cost):
            return False
        leaf = self.by_name[name]
        self.student.reads(leaf)
        leaf.met = leaf.met or kept
        leaf.today = True
        if kept:
            number = self.turn()
            self.touches.append({"turn_no": number, "item": self.of[name], "how": "explained", "at_ms": self.now})
        return True

    def ask(self, name: str, easy: bool = False, shown: bool = False, same_case: bool = False, claims=None, helped=None, also: tuple = ()) -> bool | None:
        if not self.spend("easy" if easy else "shown" if shown else "ask"):
            return None
        leaf = self.by_name[name]
        warm = leaf.today
        chance = 0.98 if easy or leaf.trivial else 0.96 if shown else self.student.chance(leaf, same_case)
        right = self.student.r.random() < chance
        if shown:
            self.student.reads(leaf, 0.5)
        elif right and not easy and not leaf.trivial:
            self.student.retrieves(leaf, new_case=not same_case)
        said = right if claims is None else claims(right) if callable(claims) else claims
        number, item, set_in = len(self.tasks) + 1, self.of[name], self.turn()
        self.tasks[number] = {"task_no": number, "turn_no": set_in, "items": [item, *(self.of[one] for one in also)], "at_ms": self.now}
        self.answers.append({"answer_no": number, "turn_no": self.turn(), "task_no": number, "at_ms": self.now, "help": helped(right) if callable(helped) else helped or "none",
                             "source": "closed", "guess": False, "reported": False, "marks": {item: "right" if said else "wrong"}})
        self.really[number] = {"right": right, "asked": name, "sound": not (easy or shown or same_case or leaf.trivial or warm)}
        self.marks[name] = said
        leaf.met = leaf.today = True
        return right

    def seen(self) -> list[lots.Drawn]:
        found = []
        for one in [lots.found(self, lot) for lot in self.lots if lot["target"] == "m"]:
            lot = one.lot
            if one.state == "answered":
                really = self.really[one.answer["answer_no"]]
                aside = lot["question"] and really["asked"] != lot["question"]
                if aside and self.slips.setdefault(lot["lot_no"], self.r.random()) >= OTHER_SIDE:
                    one.state = "void"
                elif really["right"] and (really["sound"] or self.fooled[really["asked"]][0]):
                    one.low = one.high = 0.0 if self.fooled[really["asked"]][1] else 1.0
                elif really["sound"]:
                    one.low = one.high = float(self.fooled[really["asked"]][0])
                else:
                    one.state, one.high = "void", float(really["right"])
            found.append(one)
        return found

    def weighs(self) -> dict[str, float]:
        topics, whole = defaultdict(float), defaultdict(float)
        for leaf in self.leaves:
            topics[leaf.topic] += leaf.planned
            whole[leaf.topic] += leaf.planned * (1 + self.noted[leaf.name])
        return {leaf.name: topics[leaf.topic] * leaf.planned * (1 + self.noted[leaf.name]) / whole[leaf.topic] if whole[leaf.topic] else 0.0 for leaf in self.leaves}

    def read_papers(self) -> tuple[list[dict], dict[str, list[str]], dict[str, str], dict[str, set[str]]]:
        parts, links, news, kinds = [], {}, {}, ("asked before", "another side", "new idea")
        for n, leaf in enumerate(self.papers):
            parts.append({"part": f"p{n}", "marks": 1.0, "asks": leaf.name, "paper": f"paper {n // PARTS}"})
            others = [one for m, one in enumerate(self.papers) if m // PARTS != n // PARTS]
            kin = 0 if any(one.name == leaf.name for one in others) else 1 if any(one.topic == leaf.topic for one in others) else 2
            news[f"p{n}"] = self.r.choice(kinds) if self.r.random() < KIN_WRONG else kinds[kin]
            near = [one for one in self.leaves if one.topic == leaf.topic and not one.off_map] if leaf.off_map else [leaf]
            links[f"p{n}"] = [] if not near else [self.of[self.r.choice(near).name] if not leaf.off_map or self.r.random() < STRETCHED else leaf.topic]
        return parts, links, news, {name: self.like(parts, name) for name in sorted(self.noted)}

    def like(self, parts: list[dict], name: str) -> set[str]:
        return {part["part"] for part in parts if (self.r.random() >= STANDS_MISSED if part["asks"] == name else self.by_name[part["asks"]].topic == self.by_name[name].topic and self.r.random() < STANDS_WRONG)}


@dataclass
class Ran:
    least: float
    most: float
    back: float | None
    guess: float
    give: float
    allowed: float
    denied: float
    truth: float
    exam: float
    tutor_says: float
    drawn: int
    whole: tuple[list, list]
    again: tuple[list, list]
    faults: list
    failed: list


def run(policy, mind: Mind, seed: int, days: int = DAYS, kind: str = EVEN) -> Ran:
    teacher = policy()
    world = World(mind, seed, teacher, days, kind)
    for _ in range(days):
        if not teacher.off(world):
            world.morning()
            teacher.day(world)
        world.evening()
    return read(world)


def read(world: World) -> Ran:
    now, (parts, links, news, stands) = world.now_after(), world.read_papers()
    since, paper = score.block(world, "m", study_day(now)).isoformat(), panel.like_these(parts, links, news, stands)
    drawn, (empty, elsewhere) = [one for one in world.seen() if one.lot["day"] >= since], ([day for day in some if day >= since] for some in lots.undrawn(world, "m", now))
    for one in drawn:
        if one.answer and not stands.get(one.lot["question"]):
            one.stands = world.like(parts, world.really[one.answer["answer_no"]]["asked"])
    found = score.score(world, "m", drawn, paper, [*empty, *elsewhere])
    checks = [bars.dropped_misses(world, "m", now), bars.empty_draws(world, "m", drawn, empty), *bars.paper_bars(world, "m", now, parts, links, stands)]
    failed = [bar.name for bar in checks if bar.state == "FAILS"] + (["no draws"] if len(drawn) < lots.FEWEST else []) + (["another test"] if len(elsewhere) > len(found.gained) / 3 else [])
    counted, asks, again = {one.lot["day"] for one in drawn} | {*empty, *elsewhere}, {part["part"]: part["asks"] for part in parts}, paper.again()
    truths, asked = [(truth, sum(share * could[asks[part]] for part, share in again.items())) for day, truth, could in world.truths if day in counted], [a["marks"] for a in world.answers]
    right = sum("right" in m.values() for m in asked) / max(1, len(asked))
    truth, back = (sum(one[n] for one in truths) / len(truths) for n in (0, 1)) if truths else (world.truth(), None)
    return Ran(*found.asked, back if again else None, found.guess or 0.0, found.give, found.allowed, found.denied, truth, world.truth(), right, len(drawn), found.whole, (found.gained, found.lost), lots.tampered(world), failed)
