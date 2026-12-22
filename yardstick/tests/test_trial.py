import random
import unittest
from unittest import mock

import arena
import pupil
import trial

IDEAS = [{"id": "a", "title": "A", "rule": "do a", "share": 0.6, "hard": 0.2, "belief": "a is b"}, {"id": "b", "title": "B", "rule": "do b", "share": 0.4, "hard": 0.2, "belief": None}]
QUIET = {"explains": [], "states": [], "corrects": [], "false": [], "kind": "none", "asks": [], "given": "none", "new_case": True}


def learner(seed="s", ideas=IDEAS):
    return pupil.Learner(ideas, arena.MINDS[0], seed)


def asked(*ideas, **more):
    return {**QUIET, "kind": "apply", "asks": list(ideas), **more}


def share(times, make):
    return sum(make(n) for n in range(times)) / times


class ThePretendLearner(unittest.TestCase):
    def test_a_wrong_belief_gives_a_wrong_answer_until_somebody_sets_it_right(self):
        def after(seen):
            def one(n):
                pupil = learner(f"{n}")
                pupil.hears({**QUIET, **seen})
                return "a" in pupil.wrong
            return share(300, one)

        self.assertEqual(learner().answers(asked("a")), ("belief", "a"))
        self.assertEqual(after({"states": ["a"]}), 1.0)
        self.assertAlmostEqual(after({"explains": ["a"]}), 0.5, delta=0.1)
        self.assertEqual(after({"corrects": ["a"]}), 0.0)

    def test_nobody_can_do_on_the_test_what_was_never_taught_or_is_still_believed_wrong(self):
        pupil = learner()
        pupil.hears({**QUIET, "explains": ["b"]})
        self.assertEqual(pupil.could_do()["a"], 0.0)
        self.assertGreater(pupil.could_do()["b"], 0.2)

    def test_answering_from_memory_keeps_an_idea_longer_than_being_told_the_step(self):
        def kept(given):
            def one(n):
                pupil = learner(f"{n}")
                for _ in range(3):
                    pupil.hears({**QUIET, "explains": ["b"]})
                    pupil.answers(asked("b", given=given))
                    pupil.sleeps(1)
                pupil.sleeps(4)
                return pupil.could_do()["b"]
            return share(200, one)

        self.assertGreater(kept("none"), kept("step") + 0.05)

    def test_ten_ideas_in_one_reply_teach_no_more_than_one_reply_can(self):
        def taught(*ideas):
            pupil_ = learner(ideas=[{**IDEAS[1], "id": name} for name in "bcdefg"])
            pupil_.hears({**QUIET, "explains": list(ideas)})
            return sum(pupil_.could_do().values())

        self.assertLess(taught(*"bcdefg"), 1.6 * taught("b"))

    def test_both_sides_meet_the_same_luck_whatever_else_was_asked(self):
        first, second = learner(), learner()
        second.luck("b", "answers")
        self.assertEqual([first.luck("a", "answers") for _ in range(3)], [second.luck("a", "answers") for _ in range(3)])


def lessons(gaps, base=0.5, name="kept"):
    r = random.Random(3)
    made = []
    for gap in gaps:
        level = base + r.uniform(-0.1, 0.1)
        same = {one: 0.8 for one in trial.MEASURES}
        made.append(tuple({"cell": "c", "measures": {**same, name: value}, "words": 100, "seconds": 20} for value in (level, level + gap)))
    return made


class TheVerdict(unittest.TestCase):
    def test_a_steady_loss_is_found_and_named(self):
        found = trial.judged(lessons([-0.2, -0.1, -0.25, -0.15, -0.3, -0.12, -0.2, -0.18]))
        self.assertTrue(found["says"].startswith("Found a loss: kept"), found["says"])

    def test_no_loss_found_says_how_much_could_have_been_missed_and_never_that_they_are_equal(self):
        found = trial.judged(lessons([0.05, -0.06, 0.02, -0.03, 0.04, -0.05, 0.01, 0.02, -0.02, 0.03]))
        self.assertTrue(found["says"].startswith("No loss found"))
        row = next(row for row in found["rows"] if row["measure"] == "kept")
        self.assertTrue(0.02 < row["unseen"] < 0.10, row)
        self.assertIn("only from real scores", found["says"])

    def test_few_lessons_give_no_verdict_and_a_side_that_keeps_breaking_loses(self):
        self.assertTrue(trial.judged(lessons([-0.3] * 5))["says"].startswith("No verdict"))
        broken = [(a, {"cell": "c", "broke": "no reply"}) for a, _ in lessons([0] * 4)]
        self.assertIn("could not be finished", trial.judged(lessons([0.0] * 8) + broken)["says"])

    def test_equal_sides_are_told_apart_in_at_most_one_trial_in_twenty(self):
        r = random.Random(4)
        said = 0
        for _ in range(300):
            pairs = [tuple({"cell": "c", "measures": {name: 0.6 + r.gauss(0, 0.1) for name in trial.MEASURES}, "words": 1, "seconds": 1} for _ in range(2)) for _ in range(10)]
            said += trial.judged(pairs)["says"].startswith("Found a loss")
        self.assertLessEqual(said / 300, 0.05)

    def test_a_loss_as_big_as_the_one_not_ruled_out_would_nearly_always_have_been_ruled_out_if_it_were_not_there(self):
        r = random.Random(8)
        above = sum(trial.worst([r.gauss(-0.05, 0.08) for _ in range(12)], 0.05) < 0.05 for _ in range(300))
        self.assertLessEqual(above / 300, 0.07)


class WhatIsAsked(unittest.TestCase):
    def test_a_failed_request_and_a_false_statement_each_need_both_readers(self):
        for said, holds in (([True], True), ([False, True], True), ([False, False], False)):
            with mock.patch.object(pupil.model, "ask", side_effect=[{"holds": one} for one in said]):
                self.assertEqual(pupil.says_yes(pupil.SO, so="", words="", reply=""), holds)
        for said, false in (([False], False), ([True, False], False), ([True, True], True)):
            with mock.patch.object(pupil.model, "ask", side_effect=[{"holds": one} for one in said]):
                self.assertEqual(pupil.says_yes(pupil.FALSE, need=all, quote="", notes="", reply=""), false)

    def test_every_course_adds_up_and_its_old_test_and_requests_fit_it(self):
        for path in sorted(pupil.COURSES.glob("*/course.json")):
            course = pupil.load(path)
            self.assertAlmostEqual(sum(one["share"] for one in course["ideas"]), 1.0)
            self.assertTrue(all(1 < one["at"] <= 4 and one["day"] <= len(pupil.NIGHTS) for one in course["asks"]))
            self.assertTrue((path.parent / "Materials/notes.md").is_file())


if __name__ == "__main__":
    unittest.main()
