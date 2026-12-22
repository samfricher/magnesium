from __future__ import annotations

import math

SURE = 0.95
FALSE_PASS, FALSE_FAIL, SLIPS = 0.03, 0.08, 0.10
A_YEAR = 365
STAKES = (0.5, 1.5, 5.0)


def allowance(share: float, kinds: float) -> float:
    return share + 1.65 * math.sqrt(share * (1 - share) * kinds)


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


def above(gained: list[float], other_lost: list[float], sure: float = SURE, false_pass: float = FALSE_PASS, false_fail: float = FALSE_FAIL) -> bool:
    if not gained or not other_lost:
        return False
    mine, theirs = grown(gained), grown(other_lost)
    weakest = min(evidence(mine, len(gained), step / 200 + false_pass) + evidence(theirs, len(other_lost), 1 - step / 200 + false_fail) for step in range(201))
    return weakest >= math.log(1 / (1 - sure))


def days_until(gained: list[float], other_lost: list[float], false_pass: float = FALSE_PASS, false_fail: float = FALSE_FAIL) -> int | None:
    if not gained or not other_lost:
        return None
    for days in range(max(len(gained), len(other_lost)) + 1, A_YEAR + 1):
        if above(*([sum(side) / len(side)] * days for side in (gained, other_lost)), false_pass=false_pass, false_fail=false_fail):
            return days
    return None
