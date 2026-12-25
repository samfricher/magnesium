from __future__ import annotations

import json
import re
import shutil
import sqlite3
import uuid
from contextlib import closing
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

DAY_TURNS_AT = timedelta(hours=4)
ISO_DAY = re.compile(r"\b20\d\d-\d\d-\d\d\b")
NAMED_DAY = re.compile(r"\b(?:(Mon|Tue|Wed|Thu|Fri|Sat|Sun)([a-z]*)(,? ))?(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)([a-z]*) (\d{1,2})\b")
NEWER_TABLES = {"rolled": "target, task, from_block, closed, at_ms", "left_out": "target, item, what, from_block, at_ms", "takes": "task, minutes"}
COLUMNS_SOME_BUILDS_READ = {"targets": "forecast ANY", "files": "anchor_kind ANY", "study_rules": "rule_no DEFAULT 0", "rolled": "at_ms DEFAULT 0", "left_out": "at_ms DEFAULT 0"}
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


def complete(map_file: Path):
    with closing(sqlite3.connect(map_file)) as db, db:
        for table, columns in NEWER_TABLES.items():
            db.execute(f"CREATE TABLE IF NOT EXISTS {table}({columns})")
        for table, column in COLUMNS_SOME_BUILDS_READ.items():
            present = {name for _, name, *_ in db.execute(f"PRAGMA table_info({table})")}
            if present and column.split()[0] not in present:
                db.execute(f"ALTER TABLE {table} ADD COLUMN {column}")


def put(source: Path, to: Path, at: datetime, now: datetime):
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, to)
    if to.name == "map.sqlite":
        complete(to)
    moved, day, words = mover(at, now)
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
                    db.execute(f'UPDATE "{table}" SET "{column}" = {how}("{column}") WHERE "{column}" IS NOT NULL')
        if any(column == "key" for _, column, *_ in db.execute("PRAGMA table_info(meta)")):
            db.execute("DELETE FROM meta WHERE key IN ('projection_mark', 'workspace_id')")
        for _, sql in triggers:
            db.execute(sql)
    to.chmod(0o600)


def change(database: Path, sql: str, params: tuple = ()):
    with closing(sqlite3.connect(database)) as db, db:
        db.execute(sql, params)


class Chat:
    def __init__(self, conversation: str, folder: Path, model: str = "claude-opus-5-6"):
        self.conversation, self.folder, self.model = conversation, folder, model
        self.rows: list[dict] = []
        self.started = datetime.now(timezone.utc)

    def add(self, row: dict) -> str:
        key = str(uuid.uuid4())
        stamp = self.started + timedelta(milliseconds=len(self.rows))
        self.rows.append({"parentUuid": self.rows[-1]["uuid"] if self.rows else None, "isSidechain": False, **row, "uuid": key,
                          "timestamp": stamp.isoformat(timespec="milliseconds").replace("+00:00", "Z"), "userType": "external",
                          "entrypoint": "sdk-cli", "cwd": str(self.folder), "sessionId": self.conversation, "version": "2.1.326", "gitBranch": "HEAD"})
        return key

    def context(self, event: str, text: str):
        if text:
            self.add({"type": "attachment", "attachment": {"type": "hook_additional_context", "content": [text], "hookName": event,
                                                           "toolUseID": f"hook-{uuid.uuid4()}", "hookEvent": event}})

    def learner(self, text: str, skill: str):
        command, _, words = text.partition(" ")
        if not command.startswith("/magnesium:"):
            self.add({"type": "user", "message": {"role": "user", "content": text}})
            return
        self.add({"type": "user", "message": {"role": "user", "content": f"<command-message>{command[1:]}</command-message>\n"
                                              f"<command-name>{command}</command-name>\n<command-args>{words}</command-args>"}})
        self.add({"type": "user", "isMeta": True, "message": {"role": "user", "content": [{"type": "text", "text": f"{skill}\n\n\nARGUMENTS: {words}"}]}})

    def says(self, content: list[dict], stop: str):
        self.add({"type": "assistant", "message": {"id": f"msg_{uuid.uuid4().hex[:24]}", "type": "message", "role": "assistant", "model": self.model,
                                                   "content": content, "stop_reason": stop, "stop_sequence": None,
                                                   "usage": {"input_tokens": 0, "output_tokens": 0}}})

    def call(self, tool: str, request: dict, result: str):
        key = f"toolu_{uuid.uuid4().hex[:24]}"
        self.says([{"type": "tool_use", "id": key, "name": tool, "input": request}], "tool_use")
        self.add({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": key,
                                                                           "content": [{"type": "text", "text": result}]}]}})

    def tutor(self, text: str):
        self.says([{"type": "text", "text": text}], "end_turn")

    def save(self, home: Path) -> Path:
        path = home / ".claude" / "projects" / re.sub(r"[^A-Za-z0-9]", "-", str(self.folder)) / f"{self.conversation}.jsonl"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in self.rows), encoding="utf-8")
        return path
