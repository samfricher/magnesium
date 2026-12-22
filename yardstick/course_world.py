from __future__ import annotations

import hashlib
import json
import os
import shutil
import sqlite3
import subprocess
import time
from contextlib import closing
from datetime import datetime, timedelta
from pathlib import Path

import earlier
import score_course
from common import load

LEAVES = {"form", "idea", "foundation", "bridge"}


class Course:
    def __init__(self, path: Path):
        self.path = Path(path).resolve()
        self.data = load(self.path / "course.json")
        self.name = self.data["name"]
        self.target = self.data["target"]
        self.as_of = datetime.fromisoformat(self.data["as_of"]).astimezone()
        self.test_at = datetime.fromisoformat(self.data["test_at"]).astimezone()
        self.map = self.path / "start" / "map.sqlite"
        self.record = self.path / "start" / "record.sqlite"
        self.materials = Path(self.data["materials"]) if self.data.get("materials") else None
        self.exams = [load(self.path.parent / "exams" / f"{name}.json") for name in self.data["exams"]]


def courses(root: Path) -> dict[str, Course]:
    return {p.parent.name: Course(p.parent) for p in sorted(Path(root).glob("*/course.json"))}


class World:
    def __init__(self, course: Course, root: Path, binary: Path, start: datetime, test_at: datetime, materials: bool = False):
        self.course, self.root, self.binary = course, Path(root).resolve(), Path(binary).resolve()
        self.folder, self.home, self.ahead = self.root / "folder", self.root / "home", self.root / "ahead"
        self.target, self.conversation = course.target, "start"
        self.refused: list[dict] = []
        self.calls = 0
        shutil.rmtree(self.root, ignore_errors=True)
        self.folder.mkdir(parents=True, exist_ok=True)
        self.left_out = self.place_materials() if materials and course.materials else []
        self.home.mkdir()
        self.set(start)
        self.run("init", "--json")
        store = self.folder / ".magnesium"
        earlier.put(course.map, store / "map.sqlite", course.as_of, start)
        if course.record.is_file():
            earlier.put(course.record, store / "record.sqlite", course.as_of, start)
            with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                db.execute("DELETE FROM meta WHERE key = 'workspace_id'")
        self.move_test(test_at)

    @classmethod
    def again(cls, course: Course, root: Path, binary: Path) -> World:
        world = cls.__new__(cls)
        world.course, world.root, world.binary = course, Path(root).resolve(), Path(binary).resolve()
        world.folder, world.home, world.ahead = world.root / "folder", world.root / "home", world.root / "ahead"
        world.target, world.conversation, world.refused, world.calls = course.target, "start", [], 0
        world.at = datetime.fromtimestamp(time.time() + int(world.ahead.read_text()) / 1000).astimezone()
        return world

    def place_materials(self) -> list[str]:
        left_out = []
        with closing(sqlite3.connect(f"file:{self.course.map}?mode=ro", uri=True)) as db:
            named = db.execute("SELECT path, content_sha256 FROM files").fetchall()
        for path, was in named:
            source, copy = self.course.materials / path, self.folder / path
            if not source.is_file() or not self.as_it_was(source, was):
                left_out.append(path)
                continue
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, copy)
        return left_out

    def as_it_was(self, source: Path, was: str | None) -> bool:
        if was:
            return hashlib.sha256(source.read_bytes()).hexdigest() == was
        return source.stat().st_mtime <= self.course.as_of.timestamp()

    def env(self, **more) -> dict:
        return {"HOME": str(self.home), "PATH": "/usr/bin:/bin", "LANG": os.environ.get("LANG", "en_CA.UTF-8"), "TMPDIR": str(self.root),
                "MAGNESIUM_TEST_AHEAD": str(self.ahead), "MAGNESIUM_SESSION": "on", "CLAUDE_CODE_SESSION_ID": self.conversation, **more}

    def set(self, moment: datetime):
        self.at = moment
        self.ahead.parent.mkdir(parents=True, exist_ok=True)
        beside = self.ahead.with_suffix(".new")
        beside.write_text(str(int((moment.timestamp() - time.time()) * 1000)))
        beside.replace(self.ahead)

    def pass_minutes(self, minutes: float):
        self.set(self.at + timedelta(minutes=minutes))

    @property
    def now_ms(self) -> int:
        return int(self.at.timestamp() * 1000)

    def run(self, *args: str, feed: str | None = None) -> subprocess.CompletedProcess:
        self.calls += 1
        return subprocess.run([str(self.binary), *args], cwd=self.folder, env=self.env(), input=feed, capture_output=True, text=True)

    def read(self, *args: str) -> dict:
        out = self.run(*args)
        if out.returncode:
            raise RuntimeError(f"magnesium {' '.join(args)}: {out.stderr or out.stdout}")
        return json.loads(out.stdout)

    def schedule(self) -> dict:
        value = self.read("schedule", "--json", "--target", self.target)
        if value["today"] != (self.at - timedelta(hours=4)).date().isoformat():
            raise RuntimeError(f"the engine's day is {value['today']}, the simulated day is {self.at}")
        return value

    def map(self) -> dict:
        return self.read("map", "--json", "--target", self.target)

    def items(self) -> dict[str, dict]:
        return score_course.items_in(self.folder / ".magnesium/map.sqlite")

    def says(self, words: str):
        body = {"session_id": self.conversation, "cwd": str(self.folder), "hook_event_name": "UserPromptSubmit", "prompt": words,
                "prompt_id": f"p{self.calls}"}
        self.run("_internal", "hook", "user-prompt-submit", "--plugin-version", "0.2.0", "--adapter-protocol-version", "2",
                 "--host-kind", "claude", feed=json.dumps(body))

    def turn(self, request: dict) -> dict:
        out = self.run("adapter", "call", "turn", "--protocol-version", "2", "--json-input", "-", feed=json.dumps(request))
        try:
            value = json.loads(out.stdout)
        except json.JSONDecodeError:
            value = {}
        if out.returncode or "turn" not in value:
            self.refused.append({"at": self.at.isoformat(), "request": request, "said": (out.stdout + out.stderr)[:900]})
            return {"refused": True, "said": (out.stdout + out.stderr)[:900]}
        return value

    def write_map(self, request: dict) -> dict:
        out = self.run("adapter", "call", "course_map", "--protocol-version", "2", "--json-input", "-",
                       feed=json.dumps({"action": "write", "target": self.target, **request}))
        return json.loads(out.stdout) if out.returncode == 0 and out.stdout.strip() else {"refused": (out.stdout + out.stderr)[:600]}

    def move_test(self, moment: datetime):
        self.test_at = moment
        with closing(sqlite3.connect(self.folder / ".magnesium/map.sqlite")) as db, db:
            db.execute("UPDATE targets SET at = ? WHERE slug = ?", (moment.strftime("%Y-%m-%d %H:%M"), self.target))

    def query(self, sql: str, *params) -> list[tuple]:
        with closing(sqlite3.connect(f"file:{self.folder / '.magnesium/record.sqlite'}?mode=ro", uri=True)) as db:
            return db.execute(sql, params).fetchall()
