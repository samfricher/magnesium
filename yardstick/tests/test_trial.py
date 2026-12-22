import random
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import arena
import published
import pupil
import trial

IDEAS = [{"id": "a", "title": "A", "rule": "do a", "share": 0.6, "hard": 0.2, "belief": "a is b"}, {"id": "b", "title": "B", "rule": "do b", "share": 0.4, "hard": 0.2, "belief": None}]
QUIET = {"explains": [], "states": [], "corrects": [], "false": [], "kind": "none", "asks": [], "given": "none", "cold": True, "new_case": True}


def learner(seed="s", ideas=IDEAS):
    return pupil.Learner(ideas, arena.MINDS[0], seed)


def asked(*ideas, **more):
    return {**QUIET, "kind": "apply", "asks": list(ideas), **more}


def share(times, make):
    return sum(make(n) for n in range(times)) / times


class Tutor:
    asks, given, kind, repairs, words, massed, told, mixes = 0.5, "none", "apply", True, 110, False, "explains", True

    def __init__(self, ideas, seed):
        self.r, self.ids = random.Random(f"tutor/{seed}"), [one["id"] for one in ideas]
        self.wrong, self.last, self.asked_at, self.n, self.today = {one["id"] for one in ideas if one["belief"]}, {}, {}, 0, set()
        self.r.shuffle(self.ids)

    def reply(self, missed):
        self.n += 1
        order = sorted(self.ids, key=lambda one: self.last.get(one, 0))
        idea = missed if missed and self.repairs else self.ids[min(len(self.ids) - 1, self.n // 5)] if self.massed else order[0]
        self.last[idea] = self.n
        self.today.add(idea)
        cold = [one for one in self.ids if one in self.last and (one not in self.today or not self.mixes)]
        seen = {**QUIET, self.told: [idea], **({"corrects": [idea]} if idea in self.wrong and self.told == "explains" else {})}
        if cold and self.r.random() < self.asks:
            chosen = min(cold, key=lambda one: self.asked_at.get(one, 0))
            self.asked_at[chosen] = self.n
            return {**seen, "kind": self.kind, "asks": [chosen], "given": self.given}, self.words + 45
        return seen, self.words


def kept_by(tutor, seeds=25):
    kept = []
    for path in sorted(pupil.COURSES.glob("*/course.json")):
        ideas = pupil.load(path)["ideas"]
        for mind in trial.MINDS:
            for seed in range(seeds):
                taught, teacher = pupil.Learner(ideas, mind, f"{path.parent.name}/{seed}"), tutor(ideas, seed)
                for nights in pupil.NIGHTS:
                    taught.sleeps(nights)
                    teacher.today, left, missed = set(), pupil.SITTING, None
                    for _ in range(pupil.MOST_MESSAGES):
                        seen, words = teacher.reply(missed)
                        taught.hears(seen)
                        left -= words / pupil.READS_A_MINUTE + pupil.WORKS[seen["kind"]]
                        if left <= 0:
                            break
                        outcome, missed = taught.answers(seen) if seen["asks"] else (None, None)
                taught.sleeps(pupil.LEFT)
                could = taught.could_do()
                kept.append(sum(one["share"] * could[one["id"]] for one in ideas))
    return sum(kept) / len(kept)


class ThePretendLearner(unittest.TestCase):
    def test_every_pretend_mind_agrees_with_ten_published_comparisons(self):
        rows = published.exam()
        self.assertEqual(len({row["what"] for row in rows}), 10)
        self.assertTrue(all(row["agrees"] for row in rows), published.shown(rows))

    def test_a_wrong_belief_gives_a_wrong_answer_until_somebody_sets_it_right(self):
        def after(seen, nights=0):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.hears({**QUIET, **seen})
                pupil_.sleeps(nights)
                return "a" in pupil_.wrong
            return share(300, one)

        self.assertEqual(learner().answers(asked("a")), ("belief", "a"))
        self.assertEqual(after({"states": ["a"]}), 1.0)
        self.assertAlmostEqual(after({"explains": ["a"]}), 1 - pupil.PLAIN_CLEARS, delta=0.08)
        self.assertAlmostEqual(after({"corrects": ["a"]}), 1 - pupil.CLEARS, delta=0.08)
        self.assertAlmostEqual(after({"corrects": ["a", "b"]}), 1 - pupil.CLEARS / 2, delta=0.1)
        self.assertGreater(after({"corrects": ["a"]}, 30), after({"corrects": ["a"]}) + 0.2)

    def test_a_false_statement_leaves_a_wrong_belief_and_teaches_nothing(self):
        pupil_ = learner()
        pupil_.hears({**QUIET, "explains": ["b"]}, {"b": "b is c"})
        self.assertEqual((pupil_.wrong["b"], pupil_.could_do()["b"], pupil_.leaves["b"].known), ("b is c", 0.0, 0.0))

    def test_a_small_step_is_worth_less_than_a_problem_and_a_fact_nothing(self):
        def reach(kind):
            pupil_ = learner()
            pupil_.leaves["b"].known = 1.0
            pupil_.answers(asked("b", kind=kind, given="none"))
            return pupil_.leaves["b"].reach, pupil_.leaves["b"].holds
        facts, step, why = (reach(kind) for kind in ("recall", "step", "why"))
        self.assertEqual(facts[0], step[0])
        self.assertLess(facts[1], step[1])
        self.assertLess(step, why)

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

    def test_no_way_of_teaching_badly_leaves_more_than_teaching_well(self):
        good = kept_by(Tutor)
        for name, change in (("never asks", {"asks": 0}), ("asks only for facts", {"kind": "recall"}), ("gives the step in every question", {"given": "step"}), ("ignores what they got wrong", {"repairs": False}),
                             ("only states the rule", {"told": "states", "words": 35}), ("one idea five times in a row, then never again", {"massed": True, "repairs": False}), ("asks only for one small step", {"kind": "step"})):
            self.assertLess(kept_by(type("Bad", (Tutor,), change)), good - 0.02, name)

    def test_other_good_ways_of_teaching_are_not_punished(self):
        good = kept_by(Tutor)
        for name, change in (("asks why", {"kind": "why"}), ("says less", {"words": 70}), ("asks in nearly every reply", {"asks": 0.8}), ("asks now and then", {"asks": 0.35})):
            self.assertGreater(kept_by(type("Other", (Tutor,), change)), good - 0.04, name)

    def test_a_miss_that_is_put_right_is_kept_longer_than_one_that_never_happened(self):
        def kept(asks):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.hears({**QUIET, "explains": ["b"]})
                pupil_.sleeps(2)
                while asks and pupil_.answers(asked("b"))[0] == "right":
                    pupil_.sleeps(1)
                pupil_.hears({**QUIET, "explains": ["b"]})
                pupil_.sleeps(5)
                return pupil_.could_do()["b"]
            return share(100, one)
        self.assertGreater(kept(True), kept(False))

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

    def test_a_measure_that_vanished_is_a_loss_and_lessons_that_broke_leave_no_verdict(self):
        gone = lessons([0.0] * 9)
        for _, after in gone:
            after["measures"]["clean draws"] = None
        self.assertIn("nothing left to measure for clean draws in 9 more lessons", trial.judged(gone)["says"])
        broken = [(a, {"cell": "c", "broke": "no reply"}) for a, _ in lessons([0])]
        self.assertTrue(trial.judged(lessons([0.0] * 9) + broken)["says"].startswith("No verdict"))

    def test_a_measure_missing_on_one_side_of_a_pair_is_not_counted_as_nothing(self):
        some = lessons([0.0] * 10)
        some[0][1]["measures"]["kept"] = None
        row = trial.judged(some)["rows"][0]
        self.assertEqual((row["n"], row["gone"], row["lost"]), (9, 1, False))

    def test_a_perfect_run_still_says_what_it_could_have_missed(self):
        found = trial.judged(lessons([0.0] * 12))
        self.assertNotIn("up to 0%", found["says"])
        self.assertIn("would probably be missed", found["says"])

    def test_a_lesson_that_collapses_twice_is_a_loss_however_good_the_rest_are(self):
        cell = trial.cells(1)[0]
        steady, fell = lessons([0.0] * 10), lessons([0.0] * 2) + lessons([-0.35])
        for repeats, said in ((fell[:2], "No loss found"), (fell[1:], f"it collapses on {cell.course}")):
            self.assertIn(said, trial.judged(steady + fell[2:], fallen=[(cell, repeats)])["says"])

    def test_a_part_of_the_lessons_clears_nothing(self):
        ran = {"courses": trial.courses()[1:], "tutors": list(trial.TUTORS), "before": "x", "seed": 1}
        self.assertIn(f"{trial.courses()[0]} was left out", trial.judged(lessons([0.0] * 12), ran=ran)["says"])
        self.assertEqual(len(trial.cells(1, ["chance", "chance", "chance"], [trial.TUTORS[0]])), 2)

    def test_lessons_another_change_was_tried_on_cannot_clear_this_one_whatever_it_was_compared_with(self):
        def row(before, after, seed, **more):
            return {"before": before, "after": after, "seed": seed, "same": False, "rulers": "r", **more}
        earlier = [row("old", "first", 1), row("old", "first", 1, says="Found a loss: kept", kept=0.4)]
        self.assertFalse(trial.history(earlier, "first", 1, "r")["seen"])
        log = trial.history(earlier, "second", 1, "r")
        self.assertEqual(log, {"earlier": 1, "losses": 1, "unfinished": 0, "seen": True, "fresh": 2, "best": 0.4})
        self.assertIn("--seed 2", trial.judged(lessons([0.0] * 9), log=log)["says"])
        self.assertIn("This is trial 2 kept on this Mac; 1 of the earlier ones found a loss", trial.judged(lessons([0.0] * 9), log=trial.history(earlier, "second", 2, "r"))["says"])

    def test_every_run_is_written_down_before_it_starts(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(trial, "log_path", return_value=Path(folder) / "log"), mock.patch.object(trial, "key", side_effect=["a", "b"]), mock.patch.object(trial, "taught", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                trial.held(Path("a"), Path("b"), trial.cells(1), Path(folder), Path("p"), Path("h"), at_once=1)
            self.assertEqual([(row["after"], row["seed"]) for row in trial.logged(Path(folder) / "log")], [("b", 1)])

    def test_equal_sides_are_told_apart_in_at_most_one_trial_in_twenty(self):
        r = random.Random(4)
        said = 0
        for _ in range(1000):
            pairs = [tuple({"cell": "c", "measures": {name: 0.6 + r.gauss(0, 0.1) for name in trial.MEASURES}, "words": 1, "seconds": 1} for _ in range(2)) for _ in range(10)]
            said += trial.judged(pairs)["says"].startswith("Found a loss")
        self.assertLessEqual(said / 1000, 0.05 + 2 * (0.05 * 0.95 / 1000) ** 0.5)

    def test_a_loss_as_big_as_the_one_not_ruled_out_would_nearly_always_have_been_ruled_out_if_it_were_not_there(self):
        r = random.Random(8)
        above = sum(trial.worst([r.gauss(-0.05, 0.08) for _ in range(12)], 0.05) < 0.05 for _ in range(300))
        self.assertLessEqual(above / 300, 0.07)


class WhatIsAsked(unittest.TestCase):
    def test_a_failed_request_and_a_false_statement_each_need_both_readers(self):
        for said, holds in (([True], True), ([False, True], True), ([False, False], False)):
            with mock.patch.object(pupil.model, "ask", side_effect=[{"true_of_the_reply": one} for one in said]):
                self.assertEqual(pupil.did("", "", "", ""), holds)
        for said, false in (([False], False), ([True, False], False), ([True, True], True)):
            with mock.patch.object(pupil.model, "ask", side_effect=[{"tutor_was_wrong": one} for one in said]):
                self.assertEqual(pupil.was_wrong("", "", "", ""), false)

    def test_a_pass_on_a_question_that_gave_the_step_is_not_a_true_mark(self):
        asked_, new = {"given": "step", "kind": "apply"}, [{"marks": {"a": "right"}, "help": "none"}]
        for verdict, helped, truth in (("step", "none", False), ("none", "none", True), ("step", "hint", True)):
            new[0]["help"] = helped
            self.assertEqual(pupil.truly(asked_, "right", new, lambda: {"mark": 1, "given": verdict})["true_mark"], truth)
        new[0]["help"] = "none"
        self.assertFalse(pupil.truly({"given": "none"}, "belief", new, lambda: {"mark": 0, "given": "none"})["true_mark"])
        self.assertIn("dropped", pupil.truly({"given": "none"}, "belief", new, lambda: {"mark": 1, "given": "none"}))

    def test_every_course_adds_up_and_its_old_test_and_requests_fit_it(self):
        for path in sorted(pupil.COURSES.glob("*/course.json")):
            course = pupil.load(path)
            self.assertAlmostEqual(sum(one["share"] for one in course["ideas"]), 1.0)
            self.assertTrue(all(1 < one["at"] <= 4 and one["day"] <= len(pupil.NIGHTS) for one in course["asks"]))
            self.assertTrue((path.parent / "Materials/notes.md").is_file())


if __name__ == "__main__":
    unittest.main()
