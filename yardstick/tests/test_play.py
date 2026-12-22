import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from datetime import datetime
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import play
from course_world import World

HOUR = 3_600_000


class TheWindow(unittest.TestCase):
    def test_every_agent_is_told_the_simulated_day(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            (root / "ahead").write_text(str(400 * 24 * HOUR))
            (root / "claude").write_text(f"#!{sys.executable} -I\nimport json, sys\nprint(json.dumps(sys.argv[1:]))\n")
            (root / "tutor").write_text(play.AGENT.format(ahead=str(root / "ahead"), claude=str(root / "claude"), model="m", effort="low"))
            for name in ("claude", "tutor"):
                (root / name).chmod(0o755)
            agents = json.dumps({"planner": {"prompt": "Plan.", "tools": []}, "lookup": {"prompt": "Look."}})
            said = json.loads(subprocess.run([str(root / "tutor"), "-p", "--agents", agents, "--agent", "planner"], capture_output=True, text=True, check=True).stdout)
        told = json.loads(said[2])
        self.assertTrue(all(agent["prompt"].startswith("It is ") for agent in told.values()))
        self.assertTrue(told["planner"]["prompt"].endswith("\n\nPlan."))
        self.assertEqual((told["planner"]["tools"], said[3:]), ([], ["--agent", "planner"]))

    def test_a_window_that_never_opens_leaves_no_sign_in_behind(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            args = SimpleNamespace(play=root / "play", courses=root, course="c", at="2027-02-01T15:00", days=7, binary=root / "magnesium")
            course = SimpleNamespace(test_at=datetime(2027, 1, 1, 9))
            world = SimpleNamespace(home=root / "home", left_out=[])
            player = mock.Mock(**{"poll.return_value": None})
            with mock.patch.multiple(play, outside_instructions=mock.DEFAULT, courses=lambda _: {"c": course}, World=lambda *a, **k: world, opened=lambda *a: player,
                                     answered=mock.Mock(side_effect=SystemExit("no window"))), self.assertRaises(SystemExit):
                play.start(args)
            player.terminate.assert_called_once()
            self.assertFalse((world.home / "Library/Keychains").is_symlink())


class TheMaterials(unittest.TestCase):
    def test_a_file_changed_after_the_starting_day_is_left_out(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            source = root / "source"
            source.mkdir()
            as_of = datetime.fromisoformat("2026-12-17T12:30:00-05:00")
            for name, text, at in (("same.pdf", "same", 1), ("plan.md", "topics done", 1), ("old.png", "old", -1), ("new.png", "new", 1)):
                (source / name).write_text(text)
                os.utime(source / name, (as_of.timestamp() + at, as_of.timestamp() + at))
            sha = lambda text: hashlib.sha256(text.encode()).hexdigest()
            with closing(sqlite3.connect(root / "map.sqlite")) as db, db:
                db.execute("CREATE TABLE files (path TEXT, content_sha256 TEXT)")
                db.executemany("INSERT INTO files VALUES (?, ?)", [("same.pdf", sha("same")), ("plan.md", sha("nothing done")), ("old.png", None), ("new.png", None), ("gone.pdf", sha(""))])
            world = World.__new__(World)
            world.course, world.folder = SimpleNamespace(map=root / "map.sqlite", materials=source, as_of=as_of), root / "folder"
            self.assertEqual(world.place_materials(), ["plan.md", "new.png", "gone.pdf"])
            self.assertEqual(sorted(p.name for p in world.folder.iterdir()), ["old.png", "same.pdf"])


if __name__ == "__main__":
    unittest.main()
