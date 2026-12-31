from __future__ import annotations

import json
import re
import shutil
import sqlite3
import uuid
from contextlib import closing
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

from common import change_map, in_tables

DAY_TURNS_AT = timedelta(hours=4)
ISO_DAY = re.compile(r"\b20\d\d-\d\d-\d\d\b")
NAMED_DAY = re.compile(r"\b(?:(Mon|Tue|Wed|Thu|Fri|Sat|Sun)([a-z]*)(,? ))?(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)"
                       r"((?<=Jan)uary|(?<=Feb)ruary|(?<=Mar)ch|(?<=Apr)il|(?<=Jun)e|(?<=Jul)y|(?<=Aug)ust|(?<=Sep)t(?:ember)?|(?<=Oct)ober|(?<=Nov)ember|(?<=Dec)ember|) (\d{1,2})\b")
DATED_TEXT = {"targets": ("at", "words", "sessions"), "blocks": ("title", "opens_with", "note", "done"), "earlier": ("was",),
              "rolled": ("from_block", "closed"), "left_out": ("from_block",)}


def study_day(moment: datetime) -> date:
    return (moment - DAY_TURNS_AT).date()


def mover(at: datetime, now: datetime):
    days = (study_day(now) - study_day(at)).days
    opened = datetime.combine(study_day(at), datetime.min.time(), at.tzinfo) + DAY_TURNS_AT
    opens = datetime.combine(study_day(now), datetime.min.time(), now.tzinfo) + DAY_TURNS_AT
    room = min(1.0, max(0.0, (now - opens) / max(at - opened, timedelta(seconds=1))))

    def moved(ms):
        then = datetime.fromtimestamp(ms / 1000, at.tzinfo)
        moment = then + timedelta(days=days) if study_day(then) < study_day(at) else now - (at - then) * room
        return int(moment.timestamp() * 1000)

    def day(text):
        return (date.fromisoformat(text) + timedelta(days=days)).isoformat()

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


def dated(value, moved, words):
    if isinstance(value, list):
        return [dated(part, moved, words) for part in value]
    if not isinstance(value, dict):
        return value
    out = {}
    for key, part in value.items():
        if key == "planned":
            part = {task: moved(at) for task, at in part.items()}
        elif key.endswith("_ms") and part is not None:
            part = moved(part)
        elif key in DATED_TEXT and isinstance(part, list):
            part = [{**dated(row, moved, words), **{name: words(row[name]) for name in DATED_TEXT[key] if name in row}} if isinstance(row, dict) else row for row in part]
        else:
            part = dated(part, moved, words)
        out[key] = part
    return out


def put(source: Path, to: Path, at: datetime, now: datetime):
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, to)
    moved, day, words = mover(at, now)
    if to.name == "map.sqlite" and not in_tables(to):
        change_map(to, lambda value: dated(value, moved, words))
    else:
        put_tables(to, moved, day, words)
    to.chmod(0o600)


def put_tables(to: Path, moved, day, words):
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
        if to.name == "record.sqlite":
            db.execute("DELETE FROM meta WHERE key = 'workspace_id'")
        for _, sql in triggers:
            db.execute(sql)


class Chat:
    def __init__(self, conversation: str, folder: Path, model: str = "claude-opus-5-6"):
        self.conversation, self.folder, self.model = conversation, folder, model
        self.rows: list[dict] = []
        self.started = datetime.now(timezone.utc)

    def add(self, row: dict):
        stamp = self.started + timedelta(milliseconds=len(self.rows))
        self.rows.append({"parentUuid": self.rows[-1]["uuid"] if self.rows else None, "isSidechain": False, **row, "uuid": str(uuid.uuid4()),
                          "timestamp": stamp.isoformat(timespec="milliseconds").replace("+00:00", "Z"), "userType": "external",
                          "entrypoint": "sdk-cli", "cwd": str(self.folder), "sessionId": self.conversation, "version": "2.1.326", "gitBranch": "HEAD"})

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

    def save(self, home: Path):
        path = home / ".claude" / "projects" / re.sub(r"[^A-Za-z0-9]", "-", str(self.folder)) / f"{self.conversation}.jsonl"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in self.rows), encoding="utf-8")
