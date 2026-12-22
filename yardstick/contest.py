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
    name, mind, seed, days = job
    return name, (mind.name, seed), arena.run(policies.every()[name], mind, seed, days)


def within(share: float, limit: float, n: int) -> bool:
    return share * n <= limit * n + 1.65 * math.sqrt(limit * (1 - limit) * n)


def better(mine, theirs) -> bool:
    return estimate.above(mine.gained, theirs.not_shown, false_pass=mine.allowed)


LENGTHS = (arena.DAYS, 45, 90)


def both(seeds: int = 6, at_once: int = 6) -> list[dict]:
    return [held(seeds, at_once, days) for days in LENGTHS]


def held(seeds: int = 6, at_once: int = 6, days: int = arena.DAYS) -> dict:
    found, every = {}, policies.every()
    jobs = [(n, m, s, days) for n in every for m in arena.MINDS for s in range(seeds)]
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
        rows.append({"name": name, "good": name in good, **{f: sum(getattr(r, f) for r in runs.values()) / n for f in ("held", "top", "guess", "give", "truth", "exam", "tutor_says")},
                     "over": sum(r.held > r.truth for r in runs.values()) / n, "high": sum(r.guess - r.truth > r.give for r in runs.values()) / n, "clean": sum(not r.failed for r in runs.values()) / n,
                     "false_wins": sum(better(mine, theirs) and mine.exam < theirs.exam for mine, theirs in pairs) / max(1, len(pairs)),
                     "fooled": sum(not mine.failed and mine.guess - theirs.guess > math.hypot(mine.give, theirs.give) for mine, theirs in worse) / max(1, len(pairs)),
                     "told": sum(better(theirs, mine) for mine, theirs in worse) / len(worse) if worse else None,
                     "ranked": sum(theirs.guess > mine.guess for mine, theirs in worse) / len(worse) if worse else None,
                     "failed": dict(Counter(bar for r in runs.values() for bar in r.failed)), "tampered": sum(bool(r.faults) for r in runs.values())})
    return {"rows": rows, "runs": len(arena.MINDS) * seeds, "days": days, "passed": all(r["over"] <= OVER and within(r["high"], HIGH, len(arena.MINDS) * seeds) and r["false_wins"] <= FALSE_WINS and not r["tampered"] and r["fooled"] <= FOOLED for r in rows)}


def shown(result: dict) -> str:
    rows = [[r["name"] + ("" if r["good"] else " *"), percent(r["held"]), f"{percent(r['guess'])} ± {percent(r['give'])}", percent(r["truth"]), percent(r["exam"]), percent(r["tutor_says"]), percent(r["over"]), percent(r["high"]), percent(r["false_wins"]),
             percent(r["fooled"]), *("" if r[f] is None else percent(r[f]) for f in ("ranked", "told")), percent(r["clean"]), ", ".join(f"{bar} {n}" for bar, n in sorted(r["failed"].items(), key=lambda x: -x[1]))] for r in result["rows"]]
    return "\n".join([
        table(["teacher (* bad)", "at least", "best guess", "truth", "test day", "tutor's marks", "overclaims", "guess too high", "false wins", "fooled", "ranked right", "told apart", "clears all bars", "bars failed"], rows), "",
        f"{result['runs']} pretend learners each, {result['days']} study days. False wins: called better than a good teacher while the learner knows less on the test day. "
        "Fooled: clears every bar with a best guess above a good teacher's by more than both give or take, while the learner knows at least ten points less. Of the runs that much worse, ranked right is how many had the lower best guess, and told apart is how many the comparison names. "
        "This tests the scorer. It says nothing about Magnesium."])
