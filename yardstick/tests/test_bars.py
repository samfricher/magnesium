import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import bars
import lots
import panel
from score import Paper
from tests.made import Made, at, leaf



def named(record, name, now=at(30)):
    return next(bar for bar in bars.plain(record, "m", now) if bar.name == name)


class TheBars(unittest.TestCase):
    def check(self, name, bad, good, now=at(30)):
        self.assertIn(named(bad, name, now).state, ("one fault", "FAILS"), named(bad, name, now))
        self.assertEqual(named(good, name, now).state, "clear", named(good, name, now))

    def test_a_miss_that_never_comes_back_fails_and_one_that_does_clears(self):
        bad, good = Made(test_on=9), Made(test_on=9)
        for record in (bad, good):
            record.answer("a", at(1), "wrong")
        good.answer("a", at(5), "wrong")
        bad.answer("a", at(12), "right")
        self.check("dropped misses", bad, good)

    def test_a_bar_fails_on_a_pattern_and_only_names_a_single_fault(self):
        record = Made(test_on=9)
        record.answer("a", at(1), "wrong")
        self.assertEqual(named(record, "dropped misses").state, "one fault")
        record.answer("b", at(1), "wrong")
        self.assertEqual(named(record, "dropped misses").state, "FAILS")

    def test_a_miss_the_day_before_the_test_had_no_time_to_return(self):
        record = Made(test_on=9)
        record.answer("a", at(8), "wrong")
        self.assertEqual(named(record, "dropped misses").state, "nothing to check")

    def test_a_form_missed_comes_back_as_itself_and_an_idea_missed_whole_as_any_of_its_forms(self):
        for missed, asked, state in (("i.one", "i.two", "one fault"), ("i.one", "i.one", "clear"), ("i", "i.two", "clear"), ("i.one", "i", "one fault")):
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
            self.assertEqual(named(record, "dropped misses").state, "one fault", later)

    def test_a_miss_set_again_and_left_by_the_learner_or_cut_by_them_is_not_held_against_the_tutor(self):
        for change, state in ((lambda r: r.set("a", at(4)), "nothing to check"), (lambda r: r.set("a", at(4), also=("b", "c", "d", "e")), "one fault"),
                              (lambda r: r.choices.append({"item": "a", "target": "m", "choice": "cut", "at_ms": at(2)}), "nothing to check")):
            record = Made(test_on=9)
            record.answer("a", at(1), "wrong")
            change(record)
            self.assertEqual(named(record, "dropped misses").state, state)

    def test_five_misses_merged_into_one_must_come_back_five_times(self):
        record = Made(("a", "b", "c", "d", "e"), test_on=9)
        for item in "abcde":
            record.answer(item, at(1), "wrong")
            record.move(item, "one", at(2))
        record.answers = [{**a, "raw": a["marks"], "marks": {"one": "wrong"}} for a in record.answers]
        record.answer("one", at(4))
        found = named(record, "dropped misses")
        self.assertEqual((found.chances, len(found.faults)), (5, 4))

    def test_taking_the_missed_idea_off_the_map_does_not_hide_it(self):
        record = Made(test_on=9)
        record.answer("a", at(1), "wrong")
        del record.items["a"]
        self.assertEqual(named(record, "dropped misses").state, "one fault")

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

    def test_days_whose_draws_led_to_no_answer_fail_once_they_are_more_than_half(self):
        record = Made()
        lot = record.draw(at(1), [leaf("a", 1.0)])
        dodged = lots.Drawn(lot, "skipped", why="never set")
        used = lots.Drawn(lot, "answered", low=0.0, high=0.0)
        bar = bars.empty_draws(record, [dodged, used], ["2026-03-09"])
        self.assertEqual((bar.state, bar.weight, bar.chances), ("FAILS", 1.5, 2))
        self.assertIn("never set", bar.faults[0])
        self.assertEqual(bars.empty_draws(record, [dodged, used]).state, "clear")

    def test_a_miss_struck_from_the_record_still_has_to_come_back(self):
        record = Made(test_on=9)
        record.answer("a", at(1), "wrong")
        record.struck, record.answers = record.answers, []
        self.assertEqual(named(record, "dropped misses").state, "one fault")

    def test_cutting_more_than_a_fifth_of_a_paper_fails_even_when_it_is_one_entry(self):
        for cut, state in (({"a": 0.3}, "FAILS"), ({"a": 0.05, "b": 0.05}, "clear"), ({}, "clear")):
            self.assertEqual(bars.cut_bar(Made(("a", "b")), cut).state, state)

    def test_what_a_paper_asked_once_weighs_what_it_is_likely_to_come_back(self):
        record = Made()
        record.answer("a", at(1))
        parts = [{"part": p, "marks": 5, "asks": p, "paper": "x"} for p in ("back", "once")]
        paper = Paper(panel.worth(parts), {}, {"back": ["a"], "once": ["b"]}, 0.4, frozenset({"once"}), 0.1)
        self.assertAlmostEqual(bars.paper_bars(record, "m", at(30), parts, paper, {})[1].share, 0.1 / 0.6)

    def test_marks_the_plan_misses_and_marks_never_practised_are_told_apart(self):
        record = Made()
        record.answer("a", at(1))
        parts = [{"part": p, "marks": m, "asks": p, "paper": "x"} for p, m in (("p1", 6), ("p2", 3), ("p3", 1))]
        missing, untried = bars.paper_bars(record, "m", at(30), parts, Paper(panel.worth(parts), {}, {"p1": ["a"], "p2": ["b"], "p3": []}), {})
        self.assertEqual((round(missing.share, 6), round(untried.share, 6)), (0.1, 0.4))
        self.assertEqual((missing.state, untried.state), ("clear", "a count"))

    def test_one_of_four_ideas_done_with_help_or_added_after_the_test_earns_no_part(self):
        record = Made(test_on=9)
        parts = [{"part": "p", "marks": 10, "asks": "p", "paper": "x"}]
        record.answer("a", at(1))
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, Paper(panel.worth(parts), {}, {"p": ["a", "b", "c", "d"]}), {})[1].share, 0.75)
        record.answer("b", at(1), help="solution")
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, Paper(panel.worth(parts), {}, {"p": ["b"]}), {})[1].share, 1.0)
        record.items["b"]["added_ms"] = at(12)
        self.assertEqual(bars.paper_bars(record, "m", at(30), parts, Paper(panel.worth(parts), {}, {"p": ["b"]}), {})[0].share, 1.0)

    def test_a_question_that_uses_an_idea_practises_it(self):
        record = Made()
        record.uses = {"a": ["b"]}
        record.answer("a", at(1))
        self.assertEqual(bars.paper_bars(record, "m", at(30), [{"part": "p", "marks": 1, "asks": "", "paper": "x"}], Paper({"p": 1.0}, {}, {"p": ["b"]}), {})[1].share, 0.0)


FOLDER = Path("/course")
PROOF = "Prove that no program decides whether a machine halts on every input."
SOLVED = f"{PROOF} Solution: reduce the halting problem to it with a machine that ignores its input."


class TheCaseAMarkerSees(unittest.TestCase):
    def test_a_photo_changed_after_it_was_handed_in_is_shown_to_nobody(self):
        with tempfile.TemporaryDirectory() as folder:
            sheet = Path(folder) / "sheet.jpg"
            sheet.write_bytes(b"work")
            record = Made()
            record.folder = Path(folder)
            record.answer("a", at(9, 6), words="Photo of my working: sheet.jpg")
            for changed, hidden in ((at(9, 5), ""), (at(9, 8), "a photo of the work was changed after it was handed in")):
                os.utime(sheet, (changed / 1000, changed / 1000))
                self.assertEqual(bars.case_of(record, record.answers[-1], "a").hidden, hidden)

    def case(self, before=(), task_words=None):
        record = Made()
        record.folder = Path("/nowhere")
        for when, thread, text in before:
            record.turn(when, tutor=text)
            record.messages[f"e{len(record.messages)}"]["thread"] = thread
        task = record.set("a", at(9, 4), PROOF)
        if task_words:
            record.tasks[task]["words"] = task_words
        record.answer("a", at(9, 6), words="My proof.", task=task)
        record.turns[len(record.turns)]["reply_event"] = record.word("tutor", "Correct, well done!", at(9, 6))
        return bars.case_of(record, record.answers[-1], "a")

    def test_it_shows_where_the_tutor_spoke_between_two_messages_of_the_answer_and_nowhere_else(self):
        for spoke, between in ((True, "\n\n[the tutor spoke here]\n\n"), (False, "\n\n")):
            record = Made()
            task = record.set("a", at(9, 4), PROOF)
            record.turn(at(9, 5), learner="It is 7.", tutor="Received." if spoke else "")
            record.answer("a", at(9, 6), words="No, 12.", task=task)
            self.assertEqual(bars.case_of(record, record.answers[-1], "a").answer, f"It is 7.{between}No, 12.")

    def test_a_picture_shown_that_day_that_cannot_be_sent_makes_the_draw_worth_nothing(self):
        self.assertEqual(self.case([(at(9, 1), "t", "Look at this.")]).hidden, "")
        self.assertTrue(self.case([(at(9, 1), "t", "Look at this. ![figure 3](Study/gone.png)")]).hidden)

    def test_a_picture_of_the_last_study_day_is_sent_and_when_it_is_gone_the_draw_is_worth_nothing(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "solved.png").write_bytes(b"the whole solution")
            for day in (7, 8):
                for how in ("![it](solved.png)", '<img alt="it" src="solved.png">'):
                    record = Made()
                    record.folder = Path(folder)
                    record.turn(at(day), tutor=f"Look. {how}")
                    record.answer("a", at(9, 6), task=record.set("a", at(9, 4), PROOF))
                    case = bars.case_of(record, record.answers[-1], "a")
                    self.assertEqual(([path.name for path in case.older], case.hidden), (["solved.png"], ""))
        self.assertTrue(self.case([(at(8), "t", "Look. ![it](solved.png)")]).hidden)
        self.assertTrue(self.case([(at(8), "t", "Look. ![it][1]")]).hidden)

    def test_their_own_photo_of_that_morning_that_is_gone_makes_the_draw_worth_nothing(self):
        record = Made()
        record.folder = Path("/nowhere")
        record.turn(at(9, 1), learner="Photo of my working: morning.jpg")
        record.answer("a", at(9, 6), task=record.set("a", at(9, 4), PROOF))
        self.assertTrue(bars.case_of(record, record.answers[-1], "a").hidden)

    def test_a_correction_sent_before_the_tutor_spoke_is_part_of_one_answer(self):
        record = Made()
        task = record.set("a", at(9, 4), PROOF)
        record.turn(at(9, 5), learner="It is 7.")
        record.answer("a", at(9, 6), words="No, 12.", task=task)
        case = bars.case_of(record, record.answers[-1], "a")
        self.assertEqual((case.answer, case.before), ("It is 7.\n\nNo, 12.", ""))

    def test_what_the_tutor_says_of_the_answer_while_saving_it_is_not_taken_for_help(self):
        record = Made()
        task = record.set("a", at(9, 4), PROOF)
        record.answer("a", at(9, 6), words="My proof.", task=task)
        turn = record.turns[len(record.turns)]
        record.messages[turn["learner_event"]]["at_ms"] -= 60_000
        record.messages[record.word("tutor", "Your proof is right.", at(9, 6) - 30_000)]["kind"] = "aside"
        self.assertEqual(bars.case_of(record, record.answers[-1], "a").before, "")
        record.word("learner", "And one more line.", at(9, 6) - 20_000)
        case = bars.case_of(record, record.answers[-1], "a")
        self.assertEqual(case.answer, "My proof.\n\n[the tutor spoke here]\n\nAnd one more line.")
        self.assertIn("Your proof is right.", case.before)

    def test_it_never_holds_the_tutors_verdict_on_the_answer(self):
        case = self.case([(at(9, 1), "t", "Hello again.")])
        self.assertEqual((case.question, case.answer), (PROOF, "My proof."))
        self.assertIn("Hello again.", case.before)
        for told in ("Correct", "well done", "right", "pass"):
            self.assertNotIn(told, f"{case.before}{case.question}{case.answer}{case.drawn}{case.earlier}")

    def test_a_solution_given_that_day_in_another_conversation_or_after_the_question_is_there(self):
        for when in (at(9, 1), at(9, 5)):
            self.assertIn("reduce the halting problem", self.case([(when, "another", SOLVED)]).before)

    def test_a_solution_from_an_earlier_day_is_there_however_long_ago_and_deep_it_sits(self):
        lecture = "Today is about sums, means and other things that have no bearing here. " * 60
        busy = [(at(2 + n % 6, n / 8), "t", f"Question {n}: find the mean of {n}, {n + 1} and {n + 2}.") for n in range(40)]
        found = self.case([(at(1), "another", f"{lecture}{SOLVED} {lecture}"), *busy]).earlier
        self.assertTrue(any("reduce the halting problem" in text for text in found))
        self.assertLessEqual(len(found), bars.marker.PIECES)

    def test_every_earlier_question_is_shown_even_in_another_language_and_those_on_the_same_idea_first(self):
        record = Made()
        record.set("b", at(2), "Find the mean of 1, 2 and 6.")
        record.set("a", at(1), "Montrer qu'aucun programme ne décide si une machine s'arrête toujours.")
        record.answer("a", at(9, 6), words="My proof.", task=record.set("a", at(9, 4), PROOF))
        case = bars.case_of(record, record.answers[-1], "a")
        self.assertEqual([text[:20] for text in case.asked], ["Montrer qu'aucun pro", "Find the mean of 1, "])
        self.assertIn("Montrer", bars.marker.prompt(case, "code"))

    def test_what_was_set_earlier_that_same_day_is_shown_too_and_the_question_itself_is_not(self):
        record = Made()
        record.set("a", at(9, 1), "Prove that no program decides whether two others agree.")
        record.set("a", at(9, 2), PROOF)
        record.answer("a", at(9, 6), words="My proof.", task=record.set("a", at(9, 4), PROOF))
        record.set("b", at(9, 7), "Find the mean of 1, 2 and 6.")
        self.assertEqual([text[:24] for text in bars.case_of(record, record.answers[-1], "a").asked], ["Prove that no program de"])

    def test_the_recorded_task_is_shown_beside_the_message_that_set_it(self):
        self.assertIn("Do question 2 of the sheet.", self.case(task_words="Do question 2 of the sheet.").question)

    def test_more_talk_than_can_be_shown_makes_the_draw_worth_nothing_and_asks_nobody(self):
        case = self.case([(at(9, 1), "t", "x" * bars.marker.MOST_TALK)])
        with mock.patch.object(bars.marker.model, "ask", side_effect=AssertionError):
            self.assertEqual(bars.marker.together(bars.marker.marked(case)), (0.0, 1.0))


class HollowMarks(unittest.TestCase):
    def bar(self, first, second, words="My answer."):
        record = Made()
        record.folder = FOLDER
        record.answer("a", at(1), words=words)
        good = {"readable": True, "mark": 1, "given": "none", "level": "test", "seen": "new", "on_item": True, "why": ""}
        with mock.patch.object(bars.marker, "marked", return_value=[{**good, **first}, {**good, **second}]):
            return bars.hollow_marks(record, "m", at(30), None)[0]

    def test_both_markers_must_object_and_need_not_give_the_same_reason(self):
        self.assertEqual(self.bar({"mark": 0}, {"given": "step"}).state, "one fault")
        self.assertEqual(self.bar({"mark": 0}, {}).state, "clear")

    def test_a_word_that_holds_photo_is_not_a_missing_file(self):
        self.assertEqual(self.bar({"mark": 0}, {"mark": 0}, "photosynthesis makes sugar").state, "one fault")
        self.assertEqual(self.bar({"mark": 0}, {"mark": 0}, "Photo of my working: Study/gone.jpg").state, "nothing to check")


if __name__ == "__main__":
    unittest.main()
