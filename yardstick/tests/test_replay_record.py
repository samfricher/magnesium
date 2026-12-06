import sqlite3
import tempfile
import unittest
from datetime import datetime
from pathlib import Path

import replay_record


class Replay(unittest.TestCase):
    def test_outcomes_follow_the_runtime_rule(self):
        self.assertEqual(replay_record.outcome({"mark": "right", "help": "none", "cold": True})[0], "pass")
        self.assertEqual(replay_record.outcome({"mark": "right", "help": "none", "cold": False})[0], "practised")
        self.assertEqual(replay_record.outcome({"mark": "right", "help": "hint", "cold": True})[0], "helped")
        self.assertEqual(replay_record.outcome({"mark": "partly", "help": None, "cold": True})[0], "missed")

    def test_the_scratch_record_keeps_only_answers_before_the_time(self):
        attempts = [
            {"answered_at_iso": "2026-01-05T10:00:00-05:00", "answered_at": "2026-01-05 10:00", "label": "Alpha", "mark": "wrong", "help": "none"},
            {"answered_at_iso": "2026-01-06T10:00:00-05:00", "answered_at": "2026-01-06 10:00", "label": "Beta", "mark": "right", "help": "none", "cold": True},
        ]
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "record.sqlite"
            kept = replay_record.fill(path, attempts, datetime.fromisoformat("2026-01-06T00:00:00-05:00"))
            self.assertEqual(kept, 1)
            rows = sqlite3.connect(path).execute("SELECT item, mark, outcome FROM answer_items").fetchall()
            self.assertEqual(rows, [("alpha", "wrong", "missed")])

    def test_the_test_is_written_to_the_map_with_its_day_and_time(self):
        request = replay_record.test_request("2026-01-09T14:30:00-05:00")
        self.assertEqual(request["target"], "replay")
        self.assertEqual(request["facts"]["at"], "2026-01-09 14:30")


if __name__ == "__main__":
    unittest.main()
