import hashlib
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

from record import Record, copied
from tests.made import Made, at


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
                db.executescript("CREATE TABLE meta(key, value); INSERT INTO meta VALUES('lot_seed', 'only in the log');")
                db.commit()
                self.assertTrue((store / "record.sqlite-wal").stat().st_size)
                before = bytes_of(Path(folder))
                record = Record(Path(folder))
                self.assertEqual(record.meta["lot_seed"], "only in the log")
                self.assertEqual(bytes_of(Path(folder)), before)

    def test_a_folder_with_no_record_is_said_to_have_none(self):
        with tempfile.TemporaryDirectory() as folder, self.assertRaisesRegex(SystemExit, "holds no Magnesium record"):
            Record(Path(folder))

    def test_a_missing_file_is_not_made(self):
        with tempfile.TemporaryDirectory() as folder:
            self.assertIsNone(copied(Path(folder) / "none.sqlite", Path(folder)))
            self.assertEqual(list(Path(folder).iterdir()), [])


class WhatWasSaid(unittest.TestCase):
    def test_every_way_of_sending_a_photo_is_found(self):
        record = Made()
        record.folder = Path("/course")
        for words, names in (
            ("Photo of my working: Study/a.jpg", ["/course/Study/a.jpg"]),
            ("here\nPhotos of my working: Study/a.jpg, Study/b, c.png, /tmp/d.heic", ["/course/Study/a.jpg", "/course/Study/b, c.png", "/tmp/d.heic"]),
            ('look @"/tmp/two words.png" please', ["/tmp/two words.png"]),
            ("@/tmp/one.pdf", ["/tmp/one.pdf"]),
            ("mail me @home about photo.png", []),
        ):
            self.assertEqual([str(p) for p in record.photos(words, there=False)], names, words)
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


class WhatCountsAsTheSameIdea(unittest.TestCase):
    def test_a_form_belongs_to_the_idea_above_it_and_work_on_either_counts(self):
        record = Made(("idea",))
        record.items["idea.form"] = {"kind": "form", "title": "A way it is asked", "parent": "idea", "added_ms": 0}
        self.assertEqual((record.key("idea.form"), record.key("idea")), ("idea", "idea"))
        record.teach("idea", at(1))
        self.assertTrue(record.worked("idea.form", at(1, 0), at(1, 9)))
        self.assertFalse(record.worked("idea.form", at(2, 0), at(2, 9)))


if __name__ == "__main__":
    unittest.main()
