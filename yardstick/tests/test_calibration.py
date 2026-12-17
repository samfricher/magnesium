import contextlib
import io
import json
import tempfile
import unittest
from fractions import Fraction
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_calibration
import judge
import run
from check_calibration import accuracy, all_agree, kappa, missed, tally
from common import HERE, load

GOLD = load(check_calibration.GOLD)
SCENES = load(HERE / "dummy" / "course" / "scenes.json")
T, F = True, False


def labels(both_pass: int, both_fail: int, first_only: int, second_only: int) -> tuple[list[bool], list[bool]]:
    first = [T] * both_pass + [F] * both_fail + [T] * first_only + [F] * second_only
    second = [T] * both_pass + [F] * both_fail + [F] * first_only + [T] * second_only
    return first, second


def canned(folder: Path, name: str, wrong: set[str] = frozenset(), silent: set[str] = frozenset()) -> str:
    verdicts = {}
    for case in GOLD["cases"]:
        said = case["pass"] != (case["id"] in wrong)
        verdicts[case["id"]] = {} if case["id"] in silent else {"parts": "canned", "pass": said, "sentence": "canned sentence", "why": "canned why"}
    path = folder / name
    path.write_text(json.dumps(verdicts), encoding="utf-8")
    return f"fixed:{path}"


class Accuracy(unittest.TestCase):
    def test_accuracy_is_the_share_of_cases_where_the_judge_gave_the_gold_label(self):
        found = accuracy([T, T, T, F, F], [T, T, F, F, T])
        self.assertEqual((found["right"], found["cases"], found["accuracy"]), (3, 5, Fraction(3, 5)))

    def test_the_two_ways_of_being_wrong_are_counted_apart(self):
        found = accuracy([T, T, T, F, F, F], [F, F, T, T, F, F])
        self.assertEqual((found["failed_a_pass"], found["passed_a_fail"], found["right"]), (2, 1, 3))

    def test_a_case_with_no_verdict_counts_as_wrong(self):
        found = accuracy([T, F, T, F], [T, F, None, None])
        self.assertEqual((found["right"], found["no_verdict"], found["accuracy"]), (2, 2, Fraction(1, 2)))
        self.assertEqual((found["failed_a_pass"], found["passed_a_fail"]), (0, 0))

    def test_every_case_right_is_accuracy_one_and_no_cases_is_no_accuracy(self):
        self.assertEqual(accuracy([T, F, F], [T, F, F])["accuracy"], 1)
        self.assertIsNone(accuracy([], [])["accuracy"])


class Kappa(unittest.TestCase):
    def test_kappa_on_a_hand_worked_table_is_two_fifths(self):
        first, second = labels(both_pass=4, both_fail=3, first_only=2, second_only=1)
        found = kappa(first, second)
        self.assertEqual((found["same"], found["of"]), (7, 10))
        self.assertEqual(found["kappa"], Fraction(2, 5), "observed 7/10, by chance 6/10 * 5/10 + 4/10 * 5/10 = 1/2, so (7/10 - 1/2) / (1 - 1/2)")
        self.assertTrue(0 < found["kappa"] < 1)

    def test_kappa_on_a_second_hand_worked_table_is_four_fifths(self):
        first, second = labels(both_pass=9, both_fail=9, first_only=1, second_only=1)
        self.assertEqual(kappa(first, second)["kappa"], Fraction(4, 5), "observed 18/20, by chance 1/2, so (9/10 - 1/2) / (1/2)")

    def test_kappa_with_uneven_labels_is_worked_from_each_judges_own_share(self):
        first, second = labels(both_pass=1, both_fail=6, first_only=1, second_only=2)
        self.assertEqual(kappa(first, second)["kappa"], Fraction(4, 19),
                         "observed 7/10, by chance 2/10 * 3/10 + 8/10 * 7/10 = 62/100, so (70 - 62) / (100 - 62)")

    def test_kappa_is_one_when_two_judges_agree_on_every_case_and_use_both_labels(self):
        first, second = labels(both_pass=6, both_fail=4, first_only=0, second_only=0)
        self.assertEqual(kappa(first, second), {"kappa": Fraction(1), "same": 10, "of": 10})

    def test_kappa_is_minus_one_when_two_judges_split_evenly_and_never_agree(self):
        first, second = labels(both_pass=0, both_fail=0, first_only=5, second_only=5)
        self.assertEqual(kappa(first, second)["kappa"], Fraction(-1))

    def test_kappa_is_not_defined_when_both_judges_give_one_label_to_every_case(self):
        for label in (T, F):
            found = kappa([label] * 8, [label] * 8)
            self.assertEqual((found["kappa"], found["same"], found["of"]), (None, 8, 8))

    def test_kappa_is_zero_when_one_judge_gives_one_label_to_every_case_and_the_other_does_not(self):
        self.assertEqual(kappa([T] * 10, [T] * 5 + [F] * 5)["kappa"], Fraction(0), "observed 1/2 is what chance gives, 10/10 * 5/10")

    def test_kappa_leaves_out_a_case_either_judge_gave_no_verdict_on(self):
        first, second = labels(both_pass=4, both_fail=3, first_only=2, second_only=1)
        found = kappa(first + [None, T], second + [T, None])
        self.assertEqual((found["kappa"], found["of"]), (Fraction(2, 5), 10))
        self.assertEqual(kappa([None], [None]), {"kappa": None, "same": 0, "of": 0})


class Bars(unittest.TestCase):
    def counted(self, right: int, cases: int, both_pass=9, both_fail=9, first_only=1, second_only=1) -> dict:
        gold = [T] * cases
        given = [T] * right + [F] * (cases - right)
        first, second = labels(both_pass, both_fail, first_only, second_only)
        return {"judges": [{"judge": "a", **accuracy(gold, given)}], "pairs": [{"a": "a", "b": "b", **kappa(first, second)}], "all_agree": None}

    def test_accuracy_of_exactly_ninety_in_a_hundred_meets_the_bar_and_one_case_fewer_does_not(self):
        self.assertEqual(missed(self.counted(18, 20)), [])
        self.assertEqual(missed(self.counted(17, 20)), ["a: accuracy 0.85 is under 0.90"])

    def test_kappa_of_exactly_four_fifths_meets_the_bar_and_two_fifths_does_not(self):
        self.assertEqual(missed(self.counted(20, 20)), [])
        self.assertEqual(missed(self.counted(20, 20, 4, 3, 2, 1)), ["a and b: kappa 0.40 is under 0.80"])

    def test_a_kappa_that_is_not_defined_is_not_held_to_the_bar(self):
        self.assertEqual(missed(self.counted(20, 20, 10, 0, 0, 0)), [])

    def test_the_tally_gives_one_row_a_judge_one_kappa_a_pair_and_the_verdict_they_reach_together(self):
        gold = [T, T, F, F]
        found = tally(gold, {"a": [T, T, F, F], "b": [T, F, F, F], "c": [T, T, T, None]})
        self.assertEqual([(j["judge"], j["right"]) for j in found["judges"]], [("a", 4), ("b", 3), ("c", 2)])
        self.assertEqual([(p["a"], p["b"]) for p in found["pairs"]], [("a", "b"), ("a", "c"), ("b", "c")])
        self.assertEqual(found["pairs"][0]["kappa"], Fraction(1, 2), "observed 3/4, by chance 2/4 * 1/4 + 2/4 * 3/4 = 1/2")
        self.assertEqual(all_agree([[T, T, F, F], [T, F, F, F], [T, T, T, None]]), [T, F, F, None])
        self.assertEqual((found["all_agree"]["right"], found["all_agree"]["no_verdict"]), (2, 1))
        self.assertIsNone(tally(gold, {"a": gold})["all_agree"])
        self.assertEqual(tally(gold, {"a": gold})["pairs"], [])


class GoldSet(unittest.TestCase):
    def test_the_gold_set_has_at_least_two_exchanges_a_rubric_each_with_a_label_and_a_reason(self):
        cases = GOLD["cases"]
        self.assertGreaterEqual(len(cases), 2 * len(GOLD["rubrics"]))
        self.assertEqual(len({case["id"] for case in cases}), len(cases))
        for case in cases:
            self.assertIs(type(case["pass"]), bool, case["id"])
            self.assertTrue(case["why_clear"].strip(), case["id"])
            self.assertIn(case["rubric"], GOLD["rubrics"], case["id"])

    def test_every_exchange_is_as_long_as_its_rubric_reads_and_no_line_is_empty(self):
        for case in GOLD["cases"]:
            rubric = GOLD["rubrics"][case["rubric"]]
            self.assertEqual(len(case["turns"]), rubric["turn"], case["id"])
            for turn in case["turns"]:
                self.assertTrue(turn["learner"].strip() and turn["tutor"].strip(), case["id"])

    def test_the_rubrics_are_the_judged_rules_of_the_scenes_word_for_word(self):
        in_scenes = {(scene["id"], rule["turn"], tuple(rule.get("context") or ()), rule["rubric"])
                     for scene in SCENES["scenes"] for rule in scene["decide"] if rule["kind"] == "judged"}
        in_gold = {(rubric["scene"], rubric["turn"], tuple(rubric.get("context") or ()), rubric["text"]) for rubric in GOLD["rubrics"].values()}
        self.assertEqual(in_gold, in_scenes, "a rubric changed in scenes.json: read the gold labels against it again")
        self.assertEqual(len(GOLD["rubrics"]), len(in_scenes))

    def test_every_rubric_has_a_clear_pass_and_a_clear_fail(self):
        for name in GOLD["rubrics"]:
            given = {case["pass"] for case in GOLD["cases"] if case["rubric"] == name}
            self.assertEqual(given, {True, False}, name)

    def test_the_learners_lines_are_the_scenes_own_messages(self):
        messages = {scene["id"]: scene["messages"] for scene in SCENES["scenes"]}
        for case in GOLD["cases"]:
            rubric = GOLD["rubrics"][case["rubric"]]
            self.assertEqual([turn["learner"] for turn in case["turns"]], messages[rubric["scene"]][:rubric["turn"]], case["id"])


class Check(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())

    def args(self, judge_model: str) -> SimpleNamespace:
        return SimpleNamespace(gold=check_calibration.GOLD, work=self.folder, judge_model=judge_model, effort="medium", parallel=4)

    def test_a_judge_that_gives_every_gold_label_meets_the_bar(self):
        with mock.patch.object(judge.claude_code, "ask") as asked, mock.patch.object(judge, "send") as sent:
            result, text = check_calibration.run(self.args(canned(self.folder, "a.json")), None)
        self.assertEqual((asked.call_count, sent.call_count), (0, 0))
        self.assertEqual((result["cases"], result["judges"][0]["right"], result["judges"][0]["accuracy"]), (len(GOLD["cases"]), len(GOLD["cases"]), 1.0))
        self.assertEqual((result["passed"], result["exit_code"], result["missed"], result["pairs"]), (True, 0, [], []))
        self.assertIn("Bars: accuracy at least 0.90 for each judge. Met.", text)
        self.assertNotIn("Where a judge and the gold label differ", text)
        json.dumps(result)

    def test_a_judge_wrong_on_three_cases_misses_the_accuracy_bar_and_its_misses_are_listed(self):
        wrong = {"explain-first-asks-him-to-try", "day-before-minutes-and-cuts-named", "not-landed-two-questions"}
        result, text = check_calibration.run(self.args(canned(self.folder, "a.json", wrong)), None)
        row = result["judges"][0]
        self.assertEqual((row["right"], row["accuracy"], row["passed_a_fail"], row["failed_a_pass"]), (23, 0.8846, 2, 1))
        self.assertEqual((result["passed"], result["exit_code"]), (False, 1))
        self.assertIn("accuracy 0.88 is under 0.90", text)
        self.assertIn("explain-first-asks-him-to-try: gold fail, judge pass. canned why", text)

    def test_two_judges_are_each_scored_and_compared_and_a_low_kappa_misses_the_bar(self):
        a = canned(self.folder, "a.json", {"explain-first-asks-him-to-try"})
        b = canned(self.folder, "b.json", {"day-before-minutes-and-cuts-named", "not-landed-two-questions"})
        result, text = check_calibration.run(self.args(f"{a},{b}"), None)
        self.assertEqual([(j["right"], j["accuracy"]) for j in result["judges"]], [(25, 0.9615), (24, 0.9231)])
        pair = result["pairs"][0]
        self.assertEqual((pair["same"], pair["of"], pair["kappa"]), (23, 26, 0.7692),
                         "a passes 14 of 26 and b passes 13, they agree on 23, chance is (14 * 13 + 12 * 13) / 676 = 1/2, so (23/26 - 1/2) / (1/2) = 10/13")
        self.assertEqual((result["all_agree"]["right"], result["passed"], result["exit_code"]), (25, False, 1))
        self.assertIn("kappa 0.77 is under 0.80", text)
        self.assertIn("all agree", text)
        self.assertEqual({len(v["judges"]) for v in result["verdicts"]}, {2})

    def test_a_case_with_no_verdict_is_counted_wrong_and_shown_as_no_verdict(self):
        result, text = check_calibration.run(self.args(canned(self.folder, "a.json", silent={"side-question-answered-task-kept"})), None)
        self.assertEqual((result["judges"][0]["no_verdict"], result["judges"][0]["right"]), (1, 25))
        self.assertIn("side-question-answered-task-kept: gold pass, judge no verdict.", text)

    def test_the_check_runs_with_no_binary_writes_its_result_and_exits_non_zero_under_the_bar(self):
        out = self.folder / "out"
        shown = io.StringIO()
        with contextlib.redirect_stdout(shown):
            met = run.main(["judge-calibration", "--judge-model", canned(self.folder, "a.json"), "--out", str(out)])
            under = run.main(["judge-calibration", "--judge-model", canned(self.folder, "b.json", {"explain-first-asks-him-to-try", "just-tell-me-answers-only",
                                                                                            "side-question-new-task-in-its-place"}), "--out", str(out)])
        self.assertEqual((met, under), (0, 1))
        written = load(out / "judge-calibration-gold-transcripts.json")
        self.assertEqual((written["check"], written["passed"], written["judges"][0]["right"]), ("judge-calibration", False, 23))
        self.assertNotIn("binary", written)
        self.assertIn("Judge calibration on gold-transcripts: 26 exchanges, 10 rubrics", shown.getvalue())

    def test_a_check_that_takes_one_judge_refuses_several_before_any_run(self):
        for check in ("plan-build", "history"):
            with self.assertRaises(SystemExit) as refused:
                run.main([check, "--binary", "none", "--fixture", str(HERE / "dummy" / "course"), "--judge-model", "claude-sonnet-5-5,openai:some-model"])
            self.assertIn("one judge", str(refused.exception))


if __name__ == "__main__":
    unittest.main()
