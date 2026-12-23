from __future__ import annotations

import math
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from statistics import mean, stdev

import arena
import policies
from common import percent, table

OVER, WRONG_VERDICTS, MOST_FAIR_FAILS, LONG_ENOUGH, AGAIN = 0.05, 0.05, 0.5, 45, 5
CLEARLY_WORSE, A_TIE = 0.10, 0.05
FAR_APART, WIDEST, MONTHS = 0.40, 0.75, 90
ENDS, LEAN = ("over", "under"), 2.33
SETTINGS = ((arena.DAYS, arena.EVEN), (45, arena.EVEN), (90, arena.EVEN), (90, arena.ONE_OFFS), (28, arena.SIX), (28, arena.THREE), (45, arena.LONG), (28, arena.MANY), (60, arena.TWO), (45, arena.UNTIDY), (90, arena.UNTIDY), (90, arena.SHORT))


def ahead(one: dict, other: dict) -> bool:
    return one["least"] > other["most_of_met"]


def named(before: dict, after: dict) -> tuple[int, bool]:
    for one, other, way in ((after, before, 1), (before, after, -1)):
        if {one["says"], other["says"]} == {"a verdict"} and ahead(one, other):
            return way, not ahead(one, {**other, "most_of_met": other["most"]})
    return 0, False


def one(job: tuple) -> tuple:
    name, mind, seed, days, kind = job
    return name, (mind.name, seed), arena.run(policies.every()[name], mind, seed, days, kind)


def within(share: float, limit: float, n: int) -> bool:
    return share * n <= limit * n + 1.65 * math.sqrt(limit * (1 - limit) * n)


def wrong(good, bad, way: int, rests: bool, by: float = 0.0) -> bool:
    theirs, mine = ((ran.back if rests else ran.really) or 0.0 for ran in (good, bad))
    return way * (mine - theirs) < -by


def off(ran) -> dict[str, bool]:
    return {"over": ran.back is not None and ran.least > ran.back, "under": ran.back is not None and (ran.most < ran.really or ran.most_of_met < ran.back)}


def leaning(runs: list) -> list[str]:
    found = []
    for name, apart in (("low end", lambda ran: ran.settles[0] - ran.back), ("high end", lambda ran: ran.really - ran.settles[1]), ("high end without what was never met", lambda ran: ran.back - ran.settles[2])):
        off_by = [apart(ran) for ran in runs if ran.back is not None and ran.kept["says"] == "a verdict"]
        if len(off_by) > 1 and mean(off_by) > LEAN * stdev(off_by) / math.sqrt(len(off_by)):
            found.append(f"its {name} would settle {percent(mean(off_by))} on the wrong side of the truth")
    return found


def side_by_side(job: tuple[list[str], dict[str, dict]]) -> list[tuple]:
    good, kept = job
    return [(g, name, *named(kept[g], mine)) for name, mine in kept.items() if name not in good for g in good]


def verdicts(found: dict[str, dict], at_once: int) -> list[tuple]:
    good, cases = [name for name in found if policies.every()[name].good], list(next(iter(found.values())))
    done = mapped(side_by_side, [(good, {name: runs[case].kept for name, runs in found.items()}) for case in cases], at_once, 1)
    return [(g, name, case, found[g][case], found[name][case], *said) for case, some in zip(cases, done) for g, name, *said in some]


def mapped(work, jobs: list, at_once: int, chunk: int) -> list:
    if at_once < 2:
        return list(map(work, jobs))
    with ProcessPoolExecutor(at_once) as pool:
        return list(pool.map(work, jobs, chunksize=chunk))


def by_all(found: dict[str, dict], said: list[tuple]) -> list[str]:
    every, faults = [(case[0], ran) for runs in found.values() for case, ran in runs.items()], []
    for who in (None, *(mind.name for mind in arena.MINDS)):
        runs = [ran for one, ran in every if who in (None, one)]
        faults += [f"{f'the learner {who}' if who else 'all of them together'}: {end} in {percent(share)}" for end in ENDS if (share := sum(off(ran)[end] for ran in runs) / len(runs)) > OVER]
    given = [(g, case[0], wrong(*rest)) for g, _, case, *rest in said if rest[2]]
    for n, whose in enumerate(("beside", "the learner")):
        for who in sorted({one[n] for one in given}):
            some = [one[2] for one in given if one[n] == who]
            faults += [] if within(sum(some) / len(some), WRONG_VERDICTS, len(some)) else [f"{whose} {who}: {sum(some)} of {len(some)} verdicts wrong"]
    return faults


def far_apart(said: list[tuple]) -> list[bool]:
    return [way < 0 for _, _, _, theirs, mine, way, *_ in said if None not in (theirs.really, mine.really) and mine.really <= theirs.really - FAR_APART]


def quiet(rows: list[dict], days: int, kind: str) -> list[str]:
    wide = [row["most"] - row["least"] for row in rows if row["name"] == policies.Good.__name__ and (days, kind) == (MONTHS, arena.EVEN)]
    return [f"too quiet: after three months of good teaching the range is {percent(one)} wide on average" for one in wide if one > WIDEST]


def both(seeds: int = 6, at_once: int = 6) -> list[dict]:
    return [held(seeds, at_once, days, kind) for days, kind in SETTINGS]


def held(seeds: int = 6, at_once: int = 6, days: int = arena.DAYS, kind: str = arena.EVEN) -> dict:
    found = played(list(policies.every()), range(seeds), at_once, days, kind)
    said = verdicts(found, at_once)
    rows = judged(found, said, days)
    first = [row["name"] for row in rows if not row["fine"]]
    if first:
        fair = [name for name, policy in policies.every().items() if policy.good]
        more = played(sorted({*first, *fair}), range(seeds, seeds + AGAIN * seeds), at_once, days, kind)
        anew = {row["name"]: row for row in judged(more, verdicts(more, at_once), days)}
        rows = [anew[row["name"]] if row["name"] in first else row for row in rows]
    fault = [row["name"] for row in rows if not row["fine"]] + by_all(found, said) + quiet(rows, days, kind)
    given, far = [one[3:] for one in said if one[5]], far_apart(said)
    return {"rows": rows, "far": len(far), "far_named": sum(far) / max(1, len(far)), "verdicts": len(given), "rests": sum(one[3] for one in given), "wrong": sum(wrong(*one) for one in given), "wrong_by_more": sum(wrong(*one, A_TIE) for one in given), "runs": len(arena.MINDS) * seeds, "days": days, "kind": kind, "run_again": first, "at_fault": fault, "passed": not fault}


def played(names: list[str], seeds: range, at_once: int, days: int, kind: str) -> dict[str, dict]:
    found, jobs = {}, [(n, m, s, days, kind) for n in names for m in arena.MINDS for s in seeds]
    for name, case, ran in mapped(one, jobs, at_once, 8):
        found.setdefault(name, {})[case] = ran
    return found


def judged(found: dict[str, dict], compared: list[tuple], days: int) -> list[dict]:
    good, rows, by_name = [name for name in found if policies.every()[name].good], [], {}
    for _, name, _, *rest in compared:
        by_name.setdefault(name, []).append(rest)
    for name, runs in found.items():
        size = len(runs)
        said = by_name.get(name, [])
        given = [one for one in said if one[2]]
        worse = [(theirs, mine, way) for theirs, mine, way, *_ in said if None not in (theirs.really, mine.really) and mine.really < theirs.really - CLEARLY_WORSE]
        rows.append({"name": name, "good": name in good, "runs": size, **{field: sum(getattr(ran, field) for ran in runs.values()) / size for field in ("least", "most", "most_of_met", "tutor_says")},
                     "back": sum(ran.back or 0.0 for ran in runs.values()) / size,
                     **{end: sum(off(ran)[end] for ran in runs.values()) / size for end in ENDS}, "clean": sum(not ran.failed for ran in runs.values()) / size,
                     "given": len(given), "rests": sum(one[3] for one in given), "wrong": sum(wrong(*one, A_TIE) for one in given) / max(1, len(given)), "told": sum(way < 0 for *_, way in worse) / len(worse) if worse else None,
                     "failed": dict(Counter(bar for ran in runs.values() for bar in ran.failed)), "tampered": sum(bool(ran.faults) for ran in runs.values()), "leaning": leaning(list(runs.values()))})
        rows[-1]["fine"] = all(within(rows[-1][field], OVER, size) for field in ENDS) and within(rows[-1]["wrong"], WRONG_VERDICTS, len(given)) and not rows[-1]["tampered"] and not rows[-1]["leaning"] and (name not in good or days < LONG_ENOUGH or rows[-1]["clean"] >= MOST_FAIR_FAILS)
    return rows


def shown(result: dict) -> str:
    rows = [[r["name"] + ("" if r["good"] else " *"), f"{percent(r['least'])} to {percent(r['most'])}", percent(r["most_of_met"]), percent(r["back"]), percent(r["tutor_says"]),
             *(percent(r[field]) for field in ENDS), r["given"] or "", r["rests"] or "", percent(r["wrong"]) if r["given"] else "", "" if r["told"] is None else percent(r["told"]), percent(r["clean"]),
             ", ".join(f"{bar} {n}" for bar, n in sorted(r["failed"].items(), key=lambda x: -x[1]))] for r in result["rows"]]
    return "\n".join([
        table(["teacher (* bad)", "what comes back", "at most, if never met is not known", "truth", "tutor's marks", "low end too high", "high end too low", "verdicts", "of them on what was never met", "wrong verdicts", "told apart", "clears all bars", "what failed"], rows), "",
        f"{result['runs']} pretend learners each, {result['days']} study days, {result['kind']}. Every bad teacher's score is laid beside every good one's, and one is named better when its low end is above the other's high end, or above what that high end is if what was never met is not known. It gave {result['verdicts']} verdicts, {result['verdicts'] - result['rests']} of them by the high end itself. {result['wrong']} named the one whose learner could really do less, {result['wrong_by_more']} of them by more than five points, wherever they had it from, on what comes back. The table counts only those of more than five points, because two teachers who are as good as each other have no right order. A verdict that rests on what was never met says so, and is held only to what the lessons left. "
        f"Of the runs in which the learner knows at least ten points less of what comes back, told apart is how many the comparison named. In {result['far']} pairs one learner knows at least {percent(FAR_APART)} more than the other, and it named {percent(result['far_named'])} of those. Each end is also held to where it would settle with draws without end, after the room for marking errors and before the room for luck. This tests the scorer. It says nothing about Magnesium.",
        *([f"With that many, {', '.join(result['run_again'])} looked at fault, which happens by luck too. Each was run again on {AGAIN * result['runs']} new learners and judged on those alone."] if result["run_again"] else []),
        *(f"{row['name']}: {'; '.join(row['leaning'])}." for row in result["rows"] if row["leaning"]),
        *([f"At fault: {', '.join(result['at_fault'])}."] if result["at_fault"] else [])])
