import json
import sqlite3
import subprocess
import tempfile
import unittest
from contextlib import closing
from datetime import datetime
from pathlib import Path
from unittest import mock

import forecast_check
import lesson_check
import lesson_faults
import mark_check
import model
from common import load
from earlier import DAY_TURNS_AT, study_day

HOUR = 3_600_000
DAY = study_day(datetime.fromtimestamp(101 * 3600).astimezone()).isoformat()
NIGHT_BEFORE = int((datetime.fromisoformat(DAY).astimezone() + DAY_TURNS_AT).timestamp() * 1000) - HOUR
SCHEMA = """
CREATE TABLE messages(message_no INTEGER PRIMARY KEY, event_id TEXT, thread TEXT, speaker TEXT, text TEXT, occurred_ms INTEGER, captured_ms INTEGER);
CREATE TABLE turns(turn_no INTEGER PRIMARY KEY, thread TEXT, learner_event TEXT, reply_event TEXT, at_ms INTEGER, day TEXT);
CREATE TABLE tasks(task_no INTEGER PRIMARY KEY, turn_no INTEGER);
CREATE TABLE task_words(task_no INTEGER PRIMARY KEY, text TEXT);
CREATE TABLE answers(answer_no INTEGER PRIMARY KEY, task_no INTEGER, turn_no INTEGER, day TEXT, at_ms INTEGER, help TEXT, guess INTEGER DEFAULT 0);
CREATE TABLE marks(answer_no INTEGER, item TEXT, outcome TEXT, mark TEXT, source TEXT DEFAULT 'closed', why TEXT DEFAULT '');
CREATE TABLE touches(turn_no INTEGER, item TEXT, how TEXT);
CREATE TABLE item_moves(move_no INTEGER PRIMARY KEY, item TEXT, moved_to TEXT);
"""


class Forecasts(unittest.TestCase):
    def found(self, answers, touches=()):
        with tempfile.TemporaryDirectory() as root:
            with closing(sqlite3.connect(Path(root) / "record.sqlite")) as db, db:
                db.executescript(SCHEMA)
                for at, day in sorted({(row[0], row[1]) for row in [*answers, *touches]}):
                    db.execute("INSERT INTO turns(turn_no, thread, at_ms, day) VALUES (?, 't', ?, ?)", (at, at, day))
                for n, (at, day, mark, helped) in enumerate(answers, 1):
                    db.execute("INSERT INTO answers(answer_no, turn_no, day, at_ms, help) VALUES (?, ?, ?, ?, ?)", (n, at, day, at, helped))
                    db.execute("INSERT INTO marks(answer_no, item, mark) VALUES (?, 'add', ?)", (n, mark))
                db.executemany("INSERT INTO touches VALUES (?, 'add', 'explained')", [(at,) for at, _ in touches])
            return [(a["day"], a["right"]) for a in forecast_check.later_day_answers(Path(root))]

    def test_only_the_first_unaided_answer_of_a_later_day_is_recall(self):
        first, morning = (1, "2027-01-01", "wrong", "none"), (100, "2027-01-02", "right", "none")
        self.assertEqual(self.found([first, morning, (101, "2027-01-02", "wrong", "none")]), [("2027-01-02", True)])
        self.assertEqual(self.found([first, (100, "2027-01-02", "right", "hint"), (101, "2027-01-02", "right", "none")]), [])
        self.assertEqual(self.found([first, morning], touches=[(99, "2027-01-02")]), [])

    def test_an_answer_kept_in_the_old_tables_is_a_first_meeting(self):
        with tempfile.TemporaryDirectory() as root:
            store, later = Path(root), int(datetime(2027, 1, 5, 12).timestamp() * 1000)
            with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                db.executescript(SCHEMA + "CREATE TABLE earlier_answers(answer TEXT, answered_ms INTEGER);")
                db.execute("INSERT INTO earlier_answers VALUES ('old', ?)", (later - 48 * HOUR,))
                db.execute("INSERT INTO answers VALUES (1, 1, 1, '2027-01-05', ?, 'none', 0)", (later,))
                db.execute("INSERT INTO marks(answer_no, item, mark) VALUES (1, 'rate', 'right')")
            with closing(sqlite3.connect(store / "map.sqlite")) as db, db:
                db.execute("CREATE TABLE earlier_placements(answer TEXT, item TEXT)")
                db.execute("INSERT INTO earlier_placements VALUES ('old', 'rate')")
            self.assertEqual([a["day"] for a in forecast_check.later_day_answers(store)], ["2027-01-05"])

    def test_the_closer_scheduler_is_named_and_two_mornings_settle_nothing(self):
        def said(days):
            rows = [{"course": "c", "item": f"i{d}", "day": f"2027-01-{d + 1:02}", "at_ms": d, "right": d % 3 == 0, "new": 0.2 + 0.6 * (d % 3 == 0), "old": 0.5} for d in range(days)]
            return forecast_check.text(forecast_check.with_running_share(rows), ["new", "old"])

        self.assertIn("The new scheduler is closer.", said(12))
        self.assertIn("Not settled.", said(2))


class Marks(unittest.TestCase):
    def passes(self, answer):
        with tempfile.TemporaryDirectory() as root:
            store = Path(root) / ".magnesium"
            store.mkdir()
            said = [("m0", "tutor", "Last night we did rates.", NIGHT_BEFORE), ("m1", "tutor", "Here is how a rate is found.", 100 * HOUR), ("m2", "learner", "ready", 101 * HOUR),
                    ("m3", "tutor", "Find the rate.", 101 * HOUR + 1), ("m4", "learner", answer, 102 * HOUR), ("m5", "tutor", "Right.", 102 * HOUR + 1)]
            with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                db.executescript(SCHEMA)
                db.executemany("INSERT INTO messages(event_id, thread, speaker, text, occurred_ms, captured_ms) VALUES (?, 't', ?, ?, ?, 0)", said)
                db.executemany("INSERT INTO turns VALUES (?, 't', ?, ?, ?, ?)", [(1, "m2", "m3", 101 * HOUR, DAY), (2, "m4", "m5", 102 * HOUR, DAY)])
                db.execute("INSERT INTO tasks VALUES (1, 1)")
                db.executemany("INSERT INTO answers(answer_no, task_no, turn_no, day, at_ms, help) VALUES (?, 1, 2, 'd', ?, ?)", [(n, 102 * HOUR, "hint" if n == 2 else "none") for n in (1, 2, 3)])
                db.executemany("INSERT INTO marks(answer_no, item, outcome) VALUES (?, ?, ?)", [(1, "rate", "pass"), (2, "helped", "pass"), (3, "missed", "miss")])
            with closing(sqlite3.connect(store / "map.sqlite")) as db, db:
                db.executescript("CREATE TABLE items(id TEXT, title TEXT, parent TEXT); CREATE TABLE targets(slug TEXT);")
                db.executemany("INSERT INTO items VALUES (?, ?, ?)", [("top", "Rates", None), ("rate", "Find one", "top")])
            return mark_check.passes(Path(root))

    def test_it_takes_unhelped_passes_that_stand_and_what_was_said_around_them(self):
        [one] = self.passes("It is 3.")
        self.assertEqual((one["item"], one["idea"], one["question"], one["between"]), ("rate", "Rates: Find one", "Find the rate.", "LEARNER: It is 3."))
        self.assertEqual(one["before"], "TUTOR: Here is how a rate is found.\n\nLEARNER: ready")

    def test_an_answer_whose_photo_is_gone_is_never_judged(self):
        [one] = self.passes("Photos of my working: Study/one.jpg, Study/two.jpg")
        self.assertEqual(one["missing"], 2)
        with mock.patch.object(mark_check.model, "ask", side_effect=AssertionError("asked")):
            self.assertEqual(mark_check.judged(one, Path("unused")), [])


class Lessons(unittest.TestCase):
    def row(self, side, moment, upheld):
        return {"side": side, "moment": moment, "faults": [[{"upheld": n < upheld} for n in range(max(upheld, 1))]]}

    def test_only_upheld_faults_count_and_the_same_slip_counts_once(self):
        fault = {"kind": "false", "quote": "6.2", "why": "Linearizability is section 7.2"}
        told = [{"n": 1, "check": "", "same_as": 0, "upheld": True}, {"n": 2, "check": "", "same_as": 1, "upheld": True}]
        with tempfile.TemporaryDirectory() as root, mock.patch.object(lesson_faults.model, "ask", lambda prompt, shape, *_: {"faults": told if shape == lesson_faults.UPHELD else [fault]}):
            (Path(root) / "contents.txt").write_text("6.2 Linearizability 63\n7.2 The Raft consensus algorithm 74\n")
            found = lesson_faults.faults(Path(root), [], "what next?", "Read 6.2.", [], Path(root) / "kept")
        self.assertEqual([f["upheld"] for f in found], [True, False])

    def test_tutors_are_compared_on_the_moments_both_answered_and_one_settles_nothing(self):
        rows = [r for n in range(6) for r in (self.row("new", f"m{n}", 0), self.row("old", f"m{n}", 1))]
        self.assertIn("The new tutor makes fewer faults.", lesson_check.compare(rows))
        self.assertIn("Not settled.", lesson_check.compare([*rows[:2], self.row("new", "b", 2), {"side": "old", "moment": "b", "run": 1, "error": "it stopped"}]))

    def test_each_planted_fault_changes_a_good_reply_to_a_moment_that_exists(self):
        spec, known = load(lesson_check.PLANTED), {scene["id"] for scene in load(lesson_check.BOOKS)["scenes"]}
        self.assertEqual(set(spec["replies"]), known)
        for one in spec["planted"]:
            reply = spec["replies"][one["moment"]]
            self.assertEqual(reply.count(one.get("was", reply)), 1, json.dumps(one)[:80])
            self.assertNotEqual(reply.replace(one.get("was", reply), one["now"]), reply, json.dumps(one)[:80])


class Judges(unittest.TestCase):
    def asked(self, code, **said):
        out = subprocess.CompletedProcess([], code, json.dumps(said) if said else "Claude AI usage limit reached", "")
        with mock.patch.object(model.subprocess, "run", return_value=out) as run, mock.patch.object(model, "PAUSE", 0):
            try:
                return model.ask("judge this", {}), run.call_count
            except RuntimeError as refused:
                return refused, run.call_count

    def test_an_answer_about_signing_in_is_an_answer_and_a_refusal_says_why(self):
        self.assertEqual(self.asked(0, structured_output={"why": "the user is not logged in"}), ({"why": "the user is not logged in"}, 1))
        self.assertIn("Claude Code is signed out", str(self.asked(1, is_error=True, result="Not logged in")[0]))
        refused, calls = self.asked(1)
        self.assertIn("usage limit reached", str(refused))
        self.assertEqual(calls, 1)
