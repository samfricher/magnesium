import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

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
        self.assertEqual(len(spec["scenes"]), 7)
        for scene in spec["scenes"]:
            self.assertTrue(scene["messages"] and scene["decide"] and scene["from"], scene["id"])
        self.assertEqual({s["id"] for s in spec["scenes"] if s.get("guard")}, {"explain-first", "side-question", "due-checks"})


class SignIn(unittest.TestCase):
    def test_a_run_leaves_no_keychain_link(self):
        home = Path(tempfile.mkdtemp()) / "home"
        released = []
        fake = SimpleNamespace(surface="window", place=lambda *a, **k: SimpleNamespace(home=home), release=lambda place: released.append(place))
        adapter.sign_in(home)
        self.assertTrue((home / "Library" / "Keychains").is_symlink())
        with self.assertRaises(AttributeError):
            check_scenes.one_run(SimpleNamespace(), fake, SimpleNamespace(folder=None), {"id": "x"}, 1, None, [])
        self.assertEqual(len(released), 1)
        adapter.sign_out(home)
        self.assertFalse((home / "Library" / "Keychains").exists())
        self.assertTrue((adapter.real_home() / "Library" / "Keychains").is_dir())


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
        self.assertEqual(request["answers"], [{"items": [{"item": "variance-shortcut", "mark": "blank"}], "help": "hint", "confidence": "unsure"}])
        self.assertEqual(request["reply"]["task"], {"ref": "t3", "items": ["linear-change"], "posed": "as_source"})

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
