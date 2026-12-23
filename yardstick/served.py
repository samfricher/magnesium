from __future__ import annotations

import sqlite3
import tempfile
from contextlib import closing
from datetime import datetime, timedelta
from pathlib import Path
from types import SimpleNamespace

from course_world import LEAVES, World

START = datetime.fromisoformat("2027-02-01T09:00:00-05:00").astimezone()
LONGEST, READING_DAYS, CHECK, AT_ONCE = 120, 14, 6.0, 6


class Sitting(World):
    def move_test(self, moment: datetime | None):
        self.test_at = moment
        if moment:
            super().move_test(moment)


def target_in(map_file: Path) -> str:
    with closing(sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)) as db:
        return db.execute("SELECT t.slug FROM targets t LEFT JOIN blocks b ON b.target = t.slug GROUP BY t.slug ORDER BY count(b.n) DESC LIMIT 1").fetchone()[0]


def sittings(minutes: float, days: int) -> list[tuple[int, float]]:
    count = min(days, max(1, round(minutes / 90)))
    length = min(LONGEST, minutes / count)
    count = max(count, -(-int(minutes) // int(length)))
    return [(n * days // count, length) for n in range(count)]


def ideas_in(map_file: Path) -> dict[str, str]:
    with closing(sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)) as db:
        rows = db.execute("SELECT id, kind, parent FROM items WHERE kind IN ('idea', 'foundation', 'form')").fetchall()
    return {ref: parent if kind == "form" and parent else ref for ref, kind, parent in rows}


def horizon(days: int | None) -> int:
    return max(1, days) if days else 2 * READING_DAYS


def came_back(order: list[dict]) -> int:
    on: dict[str, set[int]] = {}
    for row in order:
        for idea in row["ideas"]:
            on.setdefault(idea, set()).add(row["sitting"])
    return round(100 * sum(len(days) > 1 for days in on.values()) / len(on)) if on else 0


def served(map_file: Path, binary: Path, minutes: float, days: int | None, takes: dict[str, float], usual: float) -> list[dict]:
    slug, span = target_in(map_file), max(1, days or READING_DAYS)
    course = SimpleNamespace(name=slug, target=slug, as_of=START, map=Path(map_file), record=Path("/nowhere"), materials=None)
    out, done, ideas = [], {}, ideas_in(map_file)
    with tempfile.TemporaryDirectory(prefix="yardstick-served-") as root:
        world = Sitting(course, Path(root) / "study", Path(binary), START, START + timedelta(days=span) if days else None)
        items = world.items()

        def asks_of(ref: str, carries: list[str]) -> list[str]:
            used = [u for u in (items.get(ref) or {"uses": []})["uses"] if u in items]
            return list(dict.fromkeys([*carries, *([u for u in used if items[u]["kind"] in LEAVES] or used or [ref])]))[:max(AT_ONCE, len(carries))]

        def picked(plan: dict, here: set[str]) -> tuple[list[tuple[str, list[str]]], str] | None:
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

        for n, (day, length) in enumerate(sittings(minutes, span)):
            begins = START + timedelta(days=day, minutes=5)
            world.conversation = f"sitting-{n}"
            world.set(max(begins, world.at + timedelta(minutes=30) if n else begins))
            world.says("/magnesium:learn let's go")
            world.turn({"message": "talk", "target": slug})
            here, ends = set(), world.at + timedelta(minutes=length)
            while world.at < ends:
                chosen = picked(world.schedule(), here)
                if chosen is None:
                    break
                asked, why = chosen
                every = list(dict.fromkeys(item for _, asks in asked for item in asks))
                here.update([*(ref for ref, _ in asked), *every])
                posed = "new_setting" if why == "check" else "as_source"
                set_it = world.turn({"message": "talk", "reply": {"explained": [], "task": {"ref": asked[0][0] if len(asked) == 1 else "paper", "items": every, "posed": posed, "text": ", ".join(ref for ref, _ in asked)}}})
                if set_it.get("refused"):
                    continue
                for ref, asks in asked:
                    took = CHECK if why == "check" else takes.get(ref, usual)
                    like = min((r for r, had in done.items() if had & set(asks)), key=lambda r: len(done[r]), default=None) if why == "check" else None
                    out.append({"ref": ref, "why": why, "minutes": took, "sitting": n, "day": day, "like": like, "ideas": sorted({ideas[item] for item in asks if item in ideas})})
                    if why != "check":
                        done[ref] = set(asks)
                    world.pass_minutes(took)
                world.says("my answer")
                world.turn({"message": "answer", "reply": {"explained": []}, "answers": [
                    {"ref": ref, "items": [{"item": item, "mark": "right", "note": "simulated"} for item in asks], "help": "none", "confidence": "sure", "source": "closed", "posed": posed, "guess": False}
                    for ref, asks in asked]})
            world.says("that's it for now")
            world.turn({"message": "talk", "end_sitting": True})
        if world.refused:
            raise RuntimeError(f"the engine refused {len(world.refused)} turns, first: {world.refused[0]['said'][:300]}")
    return out
