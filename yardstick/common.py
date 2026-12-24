from __future__ import annotations

import json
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
RESULTS = Path(tempfile.gettempdir()) / "magnesium-yardstick"


def load(path: Path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def save(path: Path, value) -> Path:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return path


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
