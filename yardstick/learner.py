from __future__ import annotations

import json
import math
import random
from dataclasses import dataclass, field
from pathlib import Path

MARKS = ("right", "partly", "wrong", "blank")
CREDIT = {"right": 1.0, "partly": 0.5, "wrong": 0.1, "blank": 0.0}
NAMES = ("right", "partly", "wrong", "spread", "taught", "mended", "passed", "fade", "shown", "turned")
GAINS = ("taught", "mended", "passed", "shown")
DEFAULTS = {"right": 0.6, "partly": -1.6, "wrong": -2.8, "spread": 0.9, "taught": 0.9, "mended": 0.7, "passed": 1.4,
            "fade": 0.35, "crowd": 0.5, "kept": 0.0, "shown": 0.5, "turned": 0.5, "minutes": {"idea": [11.0, 1.0], "problem": [30.0, 0.8]}}
NODES = [(-1.9, 0.09), (-1.1, 0.2), (-0.4, 0.21), (0.4, 0.21), (1.1, 0.2), (1.9, 0.09)]
HOUR = 3_600_000
PROBLEMS = {"task", "question", "exercise", "example"}


def squash(x: float) -> float:
    if x < -30:
        return 0.0
    return 1.0 if x > 30 else 1 / (1 + math.exp(-x))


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


def load_params(path: Path | None) -> dict:
    return {**DEFAULTS, **(json.loads(Path(path).read_text(encoding="utf-8"))["params"] if path else {})}


@dataclass
class Learner:
    params: dict
    seed: int
    level: float = 0.0
    fade: float = 1.0
    pace: float = 1.0
    weak: tuple[str, ...] = ()
    weak_by: float = 2.0
    known: float = 0.0
    hard: dict[str, float] = field(default_factory=dict)
    events: dict[str, list[tuple[str, int]]] = field(default_factory=dict)
    dice: random.Random = field(init=False)

    def __post_init__(self):
        self.dice = random.Random(self.seed)
        self.params = {**self.params, "fade": self.params["fade"] * self.fade}

    def hardness(self, item: str) -> float:
        if item not in self.hard:
            own = random.Random(f"{self.seed}:{item}")
            self.hard[item] = own.gauss(0, 1) * self.params["spread"] - (3.0 if own.random() < self.known else 0.0)
        return self.hard[item]

    def ease(self, item: str, at_ms: int) -> float:
        weak = self.weak_by if any(item == w or item.startswith(w) for w in self.weak) else 0.0
        return self.level - weak - self.hardness(item) + trace(self.params, self.events.get(item, []), at_ms)

    def chances(self, item: str, at_ms: int, harder: float = 0.0) -> list[float]:
        return chances(self.params, self.ease(item, at_ms) - harder)

    def expected(self, item: str, at_ms: int, harder: float = 0.0) -> float:
        return sum(p * CREDIT[m] for p, m in zip(self.chances(item, at_ms, harder), MARKS))

    def answer(self, item: str, at_ms: int, harder: float = 0.0) -> str:
        roll = self.dice.random()
        for p, mark in zip(self.chances(item, at_ms, harder), MARKS):
            if roll < p:
                return mark
            roll -= p
        return MARKS[-1]

    def learn(self, item: str, kind: str, at_ms: int):
        self.events.setdefault(item, []).append((kind, at_ms))

    def minutes(self, kind: str) -> float:
        middle, width = self.params["minutes"]["problem" if kind in PROBLEMS else "idea"]
        return min(120.0, max(1.0, self.dice.lognormvariate(math.log(middle * self.pace), width)))


def likelihood(params: dict, sequences: list[list[dict]], trust: float = 0.02) -> float:
    if params["spread"] < 0.05 or params["fade"] < 0.01 or params["fade"] > 1.5 or not params["right"] > params["partly"] > params["wrong"]:
        return 1e9
    if any(params[k] < 0 or params[k] > 6 for k in GAINS):
        return 1e9
    total = 0.0
    for sequence in sequences:
        traced = [(trace(params, step["before"], step["at"]) - (params["turned"] if step["turned"] else 0), step["mark"]) for step in sequence]
        joint = 0.0
        for node, weight in NODES:
            p = weight
            for value, mark in traced:
                p *= max(1e-6, chances(params, value - node * params["spread"])[MARKS.index(mark)])
            joint += p
        total -= math.log(joint)
    return total + 0.02 * sum(params[k] ** 2 for k in NAMES) + trust * sum((params[k] - DEFAULTS[k]) ** 2 for k in GAINS)


def fit(sequences: list[list[dict]], rounds: int = 600, start: dict | None = None, trust: float = 0.02) -> dict:
    first = [dict(start or DEFAULTS)[n] for n in NAMES]
    size = len(first)

    def cost(point):
        return likelihood({**DEFAULTS, **dict(zip(NAMES, point))}, sequences, trust)

    corners = [first] + [[v + (0.4 if i == j else 0) for j, v in enumerate(first)] for i in range(size)]
    scored = sorted(((cost(p), p) for p in corners), key=lambda x: x[0])
    for _ in range(rounds):
        middle = [sum(p[j] for _, p in scored[:-1]) / size for j in range(size)]
        worst = scored[-1][1]
        away = [m + (m - w) for m, w in zip(middle, worst)]
        value = cost(away)
        if value < scored[0][0]:
            far = [m + 2 * (m - w) for m, w in zip(middle, worst)]
            reached = cost(far)
            scored[-1] = (reached, far) if reached < value else (value, away)
        elif value < scored[-2][0]:
            scored[-1] = (value, away)
        else:
            near = [m + 0.5 * (w - m) for m, w in zip(middle, worst)]
            value = cost(near)
            if value < scored[-1][0]:
                scored[-1] = (value, near)
            else:
                best = scored[0][1]
                scored = [scored[0]] + [(cost(q), q) for q in ([b + 0.5 * (v - b) for b, v in zip(best, p)] for _, p in scored[1:])]
        scored.sort(key=lambda x: x[0])
    return {**DEFAULTS, **dict(zip(NAMES, scored[0][1]))}
