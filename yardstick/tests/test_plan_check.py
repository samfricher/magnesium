import hashlib
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import check_plan_build
import frozen_web
import model
import plan_check
import plan_marks
import served
import reader
from common import load, save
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

    def test_credit_needs_the_thinking_time_the_part_takes(self):
        test = {"minutes": 90, "parts": [{"id": "proof", "marks": 10}, {"id": "define", "marks": 2}], "marks": 12}
        self.assertEqual(plan_marks.worth(30, {"proof": "same"}, test), 1.0)
        self.assertLess(plan_marks.worth(1, {"proof": "same"}, test), 0.1)
        self.assertLess(plan_marks.worth(1, {"proof": "method", "define": "method"}, test), plan_marks.worth(1, {"define": "method"}, test))
        self.assertEqual(plan_marks.worth(1, {"proof": "piece"}, test), 1.0)

    def test_one_question_cannot_claim_a_whole_book(self):
        book = {"ideas": 12, "parts": [{"id": f"i{n}:why", "marks": 1} for n in range(48)]}
        self.assertEqual(plan_marks.worth(10, {f"i{n}:why": "method" for n in range(5)}, book), 1.0)
        self.assertLess(plan_marks.worth(90, {f"i{n}:why": "method" for n in range(48)}, book), 0.2)
        self.assertLess(plan_marks.worth(0.5, {"i1:why": "method", "i2:why": "method"}, book), 0.3)

    def test_a_question_takes_at_least_the_time_one_takes_in_a_real_lesson(self):
        task = reader.Task("a", "a", "task", None, "", None, None)
        walk = plan_marks.steps([{"n": 1, "tasks": ["a"]}], [task], {"a": {"found": True, "does": "x", "minutes": 0.5}}, {}, {"parts": [{"id": "1", "marks": 10}]})
        self.assertEqual(walk[0].minutes, plan_marks.QUICKEST)

    def test_a_question_that_was_not_found_costs_time_and_earns_nothing(self):
        tasks = [reader.Task("a", "A", "task", None, "", None, None), reader.Task("b", "B", "task", None, "", None, None)]
        read = {"a": {"found": True, "does": "adds", "minutes": 10, "demand": "use"}, "b": {"found": False, "does": "", "minutes": 0, "demand": "recall"}}
        walk = plan_marks.steps([{"n": 1, "tasks": ["a", "b", "a"]}], tasks, read, {"adds": {"1": "same"}}, {"parts": [{"id": "1", "marks": 10}]})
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
            under_a_lecture = reader.Task("c", "C", "task", "Lectures.pdf", "t3", None, None)
            text = reader.pages_for(under_a_lecture, folder, own, Path(root), False)[0]
            self.assertEqual(reader.stands(under_a_lecture, text), "drills.md, under its title")
            self.assertEqual(reader.stands(under_a_lecture, "Lectures.pdf, pages 1 to 9: ..."), "Lectures.pdf, t3")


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

    def test_the_odds_hold_when_there_are_too_many_ways_to_count(self):
        same = [([50.0, 55, 60], [50.0, 55, 60])] * 6
        first_only = [([50.0, 51, 52], [90.0, 91, 92])] + [([50.0, 50, 50], [50.0, 50, 50])] * 5
        self.assertGreater(plan_check.chance(same), 0.9)
        self.assertAlmostEqual(plan_check.chance(first_only), 0.1, delta=0.01)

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
            web = Path(root) / "web.jsonl"
            web.write_text('{"tool": "web_search", "query": "f23_final pdf"}\n{"tool": "web_fetch", "url": "https://a.edu/f23_final.pdf", "found": false}\n', encoding="utf-8")
            self.assertEqual(plan_check.leaked(Path(root), [{"leaks": ["f23_final"]}], web), [])
            web.write_text('{"tool": "web_fetch", "url": "https://a.edu/F23_final.pdf", "found": true}\n', encoding="utf-8")
            self.assertEqual(plan_check.leaked(Path(root), [{"leaks": ["f23_final"]}], web), ["f23_final"])


class Served(unittest.TestCase):
    def test_the_score_follows_the_order_the_app_serves(self):
        exam = {"name": "t", "marks": 10, "minutes": 10, "parts": [{"id": "1", "marks": 5, "asks": "a"}, {"id": "2", "marks": 5, "asks": "b"}]}
        plan = [plan_marks.Step(name, name, 10, {part: "same"}, True, 1) for name, part in (("a", "1"), ("b", "2"))]
        order = [{"ref": "b", "why": "new", "minutes": 10, "sitting": 0}, {"ref": "form.b", "why": "check", "minutes": 6, "sitting": 1, "like": "b"}, {"ref": "form.x", "why": "new", "minutes": 10, "sitting": 1}]
        walk = plan_marks.as_served(order, plan, exam)
        self.assertEqual([(s.id, s.minutes, bool(s.links), s.block) for s in walk], [("b", 10, True, 0), ("form.b", 6, True, 1), ("form.x", 10, False, 1)])
        told = plan_marks.score(walk, exam, 30, plan)
        self.assertEqual((told["end"], told["best_end"], told["tasks"], told["missed"]), (50.0, 100.0, 2, ["1"]))
        self.assertEqual((told["lost"], told["unplanned"]), ({"never": 0.0, "thin": 0.0, "hours": 0.0, "order": 50.0}, []))
        self.assertGreater(told["slow_end"], plan_marks.score(walk[:1], exam, 30, plan)["slow_end"])
        short = plan_marks.score(walk[:1], exam, 10, [plan[1], plan_marks.Step("c", "c", 10, {"1": "piece"}, True, 1)])
        self.assertEqual((short["lost"], short["unplanned"]), ({"never": 40.0, "thin": 0.0, "hours": 10.0, "order": 0.0}, ["1"]))

    def test_what_reviews_add_is_never_counted_as_marks_lost_to_the_order(self):
        exam = {"name": "t", "marks": 10, "minutes": 10, "parts": [{"id": "1", "marks": 5, "asks": "a"}, {"id": "2", "marks": 5, "asks": "b"}]}
        plan = [plan_marks.Step(name, name, 10, {part: "method"}, True, 1) for name, part in (("a", "1"), ("b", "2"))]
        told = plan_marks.score([*plan, *plan], exam, 60, plan)
        self.assertGreater(told["end"], plan_marks.score(plan, exam, 60, plan)["end"])
        self.assertGreaterEqual(min(told["lost"].values()), 0)
        self.assertAlmostEqual(told["end"] + sum(told["lost"].values()), 100, delta=0.2)

    def test_a_learner_who_misses_does_so_the_same_way_every_time(self):
        first = [served.missed(f"q{n}", 0, served.MISSES) for n in range(1000)]
        self.assertEqual(first, [served.missed(f"q{n}", 0, served.MISSES) for n in range(1000)])
        self.assertAlmostEqual(sum(first) / 1000, served.MISSES, delta=0.05)
        self.assertLess(sum(served.missed(f"q{n}", 1, served.MISSES) for n in range(1000)), sum(first))
        self.assertFalse(any(served.missed(f"q{n}", 0, 0.0) for n in range(1000)))

    def test_what_was_practised_fades_unless_it_comes_back_on_another_day(self):
        exam = {"name": "e", "parts": [{"id": "1", "marks": 10, "asks": "one"}]}
        on = lambda *days: plan_marks.remembered([plan_marks.Step(f"s{n}", "s", 10, {"1": "method"}, True, day, day=day) for n, day in enumerate(days)], exam, 60, 7)
        self.assertLess(on(0), on(6))
        self.assertLess(on(0, 0), on(0, 3))
        self.assertLess(on(6), on(0, 6))
        self.assertLess(on(0, 3, 6), 100)

    def test_the_hours_are_spread_over_the_days(self):
        self.assertEqual(served.sittings(600, 6), [(n * 6 // 6, 100.0) for n in range(6)])
        self.assertAlmostEqual(sum(length for _, length in served.sittings(480, 14)), 480)
        self.assertGreaterEqual(sum(length for _, length in served.sittings(720, 2)), 720)
        self.assertLess(max(day for day, _ in served.sittings(720, 2)), 2)


class FrozenWeb(unittest.TestCase):
    def corpus(self, root: Path) -> Path:
        corpus = root / "web"
        corpus.mkdir()
        pages = [("https://ocw.example.edu/econ/final_f07.pdf", "Microeconomics, Fall 2007: Final exam", "A monopolist faces demand P = 10 - Q."), ("https://bio.example.edu/quiz.pdf", "Biology: Quiz 1", "Name the enzyme.")]
        for n, (_, _, text) in enumerate(pages):
            (corpus / f"{n}.txt").write_text(text)
        save(corpus / "pages.json", [{"url": url, "title": title, "file": f"{n}.txt"} for n, (url, title, _) in enumerate(pages)])
        return corpus

    def test_it_finds_opens_and_refuses_pages_and_keeps_a_log(self):
        with tempfile.TemporaryDirectory() as root:
            web, log = frozen_web.Web([self.corpus(Path(root))]), Path(root) / "log.jsonl"
            call = lambda name, **given: frozen_web.answer(web, {"id": 1, "method": "tools/call", "params": {"name": name, "arguments": given}}, log)["result"]["content"][0]["text"]
            self.assertTrue(call("web_search", query="microeconomics final exam monopolist").startswith("1. Microeconomics, Fall 2007"))
            self.assertIn("demand P = 10 - Q", call("web_fetch", url="http://ocw.example.edu/econ/final_f07.pdf/"))
            self.assertIn("404", call("web_fetch", url="https://ocw.example.edu/econ/final_f23.pdf"))
            self.assertEqual(call("web_search", query="zebra"), "No results.")
            self.assertEqual(plan_check.looked_up(log), {"searches": ["microeconomics final exam monopolist", "zebra"], "opened": ["http://ocw.example.edu/econ/final_f07.pdf/"], "missing": 1})

    def test_only_the_tools_of_a_helper_change(self):
        with tempfile.TemporaryDirectory() as root:
            plugin = Path(root) / "claude-plugin"
            shutil.copytree(plan_check.REPO / "claude-plugin", plugin)
            frozen_web.put_in(plugin, [Path(root)], Path(root) / "log")
            for agent in (plan_check.REPO / "claude-plugin/agents").glob("*.md"):
                before, after = agent.read_text().splitlines(), (plugin / "agents" / agent.name).read_text().splitlines()
                self.assertEqual([line for line in before if "ools:" not in line], [line for line in after if "ools:" not in line])
            self.assertIn("tools: " + ", ".join(frozen_web.NAMES), (plugin / "agents/lookup.md").read_text())
            self.assertIn("disallowedTools: " + ", ".join(frozen_web.NAMES), (plugin / "agents/planner.md").read_text())
            self.assertEqual(set(load(plugin / ".mcp.json")["mcpServers"]), {"magnesium", "web"})

    def test_no_planner_is_handed_the_test_it_is_held_against(self):
        given = {file["url"] for one in load(plan_check.PLANS / "public.json") for file in one["files"]} | {page["url"] for page in load(plan_check.PLANS / "web.json")["pages"]}
        for one in load(plan_check.PLANS / "public.json"):
            for name in one["fixture"].get("tests", []):
                marks = load(plan_check.PLANS / name)["leaks"]
                self.assertTrue(marks)
                self.assertEqual([url for url in given if any(m.lower() in url.lower() for m in marks)], [])


class Papers(unittest.TestCase):
    def test_a_paper_whose_letters_come_out_wrong_is_read_from_its_pictures(self):
        self.assertTrue(reader.garbled("Wkh prqrsrolvw kdv dq xszdug vorslqj PF fxuyh dqg idfhv ghpdqg " * 12))
        self.assertFalse(reader.garbled("The monopolist has an upward sloping curve and faces the demand of this market. " * 12))

    def test_no_test_part_is_a_guess(self):
        for path in plan_check.PLANS.glob("*.json"):
            value = load(path)
            for part in value.get("parts", []) if isinstance(value, dict) else []:
                self.assertNotRegex(part["asks"], "(?i)apparently|seems to|illegible|unreadable|cannot be read")


class Files(unittest.TestCase):
    def test_what_plans_are_held_against_is_whole(self):
        for path in plan_check.PLANS.glob("*.json"):
            value = load(path)
            if isinstance(value, dict) and "parts" in value:
                self.assertAlmostEqual(sum(p["marks"] for p in value["parts"]), value["marks"])
                self.assertEqual(len({p["id"] for p in value["parts"]}), len(value["parts"]))
            elif isinstance(value, dict) and "ideas" in value:
                known = {i["id"] for i in value["ideas"]}
                self.assertTrue(all(i["misreading"] and i["source"] and set(i["rests_on"]) <= known - {i["id"]} for i in value["ideas"]))
        for one in load(plan_check.PLANS / "public.json"):
            self.assertTrue(plan_check.aims(SimpleNamespace(name=one["fixture"]["name"], path=Path("/nowhere"), data=one["fixture"])))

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
