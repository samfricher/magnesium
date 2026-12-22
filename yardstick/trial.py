from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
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
RULERS = ("pupil.py", "arena.py", "model.py", "play.py", "course_world.py", "common.py", "marker.py", "lots.py", "record.py", "bars.py")
FALLS, REPEATS, NEXT_SEED = 0.5, 2, 1000
STEADY = ("kept", "lasts", "true marks", "nothing false")
CANNOT = ("It cannot judge how clear, how gripping or how well paced the teaching is, guided discovery, pictures, or anything past five short lessons. "
          "Whether it teaches a person as well comes only from real scores.")
MEASURES = {
    "kept": "what the pretend learner could still do on the test day, by the memory curves of published experiments",
    "lasts": "the same, a month after the test with no study in between",
    "true marks": "answers that reached the record with the mark they deserved",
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


def digest(paths: list[Path]) -> str:
    seen = hashlib.sha256()
    for path in paths:
        seen.update(path.read_bytes())
    return seen.hexdigest()[:16]


def key(binary: Path, pages: Path, host: Path) -> str:
    return digest([Path(binary), Path(host), *(HERE / name for name in RULERS), *sorted(COURSES.rglob("*.*")), *sorted(Path(pages).rglob("*.*"))])


def logged(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def note(path: Path, row: dict):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as log:
        log.write(json.dumps({"at": round(time.time()), **row}) + "\n")


def history(rows: list[dict], after: str, seed: int, rulers: str) -> dict:
    begun, ended = [row for row in rows if "says" not in row and not row["same"]], [row for row in rows if "says" in row and not row["same"]]
    kept = [row["kept"] for row in ended if row["rulers"] == rulers and row["kept"] is not None]
    return {"earlier": len(begun), "losses": sum(row["says"].startswith("Found a loss") for row in ended), "unfinished": len(begun) - len(ended),
            "seen": any(row["seed"] == seed and row["after"] != after for row in begun), "fresh": max([seed, *(row["seed"] for row in rows)]) + 1, "best": max(kept, default=None)}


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


def fell(before: dict, after: dict) -> list[str]:
    if "broke" in before or "broke" in after:
        return []
    return [name for name in STEADY if before["measures"][name] is not None and after["measures"][name] is not None and after["measures"][name] < FALLS * before["measures"][name]]


def held(before: Path, after: Path, wanted: list[Cell], out: Path, pages: Path, host: Path, at_once: int = 4) -> dict:
    first, second = key(before, pages, host), key(after, pages, host)
    same, path, rulers = first == second, log_path(), digest([HERE / name for name in RULERS])
    row = {"before": first, "after": second, "seed": wanted[0].seed, "same": same, "rulers": rulers, "courses": sorted({one.course for one in wanted}), "tutors": sorted({one.tutor for one in wanted})}
    log = history(logged(path), second, row["seed"], rulers)
    note(path, row)

    def both(some: list[Cell]) -> list[tuple[dict, dict]]:
        jobs = [(cell, side, binary) for cell in some for side, binary in ((first, before), (second + "-again" * same, after))]
        with ThreadPoolExecutor(at_once) as pool:
            done = list(pool.map(lambda job: taught(*job, pages, host, out), jobs))
        return list(zip(done[::2], done[1::2]))

    done = both(wanted)
    fallen = [cell for cell, pair in zip(wanted, done) if fell(*pair)]
    repeats = both([replace(cell, seed=cell.seed + NEXT_SEED * n) for cell in fallen for n in range(1, REPEATS + 1)]) if fallen else []
    found = judged(done, same, log, row, [(cell, repeats[n * REPEATS:(n + 1) * REPEATS]) for n, cell in enumerate(fallen)])
    note(path, {**row, "says": found["says"], "kept": found["rows"][0]["after"], "kept_before": found["rows"][0]["before"]})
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


def judged(done: list[tuple[dict, dict]], same: bool = False, log: dict | None = None, ran: dict | None = None, fallen: list = ()) -> dict:
    whole, alpha, rows = [(a, b) for a, b in done if "broke" not in a and "broke" not in b], (1 - SURE) / len(MEASURES), []
    for name in MEASURES:
        seen = [(a["measures"][name], b["measures"][name]) for a, b in whole]
        both = [(a, b) for a, b in seen if a is not None and b is not None]
        apart, gone = [after - before for before, after in both], [float(b is not None) - float(a is not None) for a, b in seen]
        rows.append({"measure": name, "n": len(both), "before": mean([a for a, _ in both]), "after": mean([b for _, b in both]),
                     "lost": len(apart) >= FEWEST and chance_of(apart) <= alpha, "gained": len(apart) >= FEWEST and chance_of([-one for one in apart]) <= alpha,
                     "gone": -round(sum(gone)), "vanished": len(gone) >= FEWEST and chance_of(gone) <= alpha,
                     "unseen": max(0.01, worst(apart, alpha)) if len(apart) >= FEWEST else None, "worst": min(apart, default=None)})
    broke = [[f"{side}, {one['cell']}: {one['broke']}" for one in lessons if "broke" in one] for side, lessons in zip(("before", "after"), zip(*done))]
    again = [(cell, names) for cell, repeats in fallen if (names := sorted({name for pair in repeats for name in fell(*pair)}))]
    log, ran = log or history([], "", 0, ""), ran or {"courses": courses(), "tutors": list(TUTORS), "before": "the first build", "seed": 0}
    breaks = [float("broke" in a) - float("broke" in b) for a, b in done]
    return {"rows": rows, "lessons": len(whole), "broke": broke, "same": same, "best": log["best"], "words": [mean([one[side]["words"] for one in whole]) for side in (0, 1)],
            "seconds": [mean([one[side]["seconds"] for one in whole]) for side in (0, 1)], "once": [cell.name for cell, _ in fallen if cell not in [one for one, _ in again]],
            "says": verdict(rows, whole, broke, chance_of(breaks) <= alpha, again, log, ran)}


def verdict(rows: list[dict], whole: list, broke: list[list[str]], breaks: bool, again: list, log: dict, ran: dict) -> str:
    losses = [f"{row['measure']} {percent(row['before'])} → {percent(row['after'])}" for row in rows if row["lost"]] + [f"nothing left to measure for {row['measure']} in {row['gone']} more lessons" for row in rows if row["vanished"]]
    losses += [f"{len(broke[1])} of its lessons could not be finished, against {len(broke[0])}"] if breaks else []
    losses += [f"it collapses on {cell.course} with {cell.tutor}: {' and '.join(names)} fell by more than half, and did so again when the lesson was repeated" for cell, names in again]
    if losses:
        return f"Found a loss: {'; '.join(losses)}."
    if len(whole) < FEWEST:
        return f"No verdict: {len(whole)} pairs of lessons were finished, and it takes at least {FEWEST}."
    if len(broke[1]) > len(broke[0]):
        return f"No verdict: {len(broke[1])} of its lessons could not be finished, and {len(broke[0])} of the others'. Find out why first."
    left = [one for one in (*courses(), *TUTORS) if one not in (*ran["courses"], *ran["tutors"])]
    if left:
        return f"No verdict: no loss showed, but {', '.join(left)} was left out. A change is cleared only on every course and every tutor."
    if log["seen"]:
        return f"No verdict: another build was already tried on these very lessons, so this one may have been fitted to them. Run it once more with --seed {log['fresh']}."
    lines = [f"No loss found on {', '.join(ran['courses'])}, taught by {' and '.join(ran['tutors'])}, seed {ran['seed']}, against build {ran['before']}. This is trial {log['earlier'] + 1} kept on this Mac; {log['losses']} of the earlier ones found a loss" + (f" and {log['unfinished']} never finished." if log["unfinished"] else ".")]
    lines += [" ".join(f"{row['measure'].capitalize()}: an average loss of up to {percent(row['unseen'])} could have gone unseen." for row in rows if row["unseen"] is not None)]
    unmeasured = [row["measure"] for row in rows if row["unseen"] is None]
    return " ".join(lines + ([f"Not measured: {', '.join(unmeasured)}."] if unmeasured else []) + ["A collapse in only a few kinds of lesson would probably be missed.", CANNOT])


def shown(found: dict) -> str:
    rows = [[row["measure"], row["n"], percent(row["before"]), percent(row["after"]), "LOST" if row["lost"] or row["vanished"] else "gained" if row["gained"] else "", percent(row["unseen"]), "" if row["worst"] is None else f"{100 * row['worst']:+.0f}", MEASURES[row["measure"]]] for row in found["rows"]]
    lines = [found["says"], "", table(["measure", "pairs", "before", "after", "", "average loss not ruled out", "worst pair", "what it is"], rows), "",
             f"Words to read in a reply: {found['words'][0] or 0:.0f} before, {found['words'][1] or 0:.0f} after. Seconds to a reply: {found['seconds'][0] or 0:.0f} before, {found['seconds'][1] or 0:.0f} after. These are shown, not judged."]
    lines += [f"The best build tried here with these rulers kept {percent(found['best'])}. Small losses add up over many changes, so compare with that one now and then."] if found["best"] is not None else []
    lines += [f"Fell by more than half once, and not when it was repeated: {', '.join(found['once'])}."] if found["once"] else []
    lines += ["Both sides are the same build, so any loss here is a false alarm."] if found["same"] else []
    return "\n".join(lines + [f"Broke: {one}" for side in found["broke"] for one in side])
