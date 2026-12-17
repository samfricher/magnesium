from __future__ import annotations

import json
import re
import sqlite3
import sys
from collections import Counter, defaultdict
from contextlib import closing
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

LOG_SCHEMA = """
CREATE TABLE lessons(chat TEXT PRIMARY KEY, goal TEXT NOT NULL, started TEXT NOT NULL);
CREATE TABLE turns(turn INTEGER PRIMARY KEY, event_id TEXT NOT NULL, chat TEXT NOT NULL, at TEXT NOT NULL,
                   speaker TEXT NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL);
CREATE VIRTUAL TABLE turns_fts USING fts5(text, content='turns', content_rowid='turn', tokenize='porter unicode61');
"""
FTS_SYNTAX = re.compile(r'["*()^:]|\b(?:AND|OR|NOT|NEAR)\b')
WORDS = re.compile(r"[\w']+", re.UNICODE)
ROWS_BACK = 200
CHARS_BACK = 40000
TURN_CHARS = 8000
HELP_ORDER = ["none", "hint", "step", "solution"]


def zone_of(name: str | None):
    return ZoneInfo(name) if name else datetime.now().astimezone().tzinfo


def stamp(ms: int | None, zone) -> str:
    if ms is None:
        return ""
    return datetime.fromtimestamp(ms / 1000, zone).strftime("%Y-%m-%d %H:%M:%S")


def read_only(path: Path) -> sqlite3.Connection:
    db = sqlite3.connect(f"file:{Path(path).resolve()}?mode=ro", uri=True)
    db.row_factory = sqlite3.Row
    return db


def tables(db: sqlite3.Connection) -> set[str]:
    return {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type IN ('table', 'view')")}


def chat_of(thread: str) -> str:
    return thread.rsplit(":", 1)[-1][:8]


def build_log(record: Path, dest: Path, zone_name: str | None = None) -> dict:
    zone = zone_of(zone_name)
    dest = Path(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    if dest.exists():
        dest.unlink()
    with closing(read_only(record)) as src, closing(sqlite3.connect(dest)) as out:
        out.executescript(LOG_SCHEMA)
        lessons = src.execute("SELECT thread, goal, opened_ms FROM earlier_lessons ORDER BY opened_ms").fetchall()
        out.executemany("INSERT OR IGNORE INTO lessons VALUES (?, ?, ?)", [(chat_of(r[0]), r[1], stamp(r[2], zone)) for r in lessons])
        rows = src.execute(
            "SELECT message_no, event_id, thread, coalesce(occurred_ms, captured_ms), speaker, kind, text "
            "FROM messages ORDER BY message_no").fetchall()
        out.executemany("INSERT INTO turns VALUES (?, ?, ?, ?, ?, ?, ?)",
                        [(r[0], r[1], chat_of(r[2]), stamp(r[3], zone), r[4], r[5], r[6]) for r in rows])
        out.execute("INSERT INTO turns_fts(turns_fts) VALUES ('rebuild')")
        out.commit()
        speakers = Counter(r[4] for r in rows)
    return {"turns": len(rows), "lessons": len(lessons), "by_speaker": dict(speakers),
            "first": stamp(min((r[3] for r in rows), default=None), zone), "last": stamp(max((r[3] for r in rows), default=None), zone)}


def match_query(query: str, every: bool = True) -> str:
    if FTS_SYNTAX.search(query):
        return query
    words = [w for w in WORDS.findall(query) if w]
    return (" AND " if every else " OR ").join(f'"{w}"' for w in words)


class Record:
    def __init__(self, path: Path):
        self.db = read_only(path)
        self.db.execute("PRAGMA query_only = ON")

    def close(self):
        self.db.close()

    def search(self, query: str, speaker: str | None = None, since: str | None = None, until: str | None = None,
               limit: int = 10) -> dict:
        limit = max(1, min(int(limit or 10), 50))
        found, matched = [], "every word"
        for every in (True, False):
            expression = match_query(query, every)
            if not expression:
                return {"error": "The query has no words to search for."}
            where, values = ["turns_fts MATCH ?"], [expression]
            if speaker:
                where.append("t.speaker = ?")
                values.append(speaker)
            if since:
                where.append("t.at >= ?")
                values.append(since)
            if until:
                where.append("t.at < ?")
                values.append(until)
            sql = ("SELECT t.turn, t.at, t.speaker, t.chat, snippet(turns_fts, 0, '[', ']', ' … ', 32) AS snippet "
                   "FROM turns_fts JOIN turns t ON t.turn = turns_fts.rowid WHERE " + " AND ".join(where) +
                   " ORDER BY bm25(turns_fts) LIMIT ?")
            try:
                found = [dict(r) for r in self.db.execute(sql, [*values, limit])]
            except sqlite3.OperationalError as error:
                return {"error": f"search failed: {error}. Use plain words, or FTS5 syntax such as \"exact phrase\" OR word*."}
            if found or FTS_SYNTAX.search(query):
                break
            matched = "any word (no turn holds them all)"
        return {"query": query, "matched": matched if found else "nothing", "hits": found}

    def read(self, from_turn: int, count: int = 10) -> dict:
        count = max(1, min(int(count or 10), 30))
        rows = self.db.execute("SELECT turn, at, speaker, kind, chat, text FROM turns WHERE turn >= ? ORDER BY turn LIMIT ?",
                               (int(from_turn), count)).fetchall()
        turns, used = [], 0
        for r in rows:
            text = r["text"]
            cut = len(text) > TURN_CHARS
            text = text[:TURN_CHARS] + (" [cut]" if cut else "")
            if used + len(text) > CHARS_BACK and turns:
                break
            used += len(text)
            turns.append({"turn": r["turn"], "at": r["at"], "speaker": r["speaker"], "kind": r["kind"], "chat": r["chat"], "text": text})
        last = turns[-1]["turn"] if turns else None
        more = bool(last is not None and self.db.execute("SELECT 1 FROM turns WHERE turn > ? LIMIT 1", (last,)).fetchone())
        return {"turns": turns, "next_turn": (last + 1) if more else None}

    def query(self, sql: str) -> dict:
        def allow(action, *_):
            return sqlite3.SQLITE_OK if action in (sqlite3.SQLITE_SELECT, sqlite3.SQLITE_READ, sqlite3.SQLITE_FUNCTION) else sqlite3.SQLITE_DENY

        self.db.set_authorizer(allow)
        try:
            cursor = self.db.execute(sql)
            columns = [d[0] for d in cursor.description or []]
            rows, used, cut = [], 0, False
            for row in cursor:
                values = list(row)
                size = len(json.dumps(values, ensure_ascii=False, default=str))
                if len(rows) >= ROWS_BACK or used + size > CHARS_BACK:
                    cut = True
                    break
                used += size
                rows.append(values)
            return {"columns": columns, "rows": rows, "cut": cut}
        except (sqlite3.DatabaseError, sqlite3.Warning) as error:
            return {"error": f"query refused or failed: {error}"}
        finally:
            self.db.set_authorizer(None)


TOOLS = [
    {
        "name": "search_record",
        "description": (
            "Full-text search over every turn of the learner's lessons as written: the learner's messages and the tutor's replies, never "
            "rewritten or summarised. Words match by stem. A plain query must match all its words in one turn, and falls back to "
            "any word when no turn holds them all. FTS5 syntax works too: \"exact phrase\", OR, NOT, prefix*. Narrow by speaker "
            "(learner or tutor) and by time (since and until, as 'YYYY-MM-DD' or 'YYYY-MM-DD HH:MM', local time). Each hit gives "
            "the turn number, its time, who spoke and a snippet; read the turn and its neighbours with read_turns."),
        "inputSchema": {
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "Words to find, or an FTS5 expression."},
                "speaker": {"type": "string", "enum": ["learner", "tutor", "source"]},
                "since": {"type": "string", "description": "Only turns at or after this local time."},
                "until": {"type": "string", "description": "Only turns before this local time."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10},
            },
            "required": ["query"],
        },
    },
    {
        "name": "read_turns",
        "description": (
            "Read a run of turns in order, exactly as written, starting at a turn number: each turn's local time, speaker, kind, "
            "chat and full text. Turn numbers follow the order the record captured them. next_turn says where to go on."),
        "inputSchema": {
            "type": "object",
            "properties": {
                "from_turn": {"type": "integer", "description": "The first turn to read."},
                "count": {"type": "integer", "minimum": 1, "maximum": 30, "default": 10},
            },
            "required": ["from_turn"],
        },
    },
    {
        "name": "query_record",
        "description": (
            "Run one read-only SQL SELECT over the record. Tables: turns(turn, event_id, chat, at, speaker, kind, text), "
            "where at is local time as 'YYYY-MM-DD HH:MM:SS', speaker is learner, tutor or source, and chat names the conversation; "
            "lessons(chat, goal, started); turns_fts, an FTS5 index over turns.text whose rowid is the turn. At most 200 rows "
            "come back. Writes are refused."),
        "inputSchema": {
            "type": "object",
            "properties": {"sql": {"type": "string"}},
            "required": ["sql"],
        },
    },
]


def call(record: Record, name: str, arguments: dict) -> tuple[dict, bool]:
    try:
        if name == "search_record":
            value = record.search(arguments.get("query", ""), arguments.get("speaker"), arguments.get("since"),
                                  arguments.get("until"), arguments.get("limit", 10))
        elif name == "read_turns":
            value = record.read(arguments.get("from_turn", 1), arguments.get("count", 10))
        elif name == "query_record":
            value = record.query(arguments.get("sql", ""))
        else:
            return {"error": f"unknown tool {name}"}, True
    except (TypeError, ValueError) as error:
        return {"error": f"bad arguments: {error}"}, True
    return value, "error" in value


def respond(record: Record, message: dict) -> dict | None:
    method, ident = message.get("method"), message.get("id")
    params = message.get("params") or {}
    if ident is None:
        return None
    if method == "initialize":
        result = {"protocolVersion": params.get("protocolVersion") or "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "magnesium-record", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        value, error = call(record, params.get("name", ""), params.get("arguments") or {})
        result = {"content": [{"type": "text", "text": json.dumps(value, ensure_ascii=False)}], "isError": error}
    elif method == "ping":
        result = {}
    else:
        return {"jsonrpc": "2.0", "id": ident, "error": {"code": -32601, "message": f"method not found: {method}"}}
    return {"jsonrpc": "2.0", "id": ident, "result": result}


def serve(path: Path, stdin=sys.stdin, stdout=sys.stdout):
    record = Record(path)
    try:
        for line in stdin:
            line = line.strip()
            if not line:
                continue
            try:
                message = json.loads(line)
            except json.JSONDecodeError:
                continue
            answer = respond(record, message)
            if answer is not None:
                stdout.write(json.dumps(answer, ensure_ascii=False) + "\n")
                stdout.flush()
    finally:
        record.close()


def at_ms(text: str, zone) -> int:
    return int(datetime.fromisoformat(text).replace(tzinfo=zone).timestamp() * 1000)


def fill_record(path: Path, history: dict, zone_name: str | None = None) -> dict:
    zone = zone_of(zone_name)
    events = {}
    with closing(sqlite3.connect(path)) as db, db:
        number = 0
        for chat in history["chats"]:
            thread = f"magnesium-h1:claude:{chat['id']}"
            started = at_ms(chat["turns"][0]["at"], zone)
            db.execute("INSERT INTO threads(thread, opened_ms) VALUES (?, ?)", (f"claude:{thread}", started))
            db.execute("INSERT INTO earlier_lessons(thread, session, goal, opened_ms) VALUES (?, ?, ?, ?)",
                       (f"claude:{thread}", chat["lesson"], chat["goal"], started))
            for turn in chat["turns"]:
                number += 1
                when = at_ms(turn["at"], zone)
                events[number] = (f"e-dummy-{number:04d}", when)
                db.execute(
                    "INSERT INTO messages(message_no, event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text, "
                    "metadata, occurred_ms, captured_ms) VALUES (?, ?, 'claude', ?, ?, ?, 'message', 'host_observed', ?, '{}', ?, ?)",
                    (number, events[number][0], thread, f"dummy:{number}", turn["speaker"], turn["text"], when, when))
        for n, attempt in enumerate(history.get("attempts") or [], 1):
            event, when = events[attempt["turn"]]
            db.execute(
                "INSERT INTO earlier_answers(answer, answered_ms, question, label, mark, help, cold, slow, no_start, learner_event, imported_ms) "
                "VALUES (?, ?, ?, ?, ?, ?, ?, 0, 0, ?, ?)",
                (f"a-dummy-{n:03d}", when, attempt["question"], attempt["label"], attempt["mark"], attempt.get("help", "none"),
                 1 if attempt.get("cold") else 0, event, when))
    return {"turns": len(events), "lessons": len(history["chats"]), "attempts": len(history.get("attempts") or [])}


def helped(values: list[str]) -> str:
    return max(values, key=HELP_ORDER.index) if values else "none"


def facts(record: Path, zone_name: str | None = None, sittings: Path | None = None) -> str:
    zone = zone_of(zone_name)
    with closing(read_only(record)) as db:
        lessons = db.execute("SELECT goal, opened_ms FROM earlier_lessons ORDER BY opened_ms").fetchall()
        rows = db.execute(
            "SELECT label, mark, help, cold, answered_ms, paper, paper_question FROM earlier_answers ORDER BY answered_ms, rowid").fetchall()
    lines = ["Lessons (goal, started):"]
    lines += [f"- {r['goal']} ({stamp(r['opened_ms'], zone)[:16]})" for r in lessons] or ["- none"]
    starts = []
    if sittings and Path(sittings).is_file():
        with closing(read_only(sittings)) as db:
            if "sittings" in tables(db):
                starts = [stamp(r[0], zone)[:16] for r in db.execute("SELECT started_ms FROM sittings ORDER BY started_ms")]
    if starts:
        lines += ["", "Sittings started: " + ", ".join(starts)]
    days = sorted({stamp(r["answered_ms"], zone)[:10] for r in rows})
    lines += ["", "Days with a marked answer: " + (", ".join(days) or "none"), "",
              "Items, in the order first asked. For each: how often asked and how marked, help given, answers the tutor "
              "recorded as cold, blank-page passes (right, no help, cold), dates, papers, and each answer in turn as "
              "month-day time, mark, help, cold."]
    grouped: dict[str, list] = defaultdict(list)
    for r in rows:
        grouped[r["label"]].append(r)
    for label, answers in grouped.items():
        marks = Counter(a["mark"] for a in answers)
        unaided = sum(1 for a in answers if a["help"] == "none")
        helps = [a["help"] for a in answers if a["help"] != "none"]
        clean = sum(1 for a in answers if a["mark"] == "right" and a["help"] == "none" and a["cold"])
        papers = sorted({f"{a['paper']} {a['paper_question']}" for a in answers if a["paper"]})
        last = answers[-1]
        seq = "; ".join(
            f"{stamp(a['answered_ms'], zone)[5:16]} {a['mark']}" + (f" ({a['help']})" if a["help"] != "none" else "")
            + (" cold" if a["cold"] else "") for a in answers)
        line = (f"- {label}: asked {len(answers)}; " + ", ".join(f"{k} {marks[k]}" for k in ("right", "partly", "wrong", "declined") if marks[k])
                + f"; unaided {unaided}, helped {len(helps)}" + (f" (most: {helped(helps)})" if helps else "")
                + f"; cold {sum(1 for a in answers if a['cold'])}; blank-page passes {clean}"
                + f"; first {stamp(answers[0]['answered_ms'], zone)[:16]}, last {stamp(last['answered_ms'], zone)[:16]} ({last['mark']})")
        if papers:
            line += "; papers: " + ", ".join(papers)
        lines.append(line + ". Answers: " + seq + ".")
    if not grouped:
        lines.append("- no marked answers")
    return "\n".join(lines)


NOTICED_LINES = 6
NOTICED_CHARS = 120
AFTER = {"right": "then right", "broke": "then missed", "again": "then explained again", "nothing": "nothing on it since"}


def noticed_lines(rows: list[dict] | None) -> list[str]:
    lines = []
    for row in [r for r in rows or [] if not r.get("struck")][:NOTICED_LINES]:
        words = " ".join(row["words"].split())
        words = words if len(words) <= NOTICED_CHARS else words[:NOTICED_CHARS - 1].rstrip() + "…"
        if row["saw"] == "explained":
            lines.append(f"{row['day']} explained as: {words}; {AFTER[row['after']]}")
        else:
            lines.append(f"{row['day']} {'lacked' if row['saw'] == 'gap' else 'used right'}: {words}")
    return lines


def record_facts(record: Path, views: list[dict], zone_name: str | None = None, noticed: bool = False) -> str:
    zone = zone_of(zone_name)
    items = {}
    for view in views:
        for item in view.get("items") or []:
            items.setdefault(item["id"], item)
    with closing(read_only(record)) as db:
        answers: dict[str, list[str]] = defaultdict(list)
        for row in db.execute("SELECT m.item, a.at_ms, m.mark, a.help FROM marks m JOIN answers a USING (answer_no) "
                              "WHERE a.kind = 'practice' ORDER BY a.at_ms, a.answer_no"):
            answers[row["item"]].append(f"{stamp(row['at_ms'], zone)[5:16]} {row['mark']}" + (f" ({row['help']})" if row["help"] != "none" else ""))
    lines = ["Items with anything on the record. For each: what Magnesium computes, then each answer in turn as month-day time, mark, help."]
    if noticed:
        lines[0] += (" Then, newest first, what his messages showed on it outside its own marks (lacked, or used right), and the form each "
                     "explanation took with what came after it.")
    for ident, item in items.items():
        seen = noticed_lines((item.get("evidence") or {}).get("noticed")) if noticed else []
        if not answers.get(ident) and not seen and item.get("record") in (None, "never asked"):
            continue
        line = f"- {ident} ({item.get('title') or ''}): {item.get('record') or 'never asked'}"
        if answers.get(ident):
            line += ". Answers: " + "; ".join(answers[ident])
        lines += [line + "."] + [f"    {one}" for one in seen]
    return "\n".join(lines)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "serve":
        serve(Path(sys.argv[2]))
    else:
        raise SystemExit("usage: history_record.py serve <log.sqlite>")
