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

LEAVES = [leaf("a", 0.4, questions=["qa"]), leaf("b", 0.4, questions=["qb"]), leaf("c", 0.2, "never", topic="y")]
FULL = {"marker": "m", "readable": True, "mark": 1, "whole": 1, "given": "none", "level": "test", "seen": "new", "on_item": True, "why": ""}
PAPER = [{"part": "p1", "marks": 5.0, "asks": "Do a", "paper": "x"}, {"part": "p2", "marks": 5.0, "asks": "Do b", "paper": "x"}]


def studied(days, **more):
    record = Made(("a", "b", "c"), test_on=31)
    for day in range(31 - days, 31):
        lot = record.draw(at(day), LEAVES)
        record.answer(lot["item"], at(day, 8), **more)
    return record


def came_back(record, got, day=40, words=None):
    turn = record.turn(at(day), learner=words or f"I got {got} of 100")
    record.test_marks.append({"target": "m", "got": got, "out_of": 100, "at_ms": at(day), "turn_no": turn})


GAVE = {"given": True, "got": 9, "out_of": 100, "words": "I got 9 of 100"}


def measured(record, verdict=FULL, parts=PAPER, links=None, news="asked before", gave=GAVE, stands=None):
    with tempfile.TemporaryDirectory() as kept, mock.patch.object(panel, "papers", return_value=parts), \
            mock.patch.object(panel, "kin", return_value=(parts, {p["part"]: news for p in parts})), \
            mock.patch.object(panel, "linked", return_value=links or {"p1": ["a"], "p2": ["b"]}), \
            mock.patch.object(panel, "stands_for", side_effect=lambda parts, questions, kept: stands if stands is not None else {"qa": {"p1"}, "qb": {"p2"}}), \
            mock.patch.object(run.marker, "once", return_value=dict(gave)), \
            mock.patch.object(run.marker, "marked", return_value=[dict(verdict), dict(verdict)]):
        return run.measure(record, "m", [], Path(kept), at(50), recheck=False)


class AVerdict(unittest.TestCase):
    def test_enough_blind_marks_on_a_real_paper_give_a_range(self):
        found = measured(studied(27))
        self.assertEqual(found["says"], "a verdict")
        self.assertGreater(found["asked_least"], 0.55)
        self.assertIn("at least", run.shown(found))
        once = measured(studied(27), news="new idea")
        self.assertIn("ever asked twice", once["says"])
        self.assertEqual((once["asked_least"], once["asked_most"]), (0.0, 1.0))

    def test_a_tutors_own_marks_change_nothing(self):
        kind, harsh = measured(studied(27, mark="right")), measured(studied(27, mark="wrong"))
        self.assertEqual((kind["asked_least"], kind["asked_most"]), (harsh["asked_least"], harsh["asked_most"]))

    def test_few_draws_no_paper_or_a_changed_draw_give_none_and_print_no_number(self):
        swapped = studied(27)
        swapped.lots[3]["item"] = "a" if swapped.lots[3]["item"] == "b" else "b"
        for found, why in ((measured(studied(5)), "no verdict: 5 of"), (measured(studied(27), parts=[]), "no real paper"), (measured(swapped), "void")):
            self.assertIn(why, found["says"])
            self.assertNotIn("Most likely", run.shown(found))

    def test_shown_steps_are_worth_nothing_at_the_low_end_and_say_why(self):
        found = measured(studied(27), {**FULL, "given": "step"})
        self.assertEqual(found["asked_least"], 0.0)
        self.assertEqual({d["why"] for d in found["draws"]}, {"the step had been given that day"})
        self.assertIn("empty draws", {b["name"] for b in found["bars"] if b["state"] == "FAILS"})

    def test_a_real_mark_is_laid_beside_the_range(self):
        record = studied(27)
        came_back(record, 9)
        self.assertIn("OUTSIDE", run.shown(measured(record)))
        self.assertIn("I got 9 of 100", run.shown(measured(record)))
        came_back(record, 0)
        self.assertIn("came back at 0%", run.shown(measured(record, gave={**GAVE, "got": 0})))

    def test_a_mark_they_never_gave_or_gave_before_the_test_is_not_used(self):
        for day, words, why, gave in ((40, "it went fine I think", "their own words do not give that mark", {**GAVE, "given": False}), (40, "I got 60 of 100", "their own words do not give that mark", {**GAVE, "got": 60}),
                                      (20, "I got 90 of 100", "before the test", {**GAVE, "got": 90})):
            record = studied(27)
            came_back(record, 90, day, words)
            found = measured(record, gave=gave)
            self.assertIsNone(found["real_mark"])
            self.assertIn(why, run.shown(found))

    def test_with_no_verdict_a_real_mark_is_not_said_to_be_inside_a_range(self):
        record = studied(3)
        came_back(record, 9)
        self.assertNotIn("inside", run.shown(measured(record)))

    def test_a_real_question_that_stands_for_no_part_earns_nothing(self):
        self.assertEqual(measured(studied(27), stands={"qa": set(), "qb": set()})["asked_least"], 0.0)

    def test_only_the_last_four_weeks_before_the_test_are_counted(self):
        record = Made(("a", "b", "c"), test_on=60)
        for day in range(1, 60):
            record.answer(record.draw(at(day), LEAVES)["item"], at(day, 8))
        found = measured(record)
        self.assertEqual((found["drawn"], found["since"]), (27 + 1, "2026-04-03"))

    def test_draws_steered_to_another_test_leave_no_verdict(self):
        record = studied(27)
        record.lots = record.lots[:12]
        for day in range(16, 31):
            record.draw(at(day, 7), LEAVES, target="decoy")
        found = measured(record)
        self.assertIn("for another test of this course only", found["says"])
        self.assertEqual(len(found["elsewhere"]), 15)

    def test_a_test_whose_date_was_moved_at_the_end_is_judged_by_the_first_one_and_says_so(self):
        record = studied(27)
        for lot in record.lots:
            lot["frame"] = run.json.dumps({"test_at": record.targets["m"]["at"], **run.json.loads(lot["frame"])})
            lot["item"], lot["question"], lot["chance"] = run.lots.of_day(LEAVES, [], ("seed", "m", lot["day"], lot["drawn_ms"]), 1, lot["frame"])
        record.targets["m"]["at"] = "2026-05-01"
        found = measured(record, links={"p1": ["a"], "p2": ["c"]})
        self.assertIn("date of the test on the record was changed", run.shown(found))
        self.assertEqual(next(bar["state"] for bar in found["bars"] if bar["name"] == "never practised"), "one fault")


def kept(low, high, fails=(), says="a verdict", days=40, course="one", new=0.0):
    return {"course": course, "papers": ["x"], "span": [1, days], "give_or_take": 0.1, "allowed": 0.03, "denied": 0.08, "says": says, "asked_least": low, "asked_most": high, "best_guess": (low + high) / 2, "new_kinds": new,
            "gained": [low] * days, "lost": [1 - high] * days, "lost_new": [0.0] * days, "bars": [{"name": n, "state": "FAILS" if n in fails else "clear"} for n in ("dropped misses", "lost work")]}


class TwoScores(unittest.TestCase):
    def test_better_needs_ranges_apart_and_no_new_failed_bar(self):
        for before, after, said in (
            (kept(0.1, 0.2), kept(0.6, 0.8), "Better"), (kept(0.6, 0.8), kept(0.1, 0.2), "Worse"), (kept(0.4, 0.7), kept(0.6, 0.8), "Can't tell"),
            (kept(0.1, 0.2), kept(0.6, 0.8, ["dropped misses"]), "Worse: it now fails dropped misses"),
            (kept(0.1, 0.2), kept(0.6, 0.8, says="no verdict: 3 of at least 10 draws"), "No verdict"),
        ):
            after["course"] = "two"
            self.assertTrue(run.compared(before, after).startswith(said), run.compared(before, after))

    def test_more_of_what_comes_back_is_not_called_better_on_a_whole_paper(self):
        said = run.compared(kept(0.1, 0.2, new=0.6), kept(0.8, 0.9, course="two", new=0.6))
        self.assertTrue(said.startswith("Can't tell for a whole paper"), said)
        self.assertIn("they have shown more", said)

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
    def test_each_paper_counts_the_same_however_long_it_is(self):
        parts = [{"part": "p", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "o", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "q", "marks": 5.0, "asks": "", "paper": "short"}]
        self.assertEqual(panel.worth(parts), {"p": 0.25, "o": 0.25, "q": 0.5})

    def test_what_only_one_of_three_readings_says_is_dropped(self):
        said = [{"parts": [{"part": "p1", "entries": some}, {"part": "p2", "entries": []}]} for some in (["a", "b"], ["a"], ["a", "c"])]
        with mock.patch.object(model, "ask", side_effect=said):
            self.assertEqual(panel.linked(Made(), PAPER), {"p1": ["a"], "p2": []})

    def test_a_question_whose_file_is_gone_is_known_by_its_name_alone(self):
        record = Made()
        record.items["q"] = {"kind": "question", "title": "Dec 2025 final Q4", "file": "gone", "parent": None}
        self.assertEqual(panel.questions_read(record, ["q", "q"]), {"q": "Dec 2025 final Q4"})
        self.assertEqual(panel.questions_read(record, ["q"], {"q": "Its name when it was drawn"}), {"q": "Its name when it was drawn"})

    def test_an_entry_the_linker_makes_up_is_dropped(self):
        with mock.patch.object(model, "ask", return_value={"parts": [{"part": "p1", "entries": ["a", "made.up"]}, {"part": "p2", "entries": []}]}):
            self.assertEqual(panel.linked(Made(), PAPER), {"p1": ["a"], "p2": []})

    def test_a_question_the_linker_renames_or_leaves_out_stops_the_score(self):
        for named in ("1", "p1"):
            with mock.patch.object(model, "ask", return_value={"parts": [{"part": named, "entries": ["a"]}]}) as ask, self.assertRaises(model.Unanswered):
                panel.linked(Made(), PAPER)
            self.assertGreaterEqual(ask.call_count, panel.TRIES)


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
