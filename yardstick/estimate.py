from __future__ import annotations

import math

SURE = 0.95
FALSE_PASS = 0.025
A_YEAR = 365
STAKES = (0.5, 1.5, 5.0)


def grown(values: list[float]) -> list[float]:
    if min(values, default=0.0) < 0:
        raise ValueError("a value is below nothing")
    return [sum(math.log1p(stake * value) for value in values) for stake in STAKES]


def evidence(growth: list[float], n: int, mean: float) -> float:
    each = [total - n * math.log1p(stake * mean) for stake, total in zip(STAKES, growth)]
    top = max(each)
    return top + math.log(sum(math.exp(one - top) for one in each) / len(STAKES))


def at_least(values: list[float], sure: float = SURE) -> float:
    if not values:
        return 0.0
    enough, growth, n = math.log(1 / (1 - sure)), grown(values), len(values)
    low, high = 0.0, sum(values) / n
    if evidence(growth, n, low) <= enough:
        return 0.0
    for _ in range(30):
        middle = (low + high) / 2
        if evidence(growth, n, middle) > enough:
            low = middle
        else:
            high = middle
    return low


def above(gained: list[float], other_lost: list[float], sure: float = SURE, false_pass: float = FALSE_PASS) -> bool:
    if not gained or not other_lost:
        return False
    mine, theirs = grown(gained), grown(other_lost)
    weakest = min(evidence(mine, len(gained), step / 200 + false_pass) + evidence(theirs, len(other_lost), 1 - step / 200) for step in range(201))
    return weakest >= math.log(1 / (1 - sure))


def days_needed(gap: float, middle: float = 0.5, a_day: int = 2, sure: float = SURE) -> int | None:
    gap -= FALSE_PASS
    def growth(share: float, stake: float, mean: float) -> float:
        return sum(math.comb(a_day, k) * share**k * (1 - share) ** (a_day - k) * math.log1p(stake * k / a_day) for k in range(a_day + 1)) - math.log1p(stake * mean)

    high, low = middle + gap / 2, middle - gap / 2
    a_day_gives = min(max(growth(high, stake, m / 100) for stake in STAKES) + max(growth(1 - low, stake, 1 - m / 100) for stake in STAKES) for m in range(101))
    days = (math.log(1 / (1 - sure)) + 2 * math.log(len(STAKES))) / a_day_gives if a_day_gives > 0 else math.inf
    return math.ceil(days) if days <= A_YEAR else None
