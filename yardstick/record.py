from __future__ import annotations

import re
import shutil
import sqlite3
import tempfile
import tomllib
from collections import defaultdict
from contextlib import closing
from datetime import date, datetime, timedelta
from pathlib import Path

from common import BEGINS, day_begins, study_day

ENDS = r"\.[A-Za-z0-9]{1,5}"
HANDED_IN = re.compile(r"^(?:Photos?|Files?) of my working: *(.+)$", re.M | re.I)
SENT = re.compile(r"^(?:A file|Files) for you to read: *(.+?)\. (?:It|They) may be my working or .+$", re.M | re.I)
NAMED = re.compile(r"@\"([^\"\n]+?" + ENDS + r")\"|@(/\S+?" + ENDS + r")(?=\s|$)")
OWN_WORK = re.compile(r"\bmy (?:own )?(?:solutions?|answers?|work|working|attempts?|proofs?)\b", re.I)
NEEDED = ("meta", "turns", "touches", "tasks", "task_items", "answers", "marks")


def copied(path: Path, into: Path) -> Path | None:
    if not path.is_file():
        return None
    copy = into / path.name
    for _ in range(5):
        for end in ("", "-wal"):
            beside = path.with_name(path.name + end)
            kept = into / beside.name
            kept.unlink(missing_ok=True)
            if beside.is_file():
                shutil.copy(beside, kept)
        (into / f"{path.name}-shm").unlink(missing_ok=True)
        with closing(sqlite3.connect(copy)) as db:
            if db.execute("PRAGMA quick_check").fetchone()[0] == "ok":
                return copy
    raise SystemExit(f"{path} could not be copied whole; try again when no lesson is open")


class Record:
    def __init__(self, folder: Path, until_ms: int | None = None):
        self.folder = Path(folder).resolve()
        self.name = self.folder.name
        scratch = Path(tempfile.mkdtemp(prefix="yardstick-"))
        try:
            store = self.folder / ".magnesium"
            config = store / "config.toml"
            BEGINS["hour"] = tomllib.loads(config.read_text(encoding="utf-8")).get("rollover_hour", 4) if config.is_file() else 4
            made = copied(store / "record.sqlite", scratch)
            if made is None:
                raise SystemExit(f"{self.folder} holds no Magnesium record")
            self.read(made)
            self.read_map(copied(store / "map.sqlite", scratch))
            if until_ms is not None:
                self.until(until_ms)
        finally:
            shutil.rmtree(scratch, ignore_errors=True)

    def read(self, path: Path):
        with closing(sqlite3.connect(path)) as db:
            db.row_factory = sqlite3.Row
            tables = {name for name, in db.execute("SELECT name FROM sqlite_master WHERE type IN ('table','view')")}
            lacking = [name for name in NEEDED if name not in tables]
            if lacking:
                raise SystemExit(f"{self.folder}: the record has no {', '.join(lacking)}, so it cannot be read")

            def rows(sql: str, needs: str) -> list[dict]:
                return [dict(row) for row in db.execute(sql)] if needs in tables else []

            self.meta = {r["key"]: r["value"] for r in rows("SELECT key, value FROM meta", "meta")}
            self.moves = {r["item"]: r["moved_to"] for r in rows("SELECT item, moved_to FROM item_moves ORDER BY move_no", "item_moves")}
            self.lots = rows("SELECT * FROM lots ORDER BY lot_no", "lots")
            self.test_marks = rows("SELECT * FROM test_marks ORDER BY mark_no", "test_marks")
            self.messages = {r["event_id"]: r for r in rows("SELECT event_id, thread, speaker, kind, origin, text, coalesce(occurred_ms, captured_ms) AS at_ms FROM messages ORDER BY message_no", "messages")}
            self.turns = {r["turn_no"]: r for r in rows("SELECT turn_no, thread, target, at_ms, message, learner_event, learner_reported, reply_event FROM turns ORDER BY turn_no", "turns")}
            self.touches = rows("SELECT x.turn_no, x.item, x.how, t.at_ms FROM touches x JOIN turns t USING(turn_no) ORDER BY t.at_ms", "touches")
            self.choices = rows("SELECT item, target, choice, at_ms FROM choices ORDER BY choice_no", "choices")
            self.notes = {(r["answer_no"], r["item"]): r["text"] for r in rows("SELECT answer_no, item, text FROM notes", "notes")}
            self.earlier = rows("SELECT * FROM earlier_answers", "earlier_answers")
            words = {r["task_no"]: r["text"] for r in rows("SELECT task_no, text FROM task_words", "task_words")}
            asks = defaultdict(list)
            for r in rows("SELECT task_no, item FROM task_items ORDER BY task_no, item", "task_items"):
                asks[r["task_no"]].append(self.home(r["item"]))
            self.tasks = {r["task_no"]: {**r, "items": asks[r["task_no"]], "words": words.get(r["task_no"])}
                          for r in rows("SELECT k.task_no, k.turn_no, k.thread, k.ref, k.posed, k.closed_turn, t.at_ms FROM tasks k JOIN turns t USING(turn_no) ORDER BY k.task_no", "tasks")}
            marks, sources = defaultdict(dict), {}
            for r in rows("SELECT * FROM marks", "marks"):
                marks[r["answer_no"]][self.home(r["item"])] = (r["mark"], r["outcome"])
                sources[r["answer_no"]] = r.get("source")
            struck = {r["answer_no"] for r in rows("SELECT answer_no, struck FROM answer_strikes ORDER BY strike_no", "answer_strikes") if r["struck"]}
            told = {n for n, turn in self.turns.items() if turn["learner_reported"] or (self.messages.get(turn["learner_event"]) or {}).get("origin") == "model_reported"}
            self.answers = [{**r, "source": sources.get(r["answer_no"]) or r["source"], "reported": r["turn_no"] in told, "marks": {i: m for i, (m, _) in marks[r["answer_no"]].items()}, "outcomes": {i: o for i, (_, o) in marks[r["answer_no"]].items()}}
                            for r in rows("SELECT answer_no, turn_no, task_no, kind, test, posed, help, source, guess, at_ms, ref FROM answers ORDER BY at_ms, answer_no", "answers") if r["answer_no"] not in struck]
        for row in self.touches:
            row["item"] = self.home(row["item"])

    def until(self, ms: int):
        for name, when in (("lots", "drawn_ms"), ("test_marks", "at_ms"), ("touches", "at_ms"), ("choices", "at_ms"), ("earlier", "answered_ms"), ("answers", "at_ms")):
            setattr(self, name, [row for row in getattr(self, name) if row[when] < ms])
        for name in ("messages", "turns", "tasks"):
            setattr(self, name, {key: row for key, row in getattr(self, name).items() if row["at_ms"] < ms})
        for name in ("touches", "answers", "test_marks"):
            setattr(self, name, [row for row in getattr(self, name) if row["turn_no"] in self.turns])
        self.tasks = {key: row for key, row in self.tasks.items() if row["turn_no"] in self.turns}
        self.items = {key: row for key, row in self.items.items() if row["added_ms"] is None or row["added_ms"] < ms}

    def next_target(self, today: date) -> str:
        days = {slug: self.test_day(slug) or date.max for slug in self.targets}
        if not days:
            raise SystemExit(f"{self.folder} has no test on its course map")
        ahead = [slug for slug, day in days.items() if day >= today]
        return min(ahead or days, key=lambda slug: abs((days[slug] - today).days))

    def read_map(self, path: Path | None):
        self.items, self.targets, self.uses, self.placed = {}, {}, defaultdict(list), {}
        if path is None:
            return
        with closing(sqlite3.connect(path)) as db:
            db.row_factory = sqlite3.Row
            has = {name: {c[1] for c in db.execute(f"PRAGMA table_info({name})")} for name, in db.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
            if "items" in has:
                held = ", ".join(name if name in has["items"] else f"NULL AS {name}" for name in ("id", "kind", "title", "parent", "added_ms"))
                self.items = {r["id"]: dict(r) for r in db.execute(f"SELECT {held} FROM items")}
            if "targets" in has:
                self.targets = {r["slug"]: dict(r) for r in db.execute("SELECT slug, label, at FROM targets")}
            if "uses" in has:
                for r in db.execute("SELECT item, uses FROM uses"):
                    self.uses[r["item"]].append(r["uses"])
            if "earlier_placements" in has:
                self.placed = {r["answer"]: self.home(r["item"]) for r in db.execute("SELECT answer, item FROM earlier_placements WHERE item IS NOT NULL ORDER BY placement_no")}

    def home(self, item: str) -> str:
        seen = set()
        while self.moves.get(item) and item not in seen:
            seen.add(item)
            item = self.moves[item]
        return item

    def idea(self, item: str) -> str | None:
        found = self.items.get(item)
        if not found or found["kind"] != "form":
            return None
        seen, on = set(), found["parent"]
        while on and on not in seen:
            seen.add(on)
            above = self.items.get(on)
            if above is None or above["kind"] not in ("form", "bridge"):
                return on
            on = above["parent"]
        return None

    def named(self, item: str) -> str:
        idea, found = self.idea(item), self.items.get(item)
        title = found["title"] if found else item
        return f"{self.items[idea]['title']}: {title}" if idea in self.items else title

    def text(self, event: str | None) -> str:
        return self.messages[event]["text"] if event in self.messages else ""

    def question(self, task: dict) -> str:
        reply, words = self.text(self.turns[task["turn_no"]]["reply_event"]), task["words"] or ""
        return f"{reply}\n\nThe task as it was recorded: {words}" if reply and words and words not in reply else reply or words

    def said(self, answer: dict) -> str:
        turn, task = self.turns[answer["turn_no"]], self.tasks.get(answer["task_no"])
        own = self.text(turn["learner_event"])
        since = task["at_ms"] if task else turn["at_ms"] - 3_600_000
        rest = [m["text"] for m in self.messages.values() if m["speaker"] == "learner" and m["thread"] == turn["thread"]
                and since < m["at_ms"] <= turn["at_ms"] and m["event_id"] != turn["learner_event"]]
        return "\n\n".join([*rest, own] if own else rest)

    def sent(self, words: str) -> list[Path]:
        names = [name.strip() for line in HANDED_IN.findall(words) + SENT.findall(words) for name in re.split(r",\s+(?=\S+/|/)", line)]
        names += [one or two for one, two in NAMED.findall(words)]
        return [Path(name) if name.startswith("/") else self.folder / name for name in names]

    def photos(self, words: str) -> list[Path]:
        return [path for path in self.sent(words) if path.is_file()]

    def hands_in(self, words: str) -> bool:
        return bool(HANDED_IN.search(words) or self.sent(words) and OWN_WORK.search(SENT.sub("", words)))

    def test_at(self, target: str | None) -> datetime | None:
        try:
            return datetime.fromisoformat((self.targets.get(target) or {}).get("at") or "")
        except ValueError:
            return None

    def test_day(self, target: str | None) -> date | None:
        at = self.test_at(target)
        return at.date() if at else None

    def begins(self, target: str | None) -> int | None:
        at = self.test_at(target)
        if at is None:
            return None
        return int(at.timestamp() * 1000) if at.hour or at.minute else day_begins(at.date())

    def days(self) -> list[date]:
        return sorted({study_day(a["at_ms"]) for a in self.answers})

    def worked(self, item: str, after_ms: int, before_ms: int) -> bool:
        same = {item, self.idea(item)} - {None}
        return any(t["item"] in same and after_ms <= t["at_ms"] <= before_ms for t in self.touches) or any(
            same & set(a["marks"]) and after_ms <= a["at_ms"] <= before_ms for a in self.answers)

    def shown_between(self, item: str, after_turn: int, before_turn: int) -> bool:
        same = {item, self.idea(item)} - {None}
        return any(t["item"] in same and after_turn < t["turn_no"] < before_turn for t in self.touches)

    def key(self, item: str) -> str:
        item = self.home(item)
        return self.idea(item) or item

    def let_go(self, item: str, target: str | None) -> bool:
        said = [row["choice"] for row in self.choices if row["target"] in (None, target) and self.key(row["item"]) == self.key(item)]
        return bool(said) and said[-1] == "cut"

    def day_of(self, ms: int) -> tuple[int, int]:
        day = study_day(ms)
        return day_begins(day), day_begins(day + timedelta(days=1))
