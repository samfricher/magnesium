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


def studied(days, record=None, **more):
    record = record or Made(("a", "b", "c"), test_on=31)
    for day in range(31 - days, 31):
        lot = record.draw(at(day), LEAVES)
        record.answer(lot["item"], at(day, 8), **more)
    return record


def noted_in(folder, **files):
    record = Made(("a", "b", "c"), test_on=31)
    record.folder = Path(folder)
    for question, file in files.items():
        (record.folder / file).write_text(file, encoding="utf-8")
        record.files[f"of {question}"] = (file, None)
        record.items[question] = {"kind": "question", "title": question, "file": f"of {question}", "parent": None}
    return record


def came_back(record, got, day=40, words=None):
    turn = record.turn(at(day), learner=words or f"I got {got} of 100")
    record.test_marks.append({"target": "m", "got": got, "out_of": 100, "at_ms": at(day), "turn_no": turn})


GAVE = {"given": True, "got": 9, "out_of": 100, "words": "I got 9 of 100"}


def measured(record, verdict=FULL, parts=PAPER, links=None, before=("p1", "p2"), gave=GAVE, copies=None, scope=None, out=None):
    with tempfile.TemporaryDirectory() as kept, mock.patch.object(panel, "papers", return_value=parts), \
            mock.patch.object(panel, "kin", return_value=(parts, {p["part"]: {f"old {p['part']}"} if p["part"] in before else set() for p in parts})), \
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
        self.assertGreater(found["asked_least"], 0.4)
        self.assertIn("at least", run.shown(found))
        once = measured(studied(27), before=())
        self.assertIn("no two real papers here ask the same kind", once["says"])
        self.assertEqual((once["asked_least"], once["asked_most"]), (0.0, 1.0))

    def test_a_noted_question_from_a_file_that_was_not_given_is_named(self):
        with tempfile.TemporaryDirectory() as folder:
            record = noted_in(folder, qa="given.md", qb="left-at-home.md")
            studied(27, record)
            said = run.shown(measured(record, copies={"qa": {"p1"}, "qb": set()}))
            self.assertIn("notes questions from left-at-home.md.", said)
            self.assertIn("Papers used: x.", said)
            self.assertNotIn("can't be looked up", said)
            (record.folder / "left-at-home.md").unlink()
            self.assertIn("1 questions that were on the plan when questions were drawn can't be looked up any more, because their file is gone: left-at-home.md.", run.shown(measured(record, copies={"qa": {"p1"}})))

    def test_nothing_done_to_the_plan_after_the_answers_moves_the_score(self):
        three = [{"part": f"{name}1", "marks": 1.0, "asks": "Do a", "paper": name} for name in "xyz"]
        same = {part["part"]: {one["part"] for one in three if one is not part} for part in three}

        def reads(text, shape, name, pages, kept):
            paper = Path(pages[0]).stem
            return {"tests": [paper] if paper in "xyz" else [], "questions": [{"id": one, "parts": [f"{paper}1"] if paper in "xyz" else []} for one in shape["properties"]["questions"]["items"]["properties"]["id"]["enum"]]}

        def marks(case, kept):
            return [{**FULL, "mark": float(case.answer == "qx"), "whole": float(case.answer == "qx")} for _ in range(2)]

        def score_after(change):
            with tempfile.TemporaryDirectory() as folder, tempfile.TemporaryDirectory() as kept:
                record = noted_in(folder, qx="x.md", qy="y.md", qz="z.md")
                (record.folder / "homework.md").write_text("homework", encoding="utf-8")
                record.files["h"] = ("homework.md", None)
                for day in range(4, 31):
                    lot = record.draw(at(day), [leaf("a", 1.0, questions=["qx", "qy", "qz"])])
                    record.answer("a", at(day, 8), words=lot["question"])
                change(record)
                with mock.patch.object(panel, "papers", return_value=three), mock.patch.object(panel, "kin", return_value=(three, same)), mock.patch.object(panel, "linked", return_value={}), \
                        mock.patch.object(panel, "ruled_out", return_value={}), mock.patch.object(run.marker, "once", side_effect=reads), mock.patch.object(run.marker, "marked", side_effect=marks):
                    return run.measure(record, "m", [], Path(kept), at(50), recheck=False)

        def removed(record):
            del record.items["qy"], record.items["qz"]

        def merged(record):
            for one in ("qy", "qz"):
                record.move(one, "qx", at(40))

        def moved_to_homework(record):
            for one in ("qy", "qz"):
                record.items[one]["file"] = "h"

        def renamed(record):
            record.items["qx"]["title"] = record.items["a"]["title"] = "all of it"

        def files_gone(record):
            for one in "yz":
                (record.folder / f"{one}.md").unlink()
        before = score_after(lambda record: None)
        self.assertGreater(before["asked_least"], 0.02)
        for change in (removed, merged, moved_to_homework, renamed):
            after = score_after(change)
            self.assertEqual((after["asked_least"], after["asked_most"], after["lacks"]), (before["asked_least"], before["asked_most"], before["lacks"]), change.__name__)
        gone = score_after(files_gone)
        self.assertLessEqual(gone["asked_least"], before["asked_least"])
        self.assertGreaterEqual(gone["asked_most"], before["asked_most"])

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
        self.assertIn("This score says little about what they can do", run.shown(found))
        self.assertIn("a count that fails nobody", run.shown(found))
        self.assertIn("nothing shown either way", run.shown(found))

    def test_a_real_mark_is_laid_beside_the_range(self):
        record = studied(27)
        came_back(record, 9)
        parts = [{"part": f"p{n}", "marks": 5.0, "asks": f"Do {n}", "paper": "x"} for n in range(20)]
        whole = {"parts": parts, "before": [part["part"] for part in parts], "links": {part["part"]: ["a"] for part in parts}, "copies": {"qa": {f"p{n}" for n in range(10)}, "qb": {f"p{n}" for n in range(10, 20)}}}
        self.assertIn("OUTSIDE", run.shown(measured(record, **whole)))
        self.assertIn("I got 9 of 100", run.shown(measured(record, **whole)))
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

    def test_the_range_for_a_mark_is_wider_than_what_they_could_do_and_needs_a_fresh_draw(self):
        found = measured(studied(27))
        low, high = found["mark_range"]
        self.assertTrue(low < found["likely"][0] and high >= found["likely"][1], (found["mark_range"], found["likely"]))
        self.assertIn("almost any mark would fit", run.shown(found))
        self.assertIn("On the test itself, a mark from 31% to 90%", run.shown({**found, "mark_range": (0.31, 0.9)}))
        old = studied(27)
        old.targets["m"]["at"] = "2026-05-09"
        self.assertIsNone(measured(old)["mark_range"])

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

    def test_a_likeness_stands_only_when_both_sides_keep_it(self):
        star = {"hub": {"x", "y", "z"}, "x": {"hub"}, "y": {"hub"}, "z": {"hub"}}
        self.assertEqual(panel.tight(star, {one: one for one in star}), {"hub": set(), "x": set(), "y": set(), "z": set()})
        whole = {one: {two for two in "abc" if two != one} for one in "abc"}
        self.assertEqual(panel.tight(whole, {one: one for one in whole}), whole)

    def test_a_kind_that_one_paper_asks_several_times_still_comes_back(self):
        kinds = {"a": ("x1", "x2", "y1", "y2", "y3"), "b": ("x4", "y4", "y5"), "c": ("x6", "y6")}
        same = {one: {two for two in some if two[0] != one[0]} for some in kinds.values() for one in some}
        self.assertEqual(panel.tight(same, {one: one[0] for one in same}), same)
        false = {**same, "x1": same["x1"] | {"y4"}, "y4": same["y4"] | {"x1"}}
        self.assertEqual(panel.tight(false, {one: one[0] for one in false}), same)

    def test_words_that_rule_a_part_out_must_stand_in_the_courses_own_file(self):
        with tempfile.TemporaryDirectory() as folder:
            scope = Path(folder) / "scope.md"
            scope.write_text("The test covers weeks 1 to 4.\nIt does **not** cover proofs.", encoding="utf-8")
            for words, out in (("It does not cover proofs.", {"p1"}), ("Nothing about proofs will be asked.", set())):
                with mock.patch.object(model, "ask", return_value={"out": [{"part": "p1", "words": words}]}):
                    self.assertEqual(set(panel.ruled_out([{"part": "p1", "marks": 1.0, "asks": "Prove it.", "paper": "x"}], scope)), out)

    def test_a_part_the_course_rules_out_is_left_out_and_said(self):
        found = measured(studied(27), out={"p2": "Chapter b is not on this test."})
        self.assertIn("Chapter b is not on this test.", run.shown(found))
        self.assertEqual(measured(studied(27), out={"p1": "", "p2": ""})["says"], "no verdict: no real paper to weigh it by")

    def test_no_single_best_guess_is_printed(self):
        said = run.shown(measured(studied(27)))
        self.assertIn("Of a whole new paper, most likely", said)
        self.assertLess(len(said.split()), 220)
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


def kept(low, high, fails=(), says="a verdict", days=60, course="one", returning=1.0):
    return {"course_id": course, "paper_ids": ["x"], "left_out": [], "unopened": 0.0, "span": [1, days], "allowed": [0.03, 0.0], "denied": [0.08, 0.0], "says": says, "returning": returning,
            "gained": [low] * days, "lost": [1 - high] * days, "bars": [{"name": n, "state": "FAILS" if n in fails else "clear"} for n in ("dropped misses", "lost work")]}


class TwoScores(unittest.TestCase):
    def test_a_winner_needs_ranges_apart(self):
        for before, after, said in (
            (kept(0.1, 0.2), kept(0.7, 0.8), "Better"), (kept(0.7, 0.8), kept(0.1, 0.2), "Worse"), (kept(0.4, 0.7), kept(0.6, 0.8), "Can't tell"),
            (kept(0.1, 0.2), kept(0.7, 0.8, says="no verdict: 3 of at least 10 draws"), "No verdict"),
        ):
            after["course_id"] = "two"
            self.assertTrue(compare.compared(before, after).startswith(said), compare.compared(before, after))

    def test_a_newly_failing_bar_is_a_warning_beside_the_verdict_and_never_the_verdict(self):
        for before, after, said in ((kept(0.1, 0.2), kept(0.7, 0.8, ["dropped misses"], course="two"), "Better"), (kept(0.4, 0.7), kept(0.4, 0.7, ["dropped misses"], course="two"), "Can't tell"),
                                    (kept(0.4, 0.7), kept(0.4, 0.7, ["dropped misses"]), "No verdict on the change")):
            words = compare.compared(before, after)
            self.assertTrue(words.startswith(said), words)
            self.assertIn("A warning, and no measure of what they learned: the second score fails dropped misses", words)
        self.assertNotIn("A warning", compare.compared(kept(0.4, 0.7, ["dropped misses"]), kept(0.4, 0.7, ["dropped misses"], course="two")))

    def test_a_winner_is_named_only_on_what_keeps_coming_back_and_it_says_how_little_that_is(self):
        said = compare.compared(kept(0.1, 0.2, returning=0.4), kept(0.8, 0.9, course="two", returning=0.4))
        self.assertTrue(said.startswith("Better on what keeps coming back"), said)
        self.assertIn("about 40% of a paper. It says nothing about the rest", said)

    def test_one_course_other_papers_or_other_days_prove_nothing_about_the_tutor(self):
        after = kept(0.7, 0.8, course="two")
        self.assertTrue(compare.compared(kept(0.1, 0.2), after).startswith("Better"))
        for changed in ({"course_id": "one"}, {"paper_ids": ["y"]}, {"left_out": ["p1"]}, {"span": [20, 60]}, {"picked_day": "2026-03-20"}, {"scorer": "older"}, {"examined": False}):
            self.assertTrue(compare.compared(kept(0.1, 0.2), {**after, **changed}).startswith("No verdict on the change"), changed)

    def test_it_says_how_much_of_the_papers_a_plan_cut_or_left_out_because_nothing_was_asked_about_that(self):
        before, after = kept(0.1, 0.9), {**kept(0.1, 0.9, course="two"), "cut": 0.4, "lacks": 0.02}
        said = compare.compared(before, after)
        self.assertIn("the second score knows nothing about this much: 40% cut from the plan. It counts for neither side.", said)
        self.assertNotIn("first score knows", said)

    def test_a_side_whose_draws_mostly_proved_nothing_is_named_whatever_the_verdict(self):
        for share, told in ((0.9, True), (0.3, False)):
            after = {**kept(0.0, 1.0, course="two"), "bars": [{"name": "empty draws", "state": "a count", "share": share}]}
            said = compare.compared(kept(0.1, 0.9), after)
            self.assertEqual("90% proved nothing on the second side" in said, told, said)
            self.assertNotIn("first side", said)

    def test_a_verdict_that_rests_on_what_was_never_met_says_what_would_undo_it(self):
        said = compare.compared(kept(0.6, 1.0), {**kept(0.1, 1.0, course="two"), "unopened": 0.8})
        self.assertTrue(said.startswith("Worse"), said)
        self.assertIn("rests on the 80% that the second score's lessons never opened", said)
        self.assertNotIn("rests on", compare.compared(kept(0.7, 0.8), {**kept(0.1, 0.2, course="two"), "unopened": 0.1}))

    def test_two_courses_are_told_apart_by_their_records_and_papers_by_what_is_in_them(self):
        one, other = Made(), Made()
        self.assertEqual(run.course_id(one), run.course_id(Made()))
        other.meta = {**other.meta, "lot_seed": "another"}
        self.assertNotEqual(run.course_id(one), run.course_id(other))


class ThePaper(unittest.TestCase):
    def test_each_paper_counts_the_same_however_long_it_is(self):
        parts = [{"part": "p", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "o", "marks": 100.0, "asks": "", "paper": "long"}, {"part": "q", "marks": 5.0, "asks": "", "paper": "short"}]
        self.assertEqual(panel.worth(parts), {"p": 0.25, "o": 0.25, "q": 0.5})

    def test_a_wrong_link_does_not_join_two_kinds_and_a_missed_one_does_not_split_a_kind(self):
        a, b = ({f"{kind}{n}" for n in range(5)} for kind in "ab")
        same = {one: kind - {one} for kind in (a, b) for one in kind}
        for one, other in (("a0", "b0"), ("a1", "b3")):
            same[one], same[other] = same[one] | {other}, same[other] | {one}
        same["a2"], same["a3"] = same["a2"] - {"a3"}, same["a3"] - {"a2"}
        found = panel.standing({"q": {"a0"}, "r": {"b1"}, "s": {"a2"}}, panel.tight(same, {one: one[1] for one in same}))
        self.assertEqual(found, {"q": a, "r": b, "s": a - {"a3"}})

    def test_a_question_noted_under_several_entries_gives_each_mark_away_once(self):
        self.assertEqual(panel.portions([{"easy": 0.3, "hard": 0.7}, {"easy": 0.2, "hard": 0.8}]), {"easy": 0.2, "hard": 0.7})
        five = panel.portions([{f"easy{n}": 0.5 for n in range(5)}] * 2)
        self.assertAlmostEqual(sum(five.values()), 1.0)

    def test_two_readers_share_out_only_real_questions_that_several_entries_list(self):
        both, alone, odd = ("qa", frozenset({"a", "b"})), ("qb", frozenset({"b"})), ("qz", frozenset({"a", "b"}))

        def said(name, a, b):
            return {"questions": [{"question": "1", "entries": [{"entry": "a", "share": a}, {"entry": "b", "share": b}]}]}
        with mock.patch.object(model, "ask", side_effect=[said("x", 0.2, 0.8), said("y", 0.4, 0.5)]) as ask, mock.patch.object(model, "ask_all", side_effect=lambda work, items: [work(item) for item in items]):
            found = panel.split({}, {both, alone, odd}, {"qa": {"p1"}, "qb": {"p2"}, "qz": set()}, PAPER)
        self.assertEqual((found, ask.call_count), ({both: {"a": 0.2, "b": 0.5}}, 2))
        self.assertEqual([call.args[2] for call in ask.call_args_list], list(panel.READERS))

    def test_papers_that_share_every_question_are_no_crash(self):
        parts = [{"part": f"{paper}{n}", "marks": 1.0, "asks": "", "paper": paper} for paper in "xyz" for n in range(3)]
        same = {f"{paper}{n}": {f"{other}{n}" for other in "xyz" if other != paper} for paper in "xyz" for n in range(3)}
        self.assertEqual(panel.seen_once(parts, same, 0.1), 0.0)

    def test_what_only_one_of_three_readings_says_is_dropped(self):
        said = [{"parts": [{"part": "p1", "entries": some}, {"part": "p2", "entries": []}]} for some in (["a", "b"], ["a"], ["a", "c"])]
        with mock.patch.object(model, "ask", side_effect=said):
            self.assertEqual(panel.linked(Made(), PAPER), {"p1": ["a"], "p2": []})

    def test_a_question_is_a_real_one_only_when_both_readers_find_that_very_question_in_that_very_paper(self):
        with tempfile.TemporaryDirectory() as folder:
            record = Made()
            record.folder = Path(folder)
            (record.folder / "test.pdf").write_bytes(b"paper")
            noted = {name: {"title": name, "file": file, "ref": None, "at": None} for name, file in (("q1", "test.pdf"), ("q2", "test.pdf"), ("lost", "gone.pdf"), ("nowhere", None))}

            def said(one, two, tests=("x",)):
                return {"tests": list(tests), "questions": [{"id": "q1", "parts": one}, {"id": "q2", "parts": two}]}
            for runs, found in (([said(["p1"], ["p2"]), said(["p1"], [])], {"q1": {"p1"}, "q2": set()}), ([said(["p1"], []), said(["p1"], [], tests=())], {"q1": set(), "q2": set()})):
                with mock.patch.object(panel.marker, "once", side_effect=runs) as once:
                    copies = panel.real_questions(record, noted, PAPER)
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
