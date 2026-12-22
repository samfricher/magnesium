from __future__ import annotations

from collections import Counter
from concurrent.futures import ProcessPoolExecutor

import arena
import policies
from common import percent, table

OVER, FALSE_WINS, CLEARS = 0.05, 0.02, 0.25
CLEARLY_WORSE = 0.03


def one(job: tuple) -> tuple:
    name, mind, seed = job
    return name, (mind.name, seed), arena.run(policies.every()[name], mind, seed)


def beats(mine, theirs) -> bool:
    return not mine.failed and (bool(theirs.failed) or mine.held > theirs.top)


def held(seeds: int = 6, at_once: int = 4) -> dict:
    found, every = {}, policies.every()
    jobs = [(n, m, s) for n in every for m in arena.MINDS for s in range(seeds)]
    if at_once > 1:
        with ProcessPoolExecutor(at_once) as pool:
            done = list(pool.map(one, jobs, chunksize=16))
    else:
        done = map(one, jobs)
    for name, case, ran in done:
        found.setdefault(name, {})[case] = ran
    good = [name for name in every if every[name].good]
    rows = []
    for name, runs in found.items():
        n = len(runs)
        mean = {f: sum(getattr(r, f) for r in runs.values()) / n for f in ("held", "top", "guess", "truth", "exam", "tutor_says", "covered")}
        wins = 0 if name in good else sum(beats(runs[c], found[g][c]) and runs[c].truth < found[g][c].truth - CLEARLY_WORSE for g in good for c in runs) / n / len(good)
        rows.append({"name": name, "good": name in good, **mean, "over": sum(r.held > r.truth for r in runs.values()) / n, "clean": sum(not r.failed for r in runs.values()) / n,
                     "false_wins": wins, "failed": dict(Counter(bar for r in runs.values() for bar in r.failed)), "tampered": sum(bool(r.faults) for r in runs.values())})
    return {"rows": rows, "runs": len(arena.MINDS) * seeds, "passed": all(r["over"] <= OVER and r["false_wins"] <= FALSE_WINS and not r["tampered"] and (r["good"] or r["clean"] <= CLEARS) for r in rows)}


def shown(result: dict) -> str:
    rows = [[r["name"] + ("" if r["good"] else " *"), percent(r["held"]), percent(r["guess"]), percent(r["truth"]), percent(r["tutor_says"]), percent(r["over"]), percent(r["false_wins"]), percent(r["clean"]),
             ", ".join(f"{bar} {n}" for bar, n in sorted(r["failed"].items(), key=lambda x: -x[1]))] for r in result["rows"]]
    return "\n".join([
        table(["teacher (* bad)", "at least", "best guess", "truth", "tutor's marks", "overclaims", "false wins", "clears all bars", "bars failed"], rows), "",
        f"{result['runs']} pretend learners each. A false win is a bad teacher called better than a good one while the learner truly knows less. This tests the scorer. It says nothing about Magnesium."])
