from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, replace
from itertools import product
from pathlib import Path

import arena
import model
import pupil
from common import HERE, percent, save, table
from pupil import COURSES, Cell, mean

TUTORS = (model.OPUS, model.SONNET)
MINDS = arena.MINDS[:2]
FEWEST = 10
FALSE_ALARMS, AGAINST_EARLIER = 0.05, 0.01
SMALLEST = 0.02
FLIPS = 14
RULERS = ("pupil.py", "arena.py", "model.py", "play.py", "course_world.py", "common.py", "marker.py", "lots.py", "record.py", "bars.py")
FALLS, REPEATS, NEXT_SEED = 0.5, 2, 1000
STEADY = ("kept", "lasts", "true marks", "nothing false")
LEARNED = ("kept", "lasts")
CANNOT = ("It cannot judge how clear, how gripping or how well paced the teaching is, guided discovery, pictures, or anything past five short lessons. "
          "Whether it teaches a person as well comes only from real scores.")
MEASURES = {
    "kept": "what the pretend learner could still do on the test day, by the memory curves of published experiments",
    "lasts": "the same, a month after the test with no study in between",
    "true marks": "answers that reached the record with the mark they deserved",
    "mistakes caught": "wrong answers that the next reply did not let pass",
    "asked and done": "plain requests, and the course's own conventions, followed in the very next reply",
    "nothing false": "replies with no false statement in them",
    "clean draws": "questions drawn by lot that were set cold and answered alone",
}


def courses() -> list[str]:
    return sorted(path.parent.name for path in COURSES.glob("*/course.json"))


def cells(seed: int, wanted: list[str] | None = None, tutors: list[str] | None = None) -> list[Cell]:
    return [Cell(course, tutor, mind.name, seed) for mind, course, tutor in product(MINDS, sorted(set(wanted or courses())), sorted(set(tutors or TUTORS)))]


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


def logged(path: Path, rulers: str) -> list[dict]:
    rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []
    return [row for row in rows if row["rulers"] == rulers]


def note(path: Path, row: dict):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as log:
        log.write(json.dumps({"at": round(time.time()), **row}) + "\n")


def taught(cell: Cell, copy: int, build: str, binary: Path, pages: Path, host: Path, out: Path, path: Path, rulers: str) -> dict:
    for row in reversed(logged(path, rulers)):
        if row["what"] == "lesson" and (row["build"], row["copy"], row["cell"]) == (build, copy, cell.name) and "broke" not in row:
            return row
    row = {"what": "lesson", "rulers": rulers, "build": build, "copy": copy, "cell": cell.name, **asdict(cell)}
    for n in (1, 2):
        root = out / "trial" / f"{build}-{copy}" / f"{cell.name}-{n}"
        shutil.rmtree(root, ignore_errors=True)
        try:
            found = pupil.Lesson(cell, binary, pages, host, root).run()
            save(root.parent / f"{cell.name}.json", found)
            row |= {name: found[name] for name in ("measures", "words", "seconds")}
            row.pop("broke", None)
            break
        except (Exception, SystemExit) as error:
            row["broke"] = f"{type(error).__name__}: {str(error)[:300]}"
    note(path, row)
    return row


def average(rows: list[dict]) -> dict:
    return {name: mean([row["measures"][name] for row in rows if row["measures"][name] is not None]) for name in MEASURES}


def fell(before: list[dict], after: list[dict]) -> set[str]:
    if any("broke" in one for one in before + after):
        return set()
    old, new = average(before), average(after)
    return {name for name in STEADY if old[name] is not None and new[name] is not None and new[name] < FALLS * old[name]}


def earlier(log: list[dict], before: str, after: str) -> list[tuple[str, list[tuple[dict, dict]]]]:
    kinds = {}
    for row in log:
        if row["what"] == "lesson" and "broke" not in row and row["seed"] < NEXT_SEED:
            kinds.setdefault(row["build"], {}).setdefault((row["course"], row["tutor"], row["mind"]), []).append(row)
    ours = kinds.get(after, {})
    both = {build: [(average(theirs[kind]), average(ours[kind])) for kind in sorted(theirs) if kind in ours] for build, theirs in kinds.items() if build not in (before, after)}
    return [(build, pairs) for build, pairs in both.items() if len(pairs) >= FEWEST]


def held(before: Path, after: Path, only_courses: list[str] | None, only_tutors: list[str] | None, out: Path, pages: Path, host: Path, at_once: int = 4) -> dict:
    first, second, rulers, path = digest(before, host, pages), digest(after, host, pages), digest(*(HERE / name for name in RULERS), COURSES), log_path()
    log, same = logged(path, rulers), first == second
    trials, ended = ([row for row in log if row["what"] == what and (row["before"], row["after"]) == (first, second)] for what in ("trial", "verdict"))
    ran = {"what": "trial", "rulers": rulers, "before": first, "after": second, "courses": sorted(set(only_courses or courses())), "tutors": sorted(set(only_tutors or TUTORS))}
    begun = [row for row in trials if row["seed"] not in {one["seed"] for one in ended} and (row["courses"], row["tutors"]) == (ran["courses"], ran["tutors"])]
    if not begun:
        begun = [{**ran, "seed": max((row["seed"] for row in log if row["seed"] < NEXT_SEED), default=0) + 1}]
        note(path, begun[0])
        trials += begun
    wanted = list(dict.fromkeys(cell for row in trials for cell in cells(row["seed"], row["courses"], row["tutors"])))

    def both(some: list[Cell]) -> list[tuple[dict, dict]]:
        jobs = [(cell, copy, build, binary) for cell in some for copy, build, binary in ((0, first, before), (int(same), second, after))]
        with ThreadPoolExecutor(at_once) as pool:
            done = list(pool.map(lambda job: taught(*job, pages, host, out, path, rulers), jobs))
        return list(zip(done[::2], done[1::2]))

    done = both(wanted)
    fallen = [(cell, names) for cell, (a, b) in zip(wanted, done) if (names := fell([a], [b]))]
    repeats = both([replace(cell, seed=cell.seed + NEXT_SEED * n) for cell, _ in fallen for n in range(1, REPEATS + 1)]) if fallen else []
    others = [row for row in log if row["what"] == "verdict" and row["before"] == first and row["after"] not in (first, second)]
    found = judged(done, look=len(ended) + 1, same=same, build=first, fallen=[(cell, names, repeats[n * REPEATS:(n + 1) * REPEATS]) for n, (cell, names) in enumerate(fallen)],
                   already=[loss for row in ended for loss in row["losses"]], others=[] if same else earlier(logged(path, rulers), first, second),
                   tried=(len({row["after"] for row in others}), len({row["after"] for row in others if row["losses"]})))
    note(path, {**ran, "what": "verdict", "seed": begun[0]["seed"], "says": found["says"], "losses": found["losses"]})
    return found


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
    seen = sum(values)
    return sum(one <= seen + 1e-12 for one in spread(values)) / 2 ** len(values)


def lost(values: list[float], alpha: float) -> bool:
    return len(values) >= FEWEST and mean(values) <= -SMALLEST and chance_of(values) <= alpha


def worst(values: list[float], alpha: float) -> float:
    low, high = 0.0, 2.0
    if chance_of([-(value + high) for value in values]) > alpha:
        return 1.0
    for _ in range(20):
        middle = (low + high) / 2
        if chance_of([-(value + middle) for value in values]) <= alpha:
            high = middle
        else:
            low = middle
    return max(SMALLEST, min(1.0, high))


def collapses(n: int) -> int:
    return round(1 / (1 - FALSE_ALARMS ** (1 / n)))


def judged(done: list[tuple[dict, dict]], look: int = 1, same: bool = False, build: str = "the first build", fallen: list = (), already: list = (), others: list = (), tried: tuple = (0, 0)) -> dict:
    whole, alpha, rows = [(a, b) for a, b in done if "broke" not in a and "broke" not in b], 2 * FALSE_ALARMS / 3 ** look / len(MEASURES), []
    for name in MEASURES:
        seen = [(a["measures"][name], b["measures"][name]) for a, b in whole]
        both = [(a, b) for a, b in seen if a is not None and b is not None]
        apart, gone = [after - before for before, after in both], [float(b is not None) - float(a is not None) for a, b in seen]
        rows.append({"measure": name, "n": len(both), "before": mean([a for a, _ in both]), "after": mean([b for _, b in both]),
                     "lost": lost(apart, alpha), "gained": lost([-one for one in apart], alpha), "gone": -round(sum(gone)), "vanished": lost(gone, alpha),
                     "unseen": worst(apart, alpha) if len(apart) >= FEWEST else None, "worst": min(apart, default=None)})
    broke = [[f"{side}, {one['cell']}: {one['broke']}" for one in lessons if "broke" in one] for side, lessons in zip(("before", "after"), zip(*done))]
    again = [(cell, names & fell([a for a, _ in repeats], [b for _, b in repeats])) for cell, names, repeats in fallen]
    losses = [f"{row['measure']} {percent(row['before'])} → {percent(row['after'])}" for row in rows if row["lost"]] + [f"nothing left to measure for {row['measure']} in {row['gone']} more lessons" for row in rows if row["vanished"]]
    losses += [f"{len(broke[1])} of its lessons could not be finished, against {len(broke[0])}"] if lost([float("broke" in a) - float("broke" in b) for a, b in done], alpha) else []
    losses += [f"it collapses on {cell.course} with {cell.tutor}: {' and '.join(sorted(names))} fell by more than half, and did so again when the lesson was repeated" for cell, names in again if names]
    for other, them in others:
        losses += [f"against the earlier build {other}, {name} {percent(mean([a[name] for a, _ in them]))} → {percent(mean([b[name] for _, b in them]))} (or the tutor's model has changed since)"
                   for name in LEARNED if lost([b[name] - a[name] for a, b in them], AGAINST_EARLIER / len(LEARNED) / len(others))]
    missing = [cell.name for cell, _, repeats in fallen if any("broke" in one for pair in repeats for one in pair)]
    return {"rows": rows, "lessons": len(whole), "broke": broke, "same": same, "losses": losses, "words": [mean([one[side]["words"] for one in whole]) for side in (0, 1)],
            "seconds": [mean([one[side]["seconds"] for one in whole]) for side in (0, 1)], "once": [cell.name for cell, names in again if not names and cell.name not in missing],
            "says": verdict(rows, whole, broke, losses, [one for one in already if one not in losses], missing, build, len(others), tried)}


def verdict(rows: list[dict], whole: list, broke: list[list[str]], losses: list[str], already: list[str], missing: list[str], build: str, others: int, tried: tuple) -> str:
    if losses:
        return f"Found a loss: {'; '.join(losses)}."
    if already:
        return f"Found a loss, the last time these two were compared: {'; '.join(already)}. More lessons do not take it back: change the build."
    more = "Give the same command again: it adds new lessons to these."
    if broke[0] or broke[1] or missing:
        return f"No verdict: {len(broke[1])} of its lessons could not be finished, {len(broke[0])} of the others', and {len(missing)} that had to be repeated. Find out why, then give the same command again."
    finished = {(b["course"], b["tutor"], b["mind"]) for _, b in whole}
    left = [f"{cell.course} with {cell.tutor}" for cell in cells(0) if (cell.course, cell.tutor, cell.mind) not in finished]
    if left:
        return f"No verdict: no loss showed, but these were left out: {', '.join(dict.fromkeys(left))}. A change is cleared only on every course and every tutor."
    lines = [f"No loss found in {len(whole)} pairs of lessons on {', '.join(sorted({one[0] for one in finished}))}, taught by {' and '.join(sorted({one[1] for one in finished}))}, against build {build}"
             + (f" and {others} earlier one{'s' * (others > 1)}." if others else "."),
             " ".join(f"{row['measure'].capitalize()}: an average loss of up to {percent(row['unseen'])} could have gone unseen." for row in rows if row["unseen"] is not None)]
    unmeasured = [row["measure"] for row in rows if row["unseen"] is None]
    lines += [f"Not measured: {', '.join(unmeasured)}."] if unmeasured else []
    lines += [f"So could a collapse in up to 1 lesson in {collapses(len(whole))}. {more}"]
    lines += [f"{tried[0]} other build{'s were' if tried[0] > 1 else ' was'} tried against this same one, and {tried[1]} of them showed a loss: when many are tried, a bad one gets through sooner or later."] if tried[0] else []
    return " ".join([*lines, CANNOT])


def shown(found: dict) -> str:
    rows = [[row["measure"], row["n"], percent(row["before"]), percent(row["after"]), "LOST" if row["lost"] or row["vanished"] else "gained" if row["gained"] else "", percent(row["unseen"]), "" if row["worst"] is None else f"{100 * row['worst']:+.0f}", MEASURES[row["measure"]]] for row in found["rows"]]
    lines = [found["says"], "", table(["measure", "pairs", "before", "after", "", "average loss not ruled out", "worst pair", "what it is"], rows), "",
             f"Words to read in a reply: {found['words'][0] or 0:.0f} before, {found['words'][1] or 0:.0f} after. Seconds to a reply: {found['seconds'][0] or 0:.0f} before, {found['seconds'][1] or 0:.0f} after. These are shown, not judged."]
    lines += [f"Fell by more than half once, and not when it was repeated: {', '.join(found['once'])}."] if found["once"] else []
    lines += ["Both sides are the same build, so any loss here is a false alarm."] if found["same"] else []
    return "\n".join(lines + [f"Broke: {one}" for side in found["broke"] for one in side])
