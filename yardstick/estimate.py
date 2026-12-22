from __future__ import annotations

import math

SURE = 0.95


def apart(seen: float, mean: float) -> float:
    if mean <= 0 or mean >= 1:
        return 0.0 if seen == mean else math.inf
    right = seen * math.log(seen / mean) if seen > 0 else 0.0
    wrong = (1 - seen) * math.log((1 - seen) / (1 - mean)) if seen < 1 else 0.0
    return right + wrong


def at_least(values: list[float], sure: float = SURE) -> float:
    if not values:
        return 0.0
    if min(values) < 0 or max(values) > 1:
        raise ValueError("a value is outside 0 to 1")
    seen, room = sum(values) / len(values), math.log(1 / (1 - sure)) / len(values)
    low, high = 0.0, seen
    for _ in range(50):
        middle = (low + high) / 2
        if apart(seen, middle) > room:
            low = middle
        else:
            high = middle
    return low


def draws_needed(gap: float, spread: float = 0.42) -> int:
    return math.ceil(2 * ((1.96 + 0.842) * spread / gap) ** 2)
