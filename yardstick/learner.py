from __future__ import annotations

import math
import random
from dataclasses import dataclass, field

MARKS = ("right", "partly", "wrong", "blank")
DEFAULTS = {"right": 0.6, "partly": -1.6, "wrong": -2.8, "spread": 0.9, "taught": 0.9, "mended": 0.7, "passed": 1.4,
            "fade": 0.35, "crowd": 0.5, "kept": 0.0, "shown": 0.5, "turned": 0.5, "minutes": {"idea": [11.0, 1.0], "problem": [30.0, 0.8]}}
HOUR = 3_600_000
PROBLEMS = {"task", "question", "exercise", "example"}


def squash(x: float) -> float:
    return 1 / (1 + math.exp(-x))


def trace(params: dict, events: list[tuple[str, int]], at_ms: int) -> float:
    total = 0.0
    fades: list[tuple[int, float]] = []
    for kind, when in events:
        still = sum(left(when - past, fade) for past, fade in fades if past < when)
        fade = params["fade"] * (1 + params["crowd"] * still)
        fades.append((when, fade))
        total += params[kind] * (params["kept"] + (1 - params["kept"]) * left(at_ms - when, fade))
    return total


def left(passed_ms: int, fade: float) -> float:
    return (1 + max(0.0, passed_ms / HOUR)) ** -fade


def chances(params: dict, ease: float) -> list[float]:
    right = squash(ease - params["right"])
    partly = max(right, squash(ease - params["partly"]))
    wrong = max(partly, squash(ease - params["wrong"]))
    return [right, partly - right, wrong - partly, 1 - wrong]


def after(mark: str, helped: bool) -> str:
    if mark == "right" and not helped:
        return "passed"
    return "mended"


@dataclass
class Learner:
    params: dict
    seed: int
    level: float = 0.0
    fade: float = 1.0
    pace: float = 1.0
    weak: tuple[str, ...] = ()
    known: float = 0.0
    events: dict[str, list[tuple[str, int]]] = field(default_factory=dict)
    dice: random.Random = field(init=False)

    def __post_init__(self):
        self.dice = random.Random(self.seed)
        self.params = {**self.params, "fade": self.params["fade"] * self.fade}

    def hardness(self, item: str) -> float:
        own = random.Random(f"{self.seed}:{item}")
        return own.gauss(0, 1) * self.params["spread"] - (3.0 if own.random() < self.known else 0.0)

    def ease(self, item: str, at_ms: int) -> float:
        weak = 2.0 if item.startswith(self.weak) else 0.0
        return self.level - weak - self.hardness(item) + trace(self.params, self.events.get(item, []), at_ms)

    def answer(self, item: str, at_ms: int, harder: float = 0.0) -> str:
        return self.dice.choices(MARKS, chances(self.params, self.ease(item, at_ms) - harder))[0]

    def learn(self, item: str, kind: str, at_ms: int):
        self.events.setdefault(item, []).append((kind, at_ms))

    def minutes(self, kind: str) -> float:
        middle, width = self.params["minutes"]["problem" if kind in PROBLEMS else "idea"]
        return min(120.0, max(1.0, self.dice.lognormvariate(math.log(middle * self.pace), width)))
