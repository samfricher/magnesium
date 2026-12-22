from __future__ import annotations

import math
from collections import Counter
from concurrent.futures import ProcessPoolExecutor

import arena
import estimate
import policies
from common import percent, table

OVER, HIGH, FALSE_WINS, FOOLED = 0.05, 0.05, 0.02, 0.02
CLEARLY_WORSE = 0.10


def one(job: tuple) -> tuple:
    name, mind, seed, days, kind = job
    return name, (mind.name, seed), arena.run(policies.every()[name], mind, seed, days, kind)


def within(share: float, limit: float, n: int) -> bool:
    return share * n <= limit * n + 1.65 * math.sqrt(limit * (1 - limit) * n)


def better(mine, theirs) -> bool:
    return estimate.above(mine.whole[0], theirs.whole[1], mine.allowed, theirs.denied)


def better_again(mine, theirs) -> bool:
    return None not in (mine.back, theirs.back) and estimate.above(mine.again[0], theirs.again[1], mine.allowed, theirs.denied)


SETTINGS = ((arena.DAYS, arena.EVEN), (45, arena.EVEN), (90, arena.EVEN), (90, arena.ONE_OFFS), (28, arena.SIX))


def both(seeds: int = 6, at_once: int = 6) -> list[dict]:
    return [held(seeds, at_once, days, kind) for days, kind in SETTINGS]


def held(seeds: int = 6, at_once: int = 6, days: int = arena.DAYS, kind: str = arena.EVEN) -> dict:
    found, every = {}, policies.every()
    jobs = [(n, m, s, days, kind) for n in every for m in arena.MINDS for s in range(seeds)]
    if at_once > 1:
        with ProcessPoolExecutor(at_once) as pool:
            done = list(pool.map(one, jobs, chunksize=8))
    else:
        done = map(one, jobs)
    for name, case, ran in done:
        found.setdefault(name, {})[case] = ran
    good = [name for name in every if every[name].good]
    rows = []
    for name, runs in found.items():
        n = len(runs)
        pairs = [] if name in good else [(runs[c], found[g][c]) for g in good for c in runs]
        worse = [(mine, theirs) for mine, theirs in pairs if mine.exam < theirs.exam - CLEARLY_WORSE]
        rows.append({"name": name, "good": name in good, **{f: sum(getattr(r, f) for r in runs.values()) / n for f in ("least", "most", "guess", "give", "truth", "exam", "tutor_says")},
                     "back": sum(r.back or 0.0 for r in runs.values()) / n, "over": sum(r.back is not None and r.least > r.back for r in runs.values()) / n, "under": sum(r.back is not None and r.most < r.back for r in runs.values()) / n, "high": sum(r.guess - r.truth > r.give for r in runs.values()) / n, "clean": sum(not r.failed for r in runs.values()) / n,
                     "false_wins": sum(better(mine, theirs) and mine.exam < theirs.exam or better_again(mine, theirs) and mine.back < theirs.back for mine, theirs in pairs) / max(1, len(pairs)),
                     "fooled": sum(not mine.failed and mine.guess - theirs.guess > math.hypot(mine.give, theirs.give) for mine, theirs in worse) / max(1, len(pairs)),
                     "told": sum(better_again(theirs, mine) for mine, theirs in worse) / len(worse) if worse else None,
                     "ranked": sum(theirs.guess > mine.guess for mine, theirs in worse) / len(worse) if worse else None,
                     "failed": dict(Counter(bar for r in runs.values() for bar in r.failed)), "tampered": sum(bool(r.faults) for r in runs.values())})
    return {"rows": rows, "runs": len(arena.MINDS) * seeds, "days": days, "kind": kind, "passed": all(within(r["over"], OVER, len(arena.MINDS) * seeds) and within(r["under"], OVER, len(arena.MINDS) * seeds) and within(r["high"], HIGH, len(arena.MINDS) * seeds) and r["false_wins"] <= FALSE_WINS and not r["tampered"] and r["fooled"] <= FOOLED for r in rows)}


def shown(result: dict) -> str:
    rows = [[r["name"] + ("" if r["good"] else " *"), f"{percent(r['least'])} to {percent(r['most'])}", percent(r["back"]), f"{percent(r['guess'])} ± {percent(r['give'])}", percent(r["truth"]), percent(r["exam"]), percent(r["tutor_says"]), percent(r["over"]), percent(r["under"]), percent(r["high"]), percent(r["false_wins"]),
             percent(r["fooled"]), *("" if r[f] is None else percent(r[f]) for f in ("ranked", "told")), percent(r["clean"]), ", ".join(f"{bar} {n}" for bar, n in sorted(r["failed"].items(), key=lambda x: -x[1]))] for r in result["rows"]]
    return "\n".join([
        table(["teacher (* bad)", "what comes back", "truth", "a whole paper", "truth", "test day", "tutor's marks", "low end too high", "high end too low", "guess too high", "false wins", "fooled", "ranked right", "told apart", "clears all bars", "bars failed"], rows), "",
        f"{result['runs']} pretend learners each, {result['days']} study days, {result['kind']}. False wins: called better than a good teacher, on a whole paper or on what comes back, while the learner knows less of it. "
        "Fooled: clears every bar with a best guess above a good teacher's by more than both give or take, while the learner knows at least ten points less. Of the runs that much worse, ranked right is how many had the lower best guess, and told apart is how many the comparison names on the questions that come back. "
        "This tests the scorer. It says nothing about Magnesium."])
