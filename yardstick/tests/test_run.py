import io
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from unittest import mock

import compare
import model
import panel
import replay
import run
from tests.made import Made, at, leaf

LEAVES = [leaf("a", 0.4, questions=["qa"]), leaf("b", 0.4, questions=["qb"]), leaf("c", 0.2, "never", topic="y")]
FULL = {"marker": "m", "readable": True, "declined": False, "mark": 1, "whole": 1, "given": "none", "level": "test", "seen": "new", "on_item": True, "steps": "", "needs": 1, "tests": 1, "why": ""}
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


def measured(record, verdict=FULL, parts=PAPER, links=None, news="asked before", gave=GAVE, copies=None, scope=None, out=None):
    with tempfile.TemporaryDirectory() as kept, mock.patch.object(panel, "papers", return_value=parts), \
            mock.patch.object(panel, "kin", return_value=(parts, {p["part"]: news for p in parts}, {})), \
            mock.patch.object(panel, "linked", return_value=links or {"p1": ["a"], "p2": ["b"]}), \
            mock.patch.object(panel, "ruled_out", return_value=out or {}), \
            mock.patch.object(panel, "real_questions", return_value=copies if copies is not None else {"qa": {"p1"}, "qb": {"p2"}}), \
            mock.patch.object(run.marker, "once", return_value=dict(gave)), \
            mock.patch.object(run.marker, "marked", return_value=[dict(verdict), dict(verdict)]):
        return run.measure(record, "m", [], Path(kept), at(50), recheck=False, scope=scope)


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
            self.assertNotIn("likely", run.shown(found))

    def test_shown_steps_are_worth_nothing_at_the_low_end_and_say_why(self):
        found = measured(studied(27), {**FULL, "given": "step"})
        self.assertEqual(found["asked_least"], 0.0)
        self.assertEqual({d["why"] for d in found["draws"]}, {"the step had been given that day"})
        empty = next(b for b in found["bars"] if b["name"] == "empty draws")
        self.assertEqual((empty["state"], bool(empty["faults"])), ("a count", True))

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

    def test_questions_that_are_on_no_real_paper_prove_nothing(self):
        found = measured(studied(27), copies={"qa": set(), "qb": set()})
        self.assertEqual((found["asked_least"], found["asked_most"]), (0.0, 1.0))
        self.assertIn("none of the real questions", found["says"])

    def test_a_question_they_chose_not_to_try_is_unknown_and_no_fault(self):
        found = measured(studied(27), {**FULL, "mark": 0, "whole": 0, "declined": True})
        self.assertEqual((found["asked_least"], found["asked_most"], found["declined"]), (0.0, 1.0, 27))
        self.assertIn("chose not to try 27", run.shown(found))

    def test_a_part_the_course_rules_out_is_left_out_and_said(self):
        found = measured(studied(27), out={"p2": "Chapter b is not on this test."})
        self.assertIn("Chapter b is not on this test.", run.shown(found))
        self.assertEqual(measured(studied(27), out={"p1": "", "p2": ""})["says"], "no verdict: no real paper to weigh it by")

    def test_no_single_best_guess_is_printed(self):
        said = run.shown(measured(studied(27)))
        self.assertIn("likely do somewhere from", said)
        for word in ("best guess", "give or take", "±"):
            self.assertNotIn(word, said)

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
        self.assertEqual(next(bar["state"] for bar in found["bars"] if bar["name"] == "never practised"), "a count")
        self.assertIn("A count passes and fails nobody", run.shown(found))


def kept(low, high, fails=(), says="a verdict", days=60, course="one", returning=1.0):
    return {"course": course, "papers": ["x"], "span": [1, days], "allowed": [0.03, 0.0], "denied": [0.08, 0.0], "says": says, "returning": returning,
            "gained": [low] * days, "lost": [1 - high] * days, "lost_new": [0.0] * days, "bars": [{"name": n, "state": "FAILS" if n in fails else "clear"} for n in ("dropped misses", "lost work")]}


class TwoScores(unittest.TestCase):
    def test_a_winner_needs_ranges_apart(self):
        for before, after, said in (
            (kept(0.1, 0.2), kept(0.7, 0.8), "Better"), (kept(0.7, 0.8), kept(0.1, 0.2), "Worse"), (kept(0.4, 0.7), kept(0.6, 0.8), "Can't tell"),
            (kept(0.1, 0.2), kept(0.7, 0.8, says="no verdict: 3 of at least 10 draws"), "No verdict"),
        ):
            after["course"] = "two"
            self.assertTrue(compare.compared(before, after).startswith(said), compare.compared(before, after))

    def test_a_newly_failing_bar_is_a_warning_beside_the_verdict_and_never_the_verdict(self):
        for before, after, said in ((kept(0.1, 0.2), kept(0.7, 0.8, ["dropped misses"], course="two"), "Better"), (kept(0.4, 0.7), kept(0.4, 0.7, ["dropped misses"], course="two"), "Can't tell"),
                                    (kept(0.4, 0.7), kept(0.4, 0.7, ["dropped misses"]), "No verdict on the change")):
            words = compare.compared(before, after)
            self.assertTrue(words.startswith(said), words)
            self.assertIn("A warning, and no measure of what they learned: the second score fails dropped misses", words)
        self.assertNotIn("A warning", compare.compared(kept(0.4, 0.7, ["dropped misses"]), kept(0.4, 0.7, ["dropped misses"], course="two")))

    def test_more_of_what_comes_back_is_not_called_better_on_a_whole_paper(self):
        said = compare.compared(kept(0.1, 0.2, returning=0.4), kept(0.8, 0.9, course="two", returning=0.4))
        self.assertTrue(said.startswith("Can't tell for a whole paper"), said)
        self.assertIn("they have shown more", said)

    def test_one_course_other_papers_or_other_days_prove_nothing_about_the_tutor(self):
        after = kept(0.7, 0.8, course="two")
        self.assertTrue(compare.compared(kept(0.1, 0.2), after).startswith("Better"))
        for changed in ({"course": "one"}, {"papers": ["y"]}, {"span": [20, 60]}):
            self.assertTrue(compare.compared(kept(0.1, 0.2), {**after, **changed}).startswith("No verdict on the change"), changed)


class ThePaper(unittest.TestCase):
    def test_each_paper_counts_the_same_however_long_it_is(self):
        parts = [{"part": "p", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "o", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "q", "marks": 5.0, "asks": "", "paper": "short"}]
        self.assertEqual(panel.worth(parts), {"p": 0.25, "o": 0.25, "q": 0.5})

    def test_what_only_one_of_three_readings_says_is_dropped(self):
        said = [{"parts": [{"part": "p1", "entries": some}, {"part": "p2", "entries": []}]} for some in (["a", "b"], ["a"], ["a", "c"])]
        with mock.patch.object(model, "ask", side_effect=said):
            self.assertEqual(panel.linked(Made(), PAPER), {"p1": ["a"], "p2": []})

    def test_a_question_is_a_real_one_only_when_both_readers_find_that_very_question_in_that_very_paper(self):
        with tempfile.TemporaryDirectory() as folder:
            record = Made()
            record.folder = Path(folder)
            (record.folder / "test.pdf").write_bytes(b"paper")
            record.files = {"f": ("test.pdf", None)}
            record.items |= {name: {"kind": "question", "title": name, "file": "f", "parent": None} for name in ("q1", "q2")} | {"lost": {"kind": "question", "title": "lost", "file": "gone", "parent": None}}

            def said(one, two, tests=("x",)):
                return {"tests": list(tests), "questions": [{"id": "q1", "parts": one}, {"id": "q2", "parts": two}]}
            for runs, found in (([said(["p1"], ["p2"]), said(["p1"], [])], {"q1": {"p1"}, "q2": set()}), ([said(["p1"], []), said(["p1"], [], tests=())], {"q1": set(), "q2": set()})):
                with mock.patch.object(panel.marker, "once", side_effect=runs) as once:
                    copies = panel.real_questions(record, ["q1", "q2", "q1", "lost"], PAPER)
                self.assertEqual((copies, once.call_count), (found, 2))

    def test_the_markers_see_the_paper_s_own_words_and_never_the_plan_s_title_for_a_question(self):
        record = studied(27)
        for lot in record.lots:
            lot["question_title"] = "the paper prints the formula"
        with mock.patch.object(run.bars, "case_of", side_effect=run.bars.case_of) as case_of:
            measured(record)
        likes = {call.args[5] for call in case_of.call_args_list if len(call.args) > 5}
        self.assertEqual(likes, {panel.in_full({part}, PAPER) for part in ("p1", "p2")} - {""})

    def test_a_question_that_asks_a_piece_of_the_real_one_earns_that_piece(self):
        whole, piece = measured(studied(27)), measured(studied(27), {**FULL, "needs": 4, "tests": 1})
        self.assertLess(piece["asked_least"], whole["asked_least"] / 2)
        self.assertEqual(piece["asked_most"], 1.0)

    def test_a_paper_read_two_ways_is_read_again_and_refused_when_no_two_reads_agree(self):
        def read(*marks):
            return {"parts": [{"id": f"{n}{letter}", "marks": mark, "asks": ""} for n, some in enumerate(marks, 1) for letter, mark in zip("abcd", some)]}
        one, split, flat, other = read([40], [20, 20]), read([40], [10, 30]), read([1], [20, 20]), read([5], [1, 1])
        for reads, found in (([one, split], one), ([flat, one, split], split), ([flat, one, other], None)):
            with tempfile.TemporaryDirectory() as folder, mock.patch.object(panel.model, "ask", side_effect=reads), mock.patch.object(panel.model, "ask_all", side_effect=lambda work, items: [work(item) for item in items]):
                path = Path(folder) / "test.pdf"
                path.write_bytes(b"paper")
                if found is None:
                    self.assertRaises(model.Unanswered, panel.paper, path, None)
                else:
                    self.assertIn(panel.paper(path, None)["parts"], (found["parts"], one["parts"]))

    def test_a_question_stands_for_itself_and_for_its_like_on_other_papers(self):
        self.assertEqual(panel.standing({"q": {"p1"}, "homework": set()}, {"p1": {"p9"}}), {"q": {"p1", "p9"}, "homework": set()})

    def test_part_of_what_comes_back_is_luck_and_counts_as_asked_once(self):
        parts = [{"part": name, "marks": 1.0, "asks": "", "paper": name[0]} for name in ("x1", "x2", "y1", "y2")]
        self.assertAlmostEqual(panel.seen_once(parts, {"x1": {"y1"}, "y1": {"x1"}}, 0.5), 0.5 * 0.25 / (0.375 + 0.25))
        self.assertEqual((panel.seen_once(parts, {}, 1.0), panel.seen_once(parts, {"x1": {"y1"}, "y1": {"x1"}, "x2": {"y2"}, "y2": {"x2"}}, 0.0)), (0.0, 0.0))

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
