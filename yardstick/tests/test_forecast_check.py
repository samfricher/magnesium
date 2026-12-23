import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

import forecast_check
from replay_record import schema


def store_with(folder: Path, answers: list[tuple], touches: list[tuple] = ()) -> Path:
    store = folder / ".magnesium"
    store.mkdir(parents=True)
    with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
        db.executescript(schema())
        turns = {}
        for at, day, *_ in [*answers, *touches]:
            if at not in turns:
                turns[at] = db.execute("INSERT INTO turns(turn_id, thread, at_ms, day, message, learner_reported, record_json) VALUES(?, 't', ?, ?, 'answer', 1, '{}')", (f"t{at}", at, day)).lastrowid
        for n, (at, day, item, mark, helped) in enumerate(answers):
            number = db.execute("INSERT INTO answers(answer_id, turn_no, kind, posed, help, source, at_ms, day) VALUES(?, ?, 'practice', 'as_source', ?, 'closed', ?, ?)", (f"a{n}", turns[at], helped, at, day)).lastrowid
            db.execute("INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?, ?, ?, 'missed', '')", (number, item, mark))
        for at, _, item in touches:
            db.execute("INSERT INTO touches(turn_no, item, how) VALUES(?, ?, 'explained')", (turns[at], item))
    return store


class TheAnswers(unittest.TestCase):
    def found(self, answers, touches=()):
        with tempfile.TemporaryDirectory() as root:
            return [(a["item"], a["day"], a["right"]) for a in forecast_check.later_day_answers(store_with(Path(root), answers, touches))]

    def test_a_wrong_answer_explained_in_the_same_turn_still_counts(self):
        answers = [(1, "2027-01-01", "add", "wrong", "none"), (100, "2027-01-02", "add", "wrong", "none")]
        self.assertEqual(self.found(answers, [(100, "2027-01-02", "add")]), [("add", "2027-01-02", False)])

    def test_only_the_first_unaided_answer_of_a_later_day_counts(self):
        answers = [(1, "2027-01-01", "add", "right", "none"), (100, "2027-01-02", "add", "right", "hint"), (101, "2027-01-02", "add", "right", "none"),
                   (200, "2027-01-03", "add", "right", "none"), (201, "2027-01-03", "add", "wrong", "none")]
        self.assertEqual(self.found(answers), [("add", "2027-01-03", True)])

    def test_an_answer_after_the_idea_was_taught_that_morning_is_no_recall(self):
        answers = [(1, "2027-01-01", "add", "wrong", "none"), (101, "2027-01-02", "add", "right", "none")]
        self.assertEqual(self.found(answers, [(100, "2027-01-02", "add")]), [])

    def test_an_answer_struck_out_and_put_back_counts_again(self):
        answers = [(1, "2027-01-01", "add", "wrong", "none"), (100, "2027-01-02", "add", "right", "none")]
        with tempfile.TemporaryDirectory() as root:
            store = store_with(Path(root), answers)
            with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                db.execute("CREATE TABLE IF NOT EXISTS answer_strikes(strike_no INTEGER PRIMARY KEY, answer_no INTEGER, struck INTEGER, at_ms INTEGER)")
            for struck, left in ((1, 0), (0, 1)):
                with closing(sqlite3.connect(store / "record.sqlite")) as db, db:
                    db.execute("INSERT INTO answer_strikes(answer_no, struck, at_ms) VALUES(2, ?, 0)", (struck,))
                self.assertEqual(len(forecast_check.later_day_answers(store)), left)


class TheVerdict(unittest.TestCase):
    def rows(self, days, new, old):
        return forecast_check.with_running_share([{"course": "c", "item": f"i{d}", "day": f"2027-01-{d + 1:02}", "at_ms": d, "right": d % 3 == 0, "new": new(d % 3 == 0), "old": old(d % 3 == 0)} for d in range(days)])

    def test_the_closer_scheduler_is_named(self):
        said = forecast_check.text(self.rows(12, lambda right: 0.8 if right else 0.2, lambda right: 0.5), ["new", "old"])
        self.assertIn("The new scheduler is closer.", said)
        said = forecast_check.text(self.rows(12, lambda right: 0.5, lambda right: 0.8 if right else 0.2), ["new", "old"])
        self.assertIn("The old scheduler is closer.", said)

    def test_answers_without_a_forecast_are_counted_out_loud(self):
        rows = self.rows(4, lambda right: 0.8, lambda right: 0.5)
        rows[0]["new"] = None
        self.assertIn("1 more such answers are left out", forecast_check.text(rows, ["new", "old"]))

    def test_two_mornings_settle_nothing(self):
        self.assertIn("Not settled.", forecast_check.text(self.rows(2, lambda right: 0.8 if right else 0.2, lambda right: 0.5), ["new", "old"]))


if __name__ == "__main__":
    unittest.main()
