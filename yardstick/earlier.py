from __future__ import annotations

import re
import shutil
import sqlite3
from contextlib import closing
from datetime import date, datetime, timedelta
from pathlib import Path

DAY_TURNS_AT = timedelta(hours=4)
ISO_DAY = re.compile(r"\b20\d\d-\d\d-\d\d\b")
NAMED_DAY = re.compile(r"\b(?:(Mon|Tue|Wed|Thu|Fri|Sat|Sun)([a-z]*)(,? ))?(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)([a-z]*) (\d{1,2})\b")
DATED_TEXT = {"targets": ("at", "words", "sessions"), "blocks": ("title", "opens_with", "note", "done")}


def study_day(moment: datetime) -> date:
    return (moment - DAY_TURNS_AT).date()


def mover(at: datetime, now: datetime):
    days = (study_day(now) - study_day(at)).days
    opened = datetime.combine(study_day(at), datetime.min.time(), at.tzinfo) + DAY_TURNS_AT
    opens = datetime.combine(study_day(now), datetime.min.time(), now.tzinfo) + DAY_TURNS_AT
    room = min(1.0, max(0.0, (now - opens) / max(at - opened, timedelta(seconds=1))))

    def moved(ms):
        if ms is None:
            return None
        then = datetime.fromtimestamp(ms / 1000, at.tzinfo)
        moment = then + timedelta(days=days) if study_day(then) < study_day(at) else now - (at - then) * room
        return int(moment.timestamp() * 1000)

    def day(text):
        return None if text is None else (date.fromisoformat(text) + timedelta(days=days)).isoformat()

    def words(value):
        if isinstance(value, dict):
            return {words(key): words(part) for key, part in value.items()}
        if isinstance(value, list):
            return [words(part) for part in value]
        if not isinstance(value, str):
            return value
        return NAMED_DAY.sub(lambda m: named(m, at.year, days), ISO_DAY.sub(lambda m: day(m.group(0)), value))

    return moved, day, words


def named(found: re.Match, year: int, days: int) -> str:
    weekday, rest, gap, month, ending, number = found.groups()
    try:
        moved = datetime.strptime(f"{month} {number} {year}", "%b %d %Y") + timedelta(days=days)
    except ValueError:
        return found.group(0)
    said = f"{moved.strftime('%B' if ending else '%b')} {moved.day}"
    return f"{moved.strftime('%A' if rest else '%a')}{gap}{said}" if weekday else said


def put(source: Path, to: Path, at: datetime, now: datetime) -> int:
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, to)
    moved, day, words = mover(at, now)
    rows = 0
    with closing(sqlite3.connect(to)) as db, db:
        triggers = db.execute("SELECT name, sql FROM sqlite_master WHERE type = 'trigger'").fetchall()
        for name, _ in triggers:
            db.execute(f'DROP TRIGGER "{name}"')
        db.create_function("moved", 1, moved)
        db.create_function("day", 1, day)
        db.create_function("words", 1, words)
        for (table,) in db.execute("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").fetchall():
            for _, column, *_ in db.execute(f'PRAGMA table_info("{table}")').fetchall():
                how = "moved" if column.endswith("_ms") else "day" if column == "day" else "words" if column in DATED_TEXT.get(table, ()) else None
                if how:
                    rows += db.execute(f'UPDATE "{table}" SET "{column}" = {how}("{column}") WHERE "{column}" IS NOT NULL').rowcount
        if any(column == "key" for _, column, *_ in db.execute("PRAGMA table_info(meta)")):
            db.execute("DELETE FROM meta WHERE key = 'projection_mark'")
        for _, sql in triggers:
            db.execute(sql)
    to.chmod(0o600)
    return rows
