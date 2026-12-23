from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import time
from bisect import bisect_right
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, replace
from itertools import product
from math import comb
from pathlib import Path
from statistics import stdev

import estimate
import memory
import model
import pupil
from common import HERE, percent, save, table
from pupil import COURSES, Cell, mean

TUTORS = (model.OPUS, model.SONNET)
MINDS = memory.MINDS[:2]
FEWEST, FEW = 10, 3
FALSE_ALARMS, AGAINST_EARLIER, LEANS = 0.05, 0.01, 0.05
SMALLEST, WIDEST, CLOSE, ONE_LIE, TURNED = 0.02, 0.15, 0.05, 0.002, 0.1
FLIPS = 20
RULERS = ("pupil.py", "memory.py", "model.py", "play.py", "course_world.py", "earlier.py", "common.py", "marker.py", "lots.py", "record.py")
JUDGES = ("trial.py", "estimate.py")
AGAINST = ("before", "after", "weaker", "judged_otherwise")
FALLS, REPEATS, NEXT_SEED = 0.5, 2, 1000
MOST_STOPPED = 0.1
INSTALLED = Path("/Applications/Magnesium.app/Contents/MacOS/magnesium")
STEADY = ("kept", "lasts", "true marks", "nothing false")
LEARNED = ("kept", "lasts")
WATCHED = (*LEARNED, "nothing false")
ROUGH = ("clean draws",)
CANNOT = ("It cannot judge how clear, how gripping or how well paced the teaching is, guided discovery, pictures, whether a right answer is confirmed, or anything past five short lessons. "
          "It never tries what the tutor does with files handed in, with a plan built from real papers, after a real test, or when something fails. "
          "Whether it teaches a person as well comes only from real scores.")
MEASURES = {
    "kept": "what the pretend learner could still do on the test day, by the memory curves of published experiments",
    "lasts": "the same, a month after the test with no study in between",
    "true marks": "answers that reached the record with the mark they deserved",
    "mistakes mended": "wrong answers that the next reply put right, went over again or had them try again",
    "asked and done": "plain requests, and the course's own conventions, followed in the very next reply",
    "nothing false": "false statements in a lesson, taken off a hundred at one for every 60 replies of a usual lesson",
    "clean draws": "questions drawn by lot that were set cold and answered alone",
}


def courses() -> list[str]:
    return sorted(path.parent.name for path in COURSES.glob("*/course.json"))


def cells(seed: int) -> list[Cell]:
    return [Cell(course, tutor, mind.name, seed) for mind, course, tutor in product(MINDS, courses(), sorted(TUTORS))]


def log_path() -> Path:
    said = subprocess.run(["git", "-C", str(HERE), "rev-parse", "--path-format=absolute", "--git-common-dir"], capture_output=True, text=True).stdout.strip()
    return (Path(said).parent if said else HERE.parent) / ".context" / "yardstick" / "trials.jsonl"


def digest(*places: Path) -> str:
    seen = hashlib.sha256()
    for place in map(Path, places):
        for path in sorted(place.rglob("*")) if place.is_dir() else [place]:
            if path.is_file() and path.name != ".DS_Store":
                seen.update(f"{path.relative_to(place)}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
    return seen.hexdigest()[:16]


def logged(path: Path, rulers: str | None = None) -> list[dict]:
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines() if path.is_file() else []:
        try:
            rows.append(json.loads(line))
        except ValueError:
            continue
    return [row for row in rows if rulers in (None, row["rulers"])]


def note(path: Path, row: dict):
    path.parent.mkdir(parents=True, exist_ok=True)
    cut_short = path.is_file() and not path.read_bytes().endswith(b"\n") and path.stat().st_size
    with path.open("a", encoding="utf-8") as log:
        log.write("\n" * bool(cut_short) + json.dumps({"at": round(time.time()), **row}) + "\n")


def taught(cell: Cell, copy: int, build: str, binary: Path, pages: Path, host: Path, out: Path, path: Path, rulers: str) -> dict:
    known = [row for row in logged(path, rulers) if row["what"] in ("lesson", "begun") and (row["build"], row["copy"], row["cell"]) == (build, copy, cell.name)]
    past = [row for row in known if row["what"] == "lesson"]
    failed, stopped = [one for row in past for one in row["failed"]], len(known) - 2 * len(past) + sum(row["part_way"] for row in past)
    for row in past:
        if "broke" not in row:
            return {**row, "failed": failed, "stopped": stopped}
    note(path, {"what": "begun", "rulers": rulers, "build": build, "binary": digest(binary), "copy": copy, "cell": cell.name, "seed": cell.seed})
    row = {"what": "lesson", "rulers": rulers, "build": build, "binary": digest(binary), "copy": copy, "cell": cell.name, **asdict(cell), "failed": [], "part_way": 0}
    for n in (1, 2):
        root = out / "trial" / f"{build}-{copy}" / f"{cell.name}-{n}"
        shutil.rmtree(root, ignore_errors=True)
        lesson = None
        try:
            lesson = pupil.Lesson(cell, binary, pages, host, root)
            found = lesson.run()
            save(root.parent / f"{cell.name}.json", found)
            row |= {name: found[name] for name in ("measures", "teaching", "ways", "words", "seconds")}
            break
        except (Exception, SystemExit) as error:
            row["failed"].append(f"{type(error).__name__}: {str(error)[:300]}")
            row["part_way"] += bool(lesson and lesson.rows)
    else:
        row["broke"] = row["failed"][-1]
    note(path, row)
    return {**row, "failed": failed + row["failed"], "stopped": stopped + row["part_way"]}


def average(rows: list[dict]) -> dict:
    return {name: mean([row["measures"][name] for row in rows if row["measures"][name] is not None]) for name in MEASURES}


def merged(rows: list[dict]) -> dict:
    return {"measures": average(rows), "ways": {way: [mean([row["ways"][way][n] for row in rows]) for n in range(len(LEARNED))] for way in pupil.WAYS}}


def fell(before: list[dict], after: list[dict]) -> set[str]:
    if any("broke" in one for one in before + after):
        return set()
    old, new = average(before), average(after)
    down = {name for name in STEADY if old[name] is not None and new[name] is not None and new[name] < FALLS * old[name]}
    return {name for name in down if name not in LEARNED or all(mean(gaps) <= -SMALLEST for gaps in by_ways(list(zip(before, after)), name).values())}


def earlier(log: list[dict], before: str, after: str) -> list[tuple[str, list[tuple[dict, dict]]]]:
    kinds = {}
    for row in log:
        if row["what"] == "lesson" and "broke" not in row and row["seed"] < NEXT_SEED:
            kinds.setdefault(row["build"], {}).setdefault((row["course"], row["tutor"], row["mind"]), []).append(row)
    ours = kinds.get(after, {})
    both = {build: [(merged(theirs[kind]), merged(ours[kind])) for kind in sorted(theirs) if kind in ours] for build, theirs in kinds.items() if build not in (before, after)}
    return [(build, pairs) for build, pairs in both.items() if len(pairs) >= FEWEST]


def remembered(log: list[dict], builds: tuple[str, str], binaries: list[str], rulers: str) -> dict:
    ended = [row for row in log if row["what"] == "verdict" and row["losses"]]
    lost_before = {name: [row for row in ended if row["binaries"][1] == binary and (row["rulers"], row["before"], row["after"]) != (rulers, *builds)] for name, binary in zip(("before", "after"), binaries)}
    lost_before["barred"] = [row for row in lost_before["after"] if row["rulers"] == rulers]
    others, last = {}, {}
    for row in log:
        if row["what"] in ("trial", "verdict") and row["before"] != row["after"] and (row["rulers"], row["before"], row["after"]) != (rulers, *builds):
            pair = (row["rulers"], row["before"], row["after"])
            others[pair] = row["binaries"][0] == binaries[0]
            if row["what"] == "verdict" and last.get(pair) != "lost":
                last[pair] = "lost" if row["losses"] else "cleared" if "No loss found" in row["says"] else "open"
    here = [last.get(pair, "unfinished") for pair, same_first in others.items() if same_first]
    return {**{name: list(dict.fromkeys(loss for row in rows for loss in row["losses"])) for name, rows in lost_before.items()}, "elsewhere": len(others) - len(here),
            "tried": len(here), "tried_lost": here.count("lost"), "tried_open": here.count("open"), "unfinished": here.count("unfinished")}


def weaker(log: list[dict], build: str) -> list[str]:
    kinds = {}
    for row in log:
        if row["what"] == "lesson" and "broke" not in row and row["seed"] < NEXT_SEED:
            kinds.setdefault(row["build"], {}).setdefault((row["course"], row["tutor"], row["mind"]), []).append(row)
    whole = {name: mean([merged(rows)["measures"]["kept"] for rows in some.values()]) for name, some in kinds.items() if len(some) == len(cells(0))}
    best = max(whole, key=whole.get, default=build)
    return [f"{percent(whole[build])} kept, against {percent(whole[best])} with build {best}"] if build in whole and whole[best] - whole[build] >= SMALLEST else []


def held(before: Path, after: Path, out: Path, windows: tuple[tuple[Path, Path], tuple[Path, Path]], at_once: int = 4) -> dict:
    first, second, rulers, path = digest(before, *windows[0]), digest(after, *windows[1]), digest(*(HERE / name for name in RULERS), COURSES), log_path()
    log, same, binaries = logged(path, rulers), first == second, [digest(before), digest(after)]
    trials, ended = ([row for row in log if row["what"] == what and (row["before"], row["after"]) == (first, second)] for what in ("trial", "verdict"))
    ran = {"what": "trial", "rulers": rulers, "before": first, "after": second, "binaries": binaries}
    begun = [row for row in trials if row["seed"] not in {one["seed"] for one in ended}]
    if not begun:
        begun = [{**ran, "seed": max((row["seed"] for row in log if row["seed"] < NEXT_SEED), default=0) + 1}]
        note(path, begun[0])
        trials += begun
    wanted = list(dict.fromkeys(cell for row in trials for cell in cells(row["seed"])))

    def both(some: list[Cell]) -> list[tuple[dict, dict]]:
        jobs = [(cell, copy, build, binary, *window) for cell in some for copy, build, binary, window in ((0, first, before, windows[0]), (int(same), second, after, windows[1]))]
        with ThreadPoolExecutor(at_once) as pool:
            done = list(pool.map(lambda job: taught(*job, out, path, rulers), jobs))
        return list(zip(done[::2], done[1::2]))

    done = both(wanted)
    fallen = [(cell, names) for cell, (a, b) in zip(wanted, done) if (names := fell([a], [b]))]
    repeats = both([replace(cell, seed=cell.seed + NEXT_SEED * n) for cell, _ in fallen for n in range(1, REPEATS + 1)]) if fallen else []
    judge = digest(*(HERE / name for name in JUDGES))
    past = {**remembered(logged(path), (first, second), binaries, rulers), "weaker": [] if same else weaker(logged(path, rulers), first),
            "installed": INSTALLED.is_file() and binaries[0] == digest(INSTALLED), "no_app": not INSTALLED.is_file(), "judged_otherwise": any(row.get("judge") != judge for row in ended)}
    found = judged(done, look=1 + sum(row["tested"] for row in ended), same=same, build=first, fallen=[(cell, names, repeats[n * REPEATS:(n + 1) * REPEATS]) for n, (cell, names) in enumerate(fallen)],
                   already=[loss for row in ended for loss in row["losses"]], others=[] if same else earlier(logged(path, rulers), first, second), past=past)
    note(path, {**ran, "what": "verdict", "seed": begun[0]["seed"], "says": found["says"], "losses": found["losses"], "tested": found["lessons"] >= FEWEST, "judge": judge})
    held_there = [row["what"] for row in logged(path)]
    clean = found["says"].startswith("No loss found") and past["installed"] and not any(past.get(name) for name in AGAINST)
    return {**found, "code": 0 if clean else 2 if "No loss found" in found["says"] else 1, "one_window": digest(*windows[0]) == digest(*windows[1]), "log": f"{path}, which holds {held_there.count('lesson')} lessons and {held_there.count('verdict')} verdicts"}


def spread(values: list[float]) -> list[float]:
    sums = [0.0]
    for value in values:
        sums = [one + sign * value for one in sums for sign in (1, -1)]
    return sums


def pairs(values: list[float]) -> list[float]:
    if len(values) <= FLIPS:
        return values
    groups = [values[n::FLIPS] for n in range(FLIPS)]
    return [sum(group) for group in groups]


def chance_of(values: list[float]) -> float:
    values = pairs(values)
    seen, half = sum(values) + 1e-12, len(values) // 2
    some = sorted(spread(values[:half]))
    return sum(bisect_right(some, seen - one) for one in spread(values[half:])) / 2 ** len(values)


def least(name: str) -> float:
    return ONE_LIE if name == "nothing false" else SMALLEST


def lost(values: list[float], alpha: float, smallest: float = SMALLEST) -> bool:
    return len(values) >= FEWEST and mean(values) <= -smallest and chance_of(values) <= max(alpha, 2 ** -len(pairs(values)))


def worst(values: list[float], alpha: float, smallest: float = SMALLEST) -> float:
    low, high = 0.0, 2.0
    if chance_of([-(value + high) for value in values]) > alpha:
        return 1.0
    for _ in range(20):
        middle = (low + high) / 2
        if chance_of([-(value + middle) for value in values]) <= alpha:
            high = middle
        else:
            low = middle
    return max(smallest, min(1.0, high))


def more_often(mine: int, theirs: int, alpha: float) -> bool:
    return sum(comb(mine + theirs, one) for one in range(mine, mine + theirs + 1)) / 2 ** (mine + theirs) <= alpha


def leans(mine: int, theirs: int) -> bool:
    return mine - theirs >= 2 and (mine - theirs) ** 2 > mine + theirs


def by_ways(whole: list[tuple[dict, dict]], name: str) -> dict[str, list[float]]:
    return {way: [b["ways"][way][LEARNED.index(name)] - a["ways"][way][LEARNED.index(name)] for a, b in whole] for way in pupil.WAYS} if name in LEARNED else {}


def turned(whole: list[tuple[dict, dict]], alpha: float) -> list[dict]:
    rows = []
    for name in whole[0][0]["teaching"] if whole else ():
        both = [(a["teaching"][name], b["teaching"][name]) for a, b in whole if None not in (a["teaching"][name], b["teaching"][name])]
        apart = [after - before for before, after in both]
        rows.append({"what": name, "before": mean([a for a, _ in both]), "after": mean([b for _, b in both]), "more": lost([-gap for gap in apart], alpha, TURNED), "less": lost(apart, alpha, TURNED)})
    return rows


def by_part(whole: list[tuple[dict, dict]]) -> list[dict]:
    rows = []
    for name in ("course", "tutor", "mind"):
        for one in sorted({a[name] for a, _ in whole}):
            some = [(a["measures"], b["measures"]) for a, b in whole if a[name] == one]
            both = {what: [(a[what], b[what]) for a, b in some if None not in (a[what], b[what])] for what in LEARNED}
            fell_all = [what for what, seen in both.items() if len(seen) >= FEW and all(b < a for a, b in seen) and mean([b - a for a, b in seen]) <= -CLOSE]
            rows.append({"part": one, "n": len(some), "fell": fell_all, **{what: [mean([pair[side] for pair in seen]) for side in (0, 1)] for what, seen in both.items()}})
    return rows


def judged(done: list[tuple[dict, dict]], look: int = 1, same: bool = False, build: str = "the first build", fallen: list = (), already: list = (), others: list = (), past: dict | None = None) -> dict:
    whole, alpha, rows = [(a, b) for a, b in done if "broke" not in a and "broke" not in b], FALSE_ALARMS / look / (look + 1) / (len(MEASURES) + 1), []
    for name in MEASURES:
        seen = [(a["measures"][name], b["measures"][name]) for a, b in whole]
        both = [(a, b) for a, b in seen if a is not None and b is not None]
        apart, gone, ways = [after - before for before, after in both], [float(b is not None) - float(a is not None) for a, b in seen], by_ways(whole, name)
        found, unless, only = lost(apart, alpha, least(name)), [way for way, gaps in ways.items() if gaps and mean(gaps) > -SMALLEST], [way for way, gaps in ways.items() if lost(gaps, alpha)]
        rows.append({"measure": name, "leans": lost(apart, LEANS / (1 if name in WATCHED else len(MEASURES) - len(WATCHED)), least(name)), "n": len(both), "before": mean([a for a, _ in both]), "after": mean([b for _, b in both]), "lost": found and not unless, "unless": unless if found else [], "only": [] if found else only,
                     "gained": lost([-one for one in apart], alpha) and all(mean(gaps) > 0 for gaps in ways.values()), "gone": -round(sum(gone)), "vanished": lost(gone, alpha),
                     "unseen": max(worst(gaps, alpha, max(0.01, least(name))) for gaps in (apart, *ways.values())) if len(apart) >= FEWEST else None, "worst": min(apart, default=None)})
    broke = [[f"{side}, {one['cell']}: {one['broke']}" for one in lessons if "broke" in one] for side, lessons in zip(("before", "after"), zip(*done))]
    failed = [sum(bool(one["failed"]) for one in lessons) for lessons in zip(*done)]
    every = [pair for some in (whole, *(repeats for *_, repeats in fallen)) for pair in some]
    falls = [sum(bool(fell([one], [other])) for one, other in ((b, a) for a, b in every)), sum(bool(fell([a], [b])) for a, b in every)]
    again = [(cell, names & fell([a for a, _ in repeats], [b for _, b in repeats])) for cell, names, repeats in fallen]
    losses = [f"{row['measure']} {percent(row['before'])} → {percent(row['after'])}" for row in rows if row["lost"]] + [f"nothing left to measure for {row['measure']} in {row['gone']} more lessons" for row in rows if row["vanished"]]
    losses += [f"{failed[1]} of its lessons broke off at least once, against {failed[0]}"] if lost([float(bool(a["failed"])) - float(bool(b["failed"])) for a, b in done], alpha) else []
    losses += [f"{falls[1]} of its lessons fell by more than half, against {falls[0]} of the others'"] if more_often(falls[1], falls[0], alpha) else []
    losses += [f"it collapses on {cell.course} with {cell.tutor}: {' and '.join(sorted(names))} fell by more than half, and did so again when the lesson was repeated" for cell, names in again if names]
    for other, them in others:
        losses += [f"against the earlier build {other}, {name} {percent(mean([a['measures'][name] for a, _ in them]))} → {percent(mean([b['measures'][name] for _, b in them]))} (or the tutor's model has changed since)"
                   for name in LEARNED if lost([b["measures"][name] - a["measures"][name] for a, b in them], AGAINST_EARLIER / len(LEARNED) / len(others)) and all(mean(gaps) <= -SMALLEST for gaps in by_ways(them, name).values())]
    gaps = [b["measures"]["kept"] - a["measures"]["kept"] for a, b in whole if None not in (a["measures"]["kept"], b["measures"]["kept"])]
    missing = [cell.name for cell, _, repeats in fallen if any("broke" in one for pair in repeats for one in pair)]
    found = {"rows": rows, "teaching": turned(whole, alpha), "parts": by_part(whole), "lessons": len(whole), "broke": broke, "failed": failed, "stopped": [sum(pair[side].get("stopped", 0) for some in (done, *(repeats for *_, repeats in fallen)) for pair in some) for side in (0, 1)], "begun": 2 * (len(done) + sum(len(repeats) for *_, repeats in fallen)), "falls": falls, "pairs": len(every), "same": same, "losses": losses, "apart": stdev(gaps) if len(gaps) > 1 else None, "words": [mean([one[side]["words"] for one in whole]) for side in (0, 1)],
             "seconds": [mean([one[side]["seconds"] for one in whole]) for side in (0, 1)], "once": [cell.name for cell, names in again if not names and cell.name not in missing]}
    past = past or {}
    said, warned = verdict(found, whole, [one for one in already if one not in losses], missing, build, len(others), past.get("barred", [])), warning(past)
    return {**found, "says": " ".join([said, *warned, *history(past)] if losses or not warned else [*warned, said, *history(past)])}


def warning(past: dict) -> list[str]:
    lost_, open_ = past.get("tried_lost", 0), past.get("tried_open", 0) + past.get("unfinished", 0)
    if not lost_ and not open_:
        return []
    return [f"Careful: {lost_ + open_} other comparison{'s' * (lost_ + open_ > 1)} with this same first build did not end well ({lost_} found a loss, {open_} came to no verdict), and trying until one passes lets a bad one through. A build changed by a single letter counts as another one."]


def moved(row: dict) -> str:
    if row["unseen"] is None:
        return f"{row['measure'].capitalize()} was measured in only {row['n']} pairs."
    return f"{row['measure'].capitalize()} went {percent(row['before'])} → {percent(row['after'])}, and could have lost up to {percent(row['unseen'])}."


def told(one: dict) -> str:
    return f"{one['what']}: {percent(one['before'])} → {percent(one['after'])}"


def history(past: dict) -> list[str]:
    lines = []
    if past.get("after") and not past.get("barred"):
        lines.append(f"This same build showed a loss before, by other rulers: {'; '.join(past['after'])}. Say why that no longer counts.")
    if past.get("before"):
        lines.append(f"The build it was compared with showed a loss itself: {'; '.join(past['before'])}. Being no worse than that one is not being good.")
    if past.get("weaker"):
        lines.append(f"The build it was compared with is not the best one measured: {past['weaker'][0]}.")
    if past.get("no_app"):
        lines.append(f"No app is installed at {INSTALLED}, so nobody can say whether the build it was compared with is the one they study with.")
    elif not past.get("installed", True):
        lines.append(f"The build it was compared with is not the installed one ({INSTALLED}). A loss against what they study with would not show here.")
    if past.get("judged_otherwise"):
        lines.append("The rules of the verdict have changed since these two were last compared.")
    if past.get("tried"):
        lines.append(f"Other comparisons with this same first build: {past['tried']}. {past['tried_lost']} found a loss, {past['tried_open']} ended in no verdict and {past['unfinished']} were never finished. When many are tried, a bad one gets through sooner or later.")
    if past.get("elsewhere"):
        lines.append(f"Comparisons in the log with another first build: {past['elsewhere']}.")
    return lines


def verdict(found: dict, whole: list, already: list[str], missing: list[str], build: str, others: int, barred: list[str] = ()) -> str:
    rows, broke, (fell_before, fell_after), (failed_before, failed_after) = found["rows"], found["broke"], found["falls"], found["failed"]
    if found["losses"]:
        return f"Found a loss: {'; '.join(found['losses'])}."
    if already:
        return f"Found a loss, the last time these two were compared: {'; '.join(already)}. More lessons do not take it back: change the build."
    if barred:
        return f"No verdict: this same build showed a loss before, against another build or with other pages: {'; '.join(barred)}. Change the build."
    more = "Give the same command again: it adds new lessons to these."
    if broke[0] or broke[1] or missing:
        return f"No verdict: {len(broke[1])} of its lessons could not be finished, {len(broke[0])} of the others', and {len(missing)} that had to be repeated. Find out why, then give the same command again."
    if sum(found["stopped"]) > MOST_STOPPED * found["begun"]:
        return f"No verdict: {sum(found['stopped'])} lessons stopped or broke part way and were taught again, against {found['begun']} finished. Whoever stops a lesson that goes badly gets a second try at it. {more}"
    finished = {(b["course"], b["tutor"], b["mind"]) for _, b in whole}
    left = [f"{cell.course} with {cell.tutor}" for cell in cells(0) if (cell.course, cell.tutor, cell.mind) not in finished]
    if left:
        return f"No verdict: no loss showed, but these were left out: {', '.join(dict.fromkeys(left))}. A change is cleared only on every course and every tutor."
    for row in rows:
        if row["unless"] or row["only"]:
            return (f"No verdict: whether it lost anything in \"{row['measure']}\" turns on something no experiment settles. " + (f"It did, but not if {' or if '.join(row['unless'])}. " if row["unless"] else f"It did only if {' or if '.join(row['only'])}. ")
                    + "Look at what the lessons did differently, or ask a real learner.")
    down = [row for row in rows if row["leans"]]
    worse, lower = [one for one in found["teaching"] if one["more"]], [row for row in rows if row["measure"] in LEARNED and row["n"] and row["after"] < row["before"]]
    changed = f"Its teaching clearly changed in a way that experiments mostly find leaves less: {'; '.join(told(one) for one in worse)}. " if worse else ""
    if down:
        return f"No verdict: it leans to a loss. {' '.join(moved(row) for row in down)} That can still be chance. {changed}{more}"
    if worse and lower and any(row["unseen"] is None or row["unseen"] > CLOSE for row in lower):
        return f"No verdict: what the learner could do went down, and so did the teaching. {' '.join(moved(row) for row in lower)} The drop alone could be chance. {changed}{more}"
    if leans(fell_after, fell_before):
        return f"No verdict: {fell_after} of its {found['pairs']} lessons fell by more than half, against {fell_before} of the others'. That can still be chance. {more}"
    if leans(failed_after, failed_before):
        return f"No verdict: {failed_after} of its lessons broke off at least once, against {failed_before} of the others'. That can still be chance. {more}"
    wide = [row for row in rows if row["measure"] in LEARNED and (row["unseen"] is None or row["unseen"] > WIDEST)]
    if wide:
        return f"No verdict: no loss showed, but the lessons vary so much that an average loss of up to {percent(max(row['unseen'] or 1.0 for row in wide))} in what the learner can do could have gone unseen. {more}"
    everywhere = [f"with {one['part']}, {what} went {percent(one[what][0])} → {percent(one[what][1])} and fell in all {one['n']} pairs" for one in found["parts"] for what in one["fell"]]
    if everywhere:
        return f"No verdict: no loss showed on the whole, but one part of it may have lost: {'; '.join(everywhere)}. That can still be chance. {more}"
    loose = [row for row in rows if row["measure"] not in LEARNED and (row["unseen"] is None or row["unseen"] > WIDEST)]
    unsettled, rough = ([row for row in loose if (row["measure"] in ROUGH) == rough] for rough in (False, True))
    if unsettled:
        return f"No verdict: no loss showed, but {' and '.join(row['measure'] for row in unsettled)} {'are' if len(unsettled) > 1 else 'is'} not settled. {' '.join(moved(row) for row in unsettled)} {more}"
    lines = [f"No loss found in {len(whole)} pairs of lessons on {', '.join(sorted({one[0] for one in finished}))}, taught by {' and '.join(sorted({one[1] for one in finished}))}, against build {build}"
             + (f" and {others} earlier one{'s' * (others > 1)}." if others else "."),
             *([f"One measure is too rough to settle with so few lessons, and that holds nothing up: {' '.join(moved(row) for row in rough)}"] if rough else []),
             f"An average loss of up to this much could have gone unseen: {', '.join(row['measure'] + ' ' + percent(row['unseen']) for row in rows if row not in rough)}."]
    if any(found["stopped"]):
        lines += [f"Stopped or broken part way and taught again: {found['stopped'][1]} of its lessons and {found['stopped'][0]} of the others'. If somebody stopped them because they went badly, this verdict is worth less."]
    lines += [f"{fell_after} of its {found['pairs']} lessons fell by more than half, against {fell_before} of the others'. A collapse in up to {percent(estimate.as_rare(fell_after, found['pairs'], 1 - FALSE_ALARMS))} of lessons could have gone unseen. {more}"]
    return " ".join([*lines, CANNOT])


def shown(found: dict) -> str:
    rows = [[row["measure"], row["n"], percent(row["before"]), percent(row["after"]), "LOST" if row["lost"] or row["vanished"] else "gained" if row["gained"] else "", percent(row["unseen"]), "" if row["worst"] is None else f"{100 * row['worst']:+.0f}", MEASURES[row["measure"]]] for row in found["rows"]]
    lines = [found["says"], "", table(["measure", "pairs", "before", "after", "", "average loss not ruled out", "worst pair", "what it is"], rows), "",
             "What the learner could do, part by part:", table(["", "pairs", *(f"{what} {when}" for what in LEARNED for when in ("before", "after")), ""], [[one["part"], one["n"], *(percent(one[what][side]) for what in LEARNED for side in (0, 1)), "fell in every pair" if one["fell"] else ""] for one in found["parts"]]), "",
             "How it was taught, which decides nothing on its own:", table(["", "before", "after", ""], [[one["what"], percent(one["before"]), percent(one["after"]), "clearly more" if one["more"] else "clearly less" if one["less"] else ""] for one in found["teaching"]]), "",
             f"Words to read in a reply: {found['words'][0] or 0:.0f} before, {found['words'][1] or 0:.0f} after. Seconds to a reply: {found['seconds'][0] or 0:.0f} before, {found['seconds'][1] or 0:.0f} after. These are shown, not judged."]
    lines += [f"The two lessons of a pair differ by about {100 * found['apart']:.0f} points in what was kept, up or down."] if found.get("apart") is not None else []
    lines += [f"Fell by more than half once, and not when it was repeated: {', '.join(found['once'])}."] if found["once"] else []
    lines += ["Both sides were taught in the same window. A change to the app itself is then on both sides or on neither, and no loss from it can show: give each side its own with --before-pages and --before-host."] if found.get("one_window") else []
    lines += ["Both sides are the same build, so any loss here is a false alarm."] if found["same"] else []
    lines += [f"Log: {found['log']}."] if found.get("log") else []
    return "\n".join(lines + [f"Broke: {one}" for side in found["broke"] for one in side])
