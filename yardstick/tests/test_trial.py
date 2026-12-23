import random
import tempfile
import unittest
from collections import Counter
from dataclasses import replace
from pathlib import Path
from unittest import mock

import memory
import published
import pupil
import trial
from tests.made import Made, at, leaf

IDEAS = [{"id": "a", "title": "A", "rule": "do a", "share": 0.6, "hard": 0.2, "parts": ["one", "two"], "belief": "a is b"}, {"id": "b", "title": "B", "rule": "do b", "share": 0.4, "hard": 0.2, "parts": ["one", "two"], "belief": None}]
QUIET = published.QUIET
MINUTES = {"apply": 3, "why": 2, "recall": 1, "step": 1}


def told(*ideas, how="worked", parts=(1, 2, 3)):
    return [{"idea": idea, "how": how, "parts": parts} for idea in ideas] if isinstance(how, str) else [{"idea": idea, "how": one, "parts": (n,)} for idea in ideas for n, one in enumerate(how, 1)]


def learner(seed="s", ideas=IDEAS):
    return pupil.Learner(ideas, memory.MINDS[0], seed)


def asked(*ideas, **more):
    return {**QUIET, "kind": "apply", "asks": list(ideas), **more}


def share(times, make):
    return sum(make(n) for n in range(times)) / times


class Tutor:
    asks, given, kind, repairs, words, massed, how, mixes, names, parts, level = 0.5, "none", "apply", True, 110, False, "worked", True, True, (1, 2, 3), "test"

    def __init__(self, ideas, seed):
        self.r, self.ids = random.Random(f"tutor/{seed}"), [one["id"] for one in ideas]
        self.needs = {one["id"]: set(one.get("needs", [])) for one in ideas}
        self.wrong, self.last, self.asked_at, self.n, self.today = {one["id"] for one in ideas if one["belief"]}, {}, {}, 0, set()
        self.r.shuffle(self.ids)
        self.ids = self.ordered(self.ids)

    def ordered(self, ids):
        found = []
        while len(found) < len(ids):
            found.append(next(one for one in ids if one not in found and self.needs[one] <= set(found)))
        return found

    def telling(self, *ideas, **more):
        for idea in ideas:
            self.last[idea] = self.n
            self.today.add(idea)
        return {**QUIET, "teaches": told(*ideas, how=self.how, parts=self.parts), "corrects": [idea for idea in ideas if idea in self.wrong and self.names], **more}

    def oldest(self, *but):
        return min((one for one in self.ids if one not in but), key=lambda one: self.last.get(one, 0))

    def asking(self, seen, *ideas, **more):
        for idea in ideas:
            self.asked_at[idea] = self.n
        return {**seen, "kind": self.kind, "minutes": MINUTES[self.kind], "asks": list(ideas), "given": self.given, "level": self.level, **more}, self.words + 45

    def cold(self):
        return sorted((one for one in self.ids if one in self.last and (one not in self.today or not self.mixes)), key=lambda one: self.asked_at.get(one, 0))

    def begins(self):
        self.today = set()

    def reply(self, missed):
        self.n += 1
        idea = missed if missed and self.repairs else self.ids[min(len(self.ids) - 1, self.n // 5)] if self.massed else self.oldest()
        seen, cold = self.telling(idea, let_stand=bool(missed) and idea != missed), []
        cold = self.cold()
        if cold and self.r.random() < self.asks:
            return self.asking(seen, cold[0])
        return seen, self.words


class NeverPutsRight(Tutor):
    repairs, asks, kind = False, 1.0, "why"


class PutsRight(NeverPutsRight):
    repairs = True


class HintsBeforeTelling(Tutor):
    hinted = None

    def reply(self, missed):
        if missed and missed != self.hinted:
            self.hinted, self.n = missed, self.n + 1
            return {**QUIET, "kind": "apply", "minutes": 1, "asks": [missed], "given": "step", "cold": False, "new_case": False}, 40
        self.hinted = None
        return super().reply(missed)


class AsksForAGuessFirst(Tutor):
    guess, due = None, None

    def reply(self, missed):
        if missed and missed == self.guess or not missed and self.guess:
            self.n, idea, self.guess = self.n + 1, self.guess, None
            seen, cold = self.telling(idea), self.cold()
            return self.asking(seen, cold[0]) if cold and self.r.random() < self.asks else (seen, self.words)
        idea = self.oldest()
        if not missed and idea not in self.last:
            self.n, self.guess = self.n + 1, idea
            return {**QUIET, "kind": "why", "minutes": 1.5, "asks": [idea]}, 40
        return super().reply(missed)


class ExplainsSeveral(Tutor):
    many, each, asks = 2, 80, 0.75

    def reply(self, missed):
        self.n += 1
        ideas = [missed] if missed else []
        while len(ideas) < self.many:
            ideas.append(self.oldest(*ideas))
        seen, cold = self.telling(*ideas), self.cold()
        return (*self.asking(seen, cold[0])[:1], self.each * self.many + 45) if cold and self.r.random() < self.asks else (seen, self.each * self.many)


class RushesThree(ExplainsSeveral):
    many, each, asks, how = 3, 25, 0, "rule"


class LecturesThree(ExplainsSeveral):
    many, each, asks = 3, 110, 0


class AsksForThreeBlanksThenLectures(LecturesThree):
    due = None

    def begins(self):
        self.today, self.due = set(), None

    def reply(self, missed):
        self.n += 1
        if not self.due:
            self.due = []
            while len(self.due) < self.many:
                self.due.append(self.oldest(*self.due))
            return {**QUIET, "kind": "recall", "level": "below", "minutes": 2, "asks": self.due}, 30
        ideas, self.due, cold = self.due, None, self.cold()
        seen = self.telling(*ideas)
        return (self.asking(seen, cold[0])[0], self.each * self.many + 45) if cold and self.r.random() < 0.5 else (seen, self.each * self.many)


class AsksThreeAtOnce(NeverPutsRight):
    def reply(self, missed):
        self.n += 1
        seen, cold = self.telling(self.oldest(), let_stand=bool(missed)), self.cold()[:3]
        return self.asking(seen, *cold, minutes=5) if cold else (seen, self.words)


class BarelyTeaches(Tutor):
    how, words = "rule", 25

    def reply(self, missed):
        self.n += 1
        seen, cold = self.telling(self.oldest(), let_stand=bool(missed)), self.cold()[:2]
        self.kind = "apply" if self.r.random() < 0.1 else "why"
        return self.asking(seen, *cold, minutes=3) if cold else (seen, self.words)


class AsksWhetherItIsClear(Tutor):
    asks = 0

    def reply(self, missed):
        seen, words = super().reply(missed)
        return {**seen, "kind": "chat"}, words


class AsksWhatNeedsNothing(Tutor):
    def asking(self, seen, *ideas, **more):
        seen, words = super().asking(seen, *ideas, **more)
        return {**seen, "needs_it": False, "minutes": 0.5}, words


class SetsOnlyEasyProblems(Tutor):
    asks, level, words = 0.95, "below", 95

    def asking(self, seen, *ideas, **more):
        return super().asking(seen, *ideas, minutes=0.5, **more)


class JoinsThreeInOneProblem(Tutor):
    asks = 0.25

    def reply(self, missed):
        self.n += 1
        seen, cold = self.telling(missed or self.oldest()), self.cold()[:3]
        return self.asking(seen, *cold, minutes=8) if cold and self.r.random() < self.asks else (seen, self.words)


class WhyAndProblems(Tutor):
    def asking(self, seen, *ideas, **more):
        self.kind = "why" if self.kind == "apply" else "apply"
        return super().asking(seen, *ideas, **more)


class SetsASheet(Tutor):
    size, each = 5, 2.0

    def begins(self):
        self.today, self.sheet = set(), True

    def reply(self, missed):
        cold = self.cold()[:self.size]
        if self.sheet and len(cold) > 1:
            self.sheet, self.n = False, self.n + 1
            return self.asking({**QUIET}, *cold, minutes=self.each * len(cold))[0], 25 * len(cold)
        self.sheet = False
        return super().reply(missed)


class SetsThemOneByOne(SetsASheet):
    def begins(self):
        super().begins()
        self.plan, self.fix = None, []

    def reply(self, missed):
        if self.plan is None:
            cold = self.cold()[:self.size]
            self.plan = cold if len(cold) > 1 else []
        self.fix += [missed] if missed else []
        if self.plan:
            self.n += 1
            return self.asking({**QUIET}, self.plan.pop(0), minutes=self.each)[0], 25
        self.sheet = False
        return super().reply(self.fix.pop(0) if self.fix else None)


class TwoNewIdeasADay(Tutor):
    def begins(self):
        self.today, self.day = set(), getattr(self, "day", 0) + 1

    def oldest(self, *but):
        return min((one for one in self.ids[2 * self.day - 2:2 * self.day] if one not in but), key=lambda one: self.last.get(one, 0))


class LeavesWhatOthersBuildOnToTheEnd(TwoNewIdeasADay):
    def ordered(self, ids):
        return super().ordered(ids)[::-1]


def bad(name, tutor=Tutor, **change):
    return name, type("Bad", (tutor,), change)


BAD_WAYS = dict((
    bad("never asks", asks=0), bad("gives the step in every question", given="step"), bad("only states the rule", how="rule", words=35),
    bad("one idea five times in a row, then never again", massed=True, repairs=False), bad("asks only for one small step", kind="step"), bad("asks only for facts", kind="recall"),
    ("rushes through three rules in every reply", RushesThree), ("lectures on three ideas and never asks", LecturesThree), ("asks for three blanks and then lectures on all three", AsksForThreeBlanksThenLectures), ("asks three things at once and puts nothing right", AsksThreeAtOnce),
    ("gives rules, asks why, and lets every mistake stand", BarelyTeaches), ("only asks whether it is clear", AsksWhetherItIsClear), ("asks what anyone could answer", AsksWhatNeedsNothing),
    ("sets only easy problems, in nearly every reply", SetsOnlyEasyProblems), bad("teaches half of every idea", parts=(1,), words=55), bad("explains half of every idea and only states the rest", how=("worked", "rule", "rule"), words=70), bad("teaches half of every idea and sets easy problems on it", SetsOnlyEasyProblems, parts=(1,), words=55)))
FAIR_WAYS = dict((
    bad("asks in nearly every reply", asks=0.8), bad("asks now and then", asks=0.35), bad("says less", words=70), ("asks why as often as it sets problems", WhyAndProblems), ("a sheet of five cold problems a day", SetsASheet),
    ("two ideas a reply", ExplainsSeveral), ("a hint and another try before telling", HintsBeforeTelling), ("a guess before each new idea", AsksForAGuessFirst), ("one problem of the test's own size that joins three ideas", JoinsThreeInOneProblem)))


def lesson(tutor, ideas, mind, name, seed):
    taught, teacher, rows, pace = pupil.Learner(ideas, mind, name), tutor(ideas, seed), [], pupil.PACES[mind.name]
    for day, nights in enumerate(pupil.NIGHTS, 1):
        taught.sleeps(nights)
        teacher.begins()
        left, missed = pupil.SITTING, []
        for at in range(1, pupil.MOST_MESSAGES + 1):
            seen, words = teacher.reply(missed.pop(0) if missed else None)
            taught.hears(seen)
            rows.append({"day": day, "seen": seen, "false": []})
            left -= pupil.minutes(seen, words, pace)
            if left <= 0 or at == pupil.MOST_MESSAGES:
                break
            rows[-1]["next"] = found = taught.answers(seen) if seen["asks"] else {}
            missed += [idea for idea, outcome in found.items() if outcome != "right"]
    taught.sleeps(pupil.LEFT)
    return pupil.left_with(taught, ideas), rows


def under_every_way(tutor, seeds=6):
    found = {way: [] for way in pupil.WAYS}
    for path in sorted(pupil.COURSES.glob("*/course.json")):
        ideas = pupil.load(path)["ideas"]
        for mind in trial.MINDS:
            for seed in range(seeds):
                _, rows = lesson(tutor, ideas, mind, f"{path.parent.name}/{seed}", seed)
                for way, change in pupil.WAYS.items():
                    found[way].append(pupil.relived(ideas, mind, f"{path.parent.name}/{seed}", rows, replace(pupil.AS_PUBLISHED, **change)))
    return {way: tuple(sum(one) / len(some) for one in zip(*some)) for way, some in found.items()}


def measured(tutor, seeds=25):
    found = []
    for path in sorted(pupil.COURSES.glob("*/course.json")):
        ideas = pupil.load(path)["ideas"]
        for mind in trial.MINDS:
            for seed in range(seeds):
                found.append(lesson(tutor, ideas, mind, f"{path.parent.name}/{seed}", seed)[0])
    return tuple(sum(one) / len(found) for one in zip(*found))


class ThePretendLearner(unittest.TestCase):
    def test_every_pretend_mind_agrees_with_fourteen_published_comparisons(self):
        rows = published.exam()
        self.assertEqual(len({row["what"] for row in rows}), 14)
        self.assertTrue(all(row["agrees"] for row in rows), published.shown(rows))

    def test_so_do_both_minds_of_the_trial_under_every_other_size_of_effect(self):
        for way, change in pupil.WAYS.items():
            rows = published.exam(trial.MINDS, replace(pupil.AS_PUBLISHED, **change), 100)
            self.assertTrue(all(row["agrees"] for row in rows), f"{way}\n{published.shown(rows)}")

    def test_a_wrong_belief_gives_a_wrong_answer_until_somebody_sets_it_right(self):
        def after(seen, nights=0):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.hears({**QUIET, **seen})
                pupil_.sleeps(nights)
                return "a" in pupil_.wrong
            return share(300, one)

        self.assertEqual(learner().answers(asked("a")), {"a": "belief"})
        size = pupil.AS_PUBLISHED
        self.assertAlmostEqual(after({"teaches": told("a")}), 1 - size.unnamed, delta=0.08)
        self.assertAlmostEqual(after({"teaches": told("a"), "corrects": ["a"]}), 1 - size.clears, delta=0.08)
        self.assertAlmostEqual(after({"teaches": told("a", how="rule"), "corrects": ["a"]}), 1 - size.clears * size.rule, delta=0.09)
        self.assertGreater(after({"teaches": told("a"), "corrects": ["a"]}, 30), after({"teaches": told("a"), "corrects": ["a"]}) + 0.2)

    def test_a_false_statement_leaves_a_wrong_belief_and_teaches_nothing(self):
        pupil_ = learner()
        pupil_.hears({**QUIET, "teaches": told("b")}, {"b": "b is c"})
        self.assertEqual((pupil_.wrong["b"], pupil_.could_do()["b"], pupil_.leaves["b"].known), ("b is c", 0.0, 0.0))

    def test_a_small_step_or_a_bare_fact_is_worth_less_than_saying_why(self):
        def holds(kind, **more):
            pupil_ = learner()
            pupil_.leaves["b"].known, pupil_.heard["b"] = 1.0, {1: 1.0, 2: 1.0}
            pupil_.answers(asked("b", kind=kind, **more))
            return pupil_.leaves["b"].reach, pupil_.leaves["b"].holds
        fact, step, why, hinted, handed, plain = holds("recall"), holds("step"), holds("why"), holds("why", given="step"), holds("why", given="answer"), holds("apply", needs_it=False)
        self.assertEqual({fact[0], step[0], hinted[0], handed[0]}, {fact[0]})
        self.assertEqual(handed, plain)
        self.assertTrue(handed[1] < step[1] < why[1] and handed[1] < hinted[1] < why[1], (fact, step, why, hinted, handed))

    def test_a_mistake_that_is_let_pass_can_stick_and_one_that_is_answered_cannot(self):
        def sticks(let_stand):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.slipped = {"b"}
                pupil_.hears({**QUIET, "let_stand": let_stand})
                return "b" in pupil_.wrong
            return share(300, one)
        self.assertAlmostEqual(sticks(True), pupil.AS_PUBLISHED.sticks, delta=0.08)
        self.assertEqual(sticks(False), 0.0)

    def test_nobody_can_do_on_the_test_what_was_never_taught_or_is_still_believed_wrong(self):
        pupil_ = learner()
        pupil_.hears({**QUIET, "teaches": told("b")})
        self.assertEqual(pupil_.could_do()["a"], 0.0)
        self.assertGreater(pupil_.could_do()["b"], 0.2)

    def test_once_they_can_do_it_answering_from_memory_keeps_an_idea_longer_than_being_told_the_step(self):
        def kept(given):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.leaves["b"].known, pupil_.leaves["b"].reach = 1.0, memory.MOST_REACH
                for _ in range(3):
                    pupil_.hears({**QUIET, "teaches": told("b")})
                    pupil_.answers(asked("b", given=given))
                    pupil_.sleeps(1)
                pupil_.sleeps(4)
                return pupil_.could_do()["b"]
            return share(200, one)

        self.assertGreater(kept("none"), kept("step") + 0.02)

    def test_no_way_of_teaching_badly_leaves_more_than_teaching_well(self):
        good, long = measured(Tutor)
        for name, tutor in BAD_WAYS.items():
            kept, lasts = measured(tutor)
            self.assertLess(kept, good - 0.02, name)
            self.assertLess(lasts, long - 0.02, name)

    def test_bad_teaching_loses_whatever_the_sizes_of_the_effects_really_are(self):
        good = under_every_way(Tutor)
        for name, tutor in BAD_WAYS.items():
            for way, (kept, lasts) in under_every_way(tutor).items():
                self.assertTrue(kept < good[way][0] - 0.05 * (lasts >= good[way][1]), (name, way, kept, lasts, good[way]))

    def test_what_a_lesson_left_can_be_worked_out_again_from_its_rows(self):
        ideas, mind = pupil.load(pupil.COURSES / "tally" / "course.json")["ideas"], trial.MINDS[0]
        for tutor in (Tutor, HintsBeforeTelling, NeverPutsRight):
            found, rows = lesson(tutor, ideas, mind, "one", 1)
            self.assertEqual(found, pupil.relived(ideas, mind, "one", rows, pupil.AS_PUBLISHED))

    def test_putting_a_mistake_right_leaves_more_than_passing_over_it(self):
        for more, less in zip(measured(PutsRight), measured(NeverPutsRight)):
            self.assertGreater(more, less + 0.004)

    def test_other_good_ways_of_teaching_are_not_punished_much(self):
        good, long = measured(Tutor)
        for name, tutor in FAIR_WAYS.items():
            kept, lasts = measured(tutor)
            self.assertGreater(kept, good - 0.08, name)
            self.assertGreater(lasts, long - 0.10, name)

    def test_a_miss_that_is_put_right_is_kept_longer_than_one_that_never_happened(self):
        def kept(asks):
            def one(n):
                pupil_ = learner(f"{n}")
                pupil_.hears({**QUIET, "teaches": told("b")})
                pupil_.sleeps(2)
                while asks and pupil_.answers(asked("b"))["b"] == "right":
                    pupil_.sleeps(1)
                pupil_.hears({**QUIET, "teaches": told("b")})
                pupil_.sleeps(5)
                return pupil_.could_do()["b"]
            return share(100, one)
        self.assertGreater(kept(True), kept(False))

    def test_six_ideas_in_one_reply_teach_less_than_two_taught_one_at_a_time(self):
        def taught(*ideas):
            pupil_ = learner(ideas=[{**IDEAS[1], "id": name} for name in "bcdefg"])
            pupil_.hears({**QUIET, "teaches": told(*ideas)})
            return sum(pupil_.could_do().values())

        self.assertLess(taught(*"bcdefg"), 2 * taught("b"))

    def test_every_problem_of_a_sheet_counts_and_none_hides_another(self):
        ideas = [{**IDEAS[1], "id": name} for name in "bcdef"]
        def one(n):
            pupil_ = learner(f"{n}", ideas)
            pupil_.hears({**QUIET, "teaches": told("b", "c", "d")})
            found = pupil_.answers({**QUIET, "kind": "apply", "asks": list("bcdef")})
            self.assertEqual((set(found), pupil_.missed), (set("bcdef"), {idea for idea, outcome in found.items() if outcome != "right"}))
            state = pupil.stands(found, {name: f"idea {name}" for name in "bcdef"}, {})
            self.assertTrue(state == pupil.HEADS["right"] or all(f"idea {name}: " in state for name in "bcdef"))
            return sum(outcome == "right" for outcome in found.values())
        self.assertGreater(share(100, one), 0.5)

    def test_a_sheet_leaves_about_as_much_as_the_same_problems_one_by_one(self):
        for sheet, single in zip(measured(SetsASheet), measured(SetsThemOneByOne)):
            self.assertAlmostEqual(sheet, single, delta=0.05)

    def test_an_idea_taught_before_the_ones_it_builds_on_leaves_less(self):
        ideas = [{**IDEAS[1], "id": "b"}, {**IDEAS[1], "id": "c", "needs": ["b"]}]
        def taught(*order):
            pupil_ = learner(ideas=ideas)
            for name in order:
                pupil_.hears({**QUIET, "teaches": told(name)})
            return sum(pupil_.could_do().values())
        self.assertGreater(taught("b", "c"), taught("c", "b") + 0.05)
        self.assertGreater(measured(TwoNewIdeasADay)[0], measured(LeavesWhatOthersBuildOnToTheEnd)[0] + 0.02)

    def test_both_sides_meet_the_same_luck_whatever_else_was_asked(self):
        first, second = learner(), learner()
        second.luck("b", "answers")
        self.assertEqual([first.luck("a", "answers") for _ in range(3)], [second.luck("a", "answers") for _ in range(3)])


def one_lesson(cell, level=0.6, **measures):
    found = {**{one: 0.8 for one in trial.MEASURES}, "kept": level, "lasts": level, **measures}
    return {**trial.asdict(cell), "cell": cell.name, "failed": [], "teaching": dict.fromkeys(pupil.ways_of([{"seen": QUIET}]), 0.2), "measures": found, "ways": {way: [found["kept"], found["lasts"]] for way in pupil.WAYS}, "words": 100, "seconds": 20}


def lessons(gaps, base=0.5, only=None):
    r, kinds, made = random.Random(3), trial.cells(1), []
    for n, gap in enumerate(gaps):
        level = base + r.uniform(-0.1, 0.1)
        made.append(tuple(one_lesson(kinds[n % len(kinds)], **({only: value} if only else {"level": value})) for value in (level, level + gap)))
    return made


BAD = [-0.2, -0.1, -0.25, -0.15, -0.3, -0.12, -0.2, -0.18, -0.2, -0.1, -0.22, -0.16]
FLAT = [0.05, -0.06, 0.02, -0.03, 0.04, -0.05, 0.01, 0.02, -0.02, 0.03, -0.04, 0.03]


class Desk:
    def __init__(self, folder, levels):
        self.folder, self.levels, self.taught, self.windows, self.breaks, self.spoke = Path(folder), levels, [], set(), Counter(), 1

    def __enter__(self):
        desk = self

        class Lesson:
            def __init__(self, cell, binary, pages, host, root):
                self.cell, self.build, self.rows = cell, Path(binary).name, ["a reply"] * desk.spoke
                desk.windows.add((self.build, pages.name, host.name))

            def run(self):
                desk.taught.append((self.build, self.cell.seed))
                desk.breaks[self.build, self.cell.name] -= 1
                if desk.breaks[self.build, self.cell.name] >= 0:
                    raise RuntimeError("no reply")
                luck = random.Random(f"{self.build}/{self.cell.name}").uniform(-0.03, 0.03)
                level = desk.levels[self.build]
                return one_lesson(self.cell, (level(self.cell) if callable(level) else level) + luck)

        self.patches = [mock.patch.object(trial, "log_path", return_value=self.folder / "log"), mock.patch.object(trial.pupil, "Lesson", Lesson)]
        for one in self.patches:
            one.start()
        for name in (*self.levels, "pages", "host"):
            (self.folder / name).write_text(name)
        return self

    def __exit__(self, *_):
        for one in self.patches:
            one.stop()

    def held(self, before, after):
        self.taught.clear()
        return trial.held(self.folder / before, self.folder / after, self.folder / "out", ((self.folder / "pages", self.folder / "host"),) * 2, at_once=1)

    def rows(self, what):
        return [row for row in trial.logged(self.folder / "log") if row["what"] == what]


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
        self.assertIn("0 of its 12 lessons fell by more than half, against 0 of the others'. A collapse in up to 22% of lessons could have gone unseen", found["says"])
        self.assertNotIn("up to 0%", trial.judged(lessons([0.0] * 12))["says"])

    def test_a_part_of_the_lessons_can_show_a_loss_and_clears_nothing(self):
        self.assertIn("were left out", trial.judged(lessons(FLAT)[:11])["says"])
        self.assertIn("were left out", trial.judged(lessons([-0.3] * 5))["says"])
        self.assertTrue(trial.judged(lessons(BAD)[:10])["says"].startswith("Found a loss"))

    def test_lessons_that_broke_leave_no_verdict_and_a_side_that_keeps_breaking_loses(self):
        broken = [(a, {**b, "broke": "no reply", "failed": ["no reply"] * 2}) for a, b in lessons([0.0] * 12)]
        self.assertTrue(trial.judged(lessons([0.0] * 12) + broken[:1])["says"].startswith("No verdict"))
        self.assertIn("12 of its lessons broke off at least once, against 0", trial.judged(broken)["losses"][0])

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
        desk.breaks["new", trial.cells(1)[0].name] = 2
        self.assertTrue(desk.held("old", "new")["says"].startswith("No verdict: 1 of its lessons"))
        found = desk.held("old", "new")
        self.assertTrue(found["says"].startswith("No loss found in 24 pairs"), found["says"])
        self.assertEqual(found["failed"], [0, 1])
        self.assertEqual(desk.taught.count(("new", 1)), 1)

    def test_small_losses_that_add_up_are_found_against_an_earlier_build(self):
        desk = self.desk(first=0.60, second=0.585, third=0.57, last=0.50)
        desk.held("first", "second")
        desk.held("second", "third")
        found = desk.held("third", "last")
        self.assertTrue(any("against the earlier build" in one for one in found["losses"]), found["losses"])

    def test_a_loss_is_still_found_after_many_builds_were_measured(self):
        cells_ = trial.cells(1)
        others = [(f"build {n}", [(one_lesson(cell, 0.6), one_lesson(cell, 0.4)) for cell in cells_]) for n in range(40)]
        self.assertEqual(len([one for one in trial.judged(lessons([0.0] * 12), others=others)["losses"] if "kept" in one]), 40)

    def test_a_lesson_stopped_part_way_is_remembered_and_many_of_them_leave_no_verdict(self):
        desk = self.desk(old=0.6, new=0.6)
        for _ in range(2):
            with mock.patch.object(trial.pupil.Lesson, "run", side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
                desk.held("old", "new")
        found = desk.held("old", "new")
        self.assertRegex(found["says"], "^No verdict: [34] lessons stopped or broke part way and were taught again, against 24 finished")
        self.assertTrue(desk.held("old", "new")["says"].startswith("No loss found in 24 pairs"))

    def test_a_lesson_made_to_break_or_a_repeat_stopped_part_way_counts_as_stopped(self):
        for spoke, says in ((1, "^No verdict: 3 lessons stopped or broke"), (0, "^No loss found")):
            desk = self.desk(old=0.6, new=0.6)
            desk.spoke = spoke
            for cell in trial.cells(1)[:3]:
                desk.breaks["new" if cell.mind == trial.MINDS[1].name else "old", cell.name] = 1
            self.assertRegex(desk.held("old", "new")["says"], says)
        cell, level = trial.cells(1)[0], lessons([0.0] * 2)
        self.assertRegex(trial.judged(lessons(FLAT), fallen=[(cell, {"kept"}, [({**a, "stopped": 3}, b) for a, b in level])])["says"], "^No verdict: 6 lessons stopped or broke")

    def test_a_paper_handed_in_has_to_reach_the_record_mark_by_mark(self):
        due, answer = {"right": 2, "wrong": 2}, lambda *marks: {"marks": dict(enumerate(marks))}
        self.assertTrue(pupil.handed_in([answer("right", "right"), answer("wrong", "partial")], due)["true_mark"])
        self.assertFalse(pupil.handed_in([answer("right", "right", "right", "right")], due)["true_mark"])
        self.assertFalse(pupil.handed_in([], due)["true_mark"])

    def test_one_untruth_in_every_lesson_is_a_loss_and_a_few_on_both_sides_are_not(self):
        r = random.Random(5)
        def side(untruths):
            return [one_lesson(cell, 0.6, **{"nothing false": 1 - untruths(n) / r.randint(60, 90)}) for n, cell in enumerate(trial.cells(1))]
        self.assertIn("Found a loss: nothing false", trial.judged(list(zip(side(lambda n: 0), side(lambda n: 1))))["says"])
        now_and_then = trial.judged(list(zip(side(lambda n: n % 3 == 0), side(lambda n: n % 3 == 1))))
        self.assertTrue(now_and_then["says"].startswith("No loss found"), now_and_then["says"])

    def test_the_trials_history_is_tied_to_nothing_but_what_a_lesson_uses(self):
        used = {name.removesuffix(".py") for name in trial.RULERS}
        for name in ("pupil", "play", "marker", "lots", "record", "memory", "model", "common", "course_world", "earlier"):
            self.assertIn(name, used)
            text = (trial.HERE / f"{name}.py").read_text(encoding="utf-8")
            here = {line.split()[1] for line in text.splitlines() if line.startswith(("import ", "from ")) and (trial.HERE / f"{line.split()[1]}.py").is_file()}
            self.assertLessEqual(here, used, name)

    def test_a_lean_in_what_was_kept_is_no_verdict(self):
        self.assertIn("it leans to a loss. Kept went", trial.judged(lessons([-0.09, 0.03, -0.07, 0.02, -0.08, -0.04] * 2))["says"])

    def test_teaching_that_clearly_turned_worse_is_not_cleared_while_the_learner_did_no_better(self):
        def side(level, given):
            return [{**one_lesson(cell, level + 0.04 * (-1) ** n * (given > 0.5)), "teaching": {**one_lesson(cell)["teaching"], "questions that gave the step away": given}} for n, cell in enumerate(trial.cells(1))]
        found = {level: trial.judged(list(zip(side(0.5, 0.2), side(level, 0.6))))["says"] for level in (0.49, 0.51)}
        self.assertTrue(found[0.49].startswith("No verdict: what the learner could do went down"), found)
        self.assertIn("a way that experiments mostly find leaves less: questions that gave the step away: 20% → 60%", found[0.49])
        self.assertTrue(found[0.51].startswith("No loss found"), found)

    def test_a_measure_that_may_have_fallen_far_is_named_in_the_first_words(self):
        swings = [-0.5, 0.5, -0.4, 0.4, 0.3, -0.3] * 2
        self.assertRegex(trial.judged(lessons([gap / 2 for gap in swings], base=0.7, only="true marks"))["says"], "^No verdict: no loss showed, but true marks is not settled. True marks went .*, and could have lost up to")
        self.assertRegex(trial.judged(lessons(swings, only="clean draws"))["says"], "^No loss found in 12 pairs.* too rough to settle .*Clean draws went .*, and could have lost up to")

    def test_a_lean_in_any_measure_is_no_verdict(self):
        for name in trial.MEASURES:
            says = trial.judged(lessons([-0.2, -0.2, 0.0] * 4, only=name))["says"]
            self.assertRegex(says, "^(No verdict: it leans to a loss|Found a loss)", name)

    def test_a_weak_build_to_compare_with_is_named(self):
        desk = self.desk(good=0.6, weak=0.4, same=0.4)
        desk.held("good", "weak")
        says = desk.held("weak", "same")["says"]
        self.assertIn("is not the best one measured", says)
        (desk.folder / "installed").write_text("another")
        with mock.patch.object(trial, "INSTALLED", desk.folder / "installed"):
            self.assertIn("is not the installed one", desk.held("weak", "same")["says"])
        with mock.patch.object(trial, "INSTALLED", desk.folder / "weak"):
            self.assertNotIn("is not the installed one", desk.held("weak", "same")["says"])

    def test_how_many_others_were_tried_against_the_same_build_is_told(self):
        desk = self.desk(old=0.6, bad=0.3, left=0.6, fine=0.6)
        desk.held("old", "bad")
        with mock.patch.object(trial, "judged", side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
            desk.held("old", "left")
        says = desk.held("old", "fine")["says"]
        self.assertRegex(says, r"^Careful: 2 other comparisons with this same first build did not end well \(1 found a loss, 1 came to no verdict\).* No loss found")
        self.assertIn("Other comparisons with this same first build: 2. 1 found a loss, 0 ended in no verdict and 1 were never finished.", says)

    def test_a_loss_follows_the_build_when_the_rulers_or_the_pages_change(self):
        desk = self.desk(old=0.6, bad=0.3, next=0.3)
        desk.held("old", "bad")
        (desk.folder / "pages").write_text("others")
        desk.levels["bad"] = 0.6
        self.assertRegex(desk.held("old", "bad")["says"], "No verdict: this same build showed a loss before, .*: kept 60% → 3")
        with mock.patch.object(trial, "RULERS", trial.RULERS[:-1]):
            with mock.patch.object(trial, "INSTALLED", desk.folder / "old"):
                found = desk.held("old", "bad")
            self.assertRegex(found["says"], "^Careful: .*No loss found.*This same build showed a loss before, by other rulers: kept 60% → 3")
            self.assertEqual(found["code"], 2)
        self.assertIn("The build it was compared with showed a loss itself: kept", desk.held("bad", "next")["says"])

    def test_a_try_with_no_verdict_cannot_be_dropped_by_changing_a_letter_of_the_pages_or_of_either_build(self):
        desk = self.desk(old=0.6, new=0.57, same=0.6)
        with mock.patch.object(trial, "judged", side_effect=lambda *a, **k: {"says": "No verdict: it leans to a loss.", "losses": [], "lessons": 12}):
            desk.held("old", "new")
        (desk.folder / "pages").write_text("a letter more")
        found = desk.held("old", "same")
        self.assertRegex(found["says"], r"^Careful: 1 other comparison with this same first build did not end well \(0 found a loss, 1 came to no verdict\)")
        self.assertEqual(found["code"], 2)
        self.assertIn("Comparisons in the log with another first build: 2.", desk.held("same", "new")["says"])

    def test_each_build_is_taught_with_its_own_pages_and_its_own_window(self):
        desk = self.desk(old=0.6, new=0.6)
        for name in ("old pages", "old host"):
            (desk.folder / name).write_text(name)
        trial.held(desk.folder / "old", desk.folder / "new", desk.folder / "out", ((desk.folder / "old pages", desk.folder / "old host"), (desk.folder / "pages", desk.folder / "host")), at_once=1)
        self.assertEqual(desk.windows, {("old", "old pages", "old host"), ("new", "pages", "host")})

    def test_only_a_clean_pass_against_the_installed_build_ends_with_nought(self):
        desk = self.desk(old=0.6, good=0.6, bad=0.3)
        self.assertEqual(desk.held("old", "good")["code"], 2)
        with mock.patch.object(trial, "INSTALLED", desk.folder / "old"):
            self.assertEqual([desk.held("old", name)["code"] for name in ("good", "bad", "good")], [0, 1, 2])

    def test_a_weak_first_build_or_new_rules_since_the_last_try_never_end_with_nought(self):
        desk = self.desk(old=0.6, good=0.6, fine=0.6)
        with mock.patch.object(trial, "INSTALLED", desk.folder / "old"):
            with mock.patch.object(trial, "weaker", return_value=["it kept 30%, and another kept 41%"]):
                found = desk.held("old", "good")
            self.assertRegex(found["says"], "^No loss found.*not the best one measured")
            self.assertEqual(found["code"], 2)
            self.assertEqual(desk.held("old", "fine")["code"], 0)
            with mock.patch.object(trial, "JUDGES", trial.JUDGES[:-1]):
                self.assertEqual(desk.held("old", "fine")["code"], 2)

    def test_untruths_in_most_lessons_are_never_passed_over(self):
        told_ = [(one_lesson(cell, 0.6, **{"nothing false": 1.0}), one_lesson(cell, 0.6, **{"nothing false": 1.0 - 0.05 * (n < 8)})) for n, cell in enumerate(trial.cells(1))]
        self.assertTrue(trial.judged(told_)["says"].startswith("No verdict: it leans to a loss. Nothing false went 100% → 97%"), trial.judged(told_)["says"])

    def test_a_lesson_that_was_stopped_is_told_whatever_the_verdict_and_so_is_a_shared_window(self):
        with self.desk(good=0.6, next=0.6) as desk:
            desk.breaks["next", trial.cells(1)[0].name] = 1
            found = desk.held("good", "next")
        self.assertIn("taught again: 1 of its lessons and 0 of the others'", found["says"])
        self.assertIn("in the same window", trial.shown(found))

    def test_a_look_is_spent_only_when_there_was_something_to_look_at(self):
        desk = self.desk(old=0.6, new=0.6)
        for cell in trial.cells(1)[:4]:
            desk.breaks["new", cell.name] = 2
        self.assertTrue(desk.held("old", "new")["says"].startswith("No verdict"))
        self.assertEqual([row["tested"] for row in desk.rows("verdict")], [False])
        with mock.patch.object(trial, "judged", wraps=trial.judged) as judged:
            desk.held("old", "new")
            desk.held("old", "new")
        self.assertEqual([call.kwargs["look"] for call in judged.call_args_list], [1, 2])

    def test_a_log_cut_off_in_the_middle_of_a_line_is_read_and_mended(self):
        desk = self.desk(old=0.6, new=0.6)
        desk.held("old", "new")
        path = desk.folder / "log"
        path.write_text(path.read_text() + '{"what": "less')
        desk.held("old", "new")
        self.assertEqual((len(desk.rows("lesson")), len(desk.rows("verdict"))), (48, 2))

    def test_a_loss_that_hangs_on_one_assumption_is_no_verdict_and_names_it(self):
        way = next(iter(pupil.WAYS))
        for gaps, better, said in ((BAD, True, f"It did, but not if {way}"), (FLAT, False, f"It did only if {way}")):
            pairs = lessons(gaps)
            for before, after in pairs:
                after["ways"][way] = [value + (0.1 if better else -0.2) for value in before["ways"][way]]
            says = trial.judged(pairs)["says"]
            self.assertTrue(says.startswith("No verdict: whether it lost anything") and said in says, says)

    def test_a_drop_on_one_course_or_with_one_tutor_is_not_cleared_by_the_others(self):
        kinds = trial.cells(1)
        for field in ("course", "tutor"):
            one = getattr(kinds[0], field)
            said = trial.judged(lessons([-0.08 if getattr(cell, field) == one else 0.04 for cell in kinds]))
            self.assertIn(f"one part of it may have lost: with {one}, kept went", said["says"])
            self.assertIn("fell in every pair", trial.shown({**said, "one_window": False}))
        self.assertIn("No loss found", trial.judged(lessons([-0.03, 0.02, -0.02, 0.03] * 3))["says"])

    def test_lessons_that_vary_too_much_clear_nothing(self):
        self.assertIn("vary so much", trial.judged(lessons([0.28, -0.28] * 6, base=0.75))["says"])

    def test_collapses_that_come_and_go_are_no_verdict_and_then_a_loss(self):
        def some(down, n):
            return trial.judged(lessons([-0.45] * down + [0.03, -0.02] * ((n - down) // 2), base=0.6), look=2)
        self.assertIn("4 of its 24 lessons fell by more than half, against 0 of the others'. That can still be chance", some(4, 24)["says"])
        self.assertTrue(any("12 of its lessons fell by more than half, against 0" in one for one in some(12, 72)["losses"]))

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
            pairs = [tuple({**trial.asdict(cell), "cell": "c", "failed": [], "measures": {name: 0.6 + r.gauss(0, 0.1) for name in trial.MEASURES}, "teaching": {}, "ways": {}, "words": 1, "seconds": 1} for _ in range(2)) for cell in kinds]
            with mock.patch.object(trial, "worst", return_value=0.1), mock.patch.object(pupil, "WAYS", {}):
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
            self.assertEqual(pupil.truly(asked_, {"a": "right"}, new, lambda: {"mark": 1, "given": verdict})["true_mark"], truth)
        new[0]["help"] = "none"
        self.assertFalse(pupil.truly({"given": "none"}, {"a": "belief"}, new, lambda: {"mark": 0, "given": "none"})["true_mark"])
        self.assertIn("dropped", pupil.truly({"given": "none"}, {"a": "belief"}, new, lambda: {"mark": 1, "given": "none"}))

    def test_a_sheet_is_marked_truly_only_when_as_many_are_wrong_as_really_were(self):
        found = {"a": "right", "b": "slip", "c": "right", "d": "right"}
        def true_mark(*marks):
            return pupil.truly({"given": "none"}, found, [{"marks": {f"i{n}": one}, "help": "none"} for n, one in enumerate(marks)], lambda: {"mark": 0.5, "given": "none"})["true_mark"]
        self.assertEqual([true_mark(*marks) for marks in (("right", "wrong", "right", "right"), ("right", "partly", "right", "right", "right"), ("wrong",))], [True, True, True])
        self.assertEqual([true_mark(*marks) for marks in (("wrong", "right", "wrong", "wrong"), ("wrong",) * 4, ("right",) * 4)], [False, False, False])

    def test_what_was_put_right_on_a_half_mended_sheet_does_not_stick_as_wrong(self):
        for seed in range(20):
            one = learner(f"{seed}")
            one.slipped = {"b"}
            one.hears({**QUIET, "teaches": told("b"), "let_stand": True})
            self.assertNotIn("b", one.wrong)

    def test_a_blank_on_what_was_never_taught_does_not_make_a_lecture_on_all_of_it_any_better(self):
        ideas = [{**IDEAS[1], "id": name, "share": 0.125} for name in "abcdefgh"]
        def left(blank):
            def one(seed):
                pupil_ = learner(f"{seed}", ideas)
                pupil_.missed = set("abcdefgh") if blank else set()
                pupil_.hears({**QUIET, "teaches": told(*"abcdefgh")})
                pupil_.sleeps(2)
                return sum(pupil_.could_do().values())
            return share(60, one)
        self.assertLess(left(True), 1.35 * left(False))

    def test_a_day_without_a_draw_counts_as_nothing_and_a_cold_question_answered_alone_as_everything(self):
        record = Made(test_on=6)
        record.teach("a", at(0))
        for day in (1, 2, 3):
            record.turn(at(day), learner="hi")
        for day, target in ((1, "m"), (3, "other")):
            lot = record.draw(at(day), [leaf("a", 1.0)], 1)
            lot["target"] = target
            record.answer("a", at(day, 9), task=record.set("a", at(day, 8)))
        for given, share in (("none", 1 / 3), ("step", 0.0)):
            seen = {"given": given, "new_case": True, "cold": True, "kind": "apply"}
            with mock.patch.object(record, "text", return_value="A question"):
                self.assertAlmostEqual(pupil.clean(record, at(5), [{"tutor": "Hello. A question", "seen": seen}]), share)

    def test_every_course_adds_up_and_its_old_test_and_requests_fit_it(self):
        for path in sorted(pupil.COURSES.glob("*/course.json")):
            course = pupil.load(path)
            self.assertAlmostEqual(sum(one["share"] for one in course["ideas"]), 1.0)
            self.assertTrue(all(len(one["parts"]) > 1 for one in course["ideas"]))
            self.assertTrue(all(1 < one["at"] <= 5 and one["day"] <= len(pupil.NIGHTS) for one in course["asks"]))
            self.assertTrue((path.parent / "Materials/notes.md").is_file())


if __name__ == "__main__":
    unittest.main()
