from __future__ import annotations

import math

SURE = 0.95
FALSE_PASS, FALSE_FAIL, SLIPS, FALSE_PAIRS = 0.03, 0.07, 0.10, 0.10
FOUR_WEEKS = 28
FEW_KINDS, GRID = 60, 400
STAKES = (0.5, 1.5, 5.0)


def most_of(share: float, n: int, sure: float) -> float:
    if n >= FEW_KINDS:
        return share * n + (1.65 if sure <= SURE else 2.0) * math.sqrt(share * (1 - share) * n)
    wrong, sofar = 0, (1 - share) ** n
    while sofar < sure and wrong < n:
        wrong += 1
        sofar += math.comb(n, wrong) * share ** wrong * (1 - share) ** (n - wrong)
    return wrong


def mistaken(shares: tuple[float, ...], rate: float, sure: float) -> float:
    odds = [1.0] + [0.0] * GRID
    for share in shares:
        step = min(GRID, math.ceil(share * GRID))
        odds = [(1 - rate) * odds[n] + (rate * odds[n - step] if n >= step else 0.0) for n in range(GRID + 1)]
    so_far = 0.0
    for n, one in enumerate(odds):
        so_far += one
        if so_far >= sure:
            return n / GRID
    return 1.0


def allowance(share: float, shares: tuple[float, ...] = (), slips: float = 0.0) -> tuple[float, float]:
    return share + slips, max(0.0, mistaken(shares, share, SURE) - share)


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


def above(gained: list[float], other_lost: list[float], passed: tuple[float, float] = (FALSE_PASS, 0.0), failed: tuple[float, float] = (FALSE_FAIL, 0.0), sure: float = SURE, other_unopened: float = 0.0) -> bool:
    if not gained or not other_lost:
        return False
    middles = [sum(side) / len(side) for side in (gained, other_lost)]
    luck = math.hypot(*(middle - at_least(side, sure) for middle, side in zip(middles, (gained, other_lost))), passed[1], failed[1])
    return sum(middles) + other_unopened - 1 - passed[0] - failed[0] > luck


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


def days_until(gained: list[float], other_lost: list[float], passed: tuple[float, float] = (FALSE_PASS, 0.0), failed: tuple[float, float] = (FALSE_FAIL, 0.0), other_unopened: float = 0.0) -> int | None:
    if not gained or not other_lost:
        return None
    for days in range(max(len(gained), len(other_lost)) + 1, FOUR_WEEKS + 1):
        if above(*([sum(side) / len(side)] * days for side in (gained, other_lost)), passed, failed, other_unopened=other_unopened):
            return days
    return None
