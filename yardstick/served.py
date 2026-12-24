from __future__ import annotations

import hashlib
import tempfile
from datetime import datetime, timedelta
from pathlib import Path
from types import SimpleNamespace

from common import opened
from course_world import LEAVES, World, items_in

START = datetime.fromisoformat("2027-02-01T09:00:00-05:00").astimezone()
LONGEST, READING_DAYS, CHECK, AT_ONCE = 120, 14, 6.0, 6
MISSES, MISSES_AGAIN, REPAIR = 0.35, 0.6, 4 / 3


def target_in(map_file: Path) -> str:
    with opened(map_file) as db:
        return db.execute("SELECT t.slug FROM targets t LEFT JOIN blocks b ON b.target = t.slug GROUP BY t.slug ORDER BY count(b.n) DESC LIMIT 1").fetchone()[0]


def sittings(minutes: float, days: int) -> list[tuple[int, float]]:
    count = min(days, max(1, round(minutes / 90)))
    length = min(LONGEST, minutes / count)
    count = max(count, -(-int(minutes) // int(length)))
    return [(n * days // count, length) for n in range(count)]


def missed(ref: str, tries: int, share: float) -> bool:
    draw = int(hashlib.sha256(f"{ref} {tries}".encode()).hexdigest(), 16) % 1000 / 1000
    return draw < share * (MISSES_AGAIN if tries else 1)


def picked(plan: dict, here: set[str], done: set[str], asks_of) -> tuple[list[tuple[str, list[str]]], str] | None:
    for entry in plan["sitting"]["queue"]:
        if entry["item"] in here:
            continue
        if entry["paper"]:
            left = [ref for ref in entry["paper"] if ref not in done]
            if left:
                return [(ref, asks_of(ref, [])) for ref in left], "paper"
            continue
        if entry["why"] == "new":
            return [(entry["item"], asks_of(entry["item"], entry["carries"]))], "new"
        form = plan["sitting"]["asked_as"].get(entry["item"], entry["item"])
        return [(entry.get("asked_in") or form, list(dict.fromkeys([entry["item"], form])))], "check"
    return None


def reached(map_file: Path, binary: Path, minutes: float, days: int | None, takes: dict[str, float], usual: float, misses: float = 0.0) -> set[str]:
    slug, span = target_in(map_file), max(1, days or READING_DAYS)
    course = SimpleNamespace(target=slug, as_of=START, map=Path(map_file), record=Path("/nowhere"), materials=None)
    items, done, tries = items_in(map_file), set(), {}

    def asks_of(ref: str, carries: list[str]) -> list[str]:
        used = [u for u in (items.get(ref) or {"uses": []})["uses"] if u in items]
        return list(dict.fromkeys([*carries, *([u for u in used if items[u]["kind"] in LEAVES] or used or [ref])]))[:max(AT_ONCE, len(carries))]

    with tempfile.TemporaryDirectory(prefix="yardstick-served-") as root:
        world = World(course, Path(root) / "study", binary).begin(START, START + timedelta(days=span) if days else None)
        for n, (day, length) in enumerate(sittings(minutes, span)):
            begins = START + timedelta(days=day, minutes=5)
            world.conversation = f"sitting-{n}"
            world.set(max(begins, world.at + timedelta(minutes=30) if n else begins))
            world.says("/magnesium:learn let's go")
            world.turn({"message": "talk", "target": slug})
            here, ends = set(), world.at + timedelta(minutes=length)
            while world.at < ends:
                chosen = picked(world.schedule(), here, done, asks_of)
                if chosen is None:
                    break
                asked, why = chosen
                every = list(dict.fromkeys(item for _, asks in asked for item in asks))
                here.update([*(ref for ref, _ in asked), *every])
                posed = "new_setting" if why == "check" else "as_source"
                task = {"ref": asked[0][0] if len(asked) == 1 else "paper", "items": every, "posed": posed, "text": ", ".join(ref for ref, _ in asked)}
                if world.turn({"message": "talk", "reply": {"explained": [], "task": task}}).get("refused"):
                    continue
                answers = []
                for ref, asks in asked:
                    wrong = missed(ref, tries.get(ref, 0), misses)
                    tries[ref] = tries.get(ref, 0) + 1
                    if why != "check":
                        done.add(ref)
                    world.pass_minutes((CHECK if why == "check" else takes.get(ref, usual)) * (REPAIR if wrong else 1))
                    answers.append({"ref": ref, "items": [{"item": item, "mark": "wrong" if wrong else "right", "note": "simulated"} for item in asks], "help": "none",
                                    "confidence": "unsure" if wrong else "sure", "source": "closed", "posed": posed, "guess": False})
                world.says("my answer")
                world.turn({"message": "answer", "reply": {"explained": []}, "answers": answers})
            world.says("that's it for now")
            world.turn({"message": "talk", "end_sitting": True})
        if world.refused:
            raise RuntimeError(f"the engine refused {len(world.refused)} turns, first: {world.refused[0]['said'][:300]}")
    return done
