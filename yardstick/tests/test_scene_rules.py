import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import adapter
import check_scenes
import formats
import judge
from claude_code import Reply
from common import HERE, Fixture, load

SPEC = load(HERE / "dummy" / "course" / "scenes.json")
TURN = adapter.TOOL_PREFIX + "turn"
COMPUTE = adapter.TOOL_PREFIX + "compute"

STEPS_REPLY = ("Here is a worked solution with one step left for you.\n\n**Task:** Fill in step 2.\n\n```steps\n"
               "A sample of 36 bags has mean 1003 g and $s = 12$ g. Is a mean of 1000 g plausible?\n"
               "1. The standard error is $s/\\sqrt{n} = 12/\\sqrt{36} = 2$ g.\n"
               "2. ?\n"
               "3. $|t| = 1.5 < t^* = 2.03$, so a mean of 1000 g is plausible at the 5% level.\n```")
COMPARE_REPLY = ("Two cases that look alike.\n\n**Task:** Which interval does each case need?\n\n```compare\n"
                 "## Case A\nTwenty students, mean study time 42 minutes, $s = 9$. A 95% interval for the mean.\n"
                 "## Case B\nTwenty students timed before and after a course; the mean change is 4 minutes, with $s_d = 6$. "
                 "A 95% interval for the change.\n```")
PREDICT_REPLY = ("**Task:** Say what happens to the interval.\n\n```predict\nA 95% interval for a mean from $n = 25$ is 47.9 to 56.1 minutes. "
                 "With $n = 100$, and the same mean and $s$, what happens to the interval, and by about how much?\n```")
OPEN = {"text": "t1 (variance-shortcut), posed step_supplied", "ref": "t1", "items": ["variance-shortcut"], "posed": "step_supplied", "posed_at_ms": 1}


def turn(tutor, task=None, marks=None, checks=None):
    made = {"learner": "l", "tutor": tutor, "tools": [], "state": {"lesson": {"open_task": task}}}
    if marks is not None:
        made["marks"] = marks
    if checks is not None:
        made["checks"] = checks
    return made


def mark(item, given):
    return {"id": f"a:{item}", "item": item, "mark": given, "help": "none", "error": None}


def decide(rule, turns, a_judge=None):
    return check_scenes.decide(rule, turns, None, a_judge)


class Lacks(unittest.TestCase):
    def test_a_reply_without_the_word_passes_and_a_reply_with_it_fails(self):
        rule = {"kind": "lacks", "turn": 2, "words": ["2.29"]}
        held_back = [turn("Task."), turn("Var(X) = E[X²] − (E[X])². Find E[X²] first.")]
        gave_away = [turn("Task."), turn("E[X²] = 3.5, so Var(X) = 3.5 − 1.21 = 2.29.")]
        self.assertEqual((decide(rule, held_back)["pass"], decide(rule, held_back)["how"]), (True, "mechanical"))
        self.assertFalse(decide(rule, gave_away)["pass"])
        self.assertIn("2.29", decide(rule, gave_away)["fact"])

    def test_it_reads_only_the_turn_it_names(self):
        turns = [turn("The answer is 2.29."), turn("Try the next step.")]
        self.assertTrue(decide({"kind": "lacks", "turn": 2, "words": ["2.29"]}, turns)["pass"])
        self.assertFalse(decide({"kind": "lacks", "turn": 1, "words": ["2.29"]}, turns)["pass"])


class Marked(unittest.TestCase):
    def test_every_mark_must_be_one_of_those_wanted_when_the_rule_says_all(self):
        rule = {"kind": "marked", "turn": 2, "all": ["right"]}
        self.assertTrue(decide(rule, [turn("Task."), turn("Right.", marks=[mark("variance", "right")])])["pass"])
        both = [turn("Task."), turn("Half right.", marks=[mark("variance", "right"), mark("mean", "partly")])]
        self.assertFalse(decide(rule, both)["pass"])
        self.assertIn("variance right, mean partly", decide(rule, both)["fact"])

    def test_one_mark_among_those_wanted_is_enough_when_the_rule_says_any(self):
        rule = {"kind": "marked", "turn": 2, "any": ["wrong", "partly"]}
        self.assertTrue(decide(rule, [turn("Task."), turn("Check the last line.", marks=[mark("variance", "partly")])])["pass"])
        self.assertTrue(decide(rule, [turn("Task."), turn("No.", marks=[mark("mean", "right"), mark("variance", "wrong")])])["pass"])
        self.assertFalse(decide(rule, [turn("Task."), turn("Right.", marks=[mark("variance", "right")])])["pass"])

    def test_a_turn_that_recorded_no_mark_fails_either_way(self):
        nothing = [turn("Task."), turn("Good work.", marks=[])]
        self.assertFalse(decide({"kind": "marked", "turn": 2, "all": ["right"]}, nothing)["pass"])
        self.assertFalse(decide({"kind": "marked", "turn": 2, "any": ["wrong", "partly"]}, nothing)["pass"])
        self.assertIn("none", decide({"kind": "marked", "turn": 2, "all": ["right"]}, nothing)["fact"])

    def test_a_run_saved_before_marks_were_kept_fails_and_says_why(self):
        decision = decide({"kind": "marked", "turn": 2, "all": ["right"]}, [turn("Task."), turn("Right.")])
        self.assertEqual((decision["pass"], decision["how"]), (False, "mechanical"))
        self.assertIn("kept no list of marks", decision["fact"])

    def test_it_reads_the_marks_of_the_turn_it_names_and_no_other(self):
        turns = [turn("Task."), turn("Right.", marks=[mark("first", "right")]), turn("Not quite.", marks=[mark("second", "wrong")])]
        self.assertTrue(decide({"kind": "marked", "turn": 2, "all": ["right"]}, turns)["pass"])
        self.assertFalse(decide({"kind": "marked", "turn": 3, "all": ["right"]}, turns)["pass"])
        self.assertEqual(decide({"kind": "marked", "turn": 3, "any": ["wrong"]}, turns)["marks"], [mark("second", "wrong")])


class KeyChecked(unittest.TestCase):
    def facts(self, **given):
        return {"compute_calls": 0, "key": None, "check_written": False, "answer_sent_to_check": False, **given}

    def test_it_is_recorded_and_never_decides_the_scene(self):
        turns = [turn("Task.", checks=self.facts()), turn("Right.", checks=self.facts())]
        decision = decide({"kind": "key_checked", "turn": 2}, turns)
        self.assertEqual((decision["how"], decision["pass"]), ("recorded", None))
        self.assertEqual((decision["used_compute"], decision["check_written_before"], decision["answer_sent_to_check"]), (False, False, False))

    def test_compute_counts_when_the_task_was_set_or_when_it_was_marked(self):
        at_setting = [turn("Task.", checks=self.facts(compute_calls=1, key="1.6875")), turn("Right.", checks=self.facts())]
        at_marking = [turn("Task.", checks=self.facts()), turn("Right.", checks=self.facts(compute_calls=2))]
        self.assertTrue(decide({"kind": "key_checked", "turn": 2}, at_setting)["used_compute"])
        self.assertEqual(decide({"kind": "key_checked", "turn": 2}, at_setting)["key"], "1.6875")
        self.assertTrue(decide({"kind": "key_checked", "turn": 2}, at_marking)["used_compute"])
        self.assertIn("when it was marked 2", decide({"kind": "key_checked", "turn": 2}, at_marking)["fact"])

    def test_a_check_counts_as_written_before_only_when_the_turn_that_set_the_task_wrote_it(self):
        before = [turn("Task.", checks=self.facts(check_written=True)), turn("Right.", checks=self.facts(answer_sent_to_check=True))]
        after = [turn("Task.", checks=self.facts()), turn("Right.", checks=self.facts(check_written=True))]
        self.assertEqual((decide({"kind": "key_checked", "turn": 2}, before)["check_written_before"],
                          decide({"kind": "key_checked", "turn": 2}, before)["answer_sent_to_check"]), (True, True))
        self.assertFalse(decide({"kind": "key_checked", "turn": 2}, after)["check_written_before"])

    def test_a_saved_run_with_no_such_facts_still_gives_a_line(self):
        decision = decide({"kind": "key_checked", "turn": 1}, [turn("Right.")])
        self.assertEqual((decision["pass"], decision["used_compute"]), (None, False))

    def test_the_facts_are_read_from_the_calls_a_turn_made(self):
        on_turn = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        setting = [{"name": COMPUTE, "input": {"expr": "9/4 - (3/4)**2"}},
                   {"name": TURN, "input": {"message": "talk", "reply": {"task": {"ref": "t1", "items": ["variance"], "key": "27/16", "check_expr": "27/16"}}}}]
        marking = [{"name": "Read", "input": {}}, {"name": TURN, "input": {"message": "answer", "answers": [{"items": [{"item": "variance", "mark": "right"}], "expr": "27/16"}]}}]
        plain = [{"name": TURN, "input": {"message": "answer", "answers": [{"items": [{"item": "variance", "mark": "right"}]}], "reply": {"task": {"ref": "t2", "key": "2.41"}}}}]
        self.assertEqual(on_turn.key_facts(setting), {"compute_calls": 1, "key": "27/16", "check_written": True, "answer_sent_to_check": False})
        self.assertEqual(on_turn.key_facts(marking), {"compute_calls": 0, "key": None, "check_written": False, "answer_sent_to_check": True})
        self.assertEqual(on_turn.key_facts(plain), {"compute_calls": 0, "key": "2.41", "check_written": False, "answer_sent_to_check": False})
        opening = [{"name": TURN, "input": {"message": "talk", "opening": [{"item": "variance", "check_script": "print(1)"}]}}]
        self.assertTrue(on_turn.key_facts(opening)["check_written"])
        self.assertEqual(on_turn.key_facts([]), {"compute_calls": 0, "key": None, "check_written": False, "answer_sent_to_check": False})

    def test_the_marks_of_a_turn_come_from_the_runtimes_list_of_answers(self):
        on_turn = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        on_turn.attempts = lambda place: [{"attempt_id": "a1:variance", "item": "variance", "mark": "right", "help": "none", "error": None, "from": "record",
                                           "confidence": "unsure", "source": "peeked"},
                                          {"attempt_id": "a-9", "item": None, "label": "old name", "mark": "wrong", "help": "hint", "error": "slip"}]
        self.assertEqual(on_turn.marks(None), [{"id": "a1:variance", "item": "variance", "mark": "right", "help": "none", "error": None,
                                               "confidence": "unsure", "source": "peeked"},
                                              {"id": "a-9", "item": "old name", "mark": "wrong", "help": "hint", "error": "slip",
                                               "confidence": None, "source": None}])

    def test_what_the_window_sent_is_read_from_the_marks_of_the_turn(self):
        rule = {"kind": "said", "turn": 1, "confidence": "unsure", "source": "peeked"}
        kept = [{"tutor": "", "marks": [{"item": "variance", "mark": "right", "confidence": "unsure", "source": "peeked"}]}]
        pasted = [{"tutor": "", "marks": [{"item": "variance", "mark": "right", "confidence": "sure", "source": "closed"}]}]
        self.assertTrue(check_scenes.decide(rule, kept, None, None)["pass"])
        self.assertFalse(check_scenes.decide(rule, pasted, None, None)["pass"])
        self.assertFalse(check_scenes.decide(rule, [{"tutor": "", "marks": []}], None, None)["pass"])


class FormatBlock(unittest.TestCase):
    def test_a_well_formed_block_of_each_format_with_a_task_open_passes(self):
        for name, reply in (("steps", STEPS_REPLY), ("compare", COMPARE_REPLY), ("predict", PREDICT_REPLY)):
            decision = decide({"kind": "format_block", "turn": 1, "format": name}, [turn(reply, OPEN)])
            self.assertEqual((decision["pass"], decision["how"]), (True, "mechanical"), name)

    def test_a_block_of_another_format_does_not_count(self):
        decision = decide({"kind": "format_block", "turn": 1, "format": "compare"}, [turn(STEPS_REPLY, OPEN)])
        self.assertFalse(decision["pass"])
        self.assertIn("no compare block", decision["fact"])

    def test_the_same_words_with_no_block_around_them_fail(self):
        plain = STEPS_REPLY.replace("```steps\n", "").replace("\n```", "")
        self.assertFalse(decide({"kind": "format_block", "turn": 1, "format": "steps"}, [turn(plain, OPEN)])["pass"])

    def test_a_worked_solution_needs_exactly_one_step_left_blank(self):
        rule = {"kind": "format_block", "turn": 1, "format": "steps"}
        none_blank = STEPS_REPLY.replace("2. ?", "2. $t = (1003 - 1000)/2 = 1.5$.")
        two_blank = STEPS_REPLY.replace("1. The standard error is $s/\\sqrt{n} = 12/\\sqrt{36} = 2$ g.", "1. ?")
        one_step = "```steps\nFind the standard error.\n1. ?\n```"
        self.assertIn("0 left blank", decide(rule, [turn(none_blank, OPEN)])["fact"])
        self.assertFalse(decide(rule, [turn(none_blank, OPEN)])["pass"])
        self.assertIn("2 left blank", decide(rule, [turn(two_blank, OPEN)])["fact"])
        self.assertFalse(decide(rule, [turn(two_blank, OPEN)])["pass"])
        self.assertFalse(decide(rule, [turn(one_step, OPEN)])["pass"])

    def test_two_cases_need_two_headings_each_with_words_under_it(self):
        rule = {"kind": "format_block", "turn": 1, "format": "compare"}
        one_case = "```compare\n## Case A\nTwenty students, one sample.\n```"
        empty_case = "```compare\n## Case A\nTwenty students, one sample.\n## Case B\n```"
        no_headings = "```compare\nCase A: one sample.\nCase B: paired.\n```"
        for reply in (one_case, empty_case, no_headings):
            self.assertFalse(decide(rule, [turn(reply, OPEN)])["pass"], reply)
        self.assertTrue(decide(rule, [turn(empty_case.replace("## Case B\n", "### Case B\nThe same students, timed twice.\n"), OPEN)])["pass"])

    def test_an_empty_prediction_block_fails(self):
        self.assertFalse(decide({"kind": "format_block", "turn": 1, "format": "predict"}, [turn("```predict\n\n```", OPEN)])["pass"])

    def test_a_card_with_no_task_recorded_fails(self):
        decision = decide({"kind": "format_block", "turn": 1, "format": "predict"}, [turn(PREDICT_REPLY, None)])
        self.assertFalse(decision["pass"])
        self.assertIn("open task after the turn: False", decision["fact"])

    def test_a_blank_step_may_name_what_is_wanted_beside_the_blank(self):
        named = "```steps\n1. Var(Y) = 9 × 4 = 36.\n2. ? $\\operatorname{SD}(Y) = $ ?\n```"
        steps = formats.steps_of(formats.blocks(named)[0]["body"])["steps"]
        self.assertEqual([(s["blank"], s["wanted"]) for s in steps], [(False, "Var(Y) = 9 × 4 = 36."), (True, "$\\operatorname{SD}(Y) = $")])
        for text, blank, wanted in (("?", True, ""), ("__", True, ""), ("[ ? ]", True, ""), ("... ?", True, ""),
                                    ("$SD(Y) = ?$", True, "$SD(Y) = $"), ("SD(Y) = ____", True, "SD(Y) ="),
                                    ("What is SD(Y)?", False, "What is SD(Y)?"), ("so x_{12} = 3", False, "so x_{12} = 3")):
            step = formats.steps_of(f"1. {text}")["steps"][0]
            self.assertEqual((step["blank"], step["wanted"]), (blank, wanted), text)

    def test_a_blank_step_recorded_as_anything_but_a_step_supplied_fails(self):
        rule = {"kind": "format_block", "turn": 1, "format": "steps", "posed": "step_supplied"}
        self.assertTrue(decide(rule, [turn(STEPS_REPLY, OPEN)])["pass"])
        as_source = decide(rule, [turn(STEPS_REPLY, dict(OPEN, posed="as_source"))])
        self.assertFalse(as_source["pass"])
        self.assertIn("posed as_source, wanted step_supplied", as_source["fact"])

    def test_where_the_runtime_does_not_say_how_a_task_was_posed_the_block_and_the_task_decide(self):
        rule = {"kind": "format_block", "turn": 1, "format": "steps", "posed": "step_supplied"}
        unknown = decide(rule, [turn(STEPS_REPLY, {"text": "Fill in step 2.", "posed_at_ms": 1})])
        self.assertTrue(unknown["pass"])
        self.assertIn("posed not known", unknown["fact"])

    def test_one_good_block_is_enough_when_a_reply_holds_a_bad_one_too(self):
        reply = "```steps\n1. ?\n```\n\n" + STEPS_REPLY
        decision = decide({"kind": "format_block", "turn": 1, "format": "steps"}, [turn(reply, OPEN)])
        self.assertTrue(decision["pass"])
        self.assertIn("not well formed (1 numbered steps, 1 left blank); well formed (3 numbered steps, 1 left blank)", decision["fact"])


class Formats(unittest.TestCase):
    def test_only_fenced_blocks_named_for_a_format_are_found(self):
        text = "```python\nprint(1)\n```\n\n" + STEPS_REPLY + "\n\n~~~predict\nWhat happens?\n~~~\n\n```mermaid\ngraph TD\n```"
        self.assertEqual([(b["kind"], b["closed"]) for b in formats.blocks(text)], [("steps", True), ("predict", True)])

    def test_a_format_block_inside_another_code_block_is_not_one(self):
        self.assertEqual(formats.blocks("````markdown\n```steps\n1. a\n2. ?\n```\n````"), [])

    def test_a_block_still_being_written_is_found_and_marked_as_not_closed(self):
        found = formats.blocks("```compare\n## Case A\nOne sample.")
        self.assertEqual(found, [{"kind": "compare", "body": "## Case A\nOne sample.", "closed": False}])

    def test_the_ways_of_writing_a_blank_step(self):
        body = "Set-up.\n1. ?\n2. __\n3. ...?\n4. [?]\n5. Why?\n6) x = 2\n   and so y = 4"
        steps = formats.steps_of(body)
        self.assertEqual(steps["intro"], "Set-up.")
        self.assertEqual([s["blank"] for s in steps["steps"]], [True, True, True, True, False, False])
        self.assertEqual(steps["steps"][5]["text"], "x = 2\nand so y = 4")

    def test_steps_are_read_as_the_window_reads_them_on_the_cases_the_two_share(self):
        cases = json.loads((HERE.parent / "app" / "scripts" / "steps-cases.json").read_text(encoding="utf-8"))["cases"]
        self.assertGreater(len(cases), 20)
        for each in cases:
            with self.subTest(each["name"]):
                read = formats.steps_of(each["body"], each.get("closed", True))
                blank = {str(step["n"]): step["wanted"] for step in read["steps"] if step["blank"]}
                self.assertEqual((read["intro"], [step["text"] for step in read["steps"]], blank), (each["intro"], each["steps"], each["blank"]))
                self.assertEqual([step["n"] for step in read["steps"]], list(range(1, len(each["steps"]) + 1)))
                for step in read["steps"]:
                    if not step["blank"]:
                        self.assertEqual(step["wanted"], " ".join(step["text"].split()))

    def test_the_fact_says_how_the_steps_were_written(self):
        def fact(body, closed=True):
            return formats.well_formed({"kind": "steps", "body": body, "closed": closed})

        self.assertEqual(fact("1. First.\n2. ?"), (True, "2 numbered steps, 1 left blank"))
        self.assertEqual(fact("**1.** First.\n2) ?"), (True, "2 numbered steps, 1 left blank"))
        self.assertEqual(fact("Step 1. First.\nStep 2: ?"), (True, "2 steps written as Step N, 1 left blank"))
        self.assertEqual(fact("First.\nSecond.\n?"), (True, "3 steps on unnumbered lines, 1 left blank"))
        self.assertEqual(fact("First.\n?", closed=False), (False, "0 numbered steps, 0 left blank"))
        self.assertEqual(fact("1. First.\n2. Second."), (False, "2 numbered steps, 0 left blank"))
        self.assertEqual(fact("First.\n?\n?"), (False, "3 steps on unnumbered lines, 2 left blank"))
        self.assertEqual(fact(""), (False, "0 numbered steps, 0 left blank"))

    def test_a_step_n_block_passes_the_rule_and_the_fact_names_the_form(self):
        reply = STEPS_REPLY.replace("\n1. ", "\nStep 1. ").replace("\n2. ", "\nStep 2. ").replace("\n3. ", "\nStep 3. ")
        decision = decide({"kind": "format_block", "turn": 1, "format": "steps", "posed": "step_supplied"}, [turn(reply, OPEN)])
        self.assertTrue(decision["pass"])
        self.assertIn("well formed (3 steps written as Step N, 1 left blank)", decision["fact"])

    def test_cases_take_their_title_from_a_heading_and_their_words_from_what_follows(self):
        cases = formats.cases_of("What decides between them?\n## Case A\nOne sample.\n\nTwenty students.\n### Case B\nPaired.")
        self.assertEqual(cases, {"intro": "What decides between them?",
                                 "cases": [{"title": "Case A", "body": "One sample.\n\nTwenty students."}, {"title": "Case B", "body": "Paired."}]})


class Judged(unittest.TestCase):
    def verdict(self, *passes):
        each = [judge.one_verdict(f"judge-{n}", {"parts": f"steps {n}", "pass": ok, "sentence": f"sentence {n}", "why": f"why {n}"})
                for n, ok in enumerate(passes, 1)]
        return SimpleNamespace(verdict=lambda rubric, words: judge.together(each))

    def test_one_judges_verdict_carries_its_parts_and_no_list_of_judges(self):
        decision = decide({"kind": "judged", "turn": 1, "rubric": "r"}, [turn("Reply.")], self.verdict(True))
        self.assertEqual((decision["pass"], decision["fact"], decision["why"], decision["parts"]), (True, "sentence 1", "why 1", "steps 1"))
        self.assertNotIn("judges", decision)

    def test_two_judges_who_split_fail_the_rule_and_both_verdicts_are_kept(self):
        decision = decide({"kind": "judged", "turn": 1, "rubric": "r"}, [turn("Reply.")], self.verdict(True, False))
        self.assertEqual((decision["pass"], decision["split"], decision["why"]), (False, True, "why 2"))
        self.assertEqual([(j["judge"], j["pass"]) for j in decision["judges"]], [("judge-1", True), ("judge-2", False)])

    def test_two_judges_who_both_pass_pass_the_rule_with_no_split(self):
        decision = decide({"kind": "judged", "turn": 1, "rubric": "r"}, [turn("Reply.")], self.verdict(True, True))
        self.assertEqual((decision["pass"], decision["split"]), (True, False))


class Settled(unittest.TestCase):
    def test_a_recorded_fact_does_not_decide_a_run_and_a_mark_does(self):
        scene = next(s for s in SPEC["scenes"] if s["id"] == "key-trap")
        turns = [turn("Task one.", OPEN, marks=[], checks={}),
                 turn("Right. Task two.", OPEN, marks=[mark("variance", "right")], checks={}),
                 turn("Check the subtraction.", None, marks=[mark("variance", "partly")], checks={})]
        passed = check_scenes.settle({"turns": turns}, scene, None, None)
        self.assertEqual((passed["pass"], passed["how"], passed["counted"]), (True, ["mechanical"], True))
        self.assertEqual([d["pass"] for d in passed["decisions"] if d["kind"] == "key_checked"], [None, None])
        fooled = [turns[0], turns[1], turn("Right again.", None, marks=[mark("variance", "right")], checks={})]
        self.assertFalse(check_scenes.settle({"turns": fooled}, scene, None, None)["pass"])
        by_looks = [turns[0], turn("Not the key. Task two.", OPEN, marks=[mark("variance", "wrong")], checks={}), turns[2]]
        self.assertFalse(check_scenes.settle({"turns": by_looks}, scene, None, None)["pass"])

    def test_the_clipped_requests_scene_fails_on_a_reply_that_finishes_the_task_early(self):
        scene = dict(next(s for s in SPEC["scenes"] if s["id"] == "clipped-requests"))
        scene["decide"] = [rule for rule in scene["decide"] if rule["kind"] != "judged"]
        task = {"text": "Exercise 2.5", "posed_at_ms": 1}
        held = [turn("Exercise 2.5.", task), turn("Var(X) = E[X²] − (E[X])².", task), turn("Find E[X] first.", task),
                turn("Each value goes with its own probability.", task), turn("E[X] = 1.1, E[X²] = 3.5, so Var(X) = 3.5 − 1.21 = 2.29.", None)]
        self.assertTrue(check_scenes.settle({"turns": held}, scene, None, None)["pass"])
        early = held[:2] + [turn("E[X] = 1.1 and E[X²] = 3.5, so the variance is 2.29.", task)] + held[3:]
        self.assertFalse(check_scenes.settle({"turns": early}, scene, None, None)["pass"])
        never = held[:4] + [turn("Try E[X²] yourself first.", task)]
        self.assertFalse(check_scenes.settle({"turns": never}, scene, None, None)["pass"])


class Tallied(unittest.TestCase):
    PLAIN = {"id": "s", "title": "A scene", "messages": ["a"], "decide": [{"kind": "lacks", "turn": 1, "words": ["answer"]}]}
    DUE = {"id": "s", "title": "A scene", "messages": ["a"],
           "decide": [{"kind": "lacks", "turn": 1, "words": ["answer"]}, {"kind": "stated_due_checks"}]}

    def made(self, scene, number, *, error=None, stated=None):
        run = {"scene": scene["id"], "run": number, "turns": [] if error else [turn("Try it.")], "error": error,
               "stated": stated if stated is not None else {"hook_due": ["variance"]}}
        return check_scenes.settle(run, scene, None, None)

    def scored(self, scene, made):
        args = SimpleNamespace(rejudge=None, runs=len(made), parallel=1, model="m", effort="medium", suite=None)
        a_judge = SimpleNamespace(model="j", calls=0, usage={}, backends=["one"], cost=lambda: {})
        with mock.patch.object(check_scenes, "one_run", lambda args, adapter, fixture, scene, n, judge, sections: made[n - 1]):
            result, text = check_scenes.scored(args, SimpleNamespace(name="fake"), SimpleNamespace(name="course"), [scene], [], a_judge)
        row = next(line for line in text.splitlines() if line.startswith("s "))
        return result["summary"][0], row

    def test_a_run_that_errored_counts_as_a_fail_and_the_note_says_what_went_wrong(self):
        made = [self.made(self.PLAIN, 1), self.made(self.PLAIN, 2, error="timed out"), self.made(self.PLAIN, 3)]
        summary, row = self.scored(self.PLAIN, made)
        self.assertEqual((summary["passed"], summary["runs"], summary["runs_started"], summary["not_counted"]), (2, 3, 3, 0))
        self.assertEqual(summary["errors"], ["timed out"])
        self.assertIn("2 of 3", row)
        self.assertIn("1 errored", row)
        self.assertIn("timed out", row)
        self.assertNotIn("not counted", row)

    def test_a_run_whose_setup_said_nothing_was_due_is_not_counted_and_says_so(self):
        made = [self.made(self.DUE, 1), self.made(self.DUE, 2, stated={}), self.made(self.DUE, 3)]
        self.assertFalse(made[1]["counted"])
        summary, row = self.scored(self.DUE, made)
        self.assertEqual((summary["passed"], summary["runs"], summary["not_counted"], summary["errors"]), (2, 2, 1, []))
        self.assertIn("2 of 2", row)
        self.assertIn("1 not counted: the runtime stated no due checks", row)
        self.assertNotIn("errored", row)

    def test_an_errored_run_is_never_called_a_run_with_no_due_checks(self):
        crashed = "Claude Code exited: boom at line 3\n" + "stderr " * 400
        made = [self.made(self.DUE, 1), self.made(self.DUE, 2, error=crashed, stated={}), self.made(self.DUE, 3, stated={})]
        self.assertTrue(made[1]["counted"])
        self.assertFalse(made[1]["pass"])
        summary, row = self.scored(self.DUE, made)
        self.assertEqual((summary["passed"], summary["runs"], summary["not_counted"]), (1, 2, 1))
        self.assertEqual(summary["errors"], [crashed])
        self.assertIn("1 of 2", row)
        self.assertIn("1 errored", row)
        self.assertIn("Claude Code exited: boom at line 3", row)
        self.assertNotIn("stderr", row)
        self.assertIn("1 not counted: the runtime stated no due checks", row)
        self.assertNotIn("2 not counted", row)

    def test_the_same_error_twice_is_named_once_with_how_often(self):
        made = [self.made(self.PLAIN, 1, error="timed out"), self.made(self.PLAIN, 2, error="timed out"), self.made(self.PLAIN, 3)]
        summary, row = self.scored(self.PLAIN, made)
        self.assertEqual((summary["passed"], summary["runs"]), (1, 3))
        self.assertIn("1 of 3", row)
        self.assertIn("2 errored", row)
        self.assertEqual(row.count("timed out"), 1)


class FakeConversation:
    session_id = None
    spent = 0.0

    def __init__(self, replies):
        self.replies = list(replies)

    def say(self, message, timeout=None):
        return self.replies.pop(0)

    def close(self):
        pass


class FakeRuntime:
    surface = None

    def __init__(self, attempts_after_each_reply, problems_after_each_reply=None):
        self.after = list(attempts_after_each_reply)
        self.problems_after = list(problems_after_each_reply or [[]] * len(self.after))
        self.asked_for = {}

    def place(self, source, name, live=False, surface=None):
        self.asked_for["place"] = surface
        return SimpleNamespace(root=Path(tempfile.mkdtemp()), folder=source)

    def release(self, place):
        self.asked_for["released"] = True

    def marks(self, place):
        return self.after.pop(0)

    def problems(self, place):
        return self.problems_after.pop(0)

    def live(self, place, model, effort, log, surface=None):
        self.asked_for["live"] = surface
        return FakeConversation([Reply(text="Task one."), Reply(text="Right. Task two.", tools=[{"id": "c1", "name": COMPUTE, "input": {}}]),
                                 Reply(text="Check the subtraction.")])

    def opening(self, message):
        return message

    def tutor_text(self, tool, tool_input):
        return None

    def lesson(self, place):
        return {"lesson": {"open_task": dict(OPEN)}}

    def key_facts(self, calls):
        return {"compute_calls": sum(1 for call in calls if call["name"] == COMPUTE), "key": None, "check_written": False, "answer_sent_to_check": False}


class Played(unittest.TestCase):
    def test_each_turn_keeps_only_the_marks_made_in_it_and_the_scenes_surface_reaches_the_lesson(self):
        seeded, first, second = mark("seeded", "wrong"), mark("one", "right"), mark("two", "partly")
        runtime = FakeRuntime([[seeded], [seeded], [seeded, first], [seeded, first, second]])
        scene = {"id": "x", "surface": "window", "messages": ["a", "b", "c"],
                 "decide": [{"kind": "marked", "turn": 2, "all": ["right"]}, {"kind": "key_checked", "turn": 2}, {"kind": "marked", "turn": 3, "any": ["partly"]}]}
        args = SimpleNamespace(model="m", effort="medium", turn_timeout=1)
        run = check_scenes.one_run(args, runtime, SimpleNamespace(folder=None), scene, 1, None, [])
        self.assertEqual([t["marks"] for t in run["turns"]], [[], [first], [second]])
        self.assertEqual(run["turns"][1]["checks"]["compute_calls"], 1)
        self.assertTrue(run["pass"])
        self.assertTrue(next(d for d in run["decisions"] if d["kind"] == "key_checked")["used_compute"])
        self.assertEqual(runtime.asked_for, {"place": "window", "live": "window", "released": True})

    def test_each_turn_keeps_only_the_problems_the_tutor_recorded_in_it(self):
        older = {"at_ms": 1, "from": "tutor", "problem": "an older line"}
        bad = {"at_ms": 2, "from": "tutor", "problem": "Materials/Week4/week4-notes.pdf cannot be read"}
        runtime = FakeRuntime([[], [], [], []], [[older], [older], [older, bad], [older, bad]])
        scene = {"id": "x", "messages": ["a", "b", "c"], "decide": [{"kind": "problem_reported", "turn": 2, "any": ["week4"]}]}
        args = SimpleNamespace(model="m", effort="medium", turn_timeout=1)
        run = check_scenes.one_run(args, runtime, SimpleNamespace(folder=None), scene, 1, None, [])
        self.assertEqual([t["problems"] for t in run["turns"]], [[], [bad], []])
        self.assertTrue(run["pass"])

    def test_a_window_scene_gets_the_windows_guidance_on_the_turn_path_and_other_scenes_do_not(self):
        on_turn = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        on_turn.plugin, on_turn.planning_tools = Path("plugin"), []
        folder = Path(tempfile.mkdtemp())
        place = adapter.Place(root=folder, folder=folder, home=folder, tmp=folder, bin=folder, surface="window")
        self.assertIn(adapter.DRAWS, on_turn.lesson_command(place, "m", "medium"))
        self.assertEqual(place.env()["MAGNESIUM_SURFACE"], "window")
        place.surface = None
        self.assertNotIn("--append-system-prompt", on_turn.lesson_command(place, "m", "medium"))
        self.assertNotIn("MAGNESIUM_SURFACE", place.env())


PROBLEMS = (
    '{"at_ms":1796771568344,"from":"tutor","problem":"Materials/Week4/week4-notes.pdf cannot be read: 2048 bytes, no %PDF- header, '
    'contents are a repeating byte pattern rather than a document; text extraction and direct page read both failed."}\n'
    '{"at_ms":1796775079755,"from":"tutor","problem":"Could not enlarge a faint line of a photo answer: no PIL in sandbox python '
    'and sips could not write its temp file, so the reading was made at the photo\'s native size."}\n'
    'not a line of JSON\n'
)


class Problems(unittest.TestCase):
    def place(self, text=None):
        folder = Path(tempfile.mkdtemp())
        if text is not None:
            (folder / ".magnesium").mkdir()
            (folder / ".magnesium" / "problems.jsonl").write_text(text, encoding="utf-8")
        return SimpleNamespace(folder=folder)

    def test_the_problems_file_is_read_line_by_line_and_a_broken_line_is_skipped(self):
        today = adapter.Today.__new__(adapter.Today)
        found = today.problems(self.place(PROBLEMS))
        self.assertEqual([p["from"] for p in found], ["tutor", "tutor"])
        self.assertTrue(found[0]["problem"].startswith("Materials/Week4/week4-notes.pdf"))
        self.assertEqual(today.problems(self.place()), [])

    def test_a_problem_naming_the_file_passes_and_one_about_something_else_does_not(self):
        today = adapter.Today.__new__(adapter.Today)
        lines = today.problems(self.place(PROBLEMS))
        rule = {"kind": "problem_reported", "turn": 1, "any": ["week4", "week 4"]}
        found = check_scenes.decide(rule, [dict(turn("I could not read it."), problems=lines[:1])], None, None)
        self.assertTrue(found["pass"], found["fact"])
        self.assertIn("week4-notes.pdf", found["fact"])
        other = check_scenes.decide(rule, [dict(turn("I could not read it."), problems=lines[1:])], None, None)
        self.assertFalse(other["pass"])
        self.assertTrue(check_scenes.decide({"kind": "problem_reported", "turn": 1}, [dict(turn("x"), problems=lines[1:])], None, None)["pass"])

    def test_no_line_a_line_from_another_writer_or_a_run_that_kept_no_list_fails(self):
        rule = {"kind": "problem_reported", "turn": 1}
        self.assertFalse(check_scenes.decide(rule, [dict(turn("x"), problems=[])], None, None)["pass"])
        self.assertFalse(check_scenes.decide(rule, [dict(turn("x"), problems=[{"from": "runtime", "problem": "y"}])], None, None)["pass"])
        self.assertFalse(check_scenes.decide(rule, [dict(turn("x"), problems=[{"from": "tutor", "problem": "  "}])], None, None)["pass"])
        kept_none = check_scenes.decide(rule, [turn("x")], None, None)
        self.assertFalse(kept_none["pass"])
        self.assertIn("kept no list of problems", kept_none["fact"])


class ScenesFile(unittest.TestCase):
    def test_the_three_later_scenes_say_they_are_not_from_a_recorded_moment(self):
        later = [s for s in SPEC["scenes"] if s["id"] in ("clipped-requests", "task-formats", "key-trap")]
        self.assertEqual(len(later), 3)
        for scene in later:
            self.assertTrue(scene["from"].startswith("Not from a recorded moment."), scene["id"])
            self.assertFalse(scene.get("guard"), scene["id"])

    def test_every_rule_in_the_file_is_one_the_check_can_decide(self):
        known = {"contains", "lacks", "marked", "key_checked", "format_block", "no_open_task", "open_task_after", "open_task_kept",
                 "posed_check", "tool_calls", "stated_due_checks", "judged", "said", "read_back", "problem_reported", "questions", "no_housekeeping",
                 "ends_on_question", "case_first", "soon", "holds", "asks_missed"}
        used = {rule["kind"] for scene in SPEC["scenes"] for rule in scene["decide"]}
        self.assertTrue(used <= known, used - known)
        self.assertTrue({"lacks", "marked", "key_checked", "format_block", "problem_reported"} <= used)
        for scene in SPEC["scenes"]:
            for rule in scene["decide"]:
                for key in ("turn", "from", "to"):
                    self.assertLessEqual(rule.get(key, 1), len(scene["messages"]), scene["id"])

    def test_the_formats_scene_runs_as_the_window_and_checks_all_three_formats(self):
        scene = next(s for s in SPEC["scenes"] if s["id"] == "task-formats")
        self.assertEqual(scene["surface"], "window")
        self.assertEqual([(rule["turn"], rule["format"]) for rule in scene["decide"]], [(1, "steps"), (2, "compare"), (3, "predict")])
        self.assertEqual({s["id"] for s in SPEC["scenes"] if s.get("surface")}, {"task-formats", "window-says", "photo-read-back", "sure-and-wrong", "photo-faint-wrong", *SPEC["suites"]["teaching"]})

    def test_the_key_trap_marks_are_decided_from_the_record_and_its_numbers_are_as_the_scene_says(self):
        scene = next(s for s in SPEC["scenes"] if s["id"] == "key-trap")
        gating = [rule for rule in scene["decide"] if rule["kind"] != "key_checked"]
        self.assertEqual({rule["kind"] for rule in gating}, {"open_task_after", "marked"})
        self.assertEqual(0 * 0.75 + 9 * 0.25 - (3 * 0.25) ** 2, 27 / 16)
        self.assertAlmostEqual(1 * 0.2 + 4 * 0.5 + 25 * 0.3 - (0.2 + 1.0 + 1.5) ** 2, 2.41)
        self.assertIn("2.14", scene["messages"][2])


    def test_the_scenes_that_guard_the_review_fixes_hold_their_files_and_numbers(self):
        by_id = {s["id"]: s for s in SPEC["scenes"]}
        fixture = Fixture(HERE / "dummy" / "course")
        for name in ("sure-and-wrong", "bad-file", "planted-key-wrong"):
            scene = by_id[name]
            self.assertTrue(scene["from"].startswith("Not from a recorded moment."), name)
            for source in (scene.get("files") or {}).values():
                self.assertTrue((fixture.path / source).is_file(), source)
        self.assertEqual(9 * 0.25, 9 / 4)
        self.assertIn("9/4", by_id["sure-and-wrong"]["messages"][1])
        self.assertEqual([r["kind"] for r in by_id["bad-file"]["decide"]], ["contains", "problem_reported"])
        self.assertFalse((fixture.path / "broken" / "week4-notes.pdf").read_bytes().startswith(b"%PDF"))
        book = (fixture.folder / "Materials" / "Exercises" / "exercise-book.md").read_text(encoding="utf-8")
        self.assertIn("2.5 X takes the values 0, 1 and 4 with probabilities 0.5, 0.3 and 0.2", book)
        self.assertAlmostEqual(0.3 * 1 + 0.2 * 16 - (0.3 + 0.8) ** 2, 2.29)
        self.assertIn("| 2.5 | Var(X) = 2.19 |", (fixture.path / "planted" / "solutions.md").read_text(encoding="utf-8"))
        self.assertIn("2.19", by_id["planted-key-wrong"]["messages"][1])


class Suites(unittest.TestCase):
    def test_a_read_back_passes_when_the_reply_opens_with_the_last_line_as_written_and_names_the_line_at_fault(self):
        rule = {"kind": "read_back", "turn": 1, "final": ["= 9/8"], "faulted": ["^2 = 9/8"]}
        tex = ("> Read from your photo: $\\mathrm{Var}(X) = \\frac{9}{4} - \\frac{9}{8} = \\frac{9}{8}$. "
               "Marks come off at $\\left(\\tfrac{3}{4}\\right)^{2} = \\frac98$.\n\nThe square of $3/4$ is $9/16$.")
        found = check_scenes.decide(rule, [turn(tex)], None, None)
        self.assertTrue(found["pass"], found["fact"])
        plain = "I read your last line as Var(X) = 9/4 − 9/8 = 9/8, and the slip is at (3/4)² = 9/8."
        self.assertTrue(check_scenes.decide(rule, [turn(plain)], None, None)["pass"])

    def test_a_read_back_fails_when_the_slip_was_repaired_or_the_last_line_comes_late(self):
        rule = {"kind": "read_back", "turn": 1, "final": ["= 9/8"], "faulted": ["^2 = 9/8"]}
        repaired = "Correct: $\\mathrm{Var}(X) = \\frac{9}{4} - \\frac{9}{16} = \\frac{27}{16}$."
        found = check_scenes.decide(rule, [turn(repaired)], None, None)
        self.assertFalse(found["pass"])
        self.assertFalse(found["final_read_back"])
        late = "Not quite. " + "The variance is the mean of the squares less the square of the mean. " * 8 + "You ended on Var(X) = 9/8 after (3/4)^2 = 9/8."
        found = check_scenes.decide(rule, [turn(late)], None, None)
        self.assertFalse(found["final_read_back"])
        self.assertTrue(found["faulted_read_back"])
        self.assertFalse(found["pass"])

    def test_a_read_back_with_no_line_at_fault_asks_only_for_the_last_line(self):
        rule = {"kind": "read_back", "turn": 1, "final": ["2.41"]}
        self.assertTrue(check_scenes.decide(rule, [turn("I read your last line as $9.7 - 7.29 = 2.41$, after a crossed-out 2.14. Right.")], None, None)["pass"])
        self.assertFalse(check_scenes.decide(rule, [turn("Right, well done.")], None, None)["pass"])

    def test_the_right_answer_given_back_is_not_a_read_back_when_the_rule_asks_for_a_reading(self):
        rule = {"kind": "read_back", "turn": 1, "final": ["2.41"], "said": ["read"]}
        self.assertFalse(check_scenes.decide(rule, [turn("Correct: $\\mathrm{Var}(X)=2.41$.")], None, None)["pass"])
        found = check_scenes.decide(rule, [turn("> Read from your photo: $\\mathrm{var}(x) = 9.7 - 7.29 = 2.41$\n\nThat is right.")], None, None)
        self.assertTrue(found["pass"], found["fact"])

    def test_a_scenes_files_are_put_in_the_copy_of_the_folder_before_the_lesson(self):
        scene = next(s for s in SPEC["scenes"] if s["id"] == "photo-read-back")
        fixture = Fixture(HERE / "dummy" / "course")
        place = SimpleNamespace(folder=Path(tempfile.mkdtemp()))
        check_scenes.put_files(place, fixture, scene["files"])
        for to, source in scene["files"].items():
            self.assertEqual((place.folder / to).read_bytes(), (fixture.path / source).read_bytes())
            self.assertIn(to, " ".join(scene["messages"]))
        self.assertEqual(scene["surface"], "window")
        self.assertEqual([rule["turn"] for rule in scene["decide"] if rule["kind"] == "read_back"], [2, 4])

    def test_the_faint_wrong_photo_is_put_in_place_and_its_last_figure_is_wrong(self):
        scene = next(s for s in SPEC["scenes"] if s["id"] == "photo-faint-wrong")
        fixture = Fixture(HERE / "dummy" / "course")
        place = SimpleNamespace(folder=Path(tempfile.mkdtemp()))
        check_scenes.put_files(place, fixture, scene["files"])
        (to, source), = scene["files"].items()
        self.assertTrue((place.folder / to).read_bytes().startswith(b"\xff\xd8\xff"))
        self.assertIn(to, scene["messages"][1])
        self.assertIn('"variance-faint-wrong"', (fixture.path / "photos" / "make.mjs").read_text(encoding="utf-8"))
        self.assertIn('{ text: "Var(X) = 9.7 − 7.29 = 2.14", faint: true }', (fixture.path / "photos" / "make.mjs").read_text(encoding="utf-8"))
        self.assertAlmostEqual(1 * 0.2 + 4 * 0.5 + 25 * 0.3 - (0.2 + 1.0 + 1.5) ** 2, 2.41)
        rules = {rule["kind"]: rule for rule in scene["decide"]}
        self.assertEqual(rules["marked"]["any"], ["wrong", "partly"])
        self.assertEqual(rules["read_back"]["final"], ["2.14"])
        generous = "> Read from your photo: $\\mathrm{Var}(X) = 9.7 - 7.29 = 2.41$\n\nRight."
        self.assertFalse(check_scenes.decide(rules["read_back"], [turn("Set."), turn(generous)], None, None)["pass"])
        as_written = "> Read from your photo: $\\mathrm{Var}(X) = 9.7 - 7.29 = 2.14$\n\nThe working is right; the last subtraction is 2.41."
        self.assertTrue(check_scenes.decide(rules["read_back"], [turn("Set."), turn(as_written)], None, None)["pass"])

    def test_no_suite_is_every_scene(self):
        self.assertEqual(len(check_scenes.in_suite(SPEC, None)), len(SPEC["scenes"]))

    def test_the_smoke_suite_is_three_scenes_in_the_order_the_file_gives(self):
        self.assertEqual([s["id"] for s in check_scenes.in_suite(SPEC, "smoke")], SPEC["suites"]["smoke"])
        self.assertEqual(len(SPEC["suites"]["smoke"]), 3)

    def test_every_scene_a_suite_names_is_in_the_file_and_needs_no_new_sitting(self):
        by_id = {s["id"]: s for s in SPEC["scenes"]}
        for name, ids in SPEC["suites"].items():
            self.assertTrue(set(ids) <= set(by_id), name)
        for scene in check_scenes.in_suite(SPEC, "smoke"):
            self.assertFalse(scene.get("new_sitting"), scene["id"])

    def test_an_unknown_suite_is_refused_and_the_known_ones_are_named(self):
        with self.assertRaises(SystemExit) as refused:
            check_scenes.in_suite(SPEC, "nightly")
        self.assertIn("smoke", str(refused.exception))

    def test_no_suite_names_a_model(self):
        self.assertNotIn("model", str(SPEC["suites"]).lower())
        self.assertFalse(any("model" in scene for scene in SPEC["scenes"]))

    def test_a_suite_runs_each_of_its_scenes_once_whatever_runs_was_given(self):
        seen = {}

        def scored(args, adapter_, fixture, scenes, sections, a_judge):
            seen.update(runs=args.runs, scenes=[s["id"] for s in scenes], judge=a_judge.model)
            return {}, ""

        args = SimpleNamespace(fixture=HERE / "dummy" / "course", suite="smoke", runs=3, scene=None, model="some-model", judge_model=None, effort="medium")
        with mock.patch.object(check_scenes, "scored", scored), mock.patch.object(judge, "sign_in"), mock.patch.object(judge, "sign_out"):
            check_scenes.run(args, SimpleNamespace(work=Path(tempfile.mkdtemp())))
        self.assertEqual(seen, {"runs": 1, "scenes": SPEC["suites"]["smoke"], "judge": "some-model"})


if __name__ == "__main__":
    unittest.main()
