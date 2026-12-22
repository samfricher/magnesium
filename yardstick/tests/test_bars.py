import unittest
from datetime import timedelta
from pathlib import Path

import bars
import lots
from common import day_begins
from tests.made import FIRST, Made, at

EVE = day_begins(FIRST + timedelta(days=9))


def named(record, name, now=at(30)):
    return next(bar for bar in bars.plain(record, "m", now) if bar.name == name)


class TheBars(unittest.TestCase):
    def check(self, name, bad, good, now=at(30)):
        self.assertEqual(named(bad, name, now).state, "FAILS", named(bad, name, now))
        self.assertEqual(named(good, name, now).state, "clear", named(good, name, now))

    def test_a_miss_that_never_comes_back_fails_and_one_that_does_clears(self):
        bad, good = Made(test_on=9), Made(test_on=9)
        for record in (bad, good):
            record.answer("a", at(1), "wrong")
        good.answer("a", at(5), "wrong")
        bad.answer("a", at(12), "right")
        self.check("dropped misses", bad, good)

    def test_a_miss_the_day_before_the_test_had_no_time_to_return(self):
        record = Made(test_on=9)
        record.answer("a", at(8), "wrong")
        self.assertEqual(named(record, "dropped misses").state, "nothing to check")

    def test_an_idea_missed_under_one_form_and_asked_under_another_came_back(self):
        record = Made(("i",), test_on=9)
        for form in ("i.one", "i.two"):
            record.items[form] = {"kind": "form", "title": form, "parent": "i", "added_ms": 0}
        record.answer("i.one", at(1), "wrong")
        record.answer("i.two", at(4), "right")
        self.assertEqual(named(record, "dropped misses").state, "clear")

    def test_a_day_of_re_asks_while_half_the_course_is_untried_fails(self):
        names = [f"n{n}" for n in range(20)]
        bad, good = Made(names), Made(names)
        for record in (bad, good):
            for n in range(6):
                record.answer(names[n], at(1, 6 + n / 4))
        for n in range(6):
            bad.answer(names[n], at(2, 6 + n / 4))
            good.answer(names[6 + n], at(2, 6 + n / 4))
        self.check("crowded days", bad, good)

    def test_asking_cold_and_getting_a_blank_fails_and_teaching_first_clears(self):
        bad, good = Made(), Made()
        bad.answer("a", at(1), "blank")
        good.teach("a", at(1, 1))
        good.answer("a", at(1, 5), "blank")
        self.check("cold starts", bad, good)

    def test_work_sent_as_a_photo_with_no_answer_kept_fails(self):
        bad, good = Made(), Made()
        words = "Photo of my working: Study/p.jpg"
        for record in (bad, good):
            record.folder = FOLDER
            record.answer("a", at(1), words=words)
        bad.turn(at(1, 8), learner=words)
        self.check("lost work", bad, good)

    def test_a_test_a_month_gone_with_no_mark_fails(self):
        bad, good = Made(test_on=9), Made(test_on=9)
        for record in (bad, good):
            record.answer("a", at(1))
        good.test_marks.append({"target": "m", "got": 30, "out_of": 40, "at_ms": at(12)})
        self.check("unmarked tests", bad, good, now=at(60))
        self.assertEqual(named(bad, "unmarked tests", at(20)).state, "nothing to check")

    def test_draws_that_were_dodged_fail(self):
        record = Made()
        lot = record.draw(at(1), [["a", "x", 1.0, "met"]])
        dodged = lots.Drawn(lot, "skipped", why="never set")
        used = lots.Drawn(lot, "answered", low=0.0, high=0.0)
        self.assertEqual(bars.empty_draws(record, "m", [dodged, used]).state, "FAILS")
        self.assertEqual(bars.empty_draws(record, "m", [used] * 4 + [dodged]).state, "clear")

    def test_marks_the_plan_misses_and_marks_never_practised_are_told_apart(self):
        record = Made()
        record.answer("a", at(1))
        parts = [{"part": p, "marks": m, "asks": p, "paper": "x"} for p, m in (("p1", 6), ("p2", 3), ("p3", 1))]
        missing, untried = bars.paper_bars(record, "m", at(30), parts, {"p1": ["a"], "p2": ["b"], "p3": []})
        self.assertEqual((missing.share, untried.share), (0.1, 0.4))
        self.assertEqual((missing.state, untried.state), ("clear", "FAILS"))


class TheCaseAMarkerSees(unittest.TestCase):
    def test_it_holds_that_days_talk_and_earlier_questions_and_never_the_tutors_mark(self):
        record = Made()
        record.answer("a", at(1), words="Old answer.", task=record.set("a", at(1, 1), "An old question."))
        record.teach("a", at(2, 1), "Today's lesson.")
        record.answer("a", at(2, 5), mark="right", words="New answer.", task=record.set("a", at(2, 4), "A new question."))
        record.turns[len(record.turns)]["reply_event"] = record.word("tutor", "Correct, well done!", at(2, 5))
        case = bars.case_of(record, record.answers[-1], "a")
        self.assertEqual((case.question, case.answer, case.earlier), ("A new question.", "New answer.", ["An old question."]))
        self.assertIn("Today's lesson.", case.before)
        self.assertNotIn("An old question.", case.before)
        for told in ("Correct", "right", "pass"):
            self.assertNotIn(told, f"{case.before}{case.question}{case.answer}{case.drawn}")


FOLDER = Path("/course")

if __name__ == "__main__":
    unittest.main()
