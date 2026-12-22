from __future__ import annotations

import random
from dataclasses import dataclass

CEILING, FADE, FIRST_HOLD, TEST_HOLDS, SAME_DAY, APART, FORGOT_FIRST = 0.835, 0.425, 1.674, 5.39, 7.1, 0.1, 25.0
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
        self.mind, self.r, self.latest, self.apart = mind, random.Random(f"student/{mind.name}/{seed}"), None, APART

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
        leaf.holds += worth * TEST_HOLDS * self.mind.holds * (1 + FORGOT_FIRST * forgot) / (1 + SAME_DAY * leaf.tests_today * (1 if self.latest == leaf.name else self.apart))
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
