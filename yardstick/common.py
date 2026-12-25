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

HERE = Path(__file__).resolve().parent
REPO = HERE.parent


def main_checkout() -> Path:
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=REPO, capture_output=True, text=True)
    return Path(out.stdout.strip()).parent if out.returncode == 0 else REPO


PRIVATE = main_checkout() / ".context" / "yardstick"
EXACT, DRAWS = 14, 20_000
RESULTS = Path(tempfile.gettempdir()) / "magnesium-yardstick"


def load(path: Path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def save(path: Path, value) -> Path:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return path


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
