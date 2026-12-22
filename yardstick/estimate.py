from __future__ import annotations

import math

SURE = 0.95
FALSE_PASS, FALSE_FAIL, SLIPS = 0.05, 0.12, 0.10
A_YEAR = 365
STAKES = (0.5, 1.5, 5.0)


def allowance(share: float, kinds: float = 0.0, slips: float = 0.0) -> tuple[float, float]:
    return share + slips, 1.65 * math.sqrt(share * (1 - share) * kinds)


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


def surely(values: list[float], mistakes: tuple[float, float], sure: float = SURE) -> float:
    if not values:
        return 0.0
    middle = sum(values) / len(values)
    return max(0.0, middle - mistakes[0] - math.hypot(middle - at_least(values, sure), mistakes[1]))


def above(gained: list[float], other_lost: list[float], passed: tuple[float, float] = (FALSE_PASS, 0.0), failed: tuple[float, float] = (FALSE_FAIL, 0.0), sure: float = SURE) -> bool:
    if not gained or not other_lost:
        return False
    middles = [sum(side) / len(side) for side in (gained, other_lost)]
    luck = math.hypot(*(middle - at_least(side, sure) for middle, side in zip(middles, (gained, other_lost))), passed[1], failed[1])
    return sum(middles) - 1 - passed[0] - failed[0] > luck


def as_rare(events: float, n: int, sure: float = SURE) -> float:
    def limit(some: int) -> float:
        low, high = some / n, 1.0
        for _ in range(30):
            middle = (low + high) / 2
            if sum(math.comb(n, one) * middle ** one * (1 - middle) ** (n - one) for one in range(some + 1)) > 1 - sure:
                low = middle
            else:
                high = middle
        return high

    if not n:
        return 1.0
    whole = min(n, math.floor(events + 1e-9))
    part = min(1.0, max(0.0, events - whole))
    return limit(whole) + part * (limit(min(n, whole + 1)) - limit(whole))


def days_until(gained: list[float], other_lost: list[float], passed: tuple[float, float] = (FALSE_PASS, 0.0), failed: tuple[float, float] = (FALSE_FAIL, 0.0)) -> int | None:
    if not gained or not other_lost:
        return None
    for days in range(max(len(gained), len(other_lost)) + 1, A_YEAR + 1):
        if above(*([sum(side) / len(side)] * days for side in (gained, other_lost)), passed, failed):
            return days
    return None
