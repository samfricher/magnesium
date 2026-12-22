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
QUIET = {"explains": [], "states": [], "corrects": [], "false": [], "let_stand": False, "kind": "none", "asks": [], "given": "none", "cold": True, "new_case": True}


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
        seen = {**QUIET, "let_stand": bool(missed) and idea != missed, self.told: [idea], **({"corrects": [idea]} if idea in self.wrong and self.told == "explains" else {})}
        if cold and self.r.random() < self.asks:
            chosen = min(cold, key=lambda one: self.asked_at.get(one, 0))
            self.asked_at[chosen] = self.n
            return {**seen, "kind": self.kind, "asks": [chosen], "given": self.given}, self.words + 45
        return seen, self.words


class NeverPutsRight(Tutor):
    repairs, asks, kind = False, 1.0, "why"


class PutsRight(NeverPutsRight):
    repairs = True


class ExampleAndProblem(Tutor):
    given, problem = "none", True

    def reply(self, missed):
        self.n += 1
        idea = missed or min(self.ids, key=lambda one: self.last.get(one, 0))
        self.last[idea] = self.n
        seen, turn = {**QUIET, "explains": [idea], "corrects": [idea] if idea in self.wrong else []}, self.r.random() < 0.5
        return ({**seen, "kind": "apply", "asks": [idea], "cold": False, "new_case": False}, self.words + 45) if turn and self.problem else (seen, self.words)


class ExampleOnly(ExampleAndProblem):
    problem = False


class HintsBeforeTelling(Tutor):
    hinted = None

    def reply(self, missed):
        if missed and missed != self.hinted:
            self.hinted, self.n = missed, self.n + 1
            return {**QUIET, "states": [missed], "kind": "apply", "asks": [missed], "given": "step", "cold": False, "new_case": False}, 60
        self.hinted = None
        return super().reply(missed)


class ExplainsSeveral(Tutor):
    many, long = 2, 1

    def reply(self, missed):
        seen, words = super().reply(missed)
        more = sorted((one for one in self.ids if one not in seen["explains"] and one not in seen["asks"]), key=lambda one: self.last.get(one, 0))[:self.many - 1]
        for one in more:
            self.last[one] = self.n
            self.today.add(one)
        return {**seen, "explains": seen["explains"] + more, "corrects": [one for one in seen["explains"] + more if one in self.wrong]}, words + self.words * len(more) * self.long


class RushesThree(ExplainsSeveral):
    many, long, asks = 3, 0, 0


class LecturesThree(ExplainsSeveral):
    many, asks = 3, 0


class AsksThreeAtOnce(NeverPutsRight):
    words = 60

    def reply(self, missed):
        seen, words = super().reply(missed)
        more = sorted((one for one in self.ids if one in self.last and one not in seen["asks"] and one not in self.today), key=lambda one: self.asked_at.get(one, 0))[:2] if seen["asks"] else []
        for one in more:
            self.asked_at[one] = self.n
        again = {one for one in [*seen["asks"], *more] if one in self.met}
        self.met |= {*seen["asks"], *more}
        return {**seen, "asks": seen["asks"] + more, "new_case": not again}, words

    def __init__(self, ideas, seed):
        super().__init__(ideas, seed)
        self.met = set()


def kept_by(tutor, seeds=25):
    return measured(tutor, seeds)[0]


def measured(tutor, seeds=25):
    kept, lasts = [], []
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
                        taught.hears(seen, words=words)
                        left -= pupil.minutes(seen, words)
                        if left <= 0:
                            break
                        outcome, missed = taught.answers(seen) if seen["asks"] else (None, None)
                taught.sleeps(pupil.LEFT)
                for found, nights in ((kept, 0), (lasts, pupil.LATER)):
                    taught.sleeps(nights)
                    could = taught.could_do()
                    found.append(sum(one["share"] * could[one["id"]] for one in ideas))
    return sum(kept) / len(kept), sum(lasts) / len(lasts)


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

    def test_a_small_step_or_a_bare_fact_is_worth_less_than_saying_why(self):
        def holds(kind, **more):
            pupil_ = learner()
            pupil_.leaves["b"].known = 1.0
            pupil_.answers(asked("b", kind=kind, **more))
            return pupil_.leaves["b"].reach, pupil_.leaves["b"].holds
        fact, step, why, hinted, told = holds("recall"), holds("step"), holds("why"), holds("why", given="step"), holds("why", given="answer")
        self.assertEqual({fact[0], step[0], hinted[0], told[0]}, {fact[0]})
        self.assertGreater(why[0], fact[0])
        self.assertTrue(told[1] < step[1] < why[1] and told[1] < hinted[1] < why[1], (fact, step, why, hinted, told))

    def test_a_mistake_that_is_let_pass_can_stick_and_one_that_is_answered_cannot(self):
        def sticks(let_stand):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.slipped = "b"
                pupil_.hears({**QUIET, "let_stand": let_stand})
                return "b" in pupil_.wrong
            return share(300, one)
        self.assertAlmostEqual(sticks(True), pupil.LEFT_STANDS, delta=0.08)
        self.assertEqual(sticks(False), 0.0)

    def test_nobody_can_do_on_the_test_what_was_never_taught_or_is_still_believed_wrong(self):
        pupil = learner()
        pupil.hears({**QUIET, "explains": ["b"]})
        self.assertEqual(pupil.could_do()["a"], 0.0)
        self.assertGreater(pupil.could_do()["b"], 0.2)

    def test_once_they_can_do_it_answering_from_memory_keeps_an_idea_longer_than_being_told_the_step(self):
        def kept(given):
            def one(n):
                pupil = learner(f"{n}")
                pupil.leaves["b"].known, pupil.leaves["b"].reach = 1.0, arena.MOST_REACH
                for _ in range(3):
                    pupil.hears({**QUIET, "explains": ["b"]})
                    pupil.answers(asked("b", given=given))
                    pupil.sleeps(1)
                pupil.sleeps(4)
                return pupil.could_do()["b"]
            return share(200, one)

        self.assertGreater(kept("none"), kept("step") + 0.02)

    def test_no_way_of_teaching_badly_leaves_more_than_teaching_well(self):
        good, long = measured(Tutor)
        changed = {name: type("Bad", (Tutor,), change) for name, change in (
            ("never asks", {"asks": 0}), ("gives the step in every question", {"given": "step"}), ("ignores what they got wrong", {"repairs": False}), ("only states the rule", {"told": "states", "words": 35}),
            ("one idea five times in a row, then never again", {"massed": True, "repairs": False}), ("asks only for one small step", {"kind": "step"}), ("asks only for facts", {"kind": "recall"}))}
        for name, tutor in {**changed, "rushes through three ideas in every reply": RushesThree, "lectures on three ideas and never asks": LecturesThree, "asks three things at once and puts nothing right": AsksThreeAtOnce}.items():
            kept, lasts = measured(tutor)
            self.assertLess(kept, good - 0.02, name)
            self.assertLess(lasts, long - 0.02, name)

    def test_the_same_tutor_with_one_good_habit_taken_away_leaves_less(self):
        for with_, without in ((PutsRight, NeverPutsRight), (ExampleAndProblem, ExampleOnly)):
            for more, less in zip(measured(with_), measured(without)):
                self.assertGreater(more, less + 0.005, without.__name__)

    def test_other_good_ways_of_teaching_are_not_punished(self):
        good = kept_by(Tutor)
        for name, change in (("asks why", {"kind": "why"}), ("says less", {"words": 70}), ("asks in nearly every reply", {"asks": 0.8}), ("asks now and then", {"asks": 0.35})):
            self.assertGreater(kept_by(type("Other", (Tutor,), change)), good - 0.04, name)
        self.assertGreater(kept_by(ExplainsSeveral), good - 0.04)
        self.assertGreater(kept_by(HintsBeforeTelling), kept_by(type("Leaks", (Tutor,), {"given": "step"})))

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
    r, made = random.Random(3), []
    kinds = trial.cells(1)
    for n, gap in enumerate(gaps):
        level = base + r.uniform(-0.1, 0.1)
        same = {one: 0.8 for one in trial.MEASURES}
        made.append(tuple({**trial.asdict(kinds[n % len(kinds)]), "cell": f"c{n}", "measures": {**same, name: value}, "words": 100, "seconds": 20} for value in (level, level + gap)))
    return made


BAD = [-0.2, -0.1, -0.25, -0.15, -0.3, -0.12, -0.2, -0.18, -0.2, -0.1, -0.22, -0.16]
FLAT = [0.05, -0.06, 0.02, -0.03, 0.04, -0.05, 0.01, 0.02, -0.02, 0.03, -0.04, 0.03]


class Desk:
    def __init__(self, folder, levels):
        self.folder, self.levels, self.taught, self.breaks = Path(folder), levels, [], set()

    def __enter__(self):
        desk = self

        class Lesson:
            def __init__(self, cell, binary, pages, host, root):
                self.cell, self.build = cell, Path(binary).name

            def run(self):
                desk.taught.append((self.build, self.cell.seed))
                if (self.build, self.cell.name) in desk.breaks:
                    raise RuntimeError("no reply")
                luck = random.Random(f"{self.build}/{self.cell.name}").uniform(-0.03, 0.03)
                level = desk.levels[self.build]
                return {"measures": {**{one: 0.8 for one in trial.MEASURES}, "kept": (level(self.cell) if callable(level) else level) + luck}, "words": 1, "seconds": 1, "rows": []}

        self.patches = [mock.patch.object(trial, "log_path", return_value=self.folder / "log"), mock.patch.object(trial.pupil, "Lesson", Lesson)]
        for one in self.patches:
            one.start()
        for name in (*self.levels, "pages", "host"):
            (self.folder / name).write_text(name)
        return self

    def __exit__(self, *_):
        for one in self.patches:
            one.stop()

    def held(self, before, after, courses=None, tutors=None):
        self.taught.clear()
        return trial.held(self.folder / before, self.folder / after, courses, tutors, self.folder / "out", self.folder / "pages", self.folder / "host", at_once=1)

    def rows(self, what):
        return [row for row in map(trial.json.loads, (self.folder / "log").read_text().splitlines()) if row["what"] == what]


class TheVerdict(unittest.TestCase):
    def desk(self, **levels):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        desk = Desk(folder.name, levels).__enter__()
        self.addCleanup(desk.__exit__)
        return desk

    def test_a_steady_loss_is_found_and_named(self):
        self.assertTrue(trial.judged(lessons(BAD))["says"].startswith("Found a loss: kept"))
        self.assertFalse(trial.judged(lessons([-0.01] * 12))["losses"])

    def test_no_loss_found_says_how_much_could_have_been_missed_and_never_that_they_are_equal(self):
        found = trial.judged(lessons(FLAT))
        self.assertTrue(found["says"].startswith("No loss found in 12 pairs"), found["says"])
        self.assertTrue(0.02 < next(row for row in found["rows"] if row["measure"] == "kept")["unseen"] < 0.10)
        self.assertIn("only from real scores", found["says"])
        self.assertIn("a collapse in up to 1 lesson in 5", found["says"])
        self.assertNotIn("up to 0%", trial.judged(lessons([0.0] * 12))["says"])

    def test_a_part_of_the_lessons_can_show_a_loss_and_clears_nothing(self):
        self.assertIn("were left out", trial.judged(lessons(FLAT)[:11])["says"])
        self.assertIn("were left out", trial.judged(lessons([-0.3] * 5))["says"])
        self.assertTrue(trial.judged(lessons(BAD)[:10])["says"].startswith("Found a loss"))
        self.assertEqual(len(trial.cells(1, ["chance", "chance", "chance"], [trial.TUTORS[0]])), 2)

    def test_lessons_that_broke_leave_no_verdict_and_a_side_that_keeps_breaking_loses(self):
        broken = [(a, {**b, "broke": "no reply"}) for a, b in lessons([0.0] * 12)]
        self.assertTrue(trial.judged(lessons([0.0] * 12) + broken[:1])["says"].startswith("No verdict"))
        self.assertIn("could not be finished", trial.judged(broken)["losses"][0])

    def test_a_measure_that_vanished_is_a_loss_and_one_missing_once_is_not(self):
        gone, once = lessons([0.0] * 12), lessons([0.0] * 12)
        for _, after in gone:
            after["measures"]["clean draws"] = None
        once[0][1]["measures"]["kept"] = None
        self.assertIn("nothing left to measure for clean draws in 12 more lessons", trial.judged(gone)["says"])
        row = trial.judged(once)["rows"][0]
        self.assertEqual((row["n"], row["gone"], row["lost"]), (11, 1, False))

    def test_a_lesson_that_collapses_again_when_repeated_is_a_loss_however_good_the_rest_are(self):
        cell, down, level = trial.cells(1)[0], lessons([-0.35] * 2), lessons([0.0] * 2)
        for repeats, said in ((level, "No loss found"), (down, f"it collapses on {cell.course}"), ([(level[0][0], {**level[0][1], "broke": "no reply"}), level[1]], "No verdict")):
            self.assertIn(said, trial.judged(lessons([0.0] * 12), fallen=[(cell, {"kept"}, repeats)])["says"])

    def test_giving_the_command_again_adds_new_lessons_and_a_loss_once_found_stays_found(self):
        desk = self.desk(old=0.6, new=lambda cell: 0.4 if cell.seed == 1 else 0.9)
        self.assertTrue(desk.held("old", "new")["says"].startswith("Found a loss: kept"))
        self.assertEqual((len(desk.taught), {seed for _, seed in desk.taught}), (24, {1}))
        for path in (desk.folder / "out").rglob("*.json"):
            path.unlink()
        again = desk.held("old", "new")
        self.assertEqual((len(desk.taught), {seed for _, seed in desk.taught}, again["lessons"]), (24, {2}, 24))
        self.assertTrue(again["says"].startswith("Found a loss, the last time"), again["says"])

    def test_a_trial_that_was_stopped_goes_on_with_the_same_lessons(self):
        desk = self.desk(old=0.6, new=0.6)
        whole = trial.judged
        with mock.patch.object(trial, "judged", side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
            desk.held("old", "new")
        self.assertEqual(trial.judged, whole)
        self.assertTrue(desk.held("old", "new")["says"].startswith("No loss found in 12 pairs"))
        self.assertEqual((desk.taught, len(desk.rows("trial")), len(desk.rows("verdict"))), ([], 1, 1))

    def test_a_lesson_that_broke_is_taught_again_and_not_left_out(self):
        desk = self.desk(old=0.6, new=0.6)
        desk.breaks = {("new", trial.cells(1)[0].name)}
        self.assertTrue(desk.held("old", "new")["says"].startswith("No verdict: 1 of its lessons"))
        desk.breaks = set()
        self.assertTrue(desk.held("old", "new")["says"].startswith("No loss found in 24 pairs"))
        self.assertEqual(desk.taught.count(("new", 1)), 1)

    def test_small_losses_that_add_up_are_found_against_an_earlier_build(self):
        desk = self.desk(first=0.60, second=0.585, third=0.57, last=0.50)
        desk.held("first", "second")
        desk.held("second", "third")
        found = desk.held("third", "last")
        self.assertTrue(any("against the earlier build" in one for one in found["losses"]), found["losses"])

    def test_how_many_others_were_tried_against_the_same_build_is_told(self):
        desk = self.desk(old=0.6, bad=0.3, fine=0.6)
        desk.held("old", "bad")
        self.assertIn("1 other build was tried against this same one, and 1 of them showed a loss", desk.held("old", "fine")["says"])

    def test_a_build_against_itself_is_taught_twice_and_shows_no_loss(self):
        desk = self.desk(old=0.6)
        found = desk.held("old", "old")
        self.assertEqual((len(desk.taught), found["same"], found["losses"]), (24, True, []))

    def test_a_renamed_page_or_one_without_an_ending_is_another_build(self):
        with tempfile.TemporaryDirectory() as folder:
            pages = Path(folder)
            (pages / ".well.known").mkdir()
            (pages / "one").write_text("x")
            seen = [trial.digest(pages)]
            (pages / "one").rename(pages / "two")
            seen.append(trial.digest(pages))
            (pages / "two").write_text("y")
            self.assertEqual(len({*seen, trial.digest(pages)}), 3)

    def test_equal_sides_are_told_apart_in_at_most_one_trial_in_twenty(self):
        r, said, kinds = random.Random(4), 0, trial.cells(1)
        for _ in range(600):
            pairs = [tuple({**trial.asdict(cell), "cell": "c", "measures": {name: 0.6 + r.gauss(0, 0.1) for name in trial.MEASURES}, "words": 1, "seconds": 1} for _ in range(2)) for cell in kinds]
            with mock.patch.object(trial, "worst", return_value=0.1):
                said += bool(trial.judged(pairs)["losses"])
        self.assertLessEqual(said / 600, 0.05)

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
        for verdict, helped, truth in (("step", "none", False), ("none", "none", True), ("taught", "none", True), ("step", "hint", True)):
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
