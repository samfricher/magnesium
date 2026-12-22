from __future__ import annotations

import json
import math
import shutil
import sqlite3
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from datetime import date
from pathlib import Path

from common import percent, study_day
from record import Record, copied

AT_ONCE = 4


def as_of(record: Record, target: str, moment_ms: int, binary: Path) -> dict | None:
    root = Path(tempfile.mkdtemp(prefix="yardstick-replay-"))
    try:
        folder, home = root / "folder", root / "home"
        folder.mkdir()
        home.mkdir()
        (root / "ahead").write_text(str(int(moment_ms - time.time() * 1000)))
        env = {"HOME": str(home), "PATH": "/usr/bin:/bin", "TMPDIR": str(root), "MAGNESIUM_TEST_AHEAD": str(root / "ahead"),
               "MAGNESIUM_SESSION": "on", "CLAUDE_CODE_SESSION_ID": "replay"}

        def run(*words: str) -> subprocess.CompletedProcess:
            return subprocess.run([str(Path(binary).resolve()), *words], cwd=folder, env=env, capture_output=True, text=True, timeout=300)

        run("init", "--json")
        for name in ("record.sqlite", "map.sqlite"):
            copied(record.folder / ".magnesium" / name, folder / ".magnesium")
        with closing(sqlite3.connect(folder / ".magnesium/record.sqlite")) as db, db:
            db.execute("DELETE FROM meta WHERE key = 'workspace_id'")
        out = run("schedule", "--json", "--target", target)
        return json.loads(out.stdout) if out.returncode == 0 else None
    finally:
        shutil.rmtree(root, ignore_errors=True)


def later_day_answers(record: Record) -> list[dict]:
    met: dict[str, date] = {}
    rows = [(t["at_ms"], t["item"], None) for t in record.touches] + [(a["at_ms"], item, (a, mark)) for a in record.answers for item, mark in a["marks"].items()]
    found, first = [], set()
    for at, item, answered in sorted(rows, key=lambda row: (row[0], row[2] is None)):
        day = study_day(at)
        if answered and met.get(item, day) < day and (item, day) not in first:
            answer, mark = answered
            if answer["help"] == "none" and answer["source"] not in ("open", "peeked") and mark in ("right", "partly", "wrong", "blank"):
                found.append({"item": item, "day": day, "at_ms": at, "right": mark == "right" and not answer["guess"]})
        first.add((item, day))
        met.setdefault(item, day)
    return found


def claims(record: Record, binary: Path) -> list[dict]:
    answers = later_day_answers(record)
    opens = {day: min(a["at_ms"] for a in record.answers if study_day(a["at_ms"]) == day) - 60_000 for day in {a["day"] for a in answers}}
    with ThreadPoolExecutor(AT_ONCE) as pool:
        plans = dict(zip(opens, pool.map(lambda day: as_of(record, record.next_target(day), opens[day], binary), opens)))
    said = {day: {row["item"]: (row.get("forecast") or {}).get("recall_today") for row in (plan or {}).get("items", [])} for day, plan in plans.items()}
    rows, seen = [], []
    for answer in answers:
        claim = said[answer["day"]].get(answer["item"])
        running = (sum(seen) + 1) / (len(seen) + 2)
        if claim is not None:
            rows.append({**answer, "day": answer["day"].isoformat(), "said": claim, "running": running})
        seen.append(answer["right"])
    return rows


def loss(chance: float, right: bool) -> float:
    chance = min(max(chance, 0.01), 0.99)
    return -math.log(chance if right else 1 - chance)


def reading(rows: list[dict]) -> dict:
    n = len(rows)
    if not n:
        return {"n": 0}
    said, was = sum(r["said"] for r in rows) / n, sum(r["right"] for r in rows) / n
    gains = [loss(r["running"], r["right"]) - loss(r["said"], r["right"]) for r in rows]
    mean = sum(gains) / n
    spread = math.sqrt(sum((g - mean) ** 2 for g in gains) / max(1, n - 1) / n)
    return {"n": n, "said": said, "was": was, "loss": sum(loss(r["said"], r["right"]) for r in rows) / n,
            "running_loss": sum(loss(r["running"], r["right"]) for r in rows) / n, "gain": mean, "gain_error": spread}


def shown(found: dict) -> str:
    if not found["n"]:
        return "No answer given on a later day than the first meeting, so there is no claim to check."
    better = found["gain"] - 2 * found["gain_error"] > 0
    worse = found["gain"] + 2 * found["gain_error"] < 0
    return "\n".join([
        f"On {found['n']} real answers, unaided, on a day after the idea was first met:",
        f"  the scheduler said {percent(found['said'])} would be right; {percent(found['was'])} were.",
        f"  its miss per answer is {found['loss']:.3f}, against {found['running_loss']:.3f} for guessing the share right so far (lower is better).",
        "  It knows more than that guess." if better else "  It is worse than that guess." if worse else "  That is not enough to say it knows more than that guess."])
