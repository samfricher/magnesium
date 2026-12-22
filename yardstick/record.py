from __future__ import annotations

import json
import re
import shutil
import sqlite3
import tempfile
import tomllib
from collections import defaultdict
from contextlib import closing
from datetime import date, datetime, timedelta
from pathlib import Path
from urllib.parse import unquote

from common import BEGINS, day_begins, study_day

ENDS = r"\.[A-Za-z0-9]{1,5}"
HANDED_IN = re.compile(r"^(?:Photos?|Files?) of my working: *(.+)$", re.M | re.I)
SENT = re.compile(r"^(?:A file|Files) for you to read: *(.+?)\. (?:It|They) may be my working or .+$", re.M | re.I)
NAMED = re.compile(r"@\"([^\"\n]+?" + ENDS + r")\"|@(/\S+?" + ENDS + r")(?=\s|$)")
SHOWN = re.compile(r"!\[[^\]]*\]\(\s*(<[^>]+>|[^)\s]+)|<img\b[^>]*?\bsrc\s*=\s*[\"']?([^\"'>\s]+)|(!\[[^\]]*\]\[[^\]]*\])", re.I)
PICTURES = (".png", ".jpg", ".jpeg", ".heic", ".heif", ".webp", ".gif")
OWN_WORK = re.compile(r"\bmy (?:own )?(?:solutions?|answers?|work|working|attempts?|proofs?|homework)\b|\bwhat i (?:did|wrote|got)\b", re.I)
CHANGED_AFTER = 5 * 60_000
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
            self.read_sittings(copied(store / "sittings.sqlite", scratch))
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
            self.moved = [(r["at_ms"], r["item"], r["moved_to"]) for r in rows("SELECT item, moved_to, at_ms FROM item_moves ORDER BY move_no", "item_moves")]
            self.moves = {item: to for _, item, to in self.moved}
            self.lots = rows("SELECT * FROM lots ORDER BY lot_no", "lots")
            self.test_marks = rows("SELECT * FROM test_marks ORDER BY mark_no", "test_marks")
            self.messages = {r["event_id"]: r for r in rows("SELECT event_id, thread, speaker, kind, origin, text, metadata, coalesce(occurred_ms, captured_ms) AS at_ms FROM messages ORDER BY message_no", "messages")}
            self.turns = {r["turn_no"]: r for r in rows("SELECT turn_no, thread, target, at_ms, message, learner_event, learner_reported, reply_event FROM turns ORDER BY turn_no", "turns")}
            self.touches = rows("SELECT x.turn_no, x.item, x.how, t.at_ms FROM touches x JOIN turns t USING(turn_no) ORDER BY t.at_ms", "touches")
            self.amended = [r["at_ms"] for r in rows("SELECT at_ms FROM amendments", "amendments")]
            self.choices = rows("SELECT item, target, choice, at_ms FROM choices ORDER BY choice_no", "choices")
            self.notes = {(r["answer_no"], r["item"]): r["text"] for r in rows("SELECT answer_no, item, text FROM notes", "notes")}
            self.earlier = rows("SELECT * FROM earlier_answers", "earlier_answers")
            words = {r["task_no"]: r["text"] for r in rows("SELECT task_no, text FROM task_words", "task_words")}
            asks = defaultdict(list)
            for r in rows("SELECT task_no, item FROM task_items ORDER BY task_no, item", "task_items"):
                asks[r["task_no"]].append(r["item"])
            self.tasks = {r["task_no"]: {**r, "raw": asks[r["task_no"]], "items": [self.home(item) for item in asks[r["task_no"]]], "words": words.get(r["task_no"])}
                          for r in rows("SELECT k.task_no, k.turn_no, k.thread, k.ref, k.posed, k.closed_turn, t.at_ms FROM tasks k JOIN turns t USING(turn_no) ORDER BY k.task_no", "tasks")}
            marks, sources, raw, corrected = defaultdict(dict), {}, defaultdict(dict), defaultdict(list)
            for r in rows("SELECT answer_no, source, at_ms FROM corrections WHERE source IS NOT NULL ORDER BY correction_no", "corrections"):
                corrected[r["answer_no"]].append((r["at_ms"], r["source"]))
            for r in rows("SELECT * FROM marks", "marks"):
                raw[r["answer_no"]][r["item"]] = r["mark"]
                marks[r["answer_no"]][self.home(r["item"])] = (r["mark"], r["outcome"])
                sources[r["answer_no"]] = r.get("source")
            struck = {r["answer_no"] for r in rows("SELECT answer_no, struck FROM answer_strikes ORDER BY strike_no", "answer_strikes") if r["struck"]}
            told = {n for n, turn in self.turns.items() if turn["learner_reported"] or (self.messages.get(turn["learner_event"]) or {}).get("origin") == "model_reported"}
            every = [{**r, "first_source": r["source"], "corrected": corrected[r["answer_no"]], "raw": raw[r["answer_no"]], "source": sources.get(r["answer_no"]) or r["source"], "reported": r["turn_no"] in told, "marks": {i: m for i, (m, _) in marks[r["answer_no"]].items()}, "outcomes": {i: o for i, (_, o) in marks[r["answer_no"]].items()}}
                            for r in rows("SELECT answer_no, turn_no, task_no, kind, test, posed, help, source, guess, at_ms, ref FROM answers ORDER BY at_ms, answer_no", "answers")]
            self.answers, self.struck = [a for a in every if a["answer_no"] not in struck], [a for a in every if a["answer_no"] in struck]
        for row in self.touches:
            row["raw"], row["item"] = row["item"], self.home(row["item"])

    def until(self, ms: int):
        for name, when in (("lots", "drawn_ms"), ("test_marks", "at_ms"), ("touches", "at_ms"), ("choices", "at_ms"), ("earlier", "answered_ms"), ("answers", "at_ms"), ("struck", "at_ms")):
            setattr(self, name, [row for row in getattr(self, name) if row[when] < ms])
        self.amended, self.sittings = ([at for at in some if at < ms] for some in (self.amended, self.sittings))
        for name in ("messages", "turns", "tasks"):
            setattr(self, name, {key: row for key, row in getattr(self, name).items() if row["at_ms"] < ms})
        for name in ("touches", "answers", "struck", "test_marks"):
            setattr(self, name, [row for row in getattr(self, name) if row["turn_no"] in self.turns])
        self.tasks = {key: row for key, row in self.tasks.items() if row["turn_no"] in self.turns}
        self.items = {key: row for key, row in self.items.items() if row["added_ms"] is None or row["added_ms"] < ms}

    def read_sittings(self, path: Path | None):
        self.sittings = []
        if path is not None:
            with closing(sqlite3.connect(path)) as db:
                if db.execute("SELECT 1 FROM sqlite_master WHERE name = 'sittings'").fetchone():
                    self.sittings = [at for at, in db.execute("SELECT started_ms FROM sittings")]

    def next_target(self, today: date) -> str:
        days = {slug: self.test_day(slug) or date.max for slug in self.targets}
        if not days:
            raise SystemExit(f"{self.folder} has no test on its course map")
        ahead = [slug for slug, day in days.items() if day >= today]
        return min(ahead or days, key=lambda slug: abs((days[slug] - today).days))

    def read_map(self, path: Path | None):
        self.items, self.targets, self.uses, self.placed, self.files = {}, {}, defaultdict(list), {}, {}
        if path is None:
            return
        with closing(sqlite3.connect(path)) as db:
            db.row_factory = sqlite3.Row
            has = {name: {c[1] for c in db.execute(f"PRAGMA table_info({name})")} for name, in db.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
            if "items" in has:
                held = ", ".join(name if name in has["items"] else f"NULL AS {name}" for name in ("id", "kind", "title", "parent", "added_ms", "file", "ref", "anchor_start"))
                self.items = {r["id"]: dict(r) for r in db.execute(f"SELECT {held} FROM items")}
            if "files" in has:
                self.files = {r["code"]: (r["path"], r["anchor_kind"]) for r in db.execute("SELECT code, path, anchor_kind FROM files")}
            if "targets" in has:
                self.targets = {r["slug"]: dict(r) for r in db.execute("SELECT slug, label, at FROM targets")}
            if "uses" in has:
                for r in db.execute("SELECT item, uses FROM uses"):
                    self.uses[r["item"]].append(r["uses"])
            if "earlier_placements" in has:
                self.placed = {r["answer"]: self.home(r["item"]) for r in db.execute("SELECT answer, item FROM earlier_placements WHERE item IS NOT NULL ORDER BY placement_no")}

    def home(self, item: str, by_ms: int | None = None) -> str:
        moves, seen = self.moves if by_ms is None else {one: to for at, one, to in self.moved if at < by_ms}, set()
        while moves.get(item) and item not in seen:
            seen.add(item)
            item = moves[item]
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

    def spoken(self, turn: dict) -> list[str]:
        thread = [m for m in self.messages.values() if m["thread"] == turn["thread"]]
        ends = min((m["at_ms"] for m in thread if m["speaker"] == "learner" and m["at_ms"] > turn["at_ms"]), default=None)
        heard = self.messages.get(turn["learner_event"]) or turn
        asides = [m["event_id"] for m in thread if m["speaker"] == "tutor" and m.get("kind") == "aside" and heard["at_ms"] <= m["at_ms"] and (ends is None or m["at_ms"] < ends)]
        return [*asides, *([turn["reply_event"]] if turn["reply_event"] in self.messages and turn["reply_event"] not in asides else [])]

    def question(self, task: dict) -> str:
        reply, words = "\n\n".join(self.text(event) for event in self.spoken(self.turns[task["turn_no"]])), task["words"] or ""
        return f"{reply}\n\nThe task as it was recorded: {words}" if reply and words and words not in reply else reply or words

    def turn_of(self, answer: dict) -> dict:
        return answer.get("turn") or self.turns[answer["turn_no"]]

    def unrecorded(self, task: dict, end: int) -> dict | None:
        thread = sorted((m for m in self.messages.values() if m["thread"] == self.turns[task["turn_no"]]["thread"] and task["at_ms"] < m["at_ms"] < end), key=lambda m: m["at_ms"])
        first = next((n for n, m in enumerate(thread) if m["speaker"] == "learner"), None)
        if first is None:
            return None
        spoke = next((n for n, m in enumerate(thread) if n > first and m["speaker"] == "tutor"), len(thread))
        last = thread[spoke - 1]
        return {"task_no": task["task_no"], "answer_no": None, "turn_no": None, "at_ms": last["at_ms"], "help": "none", "marks": {}, "reported": False,
                "turn": {"turn_no": None, "thread": last["thread"], "learner_event": last["event_id"], "reply_event": None, "at_ms": last["at_ms"]}}

    def their_messages(self, answer: dict) -> list[dict]:
        turn, task = self.turn_of(answer), self.tasks.get(answer["task_no"])
        since, own = task["at_ms"] if task else turn["at_ms"] - 3_600_000, turn["learner_event"]
        rest = [m for m in self.messages.values() if m["speaker"] == "learner" and m["thread"] == turn["thread"] and since < m["at_ms"] <= turn["at_ms"] and m["event_id"] != own]
        return sorted(rest + [self.messages[own]] if own in self.messages else rest, key=lambda m: m["at_ms"])

    def sent_in(self, answer: dict) -> list[str]:
        found, spoke, thread = [], [m["at_ms"] for m in self.messages.values() if m["speaker"] == "tutor"], self.their_messages(answer)
        for before, message in zip([None, *thread], thread):
            if before and not any(before["at_ms"] <= at <= message["at_ms"] for at in spoke):
                found[-1] += f"\n\n{message['text']}"
            else:
                found.append(message["text"])
        return found

    def said(self, answer: dict) -> str:
        return "\n\n".join(m["text"] for m in self.their_messages(answer))

    def chosen_source(self, message: dict) -> str | None:
        try:
            return ((json.loads(message.get("metadata") or "{}") or {}).get("said") or {}).get("source")
        except json.JSONDecodeError:
            return None

    def sent(self, words: str) -> list[Path]:
        names = [name.strip() for line in HANDED_IN.findall(words) + SENT.findall(words) for name in re.split(r",\s+(?=\S+/|/)", line)]
        names += [one or two for one, two in NAMED.findall(words)]
        return [Path(name) if name.startswith("/") else self.folder / name for name in names]

    def photos(self, words: str) -> list[Path]:
        return [path for path in self.sent(words) if path.is_file()]

    def changed(self, message: dict) -> list[Path]:
        return [path for path in self.photos(message["text"]) if path.stat().st_mtime * 1000 > message["at_ms"] + CHANGED_AFTER]

    def hands_in(self, words: str, working: bool = False) -> bool:
        sent = self.sent(words)
        picture = any(path.suffix.lower() in PICTURES for path in sent)
        return bool(HANDED_IN.search(words) or sent and OWN_WORK.search(SENT.sub("", words)) or working and picture and "?" not in words)

    def pictures(self, words: str) -> tuple[list[Path], int]:
        named = list(dict.fromkeys(next(filter(None, names)).strip("<>") for names in SHOWN.findall(words)))
        found = [path for name in named if "://" not in name and (path := self.folder / unquote(name)).is_file()]
        return found, len(named) - len(found)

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

    def worked(self, same: set[str], after_ms: int, before_ms: int, by_ms: int) -> bool:
        return any(self.home(t.get("raw", t["item"]), by_ms) in same and after_ms <= t["at_ms"] <= before_ms for t in self.touches) or any(
            same & {self.home(two, by_ms) for one in a.get("raw", a["marks"]) for two in (one, *self.uses.get(one, ()))} and after_ms <= a["at_ms"] <= before_ms for a in self.answers)

    def shown_between(self, same: set[str], after_turn: int, before_turn: int, by_ms: int) -> bool:
        return any(self.home(t.get("raw", t["item"]), by_ms) in same and after_turn < t["turn_no"] < before_turn for t in self.touches)

    def source_then(self, answer: dict) -> str | None:
        end = self.day_of(answer["at_ms"])[1]
        said = [source for at, source in answer.get("corrected", ()) if at < end]
        theirs = {self.chosen_source(message) for message in self.their_messages(answer)} - {None}
        if theirs - {"closed"}:
            return sorted(theirs - {"closed"})[0]
        return said[-1] if said else answer.get("first_source", answer["source"])

    def key(self, item: str) -> str:
        item = self.home(item)
        return self.idea(item) or item

    def let_go(self, item: str, target: str | None) -> bool:
        whole = {self.home(item), self.key(item)}
        said = [row["choice"] for row in self.choices if row["target"] in (None, target) and self.home(row["item"]) in whole]
        return bool(said) and said[-1] == "cut"

    def day_of(self, ms: int) -> tuple[int, int]:
        day = study_day(ms)
        return day_begins(day), day_begins(day + timedelta(days=1))
