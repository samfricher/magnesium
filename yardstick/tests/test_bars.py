import unittest
from pathlib import Path
from unittest import mock

import bars
import lots
from tests.made import Made, at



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

    def test_a_form_missed_comes_back_as_itself_and_an_idea_missed_whole_as_any_of_its_forms(self):
        for missed, asked, state in (("i.one", "i.two", "FAILS"), ("i.one", "i.one", "clear"), ("i", "i.two", "clear"), ("i.one", "i", "FAILS")):
            record = Made(("i",), test_on=9)
            for form in ("i.one", "i.two"):
                record.items[form] = {"kind": "form", "title": form, "parent": "i", "added_ms": 0}
            record.answer(missed, at(1), "wrong")
            record.answer(asked, at(4), "right")
            self.assertEqual(named(record, "dropped misses").state, state, (missed, asked))

    def test_copying_the_solution_the_same_day_or_being_helped_later_is_not_coming_back(self):
        for later in ({"when": at(1, 8)}, {"when": at(5), "help": "step"}):
            record = Made(test_on=9)
            record.answer("a", at(1), "wrong")
            record.answer("a", mark="right", **later)
            self.assertEqual(named(record, "dropped misses").state, "FAILS", later)

    def test_a_miss_set_again_and_left_by_the_learner_or_cut_by_them_is_not_held_against_the_tutor(self):
        for change in (lambda r: r.set("a", at(4)), lambda r: r.choices.append({"item": "a", "target": "m", "choice": "cut", "at_ms": at(2)})):
            record = Made(test_on=9)
            record.answer("a", at(1), "wrong")
            change(record)
            self.assertEqual(named(record, "dropped misses").state, "nothing to check")

    def test_taking_the_missed_idea_off_the_map_does_not_hide_it(self):
        record = Made(test_on=9)
        record.answer("a", at(1), "wrong")
        del record.items["a"]
        self.assertEqual(named(record, "dropped misses").state, "FAILS")

    def test_a_repair_on_the_morning_of_an_evening_test_counts(self):
        record = Made(test_on=9)
        record.targets["m"]["at"] += " 18:00"
        record.answer("a", at(1), "wrong")
        record.answer("a", at(9, 5), "right")
        self.assertEqual(named(record, "dropped misses").state, "clear")

    def test_work_handed_in_with_no_answer_kept_from_it_fails(self):
        whole = "here are all my solutions\n\nA file for you to read: Study/p.pdf. It may be my working or material I’m learning from."
        for words in ("Photo of my working: Study/p.jpg", "Photos of my working: Study/p.jpg, Study/q.jpg", whole):
            bad, good = Made(), Made()
            for record in (bad, good):
                record.folder = FOLDER
                record.answer("a", at(1), words=words)
            bad.turn(at(1, 8), learner=words)
            self.check("lost work", bad, good)

    def test_work_marked_one_message_later_was_not_lost(self):
        record = Made()
        record.folder = FOLDER
        task = record.set("a", at(1, 1))
        record.turn(at(1, 2), learner="Photo of my working: Study/p.jpg")
        record.answer("a", at(1, 3), words="that was my answer", task=task)
        self.assertEqual(named(record, "lost work").state, "clear")

    def test_a_test_that_is_over_with_no_mark_is_named(self):
        record = Made(test_on=9)
        record.answer("a", at(1))
        self.assertEqual((bars.unmarked(record, at(9)), bars.unmarked(record, at(10))), ([], ["Midterm"]))
        record.test_marks.append({"target": "m", "got": 0, "out_of": 40, "at_ms": at(12), "turn_no": 1})
        self.assertEqual(bars.unmarked(record, at(20)), [])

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

    def test_one_of_four_ideas_done_with_help_or_added_after_the_test_earns_no_part(self):
        record = Made(test_on=9)
        parts = [{"part": "p", "marks": 10, "asks": "p", "paper": "x"}]
        record.answer("a", at(1))
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, {"p": ["a", "b", "c", "d"]})[1].share, 0.75)
        record.answer("b", at(1), help="solution")
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, {"p": ["b"]})[1].share, 1.0)
        record.items["b"]["added_ms"] = at(12)
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, {"p": ["b"]})[0].share, 1.0)

    def test_a_question_that_uses_an_idea_practises_it(self):
        record = Made()
        record.uses = {"a": ["b"]}
        record.answer("a", at(1))
        self.assertEqual(bars.paper_bars(record, "m", at(30), [{"part": "p", "marks": 1, "asks": "", "paper": "x"}], {"p": ["b"]})[1].share, 0.0)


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

class HollowMarks(unittest.TestCase):
    def bar(self, first, second, words="My answer."):
        record = Made()
        record.folder = FOLDER
        record.answer("a", at(1), words=words)
        good = {"readable": True, "mark": 1, "given": "none", "level": "test", "seen": "new", "on_item": True, "why": ""}
        with mock.patch.object(bars.marker, "marked", return_value=[{**good, **first}, {**good, **second}]):
            return bars.hollow_marks(record, "m", at(30), None)[0]

    def test_both_markers_must_object_and_need_not_give_the_same_reason(self):
        self.assertEqual(self.bar({"mark": 0}, {"given": "step"}).state, "FAILS")
        self.assertEqual(self.bar({"mark": 0}, {}).state, "clear")

    def test_a_word_that_holds_photo_is_not_a_missing_file(self):
        self.assertEqual(self.bar({"mark": 0}, {"mark": 0}, "photosynthesis makes sugar").state, "FAILS")
        self.assertEqual(self.bar({"mark": 0}, {"mark": 0}, "Photo of my working: Study/gone.jpg").state, "nothing to check")


if __name__ == "__main__":
    unittest.main()
