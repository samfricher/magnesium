from __future__ import annotations

import hashlib
import os
import shutil
import sqlite3
import subprocess
import time
from contextlib import closing
from datetime import datetime, timedelta
from pathlib import Path

import earlier
from common import load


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


def courses(root: Path) -> dict[str, Course]:
    return {p.parent.name: Course(p.parent) for p in sorted(Path(root).glob("*/course.json"))}


class World:
    def __init__(self, course: Course, root: Path, binary: Path, start: datetime, test_at: datetime, materials: bool = False):
        self.course, self.root, self.binary = course, Path(root).resolve(), Path(binary).resolve()
        self.folder, self.home, self.ahead = self.root / "folder", self.root / "home", self.root / "ahead"
        self.target, self.conversation = course.target, "start"
        shutil.rmtree(self.root, ignore_errors=True)
        self.folder.mkdir(parents=True, exist_ok=True)
        if course.map.is_file():
            self.left_out = self.place_materials() if materials and course.materials else []
        else:
            shutil.copytree(course.path / "Materials", self.folder / "Materials")
            self.left_out = []
        self.home.mkdir()
        self.set(start)
        self.run("init", "--json")
        store = self.folder / ".magnesium"
        if course.map.is_file():
            earlier.put(course.map, store / "map.sqlite", course.as_of, start)
        if course.record.is_file():
            earlier.put(course.record, store / "record.sqlite", course.as_of, start)
            with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                db.execute("DELETE FROM meta WHERE key = 'workspace_id'")
        self.test_at = test_at
        if course.map.is_file():
            self.move_test(test_at)

    @classmethod
    def again(cls, course: Course, root: Path, binary: Path) -> World:
        world = cls.__new__(cls)
        world.course, world.root, world.binary = course, Path(root).resolve(), Path(binary).resolve()
        world.folder, world.home, world.ahead = world.root / "folder", world.root / "home", world.root / "ahead"
        world.target, world.conversation = course.target, "start"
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

    def run(self, *args: str) -> subprocess.CompletedProcess:
        return subprocess.run([str(self.binary), *args], cwd=self.folder, env=self.env(), capture_output=True, text=True)

    def move_test(self, moment: datetime):
        self.test_at = moment
        with closing(sqlite3.connect(self.folder / ".magnesium/map.sqlite")) as db, db:
            db.execute("UPDATE targets SET at = ? WHERE slug = ?", (moment.strftime("%Y-%m-%d %H:%M"), self.target))
