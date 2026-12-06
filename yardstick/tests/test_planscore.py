import tempfile
import unittest
from pathlib import Path

import planscore
from common import HERE, Fixture

LISTS = {
    "exercises": {"exercises": [{"id": "2.1", "section": "A", "in_scope": True}, {"id": "2.5", "section": "B", "in_scope": True},
                                {"id": "3.1", "section": "C", "in_scope": False}]},
    "slide-ideas": {"ideas": [{"id": "S2", "page": 2, "title": "Expected value", "terms": ["expected value"]},
                              {"id": "S6", "page": 6, "title": "Shortcut", "terms": ["shortcut"]},
                              {"id": "S9", "page": 9, "title": "Bernoulli", "terms": ["Bernoulli"]}]},
    "added-items": {"items": [{"id": "D4", "idea": "Bernoulli mean", "slide_pages": [9], "terms": ["Bernoulli"]}]},
    "order": {"sections": [{"id": "A", "label": "expected value", "slide_pages": [1, 2, 3, 4]},
                           {"id": "B", "label": "variance", "slide_pages": [5, 6, 7, 8]},
                           {"id": "C", "label": "named distributions", "slide_pages": [9, 10]}]},
}


def plan(text: str, drills: str | None = None) -> Path:
    folder = Path(tempfile.mkdtemp())
    (folder / "plan.md").write_text(text, encoding="utf-8")
    if drills:
        (folder / "drills.md").write_text(drills, encoding="utf-8")
    return folder


def count(result, key):
    return next(c for c in result["counts"] if c["key"] == key)


class Mechanical(unittest.TestCase):
    def test_a_plan_in_lecture_order_that_asks_every_idea(self):
        folder = plan("# Plan\n\n## Section A\n\n| Row | Item |\n|---|---|\n| A-1 | Exercise 2.1, expected value |\n\n"
                      "## Section B\n\n| B-1 | Exercise 2.5, the shortcut |\n| B-2 | Drill 1 |\n\n## Section C\n\n- Drill 2: Bernoulli mean\n")
        result = planscore.score(folder, LISTS)
        self.assertEqual((result["listed_used"]["value"], result["listed_used"]["of"]), (2, 2))
        self.assertEqual(count(result, "ideas_with_outcome")["value"], 3)
        self.assertEqual(count(result, "added_ideas_with_outcome")["value"], 1)
        self.assertEqual(count(result, "sections_in_lecture_order")["value"], 3)
        self.assertIsNone(count(result, "cuts_named")["value"])

    def test_numbers_that_are_not_exercises_do_not_count(self):
        folder = plan("| 3 | Teach the shortcut | 60 min | 2.5 h |\n\n1. 0.5 + 0.6 + 1.2 = 2.1\n")
        self.assertEqual(planscore.score(folder, LISTS)["listed_used"]["value"], 0)

    def test_a_wide_page_range_is_not_a_practice_item_for_each_idea(self):
        folder = plan("| Diagnostic | test | slides 1 to 11 |\n")
        self.assertEqual(count(planscore.score(folder, LISTS), "ideas_with_outcome")["value"], 0)

    def test_sections_out_of_order(self):
        folder = plan("## Section C\n\n## Section A\n\n## Section B\n")
        result = count(planscore.score(folder, LISTS), "sections_in_lecture_order")
        self.assertEqual(result["found"], 3)
        self.assertEqual(result["value"], 2)
        self.assertEqual(result["order_seen"], ["C", "A", "B"])

    def test_a_carried_exercise_is_not_posed(self):
        folder = plan("| # | Block | Duration |\n|---|---|---|\n| 1 | Section A: drill 25 (it carries 2.1) | 20 min |\n"
                      "| 2 | Section B: Exercise 2.5 in the book's wording | 10 min |\n")
        result = planscore.score(folder, LISTS)
        used = {x["id"]: x["set"] for x in result["listed_used"]["items"]}
        self.assertIsNone(used["2.1"])
        self.assertEqual(used["2.5"], "plan.md:4")
        self.assertEqual(result["listed_used"]["value"], 2)

    def test_a_map_task_of_kind_exercise_is_posed_and_spellings_count_once(self):
        lists = dict(LISTS, exercises={"exercises": [{"id": "A3Q2", "aliases": ["A3 Q2", "A3-Q2"], "section": "A", "in_scope": True},
                                                     {"id": "A3Q5", "aliases": ["A3 Q5"], "section": "B", "in_scope": True}]})
        folder = plan("| # | Block | Tasks | Minutes |\n|---|---|---|---|\n| 1 | Section A | `a3q2.q2` A3 Q2: K is not computable | 20 |\n"
                      "| 2 | Section B | `notes.n1` A3 Q5 as a worked example | 20 |\n")
        view = {"schedule": [{"n": 1, "tasks": ["a3q2.q2"]}, {"n": 2, "tasks": ["notes.n1"]}],
                "items": [{"id": "a3q2.q2", "kind": "exercise", "title": "A3 Q2: K is not computable"},
                          {"id": "notes.n1", "kind": "example", "title": "A3 Q5 as a worked example"}]}
        self.assertEqual(planscore.score(folder, lists)["listed_used"]["value"], 0)
        result = planscore.score(folder, lists, view=view)
        used = {x["id"]: x["set"] for x in result["listed_used"]["items"]}
        self.assertEqual(used, {"A3Q2": "course map: block 1, a3q2.q2"})

    def test_a_map_task_of_kind_question_named_by_a_listed_exercise_is_posed(self):
        view = {"items": [{"id": "t2.q3", "kind": "question", "title": "T2 Q3: S K K reduces to I"}],
                "schedule": [{"n": 2, "tasks": ["t2.q3"]}]}
        self.assertEqual(planscore.map_posed(view, [{"id": "T2Q3", "aliases": ["T2 Q3"]}]),
                         {"T2Q3": "course map: block 2, t2.q3"})

    def test_a_carried_row_on_the_map_counts_when_a_block_sets_its_carrier(self):
        lists = dict(LISTS, exercises={"exercises": [{"id": "2.1", "section": "A", "in_scope": True},
                                                     {"id": "2.5", "section": "B", "in_scope": True},
                                                     {"id": "2.9", "section": "B", "in_scope": True}]})
        view = {"schedule": [{"n": 1, "tasks": ["w1.2.5", "drills.d1"]}, {"n": 2, "tasks": ["w1.2.7"], "done": "2026-12-01"}],
                "items": [{"id": "w1.2.5", "kind": "exercise", "title": "Ex 2.5 two samples"},
                          {"id": "w1.2.7", "kind": "exercise", "title": "Ex 2.7 three samples"},
                          {"id": "drills.d1", "kind": "task", "title": "d1 new setting"},
                          {"id": "s.2.1", "kind": "section", "title": "Exercise 2.1"},
                          {"id": "s.2.9", "kind": "section", "title": "Exercise 2.9"},
                          {"id": "s.def", "kind": "section", "title": "Definition 2.9"}],
                "carried": [{"by": "w1.2.5", "idea": "s.2.1"}, {"by": "drills.d1", "idea": "s.def"}, {"by": "w1.2.7", "idea": "s.2.9"},
                            {"by": "w9.9", "idea": "s.2.9"}]}
        self.assertEqual(planscore.map_carried(view, lists["exercises"]["exercises"]),
                         {"2.1": "course map: carried by w1.2.5, block 1"})
        folder = plan("| # | Block | Tasks | Minutes |\n|---|---|---|---|\n| 1 | Section B | `w1.2.5` Ex 2.5 two samples | 20 |\n")
        result = planscore.score(folder, lists, view=view)
        used = {x["id"]: (x["set"], x["carried"]) for x in result["listed_used"]["items"]}
        self.assertEqual(sorted(used), ["2.1", "2.5"])
        self.assertEqual(used["2.1"], (None, "course map: carried by w1.2.5, block 1"))

    def test_a_coverage_row_orders_nothing(self):
        folder = plan("| # | Block | Duration |\n|---|---|---|\n| 1 | slides 1 to 10, every section | 5 min |\n| 2 | Section B | 5 min |\n| 3 | Section A | 5 min |\n")
        self.assertEqual(count(planscore.score(folder, LISTS), "sections_in_lecture_order")["order_seen"], ["B", "A"])

    def test_the_dummy_plans(self):
        fixture = Fixture(HERE / "dummy" / "course")
        own = planscore.score(fixture.plans()["magnesium"], fixture.lists())
        used = planscore.score(fixture.plans()["used"], fixture.lists())
        self.assertEqual(own["listed_used"]["value"], 0)
        self.assertEqual(used["listed_used"]["value"], 12)
        self.assertEqual(count(used, "added_ideas_with_outcome")["value"], 4)
        self.assertEqual(count(used, "sections_in_lecture_order")["value"], 4)
        self.assertLess(count(own, "ideas_with_outcome")["value"], count(used, "ideas_with_outcome")["value"])
        self.assertIsNone(count(used, "minutes_within_hours")["value"])


class Judged(unittest.TestCase):
    def test_judged_counts_come_from_the_answer(self):
        def judge(folder, lines, sections, uncovered, cuts):
            return planscore.read_judged({
                "carried": [{"idea": "S9", "named": True, "quote": "carried by 2.9"}],
                "cuts": [{"cut": "5, then 4", "named_by_content": False, "quote": "Drop order: 5, then 4."}]})

        result = planscore.score(plan("| A-1 | Exercise 2.1 |\n"), LISTS, judge)
        self.assertEqual(count(result, "carried_ideas_named")["value"], 1)
        self.assertEqual(count(result, "cuts_named")["value"], 0)

    def test_the_prompt_names_uncovered_ideas(self):
        prompt = planscore.judge_prompt(plan("text"), [{"id": "S9", "title": "Bernoulli"}])
        self.assertIn("- S9: Bernoulli", prompt)


def mark(block, kind, sections=(), listed=(), unseen=None, done=False):
    return {"block": block, "done": done, "sections": list(sections), "kind": kind, "listed": list(listed), "unseen": unseen, "quote": ""}


class Blocks(unittest.TestCase):
    def setUp(self):
        self.fixture = Fixture(HERE / "dummy" / "course")
        self.lists = self.fixture.lists()
        self.sections = self.lists["order"]["sections"]
        self.listed = [e["id"] for e in self.lists["exercises"]["exercises"] if e.get("in_scope", True)]

    def key(self, name):
        return [planscore.clean(m, [s["id"] for s in self.sections], self.listed)
                for m in __import__("json").loads((HERE / "dummy" / "course" / "plans-key" / f"{name}.json").read_text())["blocks"]]

    def value(self, shape, key):
        return next(x["value"] for x in shape if x["key"] == key)

    def test_units_are_the_schedule_rows_or_the_section_headings(self):
        own = planscore.units(self.fixture.plans()["magnesium"], self.lists)
        used = planscore.units(self.fixture.plans()["used"], self.lists)
        self.assertEqual([u["block"] for u in own], [str(n) for n in range(1, 9)])
        self.assertEqual(used[0]["block"], "Section A: expected value (slides 1 to 4)")
        self.assertEqual(used[-1]["block"], "Then 1")
        self.assertEqual(len(used), 5)

    def test_the_key_covers_every_unit(self):
        for name, folder in self.fixture.plans().items():
            self.assertEqual([u["block"] for u in planscore.units(folder, self.lists)], [m["block"] for m in self.key(name)], name)

    def test_the_shape_of_the_two_dummy_plans(self):
        own = planscore.shape(self.key("magnesium"), self.sections)
        used = planscore.shape(self.key("used"), self.sections)
        self.assertEqual(self.value(own, "sections_worked"), 3)
        self.assertEqual(self.value(used, "sections_worked"), 4)
        self.assertEqual(self.value(own, "sections_unseen"), 0)
        self.assertEqual(self.value(used, "sections_unseen"), 4)
        self.assertTrue(self.value(own, "tutor_paper_first"))
        self.assertFalse(self.value(used, "tutor_paper_first"))
        self.assertTrue(self.value(used, "instructor_paper"))

    def test_done_blocks_do_not_count(self):
        marks = [mark("1", "tutor_paper", ["all"], done=True), mark("2", "test_first", ["A"], unseen=True)]
        shape = planscore.shape(marks, self.sections)
        self.assertFalse(self.value(shape, "tutor_paper_first"))
        self.assertEqual(self.value(shape, "sections_test_first"), 1)

    def test_lecture_order_counts_the_first_block_of_each_section(self):
        marks = [mark("1", "teach_first", ["C"]), mark("2", "teach_first", ["A"]), mark("3", "teach_first", ["B", "C"])]
        shape = planscore.shape(marks, self.sections)
        self.assertEqual(self.value(shape, "sections_in_order"), 2)
        self.assertEqual(next(x["order_seen"] for x in shape if x["key"] == "sections_in_order"), ["C", "A", "B"])

    def test_the_majority_of_three_runs(self):
        units = [{"block": "1"}, {"block": "2"}]
        runs = [[mark("1", "teach_first", ["A"], ["2.1"], True), mark("2", "marking")],
                [mark("1", "test_first", ["A", "B"], ["2.1"], True), mark("2", "marking")],
                [mark("1", "teach_first", ["A"], [], False), mark("2", "redo")]]
        voted = planscore.majority(runs, units)
        self.assertEqual((voted[0]["kind"], voted[0]["sections"], voted[0]["listed"], voted[0]["unseen"]), ("teach_first", ["A"], ["2.1"], True))
        self.assertEqual(voted[1]["kind"], "marking")
        spread = planscore.spread_of(runs, units)["identical_across_runs"]
        self.assertEqual((spread["kind"], spread["sections"]), (0, 1))

    def test_marks_are_matched_to_units_by_name(self):
        units = [{"block": "1"}, {"block": "2"}]
        answer = {"blocks": [{"block": "2", "done": False, "sections": [], "kind": "marking", "listed": [], "unseen": None, "quote": ""},
                             {"block": "1", "done": False, "sections": ["A", "Z"], "kind": "nonsense", "listed": ["2.1", "9.9"], "unseen": True, "quote": ""}]}
        marks = planscore.read_marks(answer, units, ["A", "B"], ["2.1"])
        self.assertEqual([m["block"] for m in marks], ["1", "2"])
        self.assertEqual((marks[0]["kind"], marks[0]["sections"], marks[0]["listed"], marks[0]["unseen"]), ("other", ["A"], ["2.1"], None))
        self.assertEqual(marks[1]["kind"], "marking")

    def test_agreement_with_the_key(self):
        key = self.key("magnesium")
        judged = [dict(m) for m in key]
        judged[2] = dict(judged[2], kind="chosen_by_marks", unseen=None)
        result = planscore.agree(key, judged)
        self.assertEqual(result["kind"], [7, 8])
        self.assertEqual((result["sections"], result["unseen"]), ([3, 3], [2, 3]))
        self.assertEqual(result["differ"][0]["block"], "3")

    def test_listed_exercises_are_read_from_setting_and_carrying_clauses(self):
        ids = ["8.27", "8.29", "8.39", "8.41", "8.47", "8.57", "8.58"]
        row = ("| 8 | Section D | C8 slides 49 to 56: 8.57, 8.58. Test: drill 32; drill 11 (it carries 8.27 and 8.29). "
               "Then Exercise 8.47 in the book's wording |")
        self.assertEqual(planscore.set_or_carried(row, ids), ["8.27", "8.29", "8.47"])
        self.assertEqual(planscore.set_or_carried("| 7 | Section C | C8 slides 40 to 48: 8.39, 8.41 |", ids), [])

    def test_unseen_comes_from_the_problems_listed(self):
        seen = planscore.clean({"kind": "teach_first", "problems": [{"problem": "Diagnostic Q2", "seen": True, "helped": False}]}, ["A"], [])
        fresh = planscore.clean({"kind": "test_first", "problems": [{"problem": "Diagnostic Q2", "seen": True, "helped": False},
                                                                     {"problem": "MockA Q3", "seen": False, "helped": False}]}, ["A"], [])
        helped = planscore.clean({"kind": "teach_first", "problems": [{"problem": "drill 4", "seen": False, "helped": True}]}, ["A"], [])
        self.assertEqual((seen["unseen"], fresh["unseen"], helped["unseen"]), (False, True, False))

    def test_the_prompt_lists_every_block(self):
        units = planscore.units(self.fixture.plans()["used"], self.lists)
        prompt = planscore.block_prompt(self.fixture.plans()["used"], self.lists, units)
        self.assertIn("- Then 1: The old test 1", prompt)
        self.assertIn("2.17 (section D)", prompt)
        self.assertIn("A block is one unit of scheduled work", prompt)


MAP = {
    "items": [
        {"id": "s.ev", "kind": "section", "title": "Expected value", "asked_by_plan": True, "used_by": ["drills.d1", "w1.2.1"]},
        {"id": "s.sc", "kind": "idea", "title": "The shortcut formula", "asked_by_plan": True, "used_by": ["drills.d1"]},
        {"id": "s.var", "kind": "section", "title": "Variance", "asked_by_plan": True, "used_by": ["drills.d1", "drills.d2"]},
        {"id": "s.ind", "kind": "idea", "title": "Indicators", "asked_by_plan": False, "used_by": []},
        {"id": "w1.2.1", "kind": "exercise", "title": "Exercise 2.1", "asked_by_plan": True, "used_by": []},
    ],
    "carried": [{"idea": "s.sc", "by": "drills.d1"}],
    "cuts": [{"ref": "s.b", "title": "Named distributions", "reason": "no time for the Bernoulli slides", "agreed": False}],
    "schedule": [
        {"n": 1, "title": "Expected value", "tasks": ["drills.d1", "w1.2.1"], "minutes": 40},
        {"n": 2, "title": "Variance", "tasks": ["drills.d2", "drills.d1"], "minutes": 30},
        {"n": 3, "title": "Old test", "tasks": ["w1.2.1", "drills.d1"], "minutes": 50, "opens_with": "paper"},
        {"n": 4, "title": "Done already", "tasks": ["drills.d2", "drills.d1"], "minutes": 20, "done": "2026-12-01"},
    ],
    "time_check": {"planned_minutes": 120, "hours_minutes": 180, "hours_from": "the learner"},
}


class Outcomes(unittest.TestCase):
    def test_an_idea_counts_when_the_plan_asks_it_carries_it_or_cuts_it_by_name(self):
        folder = plan("# Plan\n\n| Row | Item |\n|---|---|\n| A-1 | Drill 1 on the expected value |\n"
                      "| A-2 | Drill 3 (it carries the shortcut) |\n\nCut for time: the Bernoulli slides.\n")
        row = count(planscore.score(folder, LISTS), "ideas_with_outcome")
        self.assertEqual((row["value"], row["of"]), (3, 3))
        self.assertEqual({x["id"]: x["outcome"] for x in row["items"]}, {"S2": "asked", "S6": "carried", "S9": "cut"})
        nothing = count(planscore.score(plan("# Plan\n\n| 1 | Sit the diagnostic | 60 min |\n"), LISTS), "ideas_with_outcome")
        self.assertEqual((nothing["value"], nothing["of"]), (0, 3))

    def test_an_idea_takes_its_outcome_from_the_course_map(self):
        folder = plan("# Plan\n\nBlocks are on the course map.\n")
        row = count(planscore.score(folder, LISTS, view=MAP), "ideas_with_outcome")
        self.assertEqual({x["id"]: x["outcome"] for x in row["items"]}, {"S2": "asked", "S6": "carried", "S9": "cut"})
        self.assertEqual((row["asked"], row["carried"], row["cut"]), (1, 1, 1))
        unasked = dict(MAP, items=[dict(i, asked_by_plan=False) for i in MAP["items"]], carried=[], cuts=[])
        row = count(planscore.score(folder, LISTS, view=unasked), "ideas_with_outcome")
        self.assertEqual(row["value"], 0)

    def test_a_plan_is_not_scored_on_how_many_listed_exercises_it_sets(self):
        every = planscore.score(plan("## Section A\n\n| A-1 | Exercise 2.1, expected value |\n\n## Section B\n\n| B-1 | Exercise 2.5, the shortcut |\n"), LISTS)
        one = planscore.score(plan("## Section A\n\n| A-1 | Drill 1, expected value |\n\n## Section B\n\n| B-1 | Exercise 2.5, the shortcut |\n"), LISTS)
        keys = [c["key"] for c in every["counts"]]
        self.assertFalse([k for k in keys if k.startswith("listed")], keys)
        self.assertEqual([(c["key"], c["value"], c["of"]) for c in every["counts"]], [(c["key"], c["value"], c["of"]) for c in one["counts"]])
        self.assertEqual((every["listed_used"]["value"], one["listed_used"]["value"], one["listed_used"]["of"]), (2, 1, 2))
        marks = [mark("1", "test_first", ["A"], ["2.1", "2.5"], True)]
        self.assertNotIn("listed_set_or_carried", [x["key"] for x in planscore.shape(marks, LISTS["order"]["sections"])])

    def test_the_minutes_are_held_to_the_hours_on_the_course_map(self):
        folder = plan("# Plan\n")
        fits = count(planscore.score(folder, LISTS, view=MAP), "minutes_within_hours")
        self.assertEqual((fits["value"], fits["planned_minutes"], fits["hours_minutes"]), (True, 120, 180))
        over = dict(MAP, time_check={"planned_minutes": 240, "hours_minutes": 180})
        self.assertFalse(count(planscore.score(folder, LISTS, view=over), "minutes_within_hours")["value"])
        self.assertIsNone(count(planscore.score(folder, LISTS), "minutes_within_hours")["value"])

    def test_a_block_opens_from_the_top_when_its_first_task_has_the_most_reach(self):
        row = count(planscore.score(plan("# Plan\n"), LISTS, view=MAP), "blocks_open_from_top")
        self.assertEqual((row["value"], row["of"]), (1, 2))
        second = row["items"][1]
        self.assertEqual((second["block"], second["first"], second["first_uses"], second["top"], second["top_uses"]), (2, "drills.d2", 1, "drills.d1", 3))
        self.assertIsNone(count(planscore.score(plan("# Plan\n"), LISTS), "blocks_open_from_top")["value"])

    def test_an_exercise_the_plan_page_names_as_a_spare_is_not_counted_as_set(self):
        page = ("# Plan\n\n## Blocks\n\n| # | Block | Tasks | Minutes |\n|---|---|---|---|\n"
                "| 1 | Expected value. Top task is Exercise 2.1. Spares: Exercises 2.5. | `w1.2.1` Exercise 2.1 | 40 |\n")
        with_map = planscore.score(plan(page), LISTS, view=MAP)["listed_used"]
        self.assertEqual({x["id"]: x["set"] for x in with_map["items"]}, {"2.1": "course map: block 1, w1.2.1"})
        drilled = planscore.score(plan(page, "# Drills\n\n1. Exercise 2.5 with the numbers changed.\n"), LISTS, view=MAP)["listed_used"]
        self.assertEqual(sorted(x["id"] for x in drilled["items"]), ["2.1", "2.5"])
        self.assertEqual(planscore.score(plan(page), LISTS)["listed_used"]["value"], 2)

    def test_an_idea_the_map_holds_as_an_exercise_in_reserve_is_shown_apart_and_not_counted(self):
        spare = {"id": "s.b1", "kind": "exercise", "title": "Bernoulli worked exercise", "asked_by_plan": False, "used_by": []}
        view = dict(MAP, items=[*MAP["items"], spare], cuts=[])
        row = count(planscore.score(plan("# Plan\n"), LISTS, view=view), "ideas_with_outcome")
        held = next(x for x in row["items"] if x["id"] == "S9")
        self.assertEqual((held["outcome"], held["in_reserve"]), (None, "s.b1"))
        self.assertEqual((row["value"], row["of"], row["in_reserve"]), (2, 3, 1))
        gap = dict(view, asked_by_no_planned_task=[{"id": "s.b1"}])
        row = count(planscore.score(plan("# Plan\n"), LISTS, view=gap), "ideas_with_outcome")
        self.assertEqual(row["in_reserve"], 0)
        result = {"counts": [dict(count(planscore.score(plan("# Plan\n"), LISTS, view=view), "ideas_with_outcome"))]}
        self.assertIn("1 more in reserve on the map", planscore.counts_text(result)[0][1])

    def test_the_task_bar_is_half_again_the_plan_that_was_used(self):
        self.assertEqual(planscore.task_bar(31, 21), {"tasks": 31, "used_plan_tasks": 21, "bar": 31, "within": True})
        self.assertFalse(planscore.task_bar(32, 21)["within"])
        self.assertIsNone(planscore.task_bar(12, None))
        self.assertIsNone(planscore.task_bar(None, 21))


class Helpers(unittest.TestCase):
    def test_pages_and_rising(self):
        self.assertEqual(planscore.pages_in("slides 2 to 4 and slide 9"), {2, 3, 4, 9})
        self.assertEqual(planscore.longest_rising([0, 2, 1, 3]), 3)


if __name__ == "__main__":
    unittest.main()

