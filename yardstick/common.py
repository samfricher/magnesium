from __future__ import annotations

import itertools
import json
import random
import sqlite3
import subprocess
import tempfile
from contextlib import closing
from datetime import datetime
from pathlib import Path

import old_map

HERE = Path(__file__).resolve().parent
REPO = HERE.parent


def main_checkout() -> Path:
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=REPO, capture_output=True, text=True)
    return Path(out.stdout.strip()).parent if out.returncode == 0 else REPO


PRIVATE = main_checkout() / ".context" / "yardstick"
EXACT, DRAWS = 14, 20_000
CHECKS = ("again", "due")
RESULTS = Path(tempfile.gettempdir()) / "magnesium-yardstick"


def load(path: Path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def save(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def json_lines(path: Path) -> list[dict]:
    found = []
    for line in Path(path).read_text(encoding="utf-8", errors="replace").split("\n"):
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict):
            found.append(value)
    return found


def luck(gaps: list[float]) -> float:
    whole = abs(sum(gaps)) - 1e-9
    if len(gaps) <= EXACT:
        signs = list(itertools.product((1, -1), repeat=len(gaps)))
    else:
        dice = random.Random(1)
        signs = [[dice.choice((1, -1)) for _ in gaps] for _ in range(DRAWS)]
    return sum(abs(sum(gap * sign for gap, sign in zip(gaps, row))) >= whole for row in signs) / len(signs)


def opened(path: Path):
    return closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True))


def course_map(path: Path) -> dict:
    with opened(path) as db:
        return old_map.document(db) if old_map.has_tables(db) else json.loads(db.execute("SELECT document FROM map").fetchone()[0])


def in_tables(path: Path) -> bool:
    with opened(path) as db:
        return old_map.has_tables(db)


def fit_map(path: Path, binary: Path):
    wants_tables = b"facts_now" in Path(binary).read_bytes()
    if not in_tables(path):
        if wants_tables:
            raise SystemExit(f"{binary} is too old to read this course's map. Use a course saved by a version as old as it.")
    elif wants_tables:
        with closing(sqlite3.connect(path)) as db, db:
            old_map.complete(db)
    else:
        map_file(path, course_map(path))


def map_file(path: Path, value: dict):
    Path(path).unlink(missing_ok=True)
    with closing(sqlite3.connect(path)) as db, db:
        db.execute("CREATE TABLE map(document TEXT NOT NULL)")
        db.execute("CREATE TABLE pages(path TEXT PRIMARY KEY, sha256 TEXT NOT NULL)")
        db.execute("INSERT INTO map VALUES (?)", (json.dumps({"files": [], "items": [], "uses": {}, "targets": [], **value}),))


def change_map(path: Path, change):
    with closing(sqlite3.connect(path)) as db, db:
        value = json.loads(db.execute("SELECT document FROM map").fetchone()[0])
        db.execute("UPDATE map SET document = ?", (json.dumps(change(value), ensure_ascii=False),))


def copied(source: Path, to: Path):
    if source.is_file():
        Path(to).unlink(missing_ok=True)
        with opened(source) as old, closing(sqlite3.connect(to)) as new:
            old.backup(new)


def now_local() -> datetime:
    return datetime.now().astimezone()


def table(headers: list[str], rows: list[list]) -> str:
    cells = [[str(h) for h in headers]] + [["" if c is None else str(c) for c in row] for row in rows]
    size = [max(len(row[i]) for row in cells) for i in range(len(headers))]
    lines = ["  ".join(cell.ljust(size[i]) for i, cell in enumerate(row)).rstrip() for row in cells]
    return "\n".join([lines[0], "  ".join("-" * width for width in size), *lines[1:]])
