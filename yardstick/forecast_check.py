#!/usr/bin/env python3
from __future__ import annotations

import argparse
import itertools
import json
import math
import random
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from datetime import datetime
from pathlib import Path

from common import RESULTS, save, table
from earlier import complete, study_day

STORE = ("record.sqlite", "record.sqlite-wal", "map.sqlite", "map.sqlite-wal", "config.toml")
MARKS = ("right", "partly", "wrong", "blank")
CLEAR, EXACT, DRAWS = 0.1, 14, 20_000


def copied(folder: Path, into: Path) -> Path:
    store = into / "folder" / ".magnesium"
    store.mkdir(parents=True)
    for name in STORE:
        if (folder / ".magnesium" / name).is_file():
            shutil.copyfile(folder / ".magnesium" / name, store / name)
    if not (store / "record.sqlite").is_file():
        raise SystemExit(f"{folder} holds no Magnesium record")
    if (store / "map.sqlite").is_file():
        complete(store / "map.sqlite")
    return store


def later_day_answers(store: Path) -> list[dict]:
    with closing(sqlite3.connect(store / "record.sqlite")) as db:
        moves = dict(db.execute("SELECT item, moved_to FROM item_moves ORDER BY move_no")) if has(db, "item_moves") else {}
        struck = {n for n, off in dict(db.execute("SELECT answer_no, struck FROM answer_strikes ORDER BY strike_no")).items() if off} if has(db, "answer_strikes") else set()
        events = [(at, 1, day, item, None) for at, day, item in db.execute("SELECT t.at_ms, t.day, x.item FROM touches x JOIN turns t USING(turn_no)")]
        for number, at, day, item, mark, helped, source, guess in db.execute(
                "SELECT a.answer_no, a.at_ms, a.day, m.item, m.mark, a.help, m.source, a.guess FROM answers a JOIN marks m USING(answer_no)"):
            alone = number not in struck and helped == "none" and source not in ("open", "peeked") and mark in MARKS
            events.append((at, 0, day, item, mark == "right" and not guess if alone else None))
        old = dict(db.execute("SELECT answer, answered_ms FROM earlier_answers")) if has(db, "earlier_answers") else {}
    with closing(sqlite3.connect(store / "map.sqlite")) as db:
        placed = db.execute("SELECT DISTINCT answer, item FROM earlier_placements WHERE item IS NOT NULL").fetchall() if has(db, "earlier_placements") else []
    events += [(old[a], 1, study_day(datetime.fromtimestamp(old[a] / 1000).astimezone()).isoformat(), item, None) for a, item in placed if a in old]
    first_met, seen, found = {}, set(), []
    for at, _, day, item, right in sorted(events, key=lambda e: e[:2]):
        item = home(moves, item)
        if right is not None and first_met.get(item, day) < day and (item, day) not in seen:
            found.append({"item": item, "day": day, "at_ms": at, "right": right})
        seen.add((item, day))
        first_met.setdefault(item, day)
    return found


def has(db: sqlite3.Connection, name: str) -> bool:
    return bool(db.execute("SELECT 1 FROM sqlite_master WHERE name = ?", [name]).fetchone())


def home(moves: dict[str, str], item: str) -> str:
    seen = set()
    while item in moves and item not in seen:
        seen.add(item)
        item = moves[item]
    return item


def said_at(folder: Path, binary: Path, moment_ms: int) -> dict[str, float]:
    root = Path(tempfile.mkdtemp(prefix="magnesium-forecast-"))
    try:
        copied(folder, root)
        (root / "home").mkdir()
        (root / "ahead").write_text(str(int(moment_ms - time.time() * 1000)))
        env = {"HOME": str(root / "home"), "PATH": "/usr/bin:/bin", "TMPDIR": str(root), "MAGNESIUM_TEST_AHEAD": str(root / "ahead"), "MAGNESIUM_SESSION": "on", "CLAUDE_CODE_SESSION_ID": "forecast"}
        out = subprocess.run([str(Path(binary).resolve()), "schedule", "--json"], cwd=root / "folder", env=env, capture_output=True, text=True, timeout=300)
        if out.returncode:
            raise SystemExit(f"{binary} could not read {folder} as it stood: {(out.stderr or out.stdout).strip()[:400]}")
        return {row["item"]: row["forecast"]["recall_today"] for row in json.loads(out.stdout)["items"] if (row.get("forecast") or {}).get("recall_today") is not None}
    finally:
        shutil.rmtree(root, ignore_errors=True)


def replayed(folder: Path, binaries: dict[str, Path], parallel: int) -> list[dict]:
    with tempfile.TemporaryDirectory(prefix="magnesium-forecast-") as scratch:
        answers = later_day_answers(copied(folder, Path(scratch)))
    opens = {day: min(a["at_ms"] for a in answers if a["day"] == day) - 60_000 for day in sorted({a["day"] for a in answers})}
    jobs = [(side, day) for side in binaries for day in opens]
    with ThreadPoolExecutor(parallel) as pool:
        told = dict(zip(jobs, pool.map(lambda job: said_at(folder, binaries[job[0]], opens[job[1]]), jobs)))
    return [{**answer, "course": folder.name, **{side: told[(side, answer["day"])].get(answer["item"]) for side in binaries}} for answer in answers]


def loss(chance: float, right: bool) -> float:
    chance = min(max(chance, 0.01), 0.99)
    return -math.log(chance if right else 1 - chance)


def with_running_share(rows: list[dict]) -> list[dict]:
    seen, out = defaultdict(list), []
    for row in sorted(rows, key=lambda r: r["at_ms"]):
        before = [right for day, right in seen[row["course"]] if day < row["day"]]
        out.append({**row, "share": (sum(before) + 1) / (len(before) + 2)})
        seen[row["course"]].append((row["day"], row["right"]))
    return out


def odds(rows: list[dict], one: str, other: str) -> tuple[float, float]:
    days = defaultdict(float)
    for r in rows:
        days[(r["course"], r["day"])] += loss(r[one], r["right"]) - loss(r[other], r["right"])
    gaps = [g for g in days.values() if abs(g) > 1e-12]
    whole = abs(sum(gaps))
    if len(gaps) <= EXACT:
        signs = list(itertools.product((1, -1), repeat=len(gaps)))
    else:
        dice = random.Random(1)
        signs = [[dice.choice((1, -1)) for _ in gaps] for _ in range(DRAWS)]
    return sum(days.values()) / len(rows), sum(abs(sum(g * s for g, s in zip(gaps, row))) >= whole - 1e-9 for row in signs) / len(signs)


def verdict(rows: list[dict], one: str, other: str, names: dict[str, str]) -> str:
    gap, luck = odds(rows, one, other)
    word = "Not settled." if luck > CLEAR else f"{names[one][0].upper()}{names[one][1:]} is closer." if gap < 0 else f"{names[other][0].upper()}{names[other][1:]} is closer."
    return f"{names[one]} against {names[other]}: {gap:+.3f} a answer. Luck alone does this {100 * luck:.0f}% of the time. {word}".replace(" a answer", " an answer")


def text(rows: list[dict], sides: list[str]) -> str:
    fair = [r for r in rows if all(r[side] is not None for side in sides)]
    if not fair:
        return "No answer was given unaided on a later day than the first meeting, so there is nothing to check."
    names = {"new": "the new scheduler", "old": "the old scheduler", "share": "the share right so far"}
    right = sum(r["right"] for r in fair) / len(fair)
    days = len({(r["course"], r["day"]) for r in fair})
    body = [[names[side], f"{100 * sum(r[side] for r in fair) / len(fair):.0f}%", f"{sum(loss(r[side], r['right']) for r in fair) / len(fair):.3f}"] for side in [*sides, "share"]]
    out = [f"{len(fair)} real answers on {days} mornings, given unaided on a later day than the idea was first met. {100 * right:.0f}% were right.",
           "", table(["Who", "said would be right", "miss an answer"], body), "", "A lower miss is better. The share right so far is the guess to beat.", ""]
    silent = [r for r in rows if r not in fair]
    if silent:
        out += [f"{len(silent)} more such answers are left out, because a scheduler gave no forecast for the idea that morning. {100 * sum(r['right'] for r in silent) / len(silent):.0f}% of them were right.", ""]
    if "old" in sides:
        out.append(verdict(fair, "new", "old", names))
    out.append(verdict(fair, "new", "share", names))
    bands = [(low, [r for r in fair if low <= r["new"] < low + 0.25 or low == 0.75 and r["new"] >= 1]) for low in (0, 0.25, 0.5, 0.75)]
    out += ["", table(["When the new scheduler said", "answers", "right"], [[f"{100 * low:.0f} to {100 * low + 25:.0f}%", len(some), f"{100 * sum(r['right'] for r in some) / len(some):.0f}%" if some else "-"] for low, some in bands])]
    return "\n".join(out)


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="yardstick/forecast_check.py", description="Open real courses as they stood each morning and compare what the scheduler said would be remembered with what was.")
    p.add_argument("--course", type=Path, nargs="+", required=True, help="study folders with a record; they are copied and never written to")
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--against", type=Path, help="the scheduler to compare it with")
    p.add_argument("--parallel", type=int, default=4)
    p.add_argument("--out", type=Path, default=RESULTS / "forecast")
    args = p.parse_args(argv)
    binaries = {"new": args.binary, **({"old": args.against} if args.against else {})}
    rows = with_running_share([row for folder in args.course for row in replayed(folder.resolve(), binaries, args.parallel)])
    save(args.out / "forecast-check.json", rows)
    print(text(rows, list(binaries)))
    print(f"\nWritten to {args.out / 'forecast-check.json'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
