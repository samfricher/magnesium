from __future__ import annotations

import sys
import tempfile
import unittest
from datetime import datetime, timedelta
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import plan_climb
from common import save


def at(hours: float) -> str:
    return (datetime.now().astimezone() + timedelta(hours=hours)).isoformat()


def row(fixture: str, n: int, end: float, **more) -> dict:
    return {"fixture": fixture, "n": n, "minutes": 10, "cost_usd": 2.0, "scores": [{"end": end, "slow_end": end / 2, "kept_end": end / 2, "miss_end": end / 2, "of_the_course": 40, "read_well": True, "plan_minutes": 600, "minutes": 600}]} | more


def rows(values: dict[str, list[float]], **more) -> list[dict]:
    return [row(name, n, end, **more) for name, ends in values.items() for n, end in enumerate(ends, 1)]


PLAN = {"fixtures": ["a", "b"], "hidden": ["h"], "first": "one", "best": "one", "target": 80, "until": at(5), "usd": 100, "stall": 3, "builds": 3, "confirms": 1, "parallel": 1}


class Deciding(unittest.TestCase):
    old = rows({"a": [40, 42, 44], "b": [50, 52, 54]})

    def decide(self, new: list[dict], last: bool = True) -> str | None:
        return plan_climb.judge(plan_climb.weigh(self.old, new, ["a", "b"]), last).get("verdict")

    def test_a_clear_gain_is_kept_and_a_lucky_one_is_not(self):
        self.assertEqual(self.decide(rows({"a": [60, 61, 62], "b": [66, 67, 68]})), "kept")
        self.assertEqual(self.decide(rows({"a": [41, 48, 40], "b": [50, 58, 51]})), "not settled")
        self.assertEqual(self.decide(rows({"a": [30, 31, 32], "b": [40, 41, 42]})), "dropped")

    def test_a_first_look_only_drops(self):
        self.assertEqual(self.decide(rows({"a": [30], "b": [50]}), last=False), "dropped")
        self.assertIsNone(self.decide(rows({"a": [60], "b": [70]}), last=False))

    def test_a_gain_that_ruins_one_subject_is_not_kept(self):
        self.assertEqual(self.decide(rows({"a": [90, 91, 92], "b": [38, 39, 40]})), "dropped")

    def test_a_gain_bought_with_more_work_or_a_longer_wait_is_not_kept(self):
        better = {"a": [60, 61, 62], "b": [66, 67, 68]}
        fuller = [r | {"scores": [r["scores"][0] | {"plan_minutes": 900}]} for r in rows(better)]
        self.assertEqual(self.decide(fuller), "dropped")
        self.assertEqual(self.decide(rows(better, minutes=30)), "dropped")

    def test_a_planner_that_saw_the_test_or_made_no_plan_is_broken(self):
        self.assertEqual(self.decide(rows({"a": [60, 61, 62]}) + rows({"b": [90, 90, 90]}, leaked=["final"])), "broken")
        self.assertEqual(self.decide(rows({"a": [60, 61, 62]})), "broken")

    def test_questions_that_were_not_found_cost_their_own_marks_and_not_the_whole_plan(self):
        found = row("a", 1, 64.9)
        unfound = found | {"scores": [found["scores"][0] | {"read_well": False}]}
        self.assertEqual(plan_climb.ready(unfound), 64.9)
        self.assertEqual((plan_climb.ready(found | {"leaked": ["final"]}), plan_climb.ready(found | {"scores": []})), (0.0, 0.0))
        self.assertEqual(self.decide([r | {"scores": [r["scores"][0] | {"read_well": False}]} for r in rows({"a": [60, 61, 62], "b": [66, 67, 68]})]), "kept")

    def test_a_gain_that_needs_a_perfect_learner_or_drops_the_courses_own_questions_is_not_kept(self):
        better = rows({"a": [60, 61, 62], "b": [66, 67, 68]})
        told = lambda **more: plan_climb.judge(plan_climb.weigh(self.old, [r | {"scores": [r["scores"][0] | more]} for r in better], ["a", "b"]), True)
        self.assertEqual(told()["verdict"], "kept")
        self.assertIn("everything right", told(miss_end=10)["why"])
        self.assertIn("own questions", told(of_the_course=5)["why"])


class Rails(unittest.TestCase):
    names = ["a", "b", "c", "d"]
    old = rows({name: [40, 42, 44] for name in names})

    def decide(self, new: list[dict], paired: bool = False) -> dict:
        return plan_climb.judge(plan_climb.weigh(self.old, new, self.names, paired), True)

    def changed(self, **more) -> list[dict]:
        return [r | {"scores": [r["scores"][0] | more]} for r in rows({name: [60, 61, 62] for name in self.names})]

    def test_the_score_cannot_be_raised_by_touching_all_once_or_by_what_is_soon_forgotten(self):
        self.assertEqual(self.decide(self.changed())["verdict"], "kept")
        self.assertEqual(self.decide(self.changed(slow_end=20))["verdict"], "dropped")
        self.assertEqual(self.decide(self.changed(kept_end=20))["verdict"], "dropped")

    def test_a_build_without_a_plan_counts_as_nothing(self):
        new = [r | ({"scores": []} if r["n"] > 1 else {}) for r in rows({name: [60, 61, 62] for name in self.names})]
        told = self.decide(new)
        self.assertEqual((told["verdict"], told["no_plan"]), ("dropped", 8))

    def test_limits_are_held_against_the_first_planner_and_do_not_slide(self):
        first = rows({"a": [55, 56, 57]} | {name: [30, 31, 32] for name in "bcd"})
        new = rows({"a": [44, 45, 46]} | {name: [60, 61, 62] for name in "bcd"})
        self.assertEqual(plan_climb.judge(plan_climb.weigh(self.old, new, self.names), True)["verdict"], "kept")
        self.assertEqual(plan_climb.judge(plan_climb.weigh(self.old, new, self.names, first=first), True)["verdict"], "dropped")

    def test_a_gain_on_one_subject_alone_is_not_kept(self):
        told = self.decide(rows({"a": [90, 91, 92], "b": [39, 41, 43], "c": [39, 41, 43], "d": [41, 43, 45]}))
        self.assertNotEqual(told["verdict"], "kept")


class Replaying(unittest.TestCase):
    def test_plans_compared_with_themselves_settle_a_small_steady_gain(self):
        ends = {"a": [30, 50, 70], "b": [20, 45, 80]}
        old, new = rows(ends), rows({name: [end + 3 for end in found] for name, found in ends.items()})
        self.assertGreater(plan_climb.weigh(old, new, ["a", "b"])["luck"], 0.5)
        self.assertLess(plan_climb.weigh(old, new, ["a", "b"], paired=True)["luck"], 0.05)
        self.assertEqual(plan_climb.flips([0.0, 0.0]), 1)


class Running(unittest.TestCase):
    def test_a_finished_plan_is_never_built_twice_and_a_limit_stops_without_losing_any(self):
        with tempfile.TemporaryDirectory() as root:
            home, asked = Path(root), []

            def make(home, plan, planner, fixture, n):
                asked.append((fixture, n))
                return {"fixture": fixture, "n": n, "errors": ["Claude usage limit reached"]} if len(asked) == 4 else row(fixture, n, 50)

            with self.assertRaises(plan_climb.Stop):
                plan_climb.build(home, PLAN, "one", ["a", "b"], 3, make)
            self.assertEqual(len(plan_climb.kept_rows(home, "one", ["a", "b"])), 3)
            self.assertEqual(len(plan_climb.build(home, PLAN, "one", ["a", "b"], 3, make)), 6)
            self.assertEqual(len(asked), 7)

    def test_a_plan_that_failed_is_tried_once_more_and_then_noted(self):
        with tempfile.TemporaryDirectory() as root:
            asked = []

            def make(home, plan, planner, fixture, n):
                asked.append(fixture)
                return {"fixture": fixture, "n": n, "errors": ["the plan was not saved"]}

            self.assertEqual(len(plan_climb.build(Path(root), PLAN, "one", ["a"], 1, make)), 1)
            self.assertEqual(asked, ["a", "a"])

    def test_it_stops_for_time_money_no_progress_or_the_target(self):
        with tempfile.TemporaryDirectory() as root:
            home = Path(root)
            for n in (1, 2, 3):
                for name in ("a", "b"):
                    save(plan_climb.place_of(home, "one", name, n), row(name, n, 50))
                    save(plan_climb.place_of(home, "two", name, n), row(name, n, 85))
            self.assertIsNone(plan_climb.why_stop(home, PLAN))
            self.assertIn("past", plan_climb.why_stop(home, PLAN | {"until": at(-1)}))
            self.assertIn("spent", plan_climb.why_stop(home, PLAN | {"usd": 20}))
            self.assertIn("target", plan_climb.why_stop(home, PLAN | {"best": "two"}))
            for verdict in ("kept", "dropped", "broken", "not settled"):
                plan_climb.note(home, {"what": "try", "planner": verdict, "verdict": verdict})
            self.assertIn("3 tries", plan_climb.why_stop(home, PLAN))


if __name__ == "__main__":
    unittest.main()
