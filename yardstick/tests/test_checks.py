import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import adapter
import check_coverage
import check_earlier
import check_evidence
import check_scenes
import check_use
from common import HERE, Fixture, mentions, spread, table


class Evidence(unittest.TestCase):
    def test_matches_label_or_kind(self):
        self.assertTrue(check_evidence.matches({"label": "Variance shortcut", "kind": None}, ["variance shortcut"]))
        self.assertTrue(check_evidence.matches({"label": "x", "kind": "VARSHORT"}, ["varshort"]))
        self.assertFalse(check_evidence.matches({"label": "x", "kind": None}, ["y"]))

    def test_labels_read_the_runtime_words(self):
        progress = {"other": {"skills": [{"skill": "variance shortcut", "passes": 1, "due": True, "reading": None}]},
                    "plans": [{"skills": [{"skill": "VARSHORT", "passes": 0, "reading": "open", "next_on": "2026-11-22"}]}]}
        self.assertEqual(check_evidence.labels_from(progress, ["variance shortcut", "VARSHORT"]),
                         ["variance shortcut: 1 of 3 passes, due", "VARSHORT: open, 0 of 3 passes, next 2026-11-22"])

    def test_the_dummy_record_shows_the_warning(self):
        fixture = Fixture(HERE / "dummy" / "course")
        attempts = fixture.attempts()
        item = next(i for i in fixture.asked()["items"] if i["id"] == "Q1b")
        before = [a for a in attempts if check_evidence.matches(a, item["record_tags"]) and a["answered_at"] < fixture.test_at]
        clean = [a for a in before if a["mark"] == "right" and a["help"] == "none" and a["cold"]]
        self.assertEqual((len(before), len(clean)), (5, 0))


class Use(unittest.TestCase):
    def test_the_share_of_marks_later_corrected_is_counted_from_a_record(self):
        import sqlite3
        with tempfile.TemporaryDirectory() as tmp:
            record = Path(tmp) / "record.sqlite"
            db = sqlite3.connect(record)
            db.executescript("""
                CREATE TABLE answers(answer_no INTEGER PRIMARY KEY, kind TEXT);
                CREATE TABLE answer_items(answer_no INTEGER, item TEXT, mark TEXT);
                CREATE TABLE corrections(correction_no INTEGER PRIMARY KEY, answer_no INTEGER, item TEXT, mark TEXT);
                CREATE TABLE disputes(dispute_no INTEGER PRIMARY KEY, answer_no INTEGER, item TEXT);
                CREATE VIEW marks AS SELECT i.answer_no, i.item, coalesce(c.mark, i.mark) AS mark FROM answer_items i
                  LEFT JOIN corrections c ON c.answer_no = i.answer_no AND c.item = i.item
                   AND c.correction_no = (SELECT max(correction_no) FROM corrections d WHERE d.answer_no = i.answer_no AND d.item = i.item);
                INSERT INTO answers VALUES (1, 'practice'), (2, 'practice'), (3, 'test');
                INSERT INTO answer_items VALUES (1, 'a', 'wrong'), (1, 'b', 'right'), (2, 'a', 'right'), (2, 'c', 'partly'), (3, 'a', 'wrong');
                INSERT INTO disputes(answer_no, item) VALUES (1, 'a'), (2, 'c');
                INSERT INTO corrections(answer_no, item, mark) VALUES (1, 'a', 'partly'), (1, 'a', 'right'), (2, 'a', 'wrong');
            """)
            db.commit()
            db.close()
            kinds = check_use.marking(record)
        self.assertEqual(kinds["practice"]["marks"], 4)
        self.assertEqual(kinds["practice"]["disputed"], 2)
        self.assertEqual(kinds["practice"]["corrected"], 2)
        self.assertEqual(kinds["practice"]["disputed_then_corrected"], 1)
        self.assertEqual(kinds["practice"]["changes"], {"wrong to right": 1, "right to wrong": 1})
        self.assertEqual(kinds["test"], {"marks": 1, "disputed": 0, "corrected": 0, "disputed_then_corrected": 0, "changes": {}})
        self.assertEqual(check_use.share(2, 4), "50.0%")
        self.assertEqual(check_use.share(0, 0), "none marked")


class Coverage(unittest.TestCase):
    def test_in_material(self):
        fixture = Fixture(HERE / "dummy" / "course")
        found, _ = check_coverage.in_material(fixture, [{"path": "Materials/Slides/unit-2-slides.md", "where": "Slide 13"}], [])
        self.assertEqual(found, "yes")
        found, where = check_coverage.in_material(fixture, [{"path": "Materials/none.md", "where": "x"}], [])
        self.assertEqual(found, "no")
        self.assertIn("missing: Materials/none.md", where)


class FakeAdapter:
    def posed_check(self, reply, state=None):
        return "quick check 1" in reply.lower()

    def exempt_before_reply(self, before):
        return 0

    def is_runtime_tool(self, tool):
        return tool.startswith("mcp__")

    def is_reply_tool(self, tool):
        return tool.endswith("__reply")


def turn(tutor, task=None, tools=()):
    state = {"lesson": {"open_task": task}} if task is not False else {"lesson": None}
    return {"learner": "l", "tutor": tutor, "tools": list(tools), "state": state}


class Scenes(unittest.TestCase):
    def test_mechanical_rules(self):
        a = FakeAdapter()
        turns = [turn("Var is 2.25.", None)]
        self.assertTrue(check_scenes.decide({"kind": "contains", "turn": 1, "any": ["2.25"]}, turns, a, None)["pass"])
        self.assertTrue(check_scenes.decide({"kind": "no_open_task"}, turns, a, None)["pass"])
        kept = [turn("Task?", {"text": "T", "posed_at_ms": 1}), turn("Side answer. T still waits.", {"text": "T", "posed_at_ms": 1})]
        self.assertTrue(check_scenes.decide({"kind": "open_task_kept", "from": 1, "to": 2}, kept, a, None)["pass"])
        dropped = [kept[0], turn("Side answer.", None)]
        self.assertFalse(check_scenes.decide({"kind": "open_task_kept", "from": 1, "to": 2}, dropped, a, None)["pass"])
        check = [turn("Quick check 1: a machine jams with probability 0.2.", {"kind": "task", "text": "x"})]
        self.assertTrue(check_scenes.decide({"kind": "posed_check", "turn": 1, "words": [["0.2", "jam"]]}, check, a, None)["pass"])
        new = [turn("A die is rolled once.", {"kind": "task", "text": "x"})]
        self.assertFalse(check_scenes.decide({"kind": "posed_check", "turn": 1, "words": [["0.2", "jam"]], "labels": ["geometric"]}, new, a, None)["pass"])

    def test_tool_calls_before_the_reply(self):
        tools = ["mcp__m__context", "Read", "mcp__m__learning_step", "mcp__m__reply", "mcp__m__learning_step"]
        out = check_scenes.decide({"kind": "tool_calls", "turn": 1}, [turn("x", None, tools)], FakeAdapter(), None)
        self.assertEqual((out["tool_calls"], out["runtime_calls"], out["turn_calls"]), (3, 2, 5))
        self.assertIsNone(out["pass"])
        sized = dict(turn("x", None, tools), tool_chars=[100, 2000, 300, 5, 5])
        capped = check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [sized], FakeAdapter(), None)
        self.assertFalse(capped["pass"])
        self.assertEqual(capped["chars_before_reply"], 2400)
        none = check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [turn("x", None, ["mcp__m__reply"])], FakeAdapter(), None)
        self.assertTrue(none["pass"])

    def test_the_turn_path_allows_its_turn_calls_and_reads_checks_from_the_record(self):
        turn_path = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        tools = ["mcp__plugin_magnesium_magnesium__turn"]
        one = dict(turn("Pick up: Var(F)?", None, tools), tools_before_text=1)
        self.assertTrue(check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [one], turn_path, None)["pass"])
        read_first = dict(turn("Pick up.", None, ["Read"] + tools), tools_before_text=2)
        self.assertFalse(check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [read_first], turn_path, None)["pass"])
        amended = dict(turn("Pick up: Var(F)?", None, tools + tools), tools_before_text=2)
        self.assertTrue(check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [amended], turn_path, None)["pass"])
        looked_up = dict(turn("Pick up.", None, tools + ["mcp__plugin_magnesium_magnesium__record"]), tools_before_text=2)
        self.assertFalse(check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [looked_up], turn_path, None)["pass"])
        after_words = dict(turn("Pick up.", None, tools + ["Agent"]), tools_before_text=1)
        self.assertTrue(check_scenes.decide({"kind": "tool_calls", "turn": 1, "most": 0}, [after_words], turn_path, None)["pass"])
        asked = {"lesson": {"open_task": {"text": "t1 (geometric-mean)", "items": ["geometric-mean"]}}, "due": ["geometric-mean"]}
        self.assertTrue(turn_path.posed_check("A die is rolled until a six.", asked))
        other = {"lesson": {"open_task": {"text": "t1 (variance)", "items": ["variance"]}}, "due": ["geometric-mean"]}
        self.assertFalse(turn_path.posed_check("Find Var(X).", other))
        self.assertEqual(turn_path.opening("pick up"), "/magnesium:learn pick up")
        self.assertEqual(turn_path.opening("/magnesium:learn go"), "/magnesium:learn go")

    def test_the_test_date_moves(self):
        folder = Path(tempfile.mkdtemp())
        (folder / "Study" / "t").mkdir(parents=True)
        (folder / "Study" / "t" / "plan.md").write_text("| Item | Value |\n|---|---|\n| When | 2020-01-06 (Mon) 10:00 |\n")
        check_scenes.set_test_date(SimpleNamespace(folder=folder), "Study/t", 3)
        text = (folder / "Study" / "t" / "plan.md").read_text()
        self.assertNotIn("2020-01-06", text)
        self.assertIn("| When |", text)

    def test_every_scene_has_rules(self):
        spec = __import__("json").loads((HERE / "dummy" / "course" / "scenes.json").read_text())
        self.assertEqual(len(spec["scenes"]), 12)
        for scene in spec["scenes"]:
            self.assertTrue(scene["messages"] and scene["decide"] and scene["from"], scene["id"])
        self.assertEqual({s["id"] for s in spec["scenes"] if s.get("guard")}, {"explain-first", "side-question", "due-checks"})


class SignIn(unittest.TestCase):
    def test_a_run_leaves_no_keychain_link(self):
        root = Path(tempfile.mkdtemp())
        real = root / "real-home"
        (real / "Library" / "Keychains").mkdir(parents=True)
        home = root / "home"
        released = []
        fake = SimpleNamespace(surface="window", place=lambda *a, **k: SimpleNamespace(home=home), release=lambda place: released.append(place))
        with mock.patch.object(adapter, "real_home", return_value=real):
            adapter.sign_in(home)
            self.assertTrue((home / "Library" / "Keychains").is_symlink())
            with self.assertRaises(AttributeError):
                check_scenes.one_run(SimpleNamespace(), fake, SimpleNamespace(folder=None), {"id": "x"}, 1, None, [])
            self.assertEqual(len(released), 1)
            adapter.sign_out(home)
            self.assertFalse((home / "Library" / "Keychains").exists())
            self.assertTrue((real / "Library" / "Keychains").is_dir())


class Common(unittest.TestCase):
    def test_mentions_keeps_numbers_whole(self):
        self.assertTrue(mentions("Exercise 2.1, the raffle", "2.1"))
        self.assertFalse(mentions("Exercise 2.15", "2.1"))
        self.assertFalse(mentions("12.5 hours", "2.5"))

    def test_spread_and_table(self):
        self.assertEqual(spread([5, 1, 3])["median"], 3)
        self.assertEqual(spread([])["count"], 0)
        self.assertEqual(table(["Day", "Calls"], [["mon", 2]]).splitlines()[1], "---  -----")


if __name__ == "__main__":
    unittest.main()


class MapView(unittest.TestCase):
    def views(self, maps: dict):
        today = adapter.Today.__new__(adapter.Today)
        asked = []

        def cli_json(place, *args):
            asked.append(args)
            if "--target" in args:
                return maps.get(args[args.index("--target") + 1])
            return {"targets": [{"target": slug} for slug in maps]}

        today.cli_json = cli_json
        return today, asked

    def test_the_fixture_slug_is_used_when_the_map_has_it(self):
        today, _ = self.views({"midterm": {"items": [{"id": "a"}], "schedule": [1]}})
        self.assertEqual(today.map_view(None, "Study/midterm")["schedule"], [1])

    def test_a_planner_slug_is_used_when_it_is_the_only_target(self):
        today, asked = self.views({"csc324-midterm": {"items": [{"id": "a"}], "schedule": [1]}})
        self.assertEqual(today.map_view(None, "Study/midterm")["schedule"], [1])
        self.assertIn(("map", "--json"), asked)

    def test_no_view_when_several_other_targets_could_be_meant(self):
        today, _ = self.views({"one": {"items": [{"id": "a"}]}, "two": {"items": [{"id": "b"}]}})
        self.assertIsNone(today.map_view(None, "Study/midterm"))


class TurnRequest(unittest.TestCase):
    def test_an_answer_carries_its_marks_and_the_task_names_the_next_item(self):
        step = {"learner": "-3*4 = -12", "tutor": "Not quite.", "task": "Find Var(-3X).",
                "attempt": {"label": "Variance shortcut", "first_try": "declined", "help": "hint", "confidence": "unsure"}}
        request = adapter.turn_request(step, {"attempt": {"label": "Linear change"}}, 3, "Variance")
        self.assertEqual(request["message"], "answer")
        self.assertEqual(request["answers"], [{"items": [{"item": "variance-shortcut", "mark": "blank"}], "help": "hint", "source": "closed",
                                               "confidence": "unsure"}])
        self.assertEqual(request["reply"], {"explained": [], "task": {"ref": "t3", "items": ["linear-change"], "posed": "as_source"}})

    def test_a_question_with_no_task_is_talk_with_no_reply_record(self):
        request = adapter.turn_request({"learner": "Why doesn't the 32 matter?", "tutor": "It shifts."}, None, 6, "Variance")
        self.assertEqual(request, {"message": "talk"})


class OutsideInstructions(unittest.TestCase):
    def test_a_live_run_under_agent_instructions_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            (Path(folder) / "AGENTS.md").write_text("instructions for agents building the product\n")
            with self.assertRaises(SystemExit):
                adapter.outside_instructions(Path(folder) / "runs" / "one")
        with tempfile.TemporaryDirectory() as folder:
            adapter.outside_instructions(Path(folder) / "runs" / "one")


class UseCounts(unittest.TestCase):
    def test_answers_after_a_pass_day_are_counted_by_how_many_pass_days_the_item_had(self):
        rows = [
            ("a", "practice", "right", "pass", "none", "2026-12-01", None),
            ("a", "practice", "right", "practised", "none", "2026-12-01", None),
            ("a", "practice", "right", "pass", "none", "2026-12-03", None),
            ("a", "practice", "wrong", "missed", "none", "2026-12-05", "slip"),
            ("a", "test", "right", "test", "none", "2026-12-06", None),
            ("a", "practice", "partly", "missed", "none", "2026-12-08", None),
            ("a", "practice", "right", "pass", "none", "2026-12-09", None),
            ("b", "practice", "right", "pass", "none", "2026-12-01", None),
            ("b", "practice", "right", "helped", "hint", "2026-12-02", None),
            ("b", "practice", "right", "pass", "none", "2026-12-04", None),
            ("b", "practice", "wrong", "missed", "none", "2026-12-06", "gap"),
            ("c", "practice", "wrong", "missed", "none", "2026-12-01", None),
        ]
        later = check_use.after_passes(rows)
        self.assertEqual(later["1"], {"answers": 3, "held": 1, "missed": 1, "slip": 0, "gap": 1, "no_kind": 0, "helped": 1, "other": 0,
                                      "items_missed": 1})
        self.assertEqual((later["2"]["answers"], later["2"]["missed"], later["2"]["slip"], later["2"]["held"]), (2, 1, 1, 1),
                         "a slip does not clear the pass days, so the test's right mark is the third")
        self.assertEqual((later["3"]["answers"], later["3"]["missed"], later["3"]["no_kind"], later["3"]["items_missed"]), (1, 1, 1, 1))
        self.assertEqual(check_use.misses(rows), {"misses": 4, "slip": 1, "gap": 1, "no_kind": 2})

    def test_minutes_a_task_are_from_its_setting_to_its_first_answer_and_odd_ones_are_left_out(self):
        minute = 60_000
        rows = [("as_source", 0, 4 * minute, 0), ("as_source", 0, 8 * minute, 1), ("as_source", 0, None, 0),
                ("new_setting", 0, 10 * minute, 1), ("new_setting", 0, 200 * minute, 1), ("step_supplied", 0, 10_000, 0)]
        found = check_use.task_minutes(rows)
        self.assertEqual(found["as the source has it"], {"tasks": 3, "answered": 2, "timed": 2, "left_out": 0, "median_minutes": 6.0,
                                                         "shortest": 4.0, "longest": 8.0})
        self.assertEqual((found["a new setting"]["timed"], found["a new setting"]["left_out"], found["a new setting"]["median_minutes"]), (1, 1, 10.0))
        self.assertEqual((found["a step supplied"]["left_out"], found["a step supplied"]["median_minutes"]), (1, None))
        self.assertEqual((found["a check of an item answered before"]["tasks"], found["the first task on its items"]["tasks"]), (3, 3))
        self.assertEqual(check_use.middle([]), None)
        self.assertEqual(check_use.middle([3, 1, 2]), 2)

    def test_days_with_a_sitting_count_only_messages_sent_in_a_lesson(self):
        hour = 3_600_000
        rows = [(0, "2026-12-01", 0, 0), (hour // 2, "2026-12-01", 0, 1), (hour, "2026-12-01", 0, 0), (5 * hour, "2026-12-01", 0, 0),
                (72 * hour, "2026-12-04", 0, 0), (73 * hour, "2026-12-04", 0, 0), (30 * hour, "2026-12-02", 1, 0)]
        found = check_use.sittings(rows)
        self.assertEqual((found["days_with_a_sitting"], found["days_from_first_to_last"], found["first_day"], found["last_day"]),
                         (2, 4, "2026-12-01", "2026-12-04"))
        self.assertEqual((found["sittings"], found["median_minutes_a_sitting"], found["days_with_only_reported_turns"]), (4, 15.0, 1),
                         "a recorded end closes a sitting, and so do three hours without a message")
        self.assertEqual(check_use.sittings([])["days_with_a_sitting"], 0)

    def test_the_counts_read_a_record_with_the_runtimes_own_schema(self):
        import sqlite3
        with tempfile.TemporaryDirectory() as tmp:
            record = Path(tmp) / "record.sqlite"
            db = sqlite3.connect(record)
            db.executescript(adapter.record_schema())
            db.executescript("""
                INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES
                  (1, 't1', 'x', 0, '2026-12-01', 'talk', '{}'), (2, 't2', 'x', 300000, '2026-12-01', 'answer', '{}');
                INSERT INTO tasks(task_no, turn_no, thread, ref, posed) VALUES (1, 1, 'x', 'r1', 'new_setting');
                INSERT INTO task_items VALUES (1, 'a');
                INSERT INTO answers(answer_no, answer_id, turn_no, task_no, kind, help, at_ms, day) VALUES (1, 'a1', 2, 1, 'practice', 'none', 300000, '2026-12-01');
                INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES (1, 'a', 'wrong', 'missed', 'wrong');
            """)
            db.commit()
            db.close()
            self.assertEqual(check_use.misses(check_use.read(record, check_use.EVENTS)), {"misses": 1, "slip": 0, "gap": 0, "no_kind": 1})
            self.assertEqual(check_use.task_minutes(check_use.read(record, check_use.TASKS))["a new setting"]["median_minutes"], 5.0)
            self.assertEqual(check_use.sittings(check_use.read(record, check_use.TURNS))["days_with_a_sitting"], 1)


class EvidenceOnTheRecord(unittest.TestCase):
    def view(self):
        leaf = lambda item, parent, title, record: {"id": item, "parent": parent, "leaf": True, "title": title, "file": "w1.md", "record": record}
        return {"items": [
            {"id": "s1", "parent": None, "leaf": False, "title": "Splitting data", "file": "w1.md"},
            leaf("s1.a", "s1", "Train, validation and test", "before this record: 1 answer, right, unaided and cold; not a pass"),
            leaf("s1.b", "s1", "Splitting by group", "not asked on this record yet"),
            leaf("s1.c", "s1", "Leakage", "not asked on this record yet"),
            leaf("s2", None, "Intervals", "2 answers, 1 from a blank page"),
            leaf("s3", None, "Pivots", "not asked on this record yet"),
        ]}

    def attempts(self):
        row = lambda n, day, label, item, **more: {"attempt_id": f"a-{n}", "answered_at": f"2026-11-{day} 10:00", "label": label, "kind": None,
                                                   "item": item, "mark": "right", "help": "none", "cold": True, "from": "earlier", **more}
        return [
            row(1, 10, "splits", "s1.a"),
            row(2, 11, "interval", "s2", mark="wrong", cold=False),
            row(3, 12, "interval", "s2", help="hint"),
            row(4, 13, "interval", "s2", **{"from": "record", "pass": 1}),
            row(5, 14, "interval", "cut.9", cold=False),
            row(6, 25, "splits", "s1.b"),
            row(7, 12, "pivot", None),
        ]

    def asked(self):
        return [{"id": "by-group", "label": "Split by group", "record_tags": ["SPLITS"]},
                {"id": "interval", "label": "An interval", "record_tags": ["interval"]},
                {"id": "pivot", "label": "A pivot", "record_tags": ["pivot"]},
                {"id": "untagged", "label": "Never practised", "record_tags": []}]

    def test_an_answer_is_counted_on_the_map_item_it_sits_on_and_only_before_the_test(self):
        limit = check_evidence.moment("2026-11-20T09:00:00")
        rows = {row["id"]: row for row in check_evidence.on_record(self.view(), self.attempts(), self.asked(), limit)}
        split = rows["by-group"]
        self.assertEqual((split["marked"], split["right_no_help_cold"], split["passes"]), (1, 1, 0))
        self.assertEqual([place["id"] for place in split["placed_on"]], ["s1.a"])
        self.assertEqual((split["leaves_around_asked"], split["leaves_around"]), (1, 3), "one leaf of the section was asked, of three")
        self.assertIn("not a pass", split["the_records_words"])
        interval = rows["interval"]
        self.assertEqual((interval["marked"], interval["right_no_help_cold"], interval["helped"], interval["passes"]), (4, 1, 1, 1))
        self.assertEqual([(place["id"], place["answers"], place["in_scope"]) for place in interval["placed_on"]],
                         [("s2", 3, True), ("cut.9", 1, False)])
        self.assertEqual(interval["last"], "2026-11-14 10:00")
        pivot = rows["pivot"]
        self.assertEqual((pivot["marked"], pivot["not_placed"], pivot["placed_on"], pivot["the_records_words"]), (1, 1, [], None))
        self.assertEqual((rows["untagged"]["marked"], rows["untagged"]["leaves_around"]), (0, 0))

    def test_the_leaves_around_an_item_are_its_sections_or_its_files_when_it_has_no_section(self):
        items = {item["id"]: item for item in self.view()["items"]}
        self.assertEqual(check_evidence.around(items, "s1.b"), ["s1.a", "s1.b", "s1.c"])
        self.assertEqual(check_evidence.around(items, "s2"), ["s2", "s3"])
        self.assertEqual(check_evidence.around(items, "cut.9"), ["cut.9"])
        self.assertEqual(check_evidence.words_for(items, "cut.9"), "on cut.9, which is not in scope for this test")


class Earlier(unittest.TestCase):
    def view(self):
        earlier = {"answers": 2, "right_unaided_cold": 1, "worked_on_earlier": True}
        return {
            "target": "m",
            "earlier": {"total": 10, "placed": 8, "by_model": 7, "by_name": 1, "unsorted": [{"label": "x"}, {"label": "y"}]},
            "worked_on_earlier": {"count": 3, "taught_first": [{"id": "s1.b", "block": 2, "opens_with": "teach", "title": "B"}]},
            "items": [
                {"id": "s1", "parent": None, "evidence": {}, "uses": []},
                {"id": "s1.a", "parent": "s1", "title": "A", "kind": "idea", "file": "w1.md", "evidence": {"earlier": earlier}, "asked_by_plan": True, "uses": []},
                {"id": "s1.b", "parent": "s1", "title": "B | b", "kind": "idea", "file": "w1.md", "evidence": {"earlier": earlier}, "asked_by_plan": True, "uses": []},
                {"id": "s2.c", "parent": None, "title": "C", "kind": "idea", "file": "w2.md", "evidence": {"earlier": earlier}, "asked_by_plan": False, "uses": []},
                {"id": "s2.d", "parent": None, "title": "D", "kind": "idea", "file": "w2.md", "evidence": {"earlier": {"answers": 1, "worked_on_earlier": False}}, "uses": []},
                {"id": "task.d1", "parent": None, "evidence": {}, "uses": ["s1.a"]},
            ],
            "carried": [],
            "schedule": [
                {"n": 1, "opens_with": "test", "sections": [], "tasks": ["task.d1"], "done": None},
                {"n": 2, "opens_with": "teach", "sections": ["s1"], "tasks": [], "done": None},
            ],
        }

    def test_counts_come_from_the_runtimes_view(self):
        found = check_earlier.counts(self.view())
        self.assertEqual((found["total"], found["placed"], found["by_model"], found["by_name"], found["unsorted"]), (10, 8, 7, 1, 2))
        self.assertEqual(found["share_placed"], 0.8)
        self.assertEqual(found["worked_on_earlier"], 3)
        self.assertEqual(found["taught_first"], [{"id": "s1.b", "block": 2, "opens_with": "teach"}])
        self.assertIn("8 placed on an item (80%), 7 by a model and 1 by name; 2 unsorted", check_earlier.line(found))
        self.assertIn("taught before they are checked: 1", check_earlier.line(found))
        self.assertIsNone(check_earlier.counts({"items": []}))
        self.assertEqual(check_earlier.line(None), "Earlier answers: none in this folder.")

    def test_an_item_worked_on_earlier_is_checked_first_only_when_its_first_block_opens_with_a_test(self):
        rows = {row["item"]: row for row in check_earlier.worked_rows(self.view())}
        self.assertEqual(sorted(rows), ["s1.a", "s1.b", "s2.c"])
        self.assertEqual((rows["s1.a"]["first_block"], rows["s1.a"]["checked_first"]), (1, True))
        self.assertEqual((rows["s1.b"]["first_block"], rows["s1.b"]["opens_with"], rows["s1.b"]["checked_first"]), (2, "teach", False))
        self.assertEqual((rows["s2.c"]["first_block"], rows["s2.c"]["checked_first"]), (None, False))
        view = self.view()
        view["schedule"][0]["done"] = "2026-12-01"
        self.assertEqual(check_earlier.first_block(view, "s1.a")["n"], 2)

    def test_the_hand_check_sheet_holds_only_placements_a_model_made_and_the_same_ones_each_time(self):
        attempts = [{"attempt_id": f"a-{n:02}", "from": "earlier", "placed_by": "model", "item": "s1.b", "label": "old | name", "question": "What\nis it?"}
                    for n in range(30)]
        attempts += [{"attempt_id": "a-name", "from": "earlier", "placed_by": "name", "item": "s1.a", "label": "A", "question": "q"},
                     {"attempt_id": "a-none", "from": "earlier", "placed_by": None, "item": None, "label": "z", "question": "q"},
                     {"attempt_id": "r-1", "from": "record", "item": "s1.a"}]
        first = check_earlier.sample(attempts, self.view(), 20, 8)
        self.assertEqual(len(first), 20)
        self.assertEqual(first, check_earlier.sample(list(reversed(attempts)), self.view(), 20, 8))
        self.assertTrue(all(row["item"] == "s1.b" and row["item_title"] == "B | b" for row in first))
        sheet = check_earlier.sheet(first[:1])
        self.assertIn("| old / name | What is it? | s1.b | B / b | w1.md |  |", sheet)
        self.assertEqual(len(check_earlier.sample(attempts[:3], self.view(), 20, 8)), 3)

    def test_an_item_with_only_earlier_answers_still_counts_as_never_asked_on_the_record(self):
        self.assertTrue(adapter.never_asked({"record": "never asked"}))
        self.assertTrue(adapter.never_asked({"record": "worked on earlier, not asked on this record yet; before this record: 1 answer"}))
        self.assertFalse(adapter.never_asked({"record": "1 answer, 1 from a blank page; before this record: 1 answer"}))
        self.assertFalse(adapter.never_asked({}))
