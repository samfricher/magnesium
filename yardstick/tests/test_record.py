import hashlib
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

from common import study_day
from record import Record, copied
from tests.made import Made, at


EMPTY = """CREATE TABLE meta(key, value); INSERT INTO meta VALUES('lot_seed', 'only in the log');
CREATE TABLE turns(turn_no, thread, target, at_ms, message, learner_event, learner_reported, reply_event); CREATE TABLE touches(turn_no, item, how);
CREATE TABLE tasks(task_no, turn_no, thread, ref, posed, closed_turn); CREATE TABLE task_items(task_no, item);
CREATE TABLE answers(answer_no, turn_no, task_no, kind, test, posed, help, source, guess, at_ms, ref); CREATE TABLE marks(answer_no, item, mark, outcome);"""


def bytes_of(folder: Path) -> dict[str, str]:
    return {str(p.relative_to(folder)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(folder.rglob("*")) if p.is_file()}


class ReadingAStore(unittest.TestCase):
    def test_an_open_store_is_read_whole_and_no_byte_of_it_changes(self):
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder) / ".magnesium"
            store.mkdir()
            with closing(sqlite3.connect(store / "record.sqlite")) as db:
                db.execute("PRAGMA journal_mode=WAL")
                db.execute("PRAGMA wal_autocheckpoint=0")
                db.executescript(EMPTY)
                db.commit()
                self.assertTrue((store / "record.sqlite-wal").stat().st_size)
                before = bytes_of(Path(folder))
                record = Record(Path(folder))
                self.assertEqual(record.meta["lot_seed"], "only in the log")
                self.assertEqual(bytes_of(Path(folder)), before)

    def test_a_folder_with_no_record_is_said_to_have_none(self):
        with tempfile.TemporaryDirectory() as folder, self.assertRaisesRegex(SystemExit, "holds no Magnesium record"):
            Record(Path(folder))

    def test_a_record_that_lacks_a_table_is_refused_and_not_read_as_empty(self):
        with tempfile.TemporaryDirectory() as folder:
            store = Path(folder) / ".magnesium"
            store.mkdir()
            with closing(sqlite3.connect(store / "record.sqlite")) as db:
                db.executescript(EMPTY + "DROP TABLE marks;")
            with self.assertRaisesRegex(SystemExit, "has no marks"):
                Record(Path(folder))

    def test_a_missing_file_is_not_made(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertIsNone(copied(Path(folder) / "none.sqlite", Path(folder)))
            self.assertEqual(list(Path(folder).iterdir()), [])


class WhatWasSaid(unittest.TestCase):
    def test_every_wording_the_window_uses_for_a_file_is_found(self):
        record = Made()
        record.folder = Path("/course")
        for words, names, work in (
            ("Photo of my working: Study/a.jpg", ["/course/Study/a.jpg"], True),
            ("here\nPhotos of my working: Study/a.jpg, Study/b, c.png, /tmp/d.heic", ["/course/Study/a.jpg", "/course/Study/b, c.png", "/tmp/d.heic"], True),
            ("Files of my working: Study/a.hs, Study/b.pdf", ["/course/Study/a.hs", "/course/Study/b.pdf"], True),
            ("here are all my solutions.\n\nA file for you to read: Study/x.pdf. It may be my working or material I’m learning from.", ["/course/Study/x.pdf"], True),
            ("what is on slide 4?\n\nA file for you to read: Study/x.pdf. It may be my working or material I’m learning from.", ["/course/Study/x.pdf"], False),
            ('look @"/tmp/two words.png" please', ["/tmp/two words.png"], False),
            ("@/tmp/one.pdf here is my answer", ["/tmp/one.pdf"], True),
            ("mail me @home about photosynthesis", [], False),
        ):
            self.assertEqual(([str(p) for p in record.sent(words)], record.hands_in(words)), (names, work), words)
        self.assertEqual(record.photos("Photo of my working: Study/a.jpg"), [])

    def test_an_answer_sent_in_two_messages_is_read_whole(self):
        record = Made()
        record.set("a", at(1, 1))
        record.word("learner", "First half.", at(1, 1.5))
        record.answer("a", at(1, 2), words="Second half.", task=1)
        self.assertEqual(record.said(record.answers[0]), "First half.\n\nSecond half.")

    def test_nothing_after_a_moment_is_seen_from_that_moment(self):
        record = Made()
        for day in (1, 2, 3):
            record.answer("a", at(day))
        record.items["late"] = {"kind": "idea", "title": "Late", "parent": None, "added_ms": at(3)}
        record.until(at(2, 5))
        self.assertEqual((len(record.answers), "late" in record.items), (1, False))
        self.assertTrue(all(t["at_ms"] < at(2, 5) for t in record.turns.values()))

    def test_an_answer_dated_back_by_a_later_turn_is_not_seen_before_that_turn(self):
        record = Made()
        record.answer("a", at(5))
        record.answers[0]["at_ms"] = at(1)
        record.until(at(3))
        self.assertEqual(record.answers, [])

    def test_a_day_is_as_long_as_the_clocks_make_it_and_an_odd_test_date_is_no_date(self):
        record = Made()
        begin, end = record.day_of(at(5))
        self.assertEqual(record.day_of(end)[0], end)
        self.assertLess(begin, end)
        record.targets["m"]["at"] = "some time in May"
        self.assertEqual((record.test_day("m"), record.begins("m")), (None, None))
        record.targets["m"]["at"] = "2026-05-04 09:00"
        self.assertEqual(study_day(record.begins("m")).isoformat(), "2026-05-04")


class WhatCountsAsTheSameIdea(unittest.TestCase):
    def test_a_form_belongs_to_the_idea_above_it_and_work_on_either_counts(self):
        record = Made(("idea",))
        record.items["idea.form"] = {"kind": "form", "title": "A way it is asked", "parent": "idea", "added_ms": 0}
        self.assertEqual((record.key("idea.form"), record.key("idea")), ("idea", "idea"))
        record.teach("idea", at(1))
        self.assertTrue(record.worked({"idea.form", "idea"}, at(1, 0), at(1, 9), at(2, 0)))
        self.assertFalse(record.worked({"idea.form", "idea"}, at(2, 0), at(2, 9), at(3, 0)))


if __name__ == "__main__":
    unittest.main()
