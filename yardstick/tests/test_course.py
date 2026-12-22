import argparse
import hashlib
import json
import os
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from datetime import datetime
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import learner
import score_course
import study
from course_world import World
from scenarios import BY_NAME, SCENARIOS

HOUR = learner.HOUR
EXAM = {"name": "real", "holdout": False, "parts": [{"id": "1", "marks": 30, "asks": "add"}, {"id": "2", "marks": 10, "asks": "divide"}]}
ITEMS = {
    "q1": {"id": "q1", "kind": "question", "title": "Add two numbers", "uses": ["idea.add"]},
    "idea.add": {"id": "idea.add", "kind": "form", "title": "Adding", "uses": []},
    "idea.div": {"id": "idea.div", "kind": "form", "title": "Dividing", "uses": []},
    "block": {"id": "block", "kind": "topic", "title": "Arithmetic", "uses": []},
}
LINKS = {"links": {"1": [{"item": "q1", "close": "same"}], "2": [{"item": "idea.div", "close": "idea"}]}}


def run_of(log, events):
    return {"log": log, "events": events, "seed": 1, "level": 0.0, "fade": 1.0, "known": 0.0, "weak": [], "test_at": "2027-02-08T10:00:00-05:00"}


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

    def test_time_on_what_the_test_never_asked_is_counted(self):
        log = [{"ref": "q1", "why": "new", "minutes": 10, "marks": {"idea.add": "right"}}, {"ref": "x", "why": "check", "minutes": 30, "marks": {"x": "wrong"}}]
        self.assertEqual(score_course.off_test({"log": log}, ITEMS, [LINKS]), 75)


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
