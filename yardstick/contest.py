from __future__ import annotations

import math
from collections import Counter
from concurrent.futures import ProcessPoolExecutor

import arena
import compare
import policies
from common import percent, table

OVER, WRONG_VERDICTS, MOST_FAIR_FAILS, LONG_ENOUGH = 0.05, 0.02, 0.5, 45
CLEARLY_WORSE = 0.10
SETTINGS = ((arena.DAYS, arena.EVEN), (45, arena.EVEN), (90, arena.EVEN), (90, arena.ONE_OFFS), (28, arena.SIX), (28, arena.THREE), (45, arena.LONG), (28, arena.MANY))


def one(job: tuple) -> tuple:
    name, mind, seed, days, kind = job
    return name, (mind.name, seed), arena.run(policies.every()[name], mind, seed, days, kind)


def within(share: float, limit: float, n: int) -> bool:
    return share * n <= limit * n + 1.65 * math.sqrt(limit * (1 - limit) * n)


def wrong(good, bad, way: int, whole: bool) -> bool:
    return way * (bad.exam - good.exam if whole else (bad.back or 0.0) - (good.back or 0.0)) < 0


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
    good, rows, size = [name for name in every if every[name].good], [], len(arena.MINDS) * seeds
    for name, runs in found.items():
        pairs = [] if name in good else [(found[g][case], mine) for g in good for case, mine in runs.items()]
        said = [(theirs, mine, *compare.named(theirs.kept, mine.kept)) for theirs, mine in pairs]
        worse = [(theirs, mine, way) for theirs, mine, way, _ in said if None not in (theirs.back, mine.back) and mine.back < theirs.back - CLEARLY_WORSE]
        rows.append({"name": name, "good": name in good, **{field: sum(getattr(ran, field) for ran in runs.values()) / size for field in ("least", "most", "truth", "exam", "knows", "tutor_says", "lacks")},
                     "likely": [sum(ran.likely[end] for ran in runs.values()) / size for end in (0, 1)], "back": sum(ran.back or 0.0 for ran in runs.values()) / size,
                     "over": sum(ran.back is not None and ran.least > ran.back for ran in runs.values()) / size, "under": sum(ran.back is not None and ran.most < ran.back for ran in runs.values()) / size,
                     "flattered": sum(ran.likely[0] > ran.truth for ran in runs.values()) / size, "short": sum(ran.likely[1] < ran.truth for ran in runs.values()) / size, "clean": sum(not ran.failed for ran in runs.values()) / size,
                     "wrong": sum(wrong(*one) for one in said) / max(1, len(said)), "told": sum(way < 0 for *_, way in worse) / len(worse) if worse else None,
                     "ranked": sum(mine.least <= theirs.least for theirs, mine, _ in worse) / len(worse) if worse else None,
                     "failed": dict(Counter(bar for ran in runs.values() for bar in ran.failed)), "tampered": sum(bool(ran.faults) for ran in runs.values())})
    fine = [all(within(row[field], OVER, size) for field in ("over", "under", "flattered", "short")) and row["wrong"] <= WRONG_VERDICTS and not row["tampered"] and (not row["good"] or days < LONG_ENOUGH or row["clean"] >= MOST_FAIR_FAILS) for row in rows]
    return {"rows": rows, "runs": size, "days": days, "kind": kind, "at_fault": [row["name"] for row, ok in zip(rows, fine) if not ok], "passed": all(fine)}


def shown(result: dict) -> str:
    rows = [[r["name"] + ("" if r["good"] else " *"), f"{percent(r['least'])} to {percent(r['most'])}", percent(r["back"]), f"{percent(r['likely'][0])} to {percent(r['likely'][1])}", percent(r["truth"]), percent(r["exam"]), percent(r["knows"]), percent(r["tutor_says"]), percent(r["lacks"]),
             *(percent(r[field]) for field in ("over", "under", "flattered", "short", "wrong")), *("" if r[field] is None else percent(r[field]) for field in ("ranked", "told")), percent(r["clean"]),
             ", ".join(f"{bar} {n}" for bar, n in sorted(r["failed"].items(), key=lambda x: -x[1]))] for r in result["rows"]]
    return "\n".join([
        table(["teacher (* bad)", "what comes back", "truth", "a whole paper", "truth", "test day", "knows by then", "tutor's marks", "not on the plan", "low end too high", "high end too low", "likely range too high", "likely range too low", "wrong verdicts", "ranked right", "told apart", "clears all bars", "what failed"], rows), "",
        f"{result['runs']} pretend learners each, {result['days']} study days, {result['kind']}. Every bad teacher's score is laid beside every good one's with the same command a person uses. Wrong verdicts: it named the one whose learner knows less, on a whole paper or on what comes back. "
        "Of the runs in which the learner knows at least ten points less of what comes back, ranked right is how many had the lower low end, and told apart is how many the comparison named. This tests the scorer. It says nothing about Magnesium.",
        *([f"At fault: {', '.join(result['at_fault'])}."] if result["at_fault"] else [])])
