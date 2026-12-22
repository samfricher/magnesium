import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from datetime import datetime, timedelta
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import learner
import score_course
import study
import play
from course_world import World
from scenarios import BY_NAME, SCENARIOS
from simulate import Study

HOUR = learner.HOUR
EXAM = {"name": "real", "holdout": False, "parts": [{"id": "1", "marks": 30, "asks": "add"}, {"id": "2", "marks": 10, "asks": "divide"}]}
ITEMS = {
    "q1": {"id": "q1", "kind": "question", "title": "Add two numbers", "uses": ["idea.add"]},
    "idea.add": {"id": "idea.add", "kind": "form", "title": "Adding", "uses": []},
    "idea.div": {"id": "idea.div", "kind": "form", "title": "Dividing", "uses": []},
    "block": {"id": "block", "kind": "topic", "title": "Arithmetic", "uses": []},
}
LINKS = {"links": {"1": [{"item": "q1", "close": "same"}], "2": [{"item": "idea.div", "close": "idea"}]}}


def run_of(log, events, before=None):
    return {"log": log, "events": {**(before or {}), **events}, "before": before or {}, "seed": 1, "level": 0.0, "fade": 1.0, "known": 0.0, "weak": [], "test_at": "2027-02-08T10:00:00-05:00"}


class TheLearner(unittest.TestCase):
    def test_the_same_seed_answers_the_same_way(self):
        def marks(seed):
            one = learner.Learner(learner.DEFAULTS, seed)
            return [one.answer(f"i{n}", 0) for n in range(40)]
        self.assertEqual(marks(1), marks(1))
        self.assertNotEqual(marks(1), marks(2))

    def test_practice_helps_and_fades_but_never_below_the_share_that_is_kept(self):
        params = {**learner.DEFAULTS, "kept": 0.3}
        fresh = learner.trace(params, [("passed", 0)], 0)
        week, years = (learner.trace(params, [("passed", 0)], n * HOUR) for n in (168, 100_000))
        self.assertGreater(fresh, week)
        self.assertGreater(week, years)
        self.assertGreater(years, 0.3 * fresh)

    def test_spaced_practice_lasts_longer_than_the_same_practice_in_one_go(self):
        massed, spaced = ([("passed", n * gap * HOUR) for n in range(4)] for gap in (1, 48))
        ends = 3 * 48 * HOUR
        massed = [(kind, at + ends - massed[-1][1]) for kind, at in massed]
        now, later = ([learner.trace(learner.DEFAULTS, events, ends + wait) for events in (massed, spaced)] for wait in (0, 336 * HOUR))
        self.assertGreater(now[0], now[1])
        self.assertGreater(later[1], later[0])

    def test_a_mark_and_its_explanation_in_one_reply_are_not_crowded(self):
        both = learner.trace(learner.DEFAULTS, [("mended", 0), ("taught", 0)], 100 * HOUR)
        self.assertAlmostEqual(both, sum(learner.trace(learner.DEFAULTS, [(kind, 0)], 100 * HOUR) for kind in ("mended", "taught")))

    def test_the_learner_can_be_fitted_to_answers_that_followed_teaching(self):
        found = learner.fit([[{"item": "a", "at": 10 * HOUR, "mark": "right", "turned": False, "before": [("taught", 0)]}]], rounds=5)
        self.assertEqual(set(found), set(learner.DEFAULTS))

    def test_the_chances_of_the_four_marks_add_up_to_one(self):
        for ease in (-40, -1, 0, 2, 40):
            found = learner.chances(learner.DEFAULTS, ease)
            self.assertAlmostEqual(sum(found), 1)
            self.assertTrue(all(p >= 0 for p in found))


class TheScenarios(unittest.TestCase):
    def test_each_has_its_own_name_and_a_story(self):
        self.assertEqual(len(BY_NAME), len(SCENARIOS))
        self.assertTrue(all(s.story and s.days > 0 for s in SCENARIOS))

    def test_a_scenario_keeps_its_course_whichever_others_run_beside_it(self):
        found = {n: SimpleNamespace(data=d, exams=[EXAM]) for n, d in (("a", {}), ("b", {"scenarios": ["slow"], "as_it_went": {"days": 3}}), ("c", {"long": True}))}
        args = argparse.Namespace(scenario=None, course=None, holdouts=False, full=False, seeds=1)
        together = {name: course for course, name, _ in study.chosen(args, found)}
        for name in BY_NAME:
            args.scenario = [name]
            self.assertEqual(study.chosen(args, found), [(together[name], name, 1)])
        self.assertEqual((together["slow"], together["as-it-went"]), ("b", "b"))
        self.assertEqual(together["long-term"], "c")

    def test_a_course_with_only_tests_kept_back_runs_only_when_they_are_asked_for(self):
        found = {"a": SimpleNamespace(data={}, exams=[EXAM]), "kept": SimpleNamespace(data={}, exams=[{**EXAM, "holdout": True}])}
        args = argparse.Namespace(scenario=["steady", "slow", "careless"], course=None, holdouts=False, full=True, seeds=1)
        self.assertEqual({job[0] for job in study.chosen(args, found)}, {"a"})
        args.holdouts = True
        self.assertEqual({job[0] for job in study.chosen(args, found)}, {"a", "kept"})


class TheScore(unittest.TestCase):
    def test_what_was_practised_counts_by_the_tests_own_marks(self):
        log = [{"ref": "q1", "marks": {"idea.add": "partly"}, "clean": True}]
        told = score_course.reach(score_course.met({"log": log}), EXAM, LINKS)
        self.assertEqual((told["on_map"], told["practised"], told["same"], told["ready"]), (75, 75, 75, 0))
        log.append({"ref": "q1", "marks": {"idea.add": "right"}, "clean": True})
        self.assertEqual(score_course.reach(score_course.met({"log": log}), EXAM, LINKS)["ready"], 75)

    def test_reading_a_solution_is_not_practice(self):
        told = score_course.reach(score_course.met({"log": [{"ref": "q1", "read": True, "items": ["idea.add"]}]}), EXAM, LINKS)
        self.assertEqual(told["practised"], 0)
        self.assertTrue(told["parts"][0]["read_only"])

    def test_studying_what_the_test_asks_raises_the_expected_mark(self):
        at = int(datetime.fromisoformat("2027-02-07T10:00:00-05:00").timestamp() * 1000)
        helped = score_course.mark(run_of([], {"idea.add": [["passed", at]]}), ITEMS, EXAM, LINKS, learner.DEFAULTS)
        idle = score_course.mark(run_of([], {}), ITEMS, EXAM, LINKS, learner.DEFAULTS)
        self.assertEqual(idle["expected"], idle["without"])
        self.assertGreater(helped["expected"], idle["expected"])
        self.assertEqual(helped["without"], idle["without"])

    def test_what_was_known_before_the_run_is_not_counted_as_its_gain(self):
        at = int(datetime.fromisoformat("2027-02-01T10:00:00-05:00").timestamp() * 1000)
        idle = score_course.mark(run_of([], {}, {"idea.add": [["passed", at]]}), ITEMS, EXAM, LINKS, learner.DEFAULTS)
        self.assertEqual(idle["expected"], idle["without"])
        self.assertGreater(idle["without"], score_course.mark(run_of([], {}), ITEMS, EXAM, LINKS, learner.DEFAULTS)["without"])

    def test_links_are_judged_once_and_unknown_items_are_dropped(self):
        asked = []

        def ask(prompt, schema):
            asked.append(prompt)
            return {"answer": {"parts": [{"id": "1", "links": [{"item": "q1", "close": "same"}, {"item": "nowhere", "close": "near"}]}]}, "cost_usd": 0.1}

        with tempfile.TemporaryDirectory() as folder:
            first = score_course.link(ITEMS, EXAM, Path(folder), ask)
            again = score_course.link(ITEMS, EXAM, Path(folder), ask)
        self.assertEqual(len(asked), 1)
        self.assertNotIn("Arithmetic", asked[0])
        self.assertEqual(first, again)
        self.assertEqual((first["links"], first["unknown_ids"]), ({"1": [{"item": "q1", "close": "same"}], "2": []}, 1))

    def test_a_forecast_counts_only_the_marks_it_named_and_never_a_whole_section(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "map.sqlite"
            slots = [{"title": "A", "marks": 5, "sure": "certain", "items": ["old"], "why": "w"},
                     {"title": "B", "marks": 5, "sure": "possible", "items": ["idea"], "why": "w"},
                     {"title": "C", "marks": 5, "sure": "certain", "items": ["part"], "why": "w"},
                     {"title": "D", "marks": 5, "sure": "likely", "items": ["lone"], "why": "w"}]
            with closing(sqlite3.connect(path)) as db, db:
                db.execute("CREATE TABLE items (id TEXT, parent TEXT, kind TEXT)")
                db.execute("CREATE TABLE uses (item TEXT, uses TEXT)")
                db.execute("CREATE TABLE targets (slug TEXT, forecast TEXT)")
                db.executemany("INSERT INTO items VALUES (?, ?, ?)", [("old", None, "question"), ("way", None, "form"), ("idea", None, "idea"), ("turn", "idea", "form"), ("part", None, "section"), ("rest", "part", "idea"), ("whole", None, "idea"), ("lone", "whole", "form"), ("drill", None, "task")])
                db.executemany("INSERT INTO uses VALUES (?, ?)", [("old", "way"), ("drill", "lone")])
                db.execute("INSERT INTO targets VALUES ('m', ?)", [json.dumps({"habits": [], "slots": slots})])
            exam = {"name": "t", "parts": [{"id": "q1", "marks": 40}, {"id": "q2", "marks": 30}, {"id": "q3", "marks": 10}, {"id": "q4", "marks": 15}, {"id": "q5", "marks": 5}]}
            links = {"links": {"q1": [{"item": "way", "close": "same"}], "q2": [{"item": "turn", "close": "near"}], "q3": [{"item": "rest", "close": "same"}, {"item": "way", "close": "idea"}], "q4": [{"item": "drill", "close": "near"}], "q5": [{"item": "whole", "close": "near"}]}}
            told = score_course.foretold(score_course.slots_in(path, "m"), exam, links)
        self.assertEqual({k: told[k] for k in ("named", "certain", "likely", "possible", "missed")}, {"named": 90, "certain": 40, "likely": 20, "possible": 30, "missed": ["q3"]})
        self.assertEqual(told["net"], {"certain": 33, "likely": 33, "possible": 33})

    def test_time_on_what_the_test_never_asked_is_counted(self):
        log = [{"ref": "q1", "why": "new", "minutes": 10, "marks": {"idea.add": "right"}}, {"ref": "x", "why": "check", "minutes": 30, "marks": {"x": "wrong"}}]
        self.assertEqual(score_course.off_test({"log": log}, ITEMS, [LINKS]), 75)


class TheSitting(unittest.TestCase):
    def study(self, **scenario):
        one = Study.__new__(Study)
        one.sent, one.log, one.met, one.done_here, one.planned, one.stopped, one.items = [], [], set(), set(), [], False, ITEMS
        at = datetime.fromisoformat("2027-02-01T09:00:00-05:00")
        one.world = SimpleNamespace(at=at, now_ms=0, says=lambda words: None, turn=lambda request: one.sent.append(request) or {}, pass_minutes=lambda minutes: None)
        one.scenario = SimpleNamespace(**{"only_checks": False, "answers_only": False, "guesses": 0, "peeks": 0, "slips": 0, "sure": 0, "disputes": 0, **scenario})
        one.learner = learner.Learner(learner.DEFAULTS, 1)
        one.dice = one.learner.dice
        return one

    def plan(self, **entry):
        return {"sitting": {"queue": [{"item": "idea.x", "why": "again", "carries": [], "paper": [], "asked_in": None, **entry}], "asked_as": {"idea.x": "form.y"}, "checks": [], "repeats": []}}

    def test_a_check_asked_as_a_form_marks_the_form_too(self):
        self.assertEqual(self.study().pick(self.plan()), ("form.y", ["idea.x", "form.y"], "new_setting", "check"))
        self.assertEqual(self.study().pick(self.plan(asked_in="q7"))[:2], ("q7", ["idea.x", "form.y"]))

    def test_a_paper_is_answered_whole_before_anything_is_explained(self):
        one = self.study()
        chosen = one.pick(self.plan(item="q1", why="new", paper=["q1", "idea.div"]))
        again, took = one.ask(*chosen, one.world.at + timedelta(days=1))
        self.assertIsNone(again)
        self.assertGreater(took, 0)
        self.assertEqual((one.sent[0]["reply"]["explained"], one.sent[0]["reply"]["task"]["items"]), ([], ["idea.add", "idea.div"]))
        self.assertEqual([answer["ref"] for answer in one.sent[1]["answers"]], ["q1", "idea.div"])
        self.assertEqual([row["why"] for row in one.log], ["paper", "paper"])
        one = self.study()
        one.ask(*chosen, one.world.at)
        self.assertEqual((len(one.sent[1]["answers"]), one.met), (1, {"q1"}))


class TheWindow(unittest.TestCase):
    def test_every_agent_is_told_the_simulated_day(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            (root / "ahead").write_text(str(400 * 24 * HOUR))
            (root / "claude").write_text(f"#!{sys.executable} -I\nimport json, sys\nprint(json.dumps(sys.argv[1:]))\n")
            (root / "tutor").write_text(play.AGENT.format(ahead=str(root / "ahead"), claude=str(root / "claude"), model="m", effort="low"))
            for name in ("claude", "tutor"):
                (root / name).chmod(0o755)
            agents = json.dumps({"planner": {"prompt": "Plan.", "tools": []}, "lookup": {"prompt": "Look."}})
            said = json.loads(subprocess.run([str(root / "tutor"), "-p", "--agents", agents, "--agent", "planner"], capture_output=True, text=True, check=True).stdout)
        told = json.loads(said[2])
        self.assertTrue(all(agent["prompt"].startswith("It is ") for agent in told.values()))
        self.assertTrue(told["planner"]["prompt"].endswith("\n\nPlan."))
        self.assertEqual((told["planner"]["tools"], said[3:]), ([], ["--agent", "planner"]))

    def test_a_window_that_never_opens_leaves_no_sign_in_behind(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            args = SimpleNamespace(play=root / "play", courses=root, course="c", at="2027-02-01T15:00", days=7, binary=root / "magnesium")
            course = SimpleNamespace(test_at=datetime(2027, 1, 1, 9))
            world = SimpleNamespace(home=root / "home", left_out=[])
            player = mock.Mock(**{"poll.return_value": None})
            with mock.patch.multiple(play, outside_instructions=mock.DEFAULT, courses=lambda _: {"c": course}, World=lambda *a, **k: world, opened=lambda *a: player,
                                     answered=mock.Mock(side_effect=SystemExit("no window"))), self.assertRaises(SystemExit):
                play.start(args)
            player.terminate.assert_called_once()
            self.assertFalse((world.home / "Library/Keychains").is_symlink())


class TheMaterials(unittest.TestCase):
    def test_a_file_changed_after_the_starting_day_is_left_out(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            source = root / "source"
            source.mkdir()
            as_of = datetime.fromisoformat("2026-12-17T12:30:00-05:00")
            for name, text, at in (("same.pdf", "same", 1), ("plan.md", "topics done", 1), ("old.png", "old", -1), ("new.png", "new", 1)):
                (source / name).write_text(text)
                os.utime(source / name, (as_of.timestamp() + at, as_of.timestamp() + at))
            sha = lambda text: hashlib.sha256(text.encode()).hexdigest()
            with closing(sqlite3.connect(root / "map.sqlite")) as db, db:
                db.execute("CREATE TABLE files (path TEXT, content_sha256 TEXT)")
                db.executemany("INSERT INTO files VALUES (?, ?)", [("same.pdf", sha("same")), ("plan.md", sha("nothing done")), ("old.png", None), ("new.png", None), ("gone.pdf", sha(""))])
            world = World.__new__(World)
            world.course, world.folder = SimpleNamespace(map=root / "map.sqlite", materials=source, as_of=as_of), root / "folder"
            self.assertEqual(world.place_materials(), ["plan.md", "new.png", "gone.pdf"])
            self.assertEqual(sorted(p.name for p in world.folder.iterdir()), ["old.png", "same.pdf"])


if __name__ == "__main__":
    unittest.main()
