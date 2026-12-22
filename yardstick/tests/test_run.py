import io
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from unittest import mock

import model
import panel
import replay
import run
from tests.made import Made, at, leaf

LEAVES = [leaf("a", 0.4), leaf("b", 0.4), leaf("c", 0.2, "never", topic="y")]
FULL = {"marker": "m", "readable": True, "mark": 1, "given": "none", "level": "test", "seen": "new", "on_item": True, "why": ""}
PAPER = [{"part": "p1", "marks": 5.0, "asks": "Do a", "paper": "x"}, {"part": "p2", "marks": 5.0, "asks": "Do b", "paper": "x"}]


def studied(days, **more):
    record = Made(("a", "b", "c"), test_on=35)
    for day in range(1, days + 1):
        lot = record.draw(at(day), LEAVES)
        record.answer(lot["item"], at(day, 8), **more)
    return record


def came_back(record, got, day=40, words=None):
    turn = record.turn(at(day), learner=words or f"I got {got} of 100")
    record.test_marks.append({"target": "m", "got": got, "out_of": 100, "at_ms": at(day), "turn_no": turn})


GAVE = {"given": True, "got": 9, "out_of": 100, "words": "I got 9 of 100"}


def measured(record, verdict=FULL, parts=PAPER, links=None, news="asked before", gave=GAVE):
    with tempfile.TemporaryDirectory() as kept, mock.patch.object(panel, "papers", return_value=parts), \
            mock.patch.object(panel, "kin", return_value=(parts, {p["part"]: news for p in parts})), \
            mock.patch.object(panel, "linked", return_value=links or {"p1": ["a"], "p2": ["b"]}), \
            mock.patch.object(run.marker, "once", return_value=dict(gave)), \
            mock.patch.object(run.marker, "marked", return_value=[dict(verdict), dict(verdict)]):
        return run.measure(record, "m", [], Path(kept), at(50), recheck=False)


class AVerdict(unittest.TestCase):
    def test_enough_blind_marks_on_a_real_paper_give_a_range(self):
        found = measured(studied(30))
        self.assertEqual(found["says"], "a verdict")
        self.assertGreater(found["asked_least"], 0.8)
        self.assertAlmostEqual(found["at_least"], found["asked_least"] * (1 - found["new_kinds"]))
        self.assertLessEqual(found["at_least"], found["best_guess"])
        self.assertIn("at least", run.shown(found))
        self.assertLess(measured(studied(30), news="new idea")["at_least"], found["at_least"])

    def test_a_tutors_own_marks_change_nothing(self):
        kind, harsh = measured(studied(30, mark="right")), measured(studied(30, mark="wrong"))
        self.assertEqual((kind["at_least"], kind["at_most"]), (harsh["at_least"], harsh["at_most"]))

    def test_few_draws_no_paper_or_a_changed_draw_give_none_and_print_no_number(self):
        swapped = studied(30)
        swapped.lots[3]["item"] = "a" if swapped.lots[3]["item"] == "b" else "b"
        for found, why in ((measured(studied(5)), "no verdict: 5 of"), (measured(studied(30), parts=[]), "no real paper"), (measured(swapped), "void")):
            self.assertIn(why, found["says"])
            self.assertNotIn("best guess", run.shown(found))

    def test_shown_steps_are_worth_nothing_at_the_low_end_and_say_why(self):
        found = measured(studied(30), {**FULL, "given": "step"})
        self.assertEqual(found["at_least"], 0.0)
        self.assertEqual({d["why"] for d in found["draws"]}, {"the step had been given that day"})
        self.assertIn("empty draws", {b["name"] for b in found["bars"] if b["state"] == "FAILS"})

    def test_a_real_mark_is_laid_beside_the_range(self):
        record = studied(30)
        came_back(record, 9)
        self.assertIn("OUTSIDE", run.shown(measured(record)))
        self.assertIn("I got 9 of 100", run.shown(measured(record)))
        came_back(record, 0)
        self.assertIn("came back at 0%", run.shown(measured(record, gave={**GAVE, "got": 0})))

    def test_a_mark_they_never_gave_or_gave_before_the_test_is_not_used(self):
        for day, words, why, gave in ((40, "it went fine I think", "their own words do not give that mark", {**GAVE, "given": False}), (40, "I got 60 of 100", "their own words do not give that mark", {**GAVE, "got": 60}),
                                      (20, "I got 90 of 100", "before the test", {**GAVE, "got": 90})):
            record = studied(30)
            came_back(record, 90, day, words)
            found = measured(record, gave=gave)
            self.assertIsNone(found["real_mark"])
            self.assertIn(why, run.shown(found))

    def test_with_no_verdict_a_real_mark_is_not_said_to_be_inside_a_range(self):
        record = studied(3)
        came_back(record, 9)
        self.assertNotIn("inside", run.shown(measured(record)))

    def test_a_real_question_known_only_by_its_number_earns_nothing(self):
        record = Made(("a", "b", "c"), test_on=35)
        for day in range(1, 31):
            lot = record.draw(at(day), [leaf("a", 0.5, questions=["q"]), leaf("b", 0.5, questions=["q"])])
            lot["question_title"] = "Dec 2025 final Q4"
            record.answer(lot["item"], at(day, 8))
        with mock.patch.object(panel, "real_question", return_value=""):
            found = measured(record)
        self.assertEqual(found["at_least"], 0.0)
        with mock.patch.object(panel, "real_question", return_value="Show that the language is not regular."):
            self.assertGreater(measured(record)["asked_least"], 0.8)

    def test_draws_steered_to_another_test_leave_no_verdict(self):
        record = studied(30)
        for day in range(5, 20):
            record.draw(at(day, 7), LEAVES, target="decoy")
        self.assertIn("drawn for another test", measured(record)["says"])


def kept(low, high, fails=(), says="a verdict", days=40, course="one"):
    return {"course": course, "papers": ["x"], "span": [1, days], "give_or_take": 0.1, "allowed": 0.03, "says": says, "at_least": low, "at_most": high, "best_guess": (low + high) / 2, "gained": [low] * days, "not_shown": [1 - high] * days, "bars": [{"name": n, "state": "FAILS" if n in fails else "clear"} for n in ("dropped misses", "lost work")]}


class TwoScores(unittest.TestCase):
    def test_better_needs_ranges_apart_and_no_new_failed_bar(self):
        for before, after, said in (
            (kept(0.1, 0.2), kept(0.6, 0.8), "Better"), (kept(0.6, 0.8), kept(0.1, 0.2), "Worse"), (kept(0.4, 0.7), kept(0.6, 0.8), "Can't tell"),
            (kept(0.1, 0.2), kept(0.6, 0.8, ["dropped misses"]), "Worse: it now fails dropped misses"),
            (kept(0.1, 0.2), kept(0.6, 0.8, says="no verdict: 3 of at least 10 draws"), "No verdict"),
        ):
            after["course"] = "two"
            self.assertTrue(run.compared(before, after).startswith(said), run.compared(before, after))

    def test_a_bar_only_one_score_could_check_is_no_verdict(self):
        after = kept(0.6, 0.8)
        after["bars"].append({"name": "hollow marks", "state": "FAILS"})
        self.assertTrue(run.compared(kept(0.1, 0.2), after).startswith("No verdict: it fails hollow marks"))

    def test_one_course_other_papers_or_other_days_prove_nothing_about_the_tutor(self):
        after = kept(0.6, 0.8, course="two")
        self.assertTrue(run.compared(kept(0.1, 0.2), after).startswith("Better"))
        for changed in ({"course": "one"}, {"papers": ["y"]}, {"span": [20, 60]}):
            self.assertTrue(run.compared(kept(0.1, 0.2), {**after, **changed}).startswith("No verdict on the change"), changed)


class ThePaper(unittest.TestCase):
    def test_a_part_shares_its_marks_and_one_off_the_plan_keeps_none(self):
        found = panel.weights(PAPER + [{"part": "p3", "marks": 10.0, "asks": "Do z", "paper": "x"}], {"p1": ["a", "b"], "p2": ["b"], "p3": []})
        self.assertEqual({k: round(v, 3) for k, v in found.items()}, {"a": 0.125, "b": 0.375})

    def test_each_paper_counts_the_same_however_many_marks_it_has(self):
        found = panel.weights([{"part": "p", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "q", "marks": 5.0, "asks": "", "paper": "short"}], {"p": ["a"], "q": ["b"]})
        self.assertEqual(found, {"a": 0.5, "b": 0.5})

    def test_an_entry_the_linker_makes_up_is_dropped(self):
        with mock.patch.object(model, "ask", return_value={"parts": [{"part": "p1", "entries": ["a", "made.up"]}, {"part": "p2", "entries": []}]}):
            self.assertEqual(panel.linked(Made(), PAPER), {"p1": ["a"], "p2": []})

    def test_a_question_the_linker_renames_or_leaves_out_stops_the_score(self):
        for named in ("1", "p1"):
            with mock.patch.object(model, "ask", return_value={"parts": [{"part": named, "entries": ["a"]}]}) as ask, self.assertRaises(model.Unanswered):
                panel.linked(Made(), PAPER)
            self.assertEqual(ask.call_count, panel.TRIES)


class TheSchedulersClaims(unittest.TestCase):
    def test_only_the_first_unaided_answer_on_a_later_day_is_a_test_of_a_claim(self):
        record = Made()
        record.answer("a", at(1), "wrong")
        record.answer("a", at(1, 8), "right")
        record.answer("a", at(2), "wrong")
        record.answer("a", at(2, 8), "right")
        record.answer("a", at(3), "right", help="hint")
        record.answer("a", at(4), "right", source="open")
        record.answer("a", at(5), "right")
        self.assertEqual([(str(a["day"])[-2:], a["right"]) for a in replay.later_day_answers(record)], [("04", False), ("07", True)])

    def test_a_claim_that_is_always_too_high_is_called_worse_than_the_share_so_far(self):
        rows = [{"said": 0.95, "right": n % 3 == 0, "running": 0.34} for n in range(60)]
        self.assertIn("worse than that guess", replay.shown(replay.reading(rows)))
        self.assertIn("no claim to check", replay.shown(replay.reading([])))


class TheMoves(unittest.TestCase):
    def test_there_is_no_move_that_names_a_winner_without_a_real_record(self):
        for words in (["score"], ["compare", "one"], ["simulate"], ["scenes"], ["plan"]):
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                run.options(words)


if __name__ == "__main__":
    unittest.main()
