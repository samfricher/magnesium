import hashlib
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import check_plan_build
import model
import plan_check
import plan_marks
import reader
from common import load
from plan_marks import Step

EXAM = {"name": "real", "parts": [{"id": "1", "marks": 30, "asks": "add"}, {"id": "2", "marks": 10, "asks": "divide"}]}
KEY = {"name": "book", "label": "A book", "ideas": [{"id": "base", "says": "b", "rests_on": [], "misreading": "m"}, {"id": "top", "says": "t", "rests_on": ["base"], "misreading": "m"}]}


def step(name, minutes, links=None, block=1):
    return Step(name, name, minutes, links or {}, True, block)


class Marks(unittest.TestCase):
    def test_a_plan_that_sets_everything_runs_out_of_time(self):
        right = [step("add", 20, {"1": "same"}), step("divide", 20, {"2": "same"})]
        padding = [step(f"p{n}", 20) for n in range(10)]
        self.assertEqual(plan_marks.score(right, EXAM, 60)["end"], 100)
        self.assertEqual(plan_marks.score(padding + right, EXAM, 60)["end"], 0)
        self.assertEqual(plan_marks.score(padding + right, EXAM, 60)["off_test"], 100)

    def test_mentions_do_not_pile_up_and_new_cases_do(self):
        mentions = plan_marks.score([step(f"m{n}", 1, {"1": "piece", "2": "piece"}) for n in range(20)], EXAM, 60)
        self.assertEqual((mentions["end"], mentions["missed"]), (20, ["1", "2"]))
        once, twice = (plan_marks.score([step(f"c{n}", 1, {"1": "method"}) for n in range(times)], EXAM, 60)["end"] for times in (1, 2))
        self.assertLess(once, twice)

    def test_the_marks_at_stake_come_first_in_the_best_order(self):
        best = plan_marks.best_order([step("divide", 10, {"2": "same"}), step("off", 1), step("add", 10, {"1": "same"})], EXAM, 60)
        self.assertEqual([s.id for s in best], ["add", "divide"])

    def test_a_question_is_judged_once_whatever_plan_it_is_in(self):
        asked = []

        def ask(prompt, *_):
            asked.append(prompt)
            return {"questions": [{"n": 1, "parts": [{"id": "1", "how": "same"}, {"id": "no such part", "how": "same"}]}]}

        with tempfile.TemporaryDirectory() as kept, mock.patch.object(model, "ask", ask):
            first = plan_marks.link(["adds two numbers", "adds two numbers", ""], EXAM, Path(kept))
            again = plan_marks.link(["adds two numbers"], EXAM, Path(kept))
        self.assertEqual(first, {"adds two numbers": {"1": "same"}})
        self.assertEqual((first, len(asked)), (again, 1))

    def test_a_question_that_was_not_found_costs_time_and_earns_nothing(self):
        tasks = [reader.Task("a", "A", "task", None, "", None, None), reader.Task("b", "B", "task", None, "", None, None)]
        read = {"a": {"found": True, "does": "adds", "minutes": 10, "demand": "use"}, "b": {"found": False, "does": "", "minutes": 0, "demand": "recall"}}
        walk = plan_marks.steps([{"n": 1, "tasks": ["a", "b", "a"]}], tasks, read, {"adds": {"1": "same"}})
        self.assertEqual([(s.id, s.minutes, s.links) for s in walk], [("a", 10 * plan_marks.LESSON, {"1": "same"}), ("b", 10 * plan_marks.LESSON, {})])


class Reading(unittest.TestCase):
    def test_a_listed_exercise_is_looked_up_in_the_book_and_not_in_its_section_heading(self):
        pages = ["8.6   Large Samples   411", "text", "  8.6   Suppose that Y is normal. Find its mean.", "8.61  Another one."]
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "book.pdf").write_bytes(b"0" * (reader.BOOK + 1))
            with mock.patch.object(reader, "book_pages", lambda path: pages):
                found = reader.elsewhere(reader.Task("w", "Exercise 8.6", "exercise", "list.png", "8.6", None, None), Path(root))
        self.assertEqual((found.path, found.pages), ("book.pdf", (3,)))

    def test_the_plans_own_file_comes_before_the_folders(self):
        with tempfile.TemporaryDirectory() as root:
            folder, own = Path(root) / "folder", Path(root) / "own"
            for place, words in ((folder, "an older plan"), (own, "this plan")):
                (place / "Study").mkdir(parents=True)
                (place / "Study/drills.md").write_text(words)
            named = reader.Task("a", "A", "task", "Study/drills.md", "", None, None)
            for task in (named, reader.Task("b", "B", "task", None, "", None, None)):
                self.assertIn("this plan", reader.pages_for(task, folder, own, Path(root), False)[0])


    def test_a_drill_is_read_where_it_is_written_whatever_file_the_plan_names(self):
        def ask(prompt, *_):
            pages = prompt.split("The pages:")[1]
            return {"questions": [{"id": i, "found": words in pages, "does": words, "minutes": 5, "demand": "use"} for i, words in (("drill", "Why must it be free?"), ("listed", "Exercise 3")) if f"{i} | " in prompt]}

        with tempfile.TemporaryDirectory() as root, mock.patch.object(model, "ask", ask):
            folder, own = Path(root) / "folder", Path(root) / "own"
            for place, name, words in ((folder, "book.txt", "The whole book. Exercise 3"), (own, "drills.md", "Why must it be free?")):
                place.mkdir()
                (place / name).write_text(words)
            tasks = [reader.Task(i, i, "task", "book.txt", "", None, None) for i in ("drill", "listed")]
            found = reader.read(tasks, folder, own, Path(root) / "kept")
        self.assertEqual({i: row["found"] for i, row in found.items()}, {"drill": True, "listed": True})


class Books(unittest.TestCase):
    def test_understanding_is_told_apart_from_recall(self):
        walk = [step("top first", 10, {"top:why": "method"}, 1), step("define", 10, {}, 1), step("base", 10, {"base:case": "method", "base:misreading": "method"}, 2), step("top again", 10, {"top:case": "method"}, 3)]
        read = {s.id: {"found": True, "demand": "recall" if s.id == "define" else "use"} for s in walk}
        told = plan_check.depth(walk, read, KEY, 60)
        self.assertEqual(told["does"], {"why": 50, "link": 0, "case": 100, "misreading": 50})
        self.assertEqual((told["recall"], told["met_again"], told["before_its_base"], told["untouched"]), (25, 50, ["top"], []))
        self.assertEqual(plan_check.depth(walk, read, KEY, 20)["untouched"], ["base"])


class Comparing(unittest.TestCase):
    def rows(self, side, values, **more):
        return [{"side": side, "fixture": "f", "n": n, "scores": [{"end": v, "read_well": True}], **more} for n, v in enumerate(values)]

    def test_a_gap_that_luck_makes_is_not_called_a_win(self):
        self.assertIn("Not settled", plan_check.compare(self.rows("old", [50, 60, 55]) + self.rows("new", [58, 52, 61])))
        self.assertIn("is better", plan_check.compare(self.rows("old", [30, 35, 31]) + self.rows("new", [58, 52, 61])))
        self.assertIn("is worse", plan_check.compare(self.rows("old", [58, 52, 61]) + self.rows("new", [30, 35, 31])))

    def test_a_planner_kept_off_the_web_keeps_its_other_rules(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / ".claude/settings.local.json"
            path.parent.mkdir()
            path.write_text('{"permissions": {"allow": ["Skill(magnesium:learn)"]}}')
            plan_check.off_the_web(Path(root))
            self.assertEqual(load(path)["permissions"], {"allow": ["Skill(magnesium:learn)"], "deny": ["WebFetch", "WebSearch"]})

    def test_a_step_that_claude_code_refused_does_not_stop_the_run(self):
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / "stream.jsonl"
            log.write_text('{"type": "system", "subtype": "permission_denied", "message": "Permission for this action was denied"}\n'
                           '{"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "a", "name": "Agent", "input": {"subagent_type": "planner"}}]}}\n')
            self.assertEqual([r["subagent_type"] for r in check_plan_build.planning_trace(log)["subagent_runs"]], ["planner"])
            self.assertEqual(check_plan_build.searches(log), [])

    def test_a_plan_whose_questions_were_not_found_gets_no_number(self):
        score = {"exam": "real", "end": 0.0, "half": 0.0, "mixed_end": 0.0, "plan_minutes": 90, "minutes": 60, "off_test": 100, "unread": 4, "read_well": False}
        told = plan_check.lines_of([{"side": "new", "fixture": "f", "n": 1, "scores": [score]}])
        self.assertIn("no score: 4 questions not found", told)
        self.assertNotIn("0.0", told)

    def test_a_planner_that_saw_the_test_is_not_counted(self):
        self.assertIn("no fair pair", plan_check.compare(self.rows("old", [30, 35]) + self.rows("new", [90, 95], leaked=["f23_final"])))
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "stream.jsonl").write_text('{"url": "https://example.org/F23_Final.pdf"}\n')
            self.assertEqual(plan_check.leaked(Path(root), [{"leaks": ["f23_final"]}]), ["f23_final"])
            self.assertEqual(plan_check.leaked(Path(root), [{"leaks": ["f24"]}]), [])


class Files(unittest.TestCase):
    def test_what_plans_are_held_against_is_whole(self):
        for path in plan_check.PLANS.glob("*.json"):
            value = load(path)
            if isinstance(value, dict) and "parts" in value:
                self.assertAlmostEqual(sum(p["marks"] for p in value["parts"]), value["marks"])
                self.assertEqual(len({p["id"] for p in value["parts"]}), len(value["parts"]))
            elif isinstance(value, dict):
                known = {i["id"] for i in value["ideas"]}
                self.assertTrue(all(i["misreading"] and i["source"] and set(i["rests_on"]) <= known - {i["id"]} for i in value["ideas"]))
        for one in load(plan_check.PLANS / "public.json"):
            self.assertTrue(plan_check.aims(SimpleNamespace(name=one["fixture"]["name"], path=Path("/nowhere"), data=one["fixture"])))
            self.assertFalse([f for f in one["files"] if "final" in f["url"].lower()])

    def test_a_pretend_plan_is_read_like_a_real_one(self):
        with tempfile.TemporaryDirectory() as root:
            map_file = plan_check.pretend({"tasks": [{"title": "One", "text": "Do this."}]}, Path(root) / "plan")
            tasks = reader.tasks_in(map_file, plan_marks.blocks_in(map_file)[0]["tasks"])
            self.assertIn("Do this.", reader.pages_for(tasks[0], Path(root), Path(root) / "plan", Path(root), False)[0])

    def test_a_public_file_that_changed_is_refused(self):
        with tempfile.TemporaryDirectory() as root:
            page = Path(root) / "page.txt"
            page.write_text("new words")
            listed = [{"licence": "x", "fixture": {"name": "one"}, "files": [{"url": page.as_uri(), "as": "Materials/page.txt", "sha256": hashlib.sha256(b"old words").hexdigest()}]}]
            with mock.patch.object(plan_check, "load", lambda _: listed), self.assertRaises(SystemExit):
                plan_check.fetch(SimpleNamespace(to=Path(root) / "to"))
            self.assertFalse((Path(root) / "to/one").exists())


if __name__ == "__main__":
    unittest.main()
