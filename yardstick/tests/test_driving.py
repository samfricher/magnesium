import hashlib
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import compare
import earlier
import forecast_check
import frozen_web
import learner
import planning
import play
import served
import simulate
from common import REPO, course_map, fit_map, in_tables, load, map_file, save
from course_world import Folder, World
from scenarios import BY_NAME, Scenario
from simulate import Study

ZONE = timezone(timedelta(hours=-5))
AT = datetime(2026, 3, 3, 16, 0, tzinfo=ZONE)
NOW = datetime(2026, 3, 8, 11, 0, tzinfo=ZONE)
HOUR = 3_600_000
OLD_MAP = """
CREATE TABLE meta(singleton INTEGER, revision INTEGER); INSERT INTO meta VALUES (1, 9);
CREATE TABLE files(code, path, content_sha256, readable); INSERT INTO files VALUES ('n', 'notes.md', NULL, 1);
CREATE TABLE items(id, file, parent, kind, title, ref, knowledge_type, note, anchor_start, anchor_end, position, marks, origin);
INSERT INTO items(id, kind, title, position, origin) VALUES ('add', 'idea', 'Adding', 1, 'written'), ('x1', 'exercise', 'One', 2, 'read'), ('q1', 'question', 'Two', 3, 'read');
CREATE TABLE uses(item, uses); INSERT INTO uses VALUES ('q1', 'add');
CREATE TABLE traces(question, source); INSERT INTO traces VALUES ('q1', 'x1');
CREATE TABLE targets(slug, label, at, hours, length_minutes, goal, aids, words, sessions);
INSERT INTO targets(slug, label, at, words, sessions) VALUES ('t', 'Test', '2026-03-09 09:00', '[]', '["2026-03-04 60 min"]');
CREATE TABLE blocks(target, n, title, sections, tasks, minutes, opens_with, note, done, spent);
INSERT INTO blocks VALUES ('t', 1, 'One', '[]', '["q1"]', 30, 'test', 'by Monday March 9', '2026-03-03', 5);
"""


def ms(moment):
    return int(moment.timestamp() * 1000)


class SavedLessons(unittest.TestCase):
    def test_a_record_moves_to_today_in_the_copy_alone_and_refuses_changes_again(self):
        with tempfile.TemporaryDirectory() as root:
            source, to = Path(root) / "kept.sqlite", Path(root) / "study/.magnesium/record.sqlite"
            with closing(sqlite3.connect(source)) as db, db:
                db.executescript("CREATE TABLE turns(at_ms INTEGER, day TEXT); CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT);"
                                 "CREATE TRIGGER turns_stay BEFORE UPDATE ON turns BEGIN SELECT RAISE(ABORT, 'append only'); END;")
                db.execute("INSERT INTO turns VALUES(?, '2026-03-03')", (ms(AT),))
            kept = source.read_bytes()
            earlier.put(source, to, AT, NOW)
            self.assertEqual(source.read_bytes(), kept)
            with closing(sqlite3.connect(to)) as db:
                self.assertEqual(db.execute("SELECT at_ms, day FROM turns").fetchone(), (ms(NOW), "2026-03-08"))
                with self.assertRaises(sqlite3.DatabaseError):
                    db.execute("UPDATE turns SET day = 'x'")

    def test_a_kept_map_opens_on_another_day_with_every_date_moved(self):
        with tempfile.TemporaryDirectory() as root:
            source, to = Path(root) / "kept.sqlite", Path(root) / "study/.magnesium/map.sqlite"
            block = {"title": "One", "note": "sat on Monday March 9, page 12", "done": {"day": "2026-03-03", "spent": 5}}
            map_file(source, {"targets": [{"at": "2026-03-09 09:00", "planned": {"task.a": ms(AT)}, "written_ms": ms(AT), "blocks": [block]}]})
            earlier.put(source, to, AT, NOW)
            target = course_map(to)["targets"][0]
            self.assertEqual((target["at"], target["planned"], target["written_ms"]), ("2026-03-14 09:00", {"task.a": ms(NOW)}, ms(NOW)))
            self.assertEqual((target["blocks"][0]["note"], target["blocks"][0]["done"]["day"]), ("sat on Saturday March 14, page 12", "2026-03-08"))

    def test_a_map_kept_in_tables_is_the_same_plan_for_a_version_of_either_kind(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            with closing(sqlite3.connect(root / "kept.sqlite")) as db, db:
                db.executescript(OLD_MAP)
            kept, read = (root / "kept.sqlite").read_bytes(), []
            (root / "old").write_bytes(b"\0facts_now\0")
            (root / "new").write_bytes(b"\0")
            for side in ("old", "new"):
                world = World(SimpleNamespace(target="t", map=root / "kept.sqlite", record=root / "none", as_of=AT), root / f"{side}-world", root / side)
                with mock.patch.object(World, "read"):
                    world.begin(NOW, NOW + timedelta(days=9))
                placed = world.store / "map.sqlite"
                self.assertEqual(in_tables(placed), side == "old")
                read.append(course_map(placed))
            self.assertEqual((root / "kept.sqlite").read_bytes(), kept)
            self.assertEqual(read[0], read[1])
            self.assertEqual((read[1]["revision"], read[1]["uses"]), (9, {"q1": ["add", "x1"]}))
            target = read[1]["targets"][0]
            self.assertEqual((target["at"], target["sessions"]), ("2026-03-17 11:00", ["2026-03-09 60 min"]))
            self.assertEqual((target["blocks"][0]["note"], target["blocks"][0]["done"]), ("by Saturday March 14", {"day": "2026-03-08", "spent": 5}))
            with self.assertRaises(SystemExit):
                fit_map(root / "new-world/folder/.magnesium/map.sqlite", root / "old")

    def test_what_comes_next_reads_the_same_whichever_version_said_it_and_is_shown_whole(self):
        entry = {"item": "add", "title": "Adding " * 60, "why": "due", "asked_in": None, "carries": [], "paper": [], "last_day": "2026-03-07"}
        day = {"today": "2026-03-08", "test_day": None, "untried": {"count": 2}}
        old = {**day, "sitting": {"queue": [entry] * 8, "checks": ["add"], "later": [], "repeats": [], "asked_as": {"add": "add.form"}}, "ranked": [], "items": []}
        new = {**day, "sitting": {"queue": [{**entry, "form": "add.form"}] * 8, "waiting": 0}, "items": []}
        said, forms = [], []
        with tempfile.TemporaryDirectory() as root:
            for value in (old, new):
                player = play.Play.__new__(play.Play)
                player.world = World(SimpleNamespace(target="t"), Path(root), Path(root) / "magnesium")
                player.world.at = NOW
                with mock.patch.object(World, "read", side_effect=lambda *_: json.loads(json.dumps(value))):
                    said.append(player.next_up())
                    forms.append(player.world.schedule()["sitting"]["queue"][0]["form"])
            self.assertEqual(said[0], said[1])
            self.assertEqual(forms, ["add.form", "add.form"])
            self.assertGreater(len(said[0]), 3000)
            save(Path(root) / "lesson.json", [])
            save(Path(root) / "facts.json", {"answers_recorded": [], "next_after": said[0]})
            self.assertTrue(compare.lesson_text(Path(root)).endswith(said[0]))

    def test_a_forecast_is_read_from_a_version_of_either_kind(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            (root / "course/.magnesium").mkdir(parents=True)
            (root / "course/.magnesium/record.sqlite").touch()
            for name, row in (("old", {"item": "add", "forecast": {"recall_today": 0.4}}), ("new", {"item": "add", "recall_today": 0.4})):
                (root / name).write_text(f"#!/bin/sh\necho '{json.dumps({'items': [row]})}'\n")
                (root / name).chmod(0o755)
                self.assertEqual(forecast_check.said_at(root / "course", root / name, ms(NOW)), {"add": 0.4})

    def test_a_file_changed_after_the_starting_day_is_left_out(self):
        with tempfile.TemporaryDirectory() as given:
            root, source = Path(given), Path(given) / "source"
            source.mkdir()
            for name, text, late in (("same.pdf", "same", 1), ("plan.md", "topics done", 1), ("old.png", "old", -1), ("new.png", "new", 1)):
                (source / name).write_text(text)
                os.utime(source / name, (AT.timestamp() + late, AT.timestamp() + late))
            sha = lambda text: hashlib.sha256(text.encode()).hexdigest()
            named = [("same.pdf", sha("same")), ("plan.md", sha("nothing done")), ("old.png", None), ("new.png", None), ("gone.pdf", sha(""))]
            map_file(root / "map.sqlite", {"files": [{"path": path, "content_sha256": was} for path, was in named]})
            world = World.__new__(World)
            world.course, world.folder = SimpleNamespace(map=root / "map.sqlite", materials=source, as_of=AT), root / "folder"
            self.assertEqual(world.place_materials(), ["plan.md", "new.png", "gone.pdf"])
            self.assertEqual(sorted(p.name for p in world.folder.iterdir()), ["old.png", "same.pdf"])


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

    def test_a_window_lesson_approves_no_edit_ahead(self):
        with tempfile.TemporaryDirectory() as root, mock.patch("course_world.model.Conversation") as talk:
            place = Folder(Path(root), Path(root) / "magnesium")
            place.window, place.tool = True, lambda *_: SimpleNamespace(stdout='{"text": "Teach."}')
            place.talk("m", "low")
        args = talk.call_args.args[2]
        self.assertEqual(json.loads(args[args.index("--settings") + 1])["permissions"]["allow"], [])

    def test_a_window_that_never_opens_leaves_no_sign_in_behind(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            args = SimpleNamespace(play=root / "play", courses=root, course="c", at="2027-02-01T15:00", days=7, binary=root / "magnesium")
            world, player = mock.Mock(left_out=[]), mock.Mock(**{"poll.return_value": None})
            world.begin.return_value = world
            with mock.patch.multiple(play, outside_instructions=mock.DEFAULT, courses=lambda _: {"c": SimpleNamespace(test_at=datetime(2027, 1, 1, 9))}, World=lambda *a: world,
                                     shown=lambda *a: player, answered=mock.Mock(side_effect=SystemExit("no window"))), self.assertRaises(SystemExit):
                play.start(args)
            player.terminate.assert_called_once()
            world.sign_out.assert_called()


class TheSimulatedLearner(unittest.TestCase):
    def test_practice_fades_and_the_same_seed_answers_the_same_way(self):
        marks = lambda seed: [one.answer(f"i{n}", 0) for one in [learner.Learner(learner.DEFAULTS, seed)] for n in range(40)]
        self.assertEqual(marks(1), marks(1))
        self.assertNotEqual(marks(1), marks(2))
        fresh, week = (learner.trace(learner.DEFAULTS, [("passed", 0)], n * HOUR) for n in (0, 168))
        self.assertGreater(fresh, week)

    def test_a_paper_is_answered_whole_before_anything_is_explained(self):
        one = Study.__new__(Study)
        sent, items = [], {"q1": {"id": "q1", "kind": "question", "title": "Add", "uses": ["idea.add"]}, "idea.add": {"id": "idea.add", "kind": "form", "title": "Adding", "uses": []},
                           "idea.div": {"id": "idea.div", "kind": "form", "title": "Dividing", "uses": []}}
        one.log, one.met, one.done_here, one.planned, one.stopped, one.items = [], set(), set(), [], False, items
        one.world = SimpleNamespace(at=AT, now_ms=0, says=lambda words: None, turn=lambda request: sent.append(request) or {}, pass_minutes=lambda minutes: None)
        one.scenario = SimpleNamespace(only_checks=False, guesses=0, peeks=0, slips=0, sure=0, disputes=0)
        one.learner = learner.Learner(learner.DEFAULTS, 1)
        one.dice = one.learner.dice
        entry = {"item": "q1", "why": "new", "carries": [], "paper": ["q1", "idea.div"], "form": None, "asked_in": None}
        chosen = one.pick({"sitting": {"queue": [entry], "waiting": 0}})
        one.ask(*chosen, AT + timedelta(days=1))
        self.assertEqual(sent[0]["reply"]["explained"], [])
        self.assertEqual([answer["ref"] for answer in sent[1]["answers"]], ["q1", "idea.div"])

    def test_a_question_whose_solution_was_given_is_named_and_is_never_a_check(self):
        def entry(item, why):
            return {"item": item, "title": item, "why": why, "form": None, "asked_in": None, "carries": [], "paper": [], "last_day": None}

        def picks(one, *entries):
            plan, here = {"sitting": {"queue": list(entries), "waiting": 0}}, set()
            one.done_here = here
            while chosen := one.pick(plan):
                here.add(chosen[0])
                yield chosen

        fresh, given, missed, due = entry("d1", "new"), entry("d2", "given"), entry("a", "again"), entry("b", "due")
        items = {name: {"id": name, "kind": "task", "title": name, "uses": ["a"]} for name in ("d1", "d2")} | {name: {"id": name, "kind": "idea", "title": name, "uses": []} for name in "ab"}
        one = Study.__new__(Study)
        one.met, one.planned, one.stopped, one.items = set(), [], False, items
        one.scenario = SimpleNamespace(only_checks=True)
        self.assertEqual(list(picks(one, fresh, given)), [])
        self.assertEqual([chosen[0] for chosen in picks(one, missed, due, given)], ["a", "b"])
        one.scenario = SimpleNamespace(only_checks=False)
        self.assertEqual(list(picks(one, fresh, given, missed)), [("d1", ["a"], "as_source", "new"), ("d2", ["a"], "as_source", "given"), ("a", ["a"], "new_setting", "check")])
        self.assertEqual(served.picked({"sitting": {"queue": [given]}}, set(), set(), items), ([("d2", ["a"])], "new"))

        player = play.Play.__new__(play.Play)
        plan = {"today": "2026-03-08", "test_day": None, "untried": {"count": 1}, "sitting": {"queue": [fresh, given, missed, due], "waiting": 0}}
        player.world = SimpleNamespace(schedule=lambda: plan)
        self.assertIn("- d2: its solution was given and never answered", player.next_up())

    def test_the_night_before_has_its_evening_and_its_morning_however_late_the_test(self):
        world = SimpleNamespace(store=Path(), refused=[], set=lambda moment: setattr(world, "at", moment))
        world.begin = lambda first, test: setattr(world, "test_at", test) or world
        with mock.patch.multiple(simulate, World=lambda *a: world, items_in=lambda path: {}, blocks_in=lambda path: [], practised=lambda path: {}):
            one = Study(SimpleNamespace(name="c", data={}, test_at=AT.replace(hour=20)), BY_NAME["night-before"], 1, None, None, learner.DEFAULTS)
        sat = []

        def sitting(minutes):
            sat.append((world.at.day - one.first.day, world.at.hour, minutes))
            one.sitting_no += 1

        one.sitting = sitting
        one.run()
        self.assertEqual((one.first.hour, sat), (18, [(0, 18, 300), (1, 8, 90)]))


    def test_the_last_hour_has_one_sitting(self):
        one = Study.__new__(Study)
        one.scenario, one.seed, one.sitting_no, one.first, one.stopped = Scenario("last-hour", "", days=0.05, sittings=((0, 70),)), 1, 0, AT, False
        one.course, one.planned, one.log, one.odd, one.dice = SimpleNamespace(name="c"), [], [], [], learner.Learner(learner.DEFAULTS, 1).dice
        one.world = SimpleNamespace(at=AT, test_at=AT + timedelta(minutes=70), refused=[], set=lambda moment: setattr(one.world, "at", moment))
        sat = []

        def sitting(minutes):
            sat.append(minutes)
            one.sitting_no += 1

        one.sitting = sitting
        one.run()
        self.assertEqual(sat, [60])


class PlannersOnAFrozenWeb(unittest.TestCase):
    def test_it_serves_kept_pages_and_a_planner_that_opened_the_test_is_noticed(self):
        with tempfile.TemporaryDirectory() as given:
            root = Path(given)
            (root / "0.txt").write_text("A monopolist faces demand P = 10 - Q.")
            save(root / "pages.json", [{"url": "https://ocw.example.edu/econ/final_f07.pdf", "title": "Microeconomics, Fall 2007: Final exam", "file": "0.txt"}])
            web, log = frozen_web.Web([root]), root / "log.jsonl"
            call = lambda name, **given: frozen_web.answer(web, {"id": 1, "method": "tools/call", "params": {"name": name, "arguments": given}}, log)["result"]["content"][0]["text"]
            fixture = SimpleNamespace(aims=[{"leaks": ["Final_F07"]}])
            self.assertTrue(call("web_search", query="final exam monopolist").startswith("1. Microeconomics"))
            self.assertIn("404", call("web_fetch", url="https://ocw.example.edu/econ/final_f23.pdf"))
            self.assertEqual(planning.leaked(None, fixture, log), [])
            self.assertIn("demand P", call("web_fetch", url="http://ocw.example.edu/econ/final_f07.pdf/"))
            self.assertEqual(planning.leaked(None, fixture, log), ["final_f07"])

    def test_an_empty_web_denies_the_live_one(self):
        with tempfile.TemporaryDirectory() as root:
            place = SimpleNamespace(folder=Path(root))
            self.assertIsNone(planning.frozen(place, SimpleNamespace(data={"web": []})))
            self.assertEqual(load(place.folder / ".claude/settings.local.json")["permissions"], {"allow": [], "deny": ["WebFetch", "WebSearch"]})

    def test_only_the_tools_of_a_helper_change(self):
        with tempfile.TemporaryDirectory() as root:
            plugin = Path(root) / "claude-plugin"
            shutil.copytree(REPO / "claude-plugin", plugin)
            frozen_web.put_in(plugin, [Path(root)], Path(root) / "log")
            for agent in (REPO / "claude-plugin/agents").glob("*.md"):
                before, after = (path.read_text(encoding="utf-8").splitlines() for path in (agent, plugin / "agents" / agent.name))
                self.assertEqual([line for line in before if "ools:" not in line], [line for line in after if "ools:" not in line])
            self.assertIn("tools: " + ", ".join(frozen_web.NAMES), (plugin / "agents/lookup.md").read_text())
            self.assertEqual(set(load(plugin / ".mcp.json")["mcpServers"]), {"magnesium", "web"})

    def test_a_hidden_subject_is_refused(self):
        with tempfile.TemporaryDirectory() as root:
            save(Path(root) / "fixture.json", {"name": "fx", "hours": 5, "hidden": True, "folder": "."})
            with self.assertRaisesRegex(SystemExit, "hidden"):
                planning.Fixture(Path(root))
