from __future__ import annotations

import json
import tempfile
from datetime import date, datetime, timedelta
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
HOUR = 3_600_000
DAY = 24 * HOUR
BEGINS = {"hour": 4}
CREDIT = {"right": 1.0, "partly": 0.5, "wrong": 0.0, "blank": 0.0}


def load(path: Path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def save(path: Path, value) -> Path:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return path


def default_out() -> Path:
    return Path(tempfile.gettempdir()) / "magnesium-yardstick"


def study_day(ms: int) -> date:
    return (datetime.fromtimestamp(ms / 1000) - timedelta(hours=BEGINS["hour"])).date()


def day_begins(day: date) -> int:
    return int((datetime(day.year, day.month, day.day) + timedelta(hours=BEGINS["hour"])).timestamp() * 1000)


def percent(value: float | None) -> str:
    return "?" if value is None else f"{100 * value:.0f}%"


def table(heads: list[str], rows: list[list]) -> str:
    cells = [heads, *[[str(c) for c in row] for row in rows]]
    wide = [max(len(row[n]) for row in cells) for n in range(len(heads))]
    lines = ["  ".join(c.ljust(w) for c, w in zip(row, wide)).rstrip() for row in cells]
    return "\n".join([lines[0], "  ".join("-" * w for w in wide), *lines[1:]])
