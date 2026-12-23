import sqlite3
import tempfile
import unittest
from contextlib import closing
from datetime import datetime
from pathlib import Path
from unittest import mock

import mark_check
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
CREATE TABLE answers(answer_no INTEGER PRIMARY KEY, task_no INTEGER, turn_no INTEGER, day TEXT, at_ms INTEGER, help TEXT);
CREATE TABLE marks(answer_no INTEGER, item TEXT, outcome TEXT);
CREATE TABLE answer_strikes(strike_no INTEGER PRIMARY KEY, answer_no INTEGER, struck INTEGER);
"""


def verdict(mark=1.0, given="none", readable=True):
    return {"readable": readable, "mark": mark, "given": given, "why": "w"}


def study_folder(root: Path, answer: str) -> Path:
    folder = root / "course"
    (folder / ".magnesium").mkdir(parents=True)
    said = [("m0", "tutor", "Last night we did rates.", NIGHT_BEFORE), ("m1", "tutor", "Here is how a rate is found.", 100 * HOUR), ("m2", "learner", "ready", 101 * HOUR),
            ("m3", "tutor", "Find the rate.", 101 * HOUR + 1), ("m4", "learner", answer, 102 * HOUR), ("m5", "tutor", "Right.", 102 * HOUR + 1)]
    with closing(sqlite3.connect(folder / ".magnesium" / "record.sqlite")) as db:
        db.executescript(SCHEMA)
        db.executemany("INSERT INTO messages(event_id, thread, speaker, text, occurred_ms, captured_ms) VALUES (?, 't', ?, ?, ?, 0)", said)
        db.executemany("INSERT INTO turns VALUES (?, 't', ?, ?, ?, ?)", [(1, "m2", "m3", 101 * HOUR, DAY), (2, "m4", "m5", 102 * HOUR, DAY)])
        db.execute("INSERT INTO tasks VALUES (1, 1)")
        db.executemany("INSERT INTO answers VALUES (?, 1, 2, 'd', ?, ?)", [(1, 102 * HOUR, "none"), (2, 102 * HOUR, "hint"), (3, 102 * HOUR, "none"), (4, 102 * HOUR, "none")])
        db.executemany("INSERT INTO marks VALUES (?, ?, ?)", [(1, "rate", "pass"), (2, "helped", "pass"), (3, "struck", "pass"), (4, "missed", "miss")])
        db.execute("INSERT INTO answer_strikes(answer_no, struck) VALUES (3, 1), (1, 1), (1, 0)")
        db.commit()
    with closing(sqlite3.connect(folder / ".magnesium" / "map.sqlite")) as db:
        db.execute("CREATE TABLE items(id TEXT, title TEXT, parent TEXT)")
        db.executemany("INSERT INTO items VALUES (?, ?, ?)", [("top", "Rates", None), ("rate", "Find one", "top")])
        db.commit()
    return folder


class TheVerdict(unittest.TestCase):
    def test_a_pass_holds_up_only_when_both_judges_say_so(self):
        self.assertEqual(mark_check.settled([verdict(), verdict(0.8)]), "holds up")
        self.assertEqual(mark_check.settled([verdict(), verdict(given="step")]), "judges split")
        self.assertEqual(mark_check.settled([]), "could not be read")

    def test_weak_work_is_named_before_the_help_it_had(self):
        self.assertEqual(mark_check.reading(verdict(0.5, "step")), "not a full answer")
        self.assertEqual(mark_check.reading(verdict(1.0, "answer")), "the step was given")
        self.assertEqual(mark_check.reading(verdict(1.0, "taught")), "taught just before")
        self.assertEqual(mark_check.reading(verdict(0.0, readable=False)), "could not be read")


class TheRecord(unittest.TestCase):
    def found(self, answer: str) -> tuple[list[dict], set[str], set[str]]:
        with tempfile.TemporaryDirectory() as root:
            folder = study_folder(Path(root), answer)
            before = {str(p) for p in folder.rglob("*")}
            return mark_check.passes(folder), before, {str(p) for p in folder.rglob("*")}

    def test_it_takes_unhelped_passes_that_stand_and_what_was_said_around_them(self):
        found, before, after = self.found("It is 3.")
        self.assertEqual([(c["item"], c["idea"]) for c in found], [("rate", "Rates: Find one")])
        self.assertEqual(found[0]["before"], "TUTOR: Here is how a rate is found.\n\nLEARNER: ready")
        self.assertEqual((found[0]["question"], found[0]["between"]), ("Find the rate.", "LEARNER: It is 3."))
        self.assertEqual(before, after)

    def test_an_answer_whose_photo_is_gone_is_never_judged(self):
        found, _, _ = self.found("A file for you to read: Study/one.jpg. It may be my working or course material.")
        self.assertEqual(found[0]["missing"], 1)
        found, _, _ = self.found("Photos of my working: Study/one.jpg, Study/two.jpg")
        self.assertEqual(found[0]["missing"], 2)
        with mock.patch.object(mark_check.model, "ask", side_effect=AssertionError("asked")):
            self.assertEqual(mark_check.judged(found[0], Path("unused")), [])


class TheKnownAnswers(unittest.TestCase):
    def test_every_known_verdict_is_one_the_check_can_give(self):
        cases = load(mark_check.KNOWN)
        self.assertLessEqual({c["is"] for c in cases}, set(mark_check.VERDICTS))
        self.assertGreaterEqual(sum(c["is"] == "holds up" for c in cases), len(cases) // 3)


if __name__ == "__main__":
    unittest.main()
