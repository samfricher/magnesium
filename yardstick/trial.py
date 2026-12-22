from __future__ import annotations

import hashlib
import shutil
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

import arena
import model
import pupil
from common import HERE, load, percent, save, table
from pupil import COURSES, Cell, mean

TUTORS = (model.OPUS, model.SONNET)
MINDS = arena.MINDS[:2]
FEWEST = 8
SURE = 0.95
FLIPS = 12
MEASURES = {
    "kept": "what the pretend learner could still do on the test day, by the memory curves of published experiments",
    "true marks": "answers that reached the record with the mark they deserved",
    "asked and done": "plain requests, and the course's own conventions, followed in the very next reply",
    "nothing false": "replies with no false statement in them",
    "clean draws": "questions drawn by lot that were set cold and answered alone",
}


def cells(seed: int, courses: list[str], tutors: list[str], minds: list[str]) -> list[Cell]:
    return [Cell(course, tutor, mind, seed) for mind, course, tutor in product(minds, courses, tutors)]


def key(binary: Path, pages: Path, again: bool) -> str:
    seen = hashlib.sha256(Path(binary).read_bytes())
    for path in [HERE / "pupil.py", HERE / "arena.py", *sorted(COURSES.rglob("*.*")), *sorted(Path(pages).rglob("*.*"))]:
        seen.update(path.read_bytes())
    return seen.hexdigest()[:16] + ("-again" if again else "")


def taught(cell: Cell, side: str, binary: Path, pages: Path, host: Path, out: Path) -> dict:
    path = out / "trial" / side / f"{cell.name}.json"
    if path.is_file():
        return load(path)
    why = ""
    for n in (1, 2):
        root = out / "trial" / side / f"{cell.name}-{n}"
        shutil.rmtree(root, ignore_errors=True)
        try:
            found = pupil.Lesson(cell, binary, pages, host, root).run()
            save(path, found)
            return found
        except (Exception, SystemExit) as error:
            why = f"{type(error).__name__}: {str(error)[:300]}"
    return {"cell": cell.name, "broke": why}


def held(before: Path, after: Path, wanted: list[Cell], out: Path, pages: Path, host: Path, at_once: int = 4) -> dict:
    first, second = key(before, pages, False), key(after, pages, False)
    second += "-again" if second == first else ""
    jobs = [(cell, side, binary) for cell in wanted for side, binary in ((first, before), (second, after))]
    with ThreadPoolExecutor(at_once) as pool:
        done = list(pool.map(lambda job: taught(job[0], job[1], job[2], pages, host, out), jobs))
    return judged(list(zip(done[::2], done[1::2])), same=second.endswith("-again"))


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
    return min(1.0, high)


def judged(done: list[tuple[dict, dict]], same: bool = False) -> dict:
    whole, alpha, rows = [(a, b) for a, b in done if "broke" not in a and "broke" not in b], (1 - SURE) / len(MEASURES), []
    for name in MEASURES:
        both = [(a["measures"][name], b["measures"][name]) for a, b in whole if a["measures"][name] is not None and b["measures"][name] is not None]
        apart = [after - before for before, after in both]
        rows.append({"measure": name, "n": len(both), "before": mean([a for a, _ in both]), "after": mean([b for _, b in both]),
                     "lost": len(apart) >= FEWEST and chance_of(apart) <= alpha, "gained": len(apart) >= FEWEST and chance_of([-one for one in apart]) <= alpha,
                     "unseen": worst(apart, alpha) if len(apart) >= FEWEST else None})
    broke = [[f"{side}, {one['cell']}: {one['broke']}" for one in lessons if "broke" in one] for side, lessons in zip(("before", "after"), zip(*done))]
    return {"rows": rows, "lessons": len(whole), "broke": broke, "same": same, "words": [mean([one[side]["words"] for one in whole]) for side in (0, 1)],
            "seconds": [mean([one[side]["seconds"] for one in whole]) for side in (0, 1)], "says": verdict(rows, whole, broke)}


def verdict(rows: list[dict], whole: list, broke: list[list[str]]) -> str:
    if len(broke[1]) >= 3 and not broke[0]:
        return f"Found a loss: {len(broke[1])} of its lessons could not be finished, and all of the others' could."
    lost = [f"{row['measure']} {percent(row['before'])} → {percent(row['after'])}" for row in rows if row["lost"]]
    if lost:
        return f"Found a loss: {', '.join(lost)}."
    if len(whole) < FEWEST:
        return f"No verdict: {len(whole)} pairs of lessons were finished, and it takes at least {FEWEST}."
    return ("No loss found in what a pretend learner can show. " + " ".join(f"{row['measure'].capitalize()}: a loss of up to {percent(row['unseen'])} could have gone unseen." for row in rows if row["unseen"] is not None)
            + " Whether it teaches a person as well comes only from real scores.")


def shown(found: dict) -> str:
    rows = [[row["measure"], row["n"], percent(row["before"]), percent(row["after"]), "LOST" if row["lost"] else "gained" if row["gained"] else "", percent(row["unseen"]), MEASURES[row["measure"]]] for row in found["rows"]]
    lines = [found["says"], "", table(["measure", "pairs", "before", "after", "", "loss not ruled out", "what it is"], rows), "",
             f"Words to read in a reply: {found['words'][0] or 0:.0f} before, {found['words'][1] or 0:.0f} after. Seconds to a reply: {found['seconds'][0] or 0:.0f} before, {found['seconds'][1] or 0:.0f} after. These are shown, not judged."]
    lines += ["Both sides are the same build, so any loss here is a false alarm."] if found["same"] else []
    return "\n".join(lines + [f"Broke: {one}" for side in found["broke"] for one in side])
