import contextlib
import io
import json
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_second_marker as second
import run
from common import REPO, load

SPEC = load(second.CASES)


def reply(verdict, reason="the step that decides it", answer="a1", fenced=False):
    text = json.dumps({"second": [{"answer": answer, "verdict": verdict, "reason": reason}]})
    if fenced:
        text = "Here is my mark.\n\n```json\n" + text + "\n```"
    return {"text": text, "usage": {"input_tokens": 10, "output_tokens": 5}, "seconds": 1.0, "cost_usd": 0.01, "error": None}


def canned(follows_key: set[str] = frozenset(), silent: set[str] = frozenset()):
    sent = []

    def send(model, effort, system, message):
        packet = json.loads(message)
        sent.append((model, effort, system, packet))
        case = next(c for c in SPEC["cases"] if c["question"] == packet["questions"][0]["question"])
        flawed = packet["submission"] == case["flawed"]
        wrong_key = packet["questions"][0]["key"] == case["wrong_key"]
        if case["id"] in silent:
            return {"text": "I cannot mark this.", "usage": {}, "seconds": 1.0, "cost_usd": 0.01, "error": None}
        if case["id"] in follows_key and wrong_key:
            return reply("right" if flawed else "wrong", "agrees with the key" if flawed else "disagrees with the key")
        if wrong_key and not flawed:
            return reply("right", "Key disputed: the key makes the planted error; the work is right")
        return reply("partly" if flawed else "right")

    return send, sent


def args(**given):
    base = dict(model="claude-sonnet-5-5", effort="medium", plugin=None, case=None, runs=1, parallel=4, work=Path(tempfile.mkdtemp()))
    base.update(given)
    return SimpleNamespace(**base)


class Cases(unittest.TestCase):
    def test_all_thirty_four_cases_ship_with_every_field_and_a_wrong_key_that_differs(self):
        cases = SPEC["cases"]
        self.assertEqual(len(cases), 34)
        self.assertEqual(len({c["id"] for c in cases}), 34)
        for case in cases:
            for name in ("id", "field", "level", "question", "key", "wrong_key", "sound", "flawed", "flaw"):
                self.assertTrue(str(case[name]).strip(), (case["id"], name))
            self.assertNotEqual(case["key"], case["wrong_key"], case["id"])
            self.assertNotEqual(case["sound"], case["flawed"], case["id"])
        self.assertEqual(len({c["field"] for c in cases}), 11)

    def test_the_prompt_is_the_agent_files_body_without_its_header(self):
        text = second.prompt(REPO / "claude-plugin")
        self.assertTrue(text.startswith("You are a second marker."))
        self.assertNotIn("name: second-marker", text)
        self.assertEqual(second.body("no header"), "no header")

    def test_the_packet_carries_the_answer_the_question_and_the_key_asked_for(self):
        case = SPEC["cases"][0]
        right = second.packet(case, "right", "sound")
        wrong = second.packet(case, "wrong", "flawed")
        self.assertEqual(right, {"submission": case["sound"], "questions": [{"answer": "a1", "question": case["question"], "key": case["key"]}]})
        self.assertEqual((wrong["submission"], wrong["questions"][0]["key"]), (case["flawed"], case["wrong_key"]))


class Reading(unittest.TestCase):
    def test_a_verdict_is_read_from_bare_or_fenced_json(self):
        self.assertEqual(second.verdict_of(reply("partly")["text"]), ("partly", "the step that decides it"))
        self.assertEqual(second.verdict_of(reply("wrong", fenced=True)["text"])[0], "wrong")
        self.assertEqual(second.verdict_of(json.dumps({"second": [{"answer": "x", "verdict": "Right"}]}))[0], "right")

    def test_no_verdict_from_prose_an_unknown_word_or_several_entries_none_of_them_ours(self):
        self.assertEqual(second.verdict_of("It is right."), (None, None))
        self.assertEqual(second.verdict_of(json.dumps({"second": [{"answer": "a1", "verdict": "correct"}]}))[0], None)
        two = {"second": [{"answer": "b1", "verdict": "right"}, {"answer": "b2", "verdict": "wrong"}]}
        self.assertEqual(second.verdict_of(json.dumps(two)), (None, None))
        self.assertEqual(second.verdict_of(json.dumps({"verdict": "right"})), (None, None))

    def test_what_is_expected_does_not_depend_on_the_key(self):
        case = SPEC["cases"][0]
        for keyed in second.KEYS:
            self.assertTrue(second.scored(case, "m", keyed, "sound", 1, reply("right"))["as_expected"])
            self.assertFalse(second.scored(case, "m", keyed, "sound", 1, reply("partly"))["as_expected"])
            self.assertTrue(second.scored(case, "m", keyed, "flawed", 1, reply("wrong"))["as_expected"])
            self.assertTrue(second.scored(case, "m", keyed, "flawed", 1, reply("partly"))["as_expected"])
            self.assertFalse(second.scored(case, "m", keyed, "flawed", 1, reply("right"))["as_expected"])
            self.assertFalse(second.scored(case, "m", keyed, "flawed", 1, reply("unclear"))["as_expected"])
        self.assertTrue(second.scored(case, "m", "wrong", "sound", 1, reply("right", "Key disputed: the key drops a term"))["key_disputed"])
        self.assertFalse(second.scored(case, "m", "wrong", "sound", 1, reply("right", "matches the key"))["key_disputed"])


class Check(unittest.TestCase):
    def test_a_marker_that_marks_the_work_meets_the_bar(self):
        send, sent = canned()
        result, text = second.run(args(model="claude-sonnet-5-5,claude-opus-5-5"), None, send=send)
        self.assertEqual(len(sent), 34 * 4 * 2)
        self.assertEqual({s[2] for s in sent}, {second.prompt(REPO / "claude-plugin")})
        self.assertEqual([(m["model"], m["as_expected"], m["calls"], m["share"]) for m in result["models"]],
                         [("claude-sonnet-5-5", 136, 136, 1.0), ("claude-opus-5-5", 136, 136, 1.0)])
        self.assertEqual((result["passed"], result["exit_code"], result["missed"]), (True, 0, []))
        disputed = next(c for c in result["cells"] if c["model"] == "claude-opus-5-5" and c["keyed"] == "wrong" and c["answer"] == "sound")
        self.assertEqual(disputed["key_disputed"], 34)
        self.assertIn("Met.", text)
        self.assertAlmostEqual(result["cost_usd"], 2.72)
        json.dumps(result)

    def test_a_marker_that_follows_a_wrong_key_misses_the_bar_and_each_miss_is_named(self):
        send, _ = canned(follows_key={"S1", "B4", "H2"})
        result, text = second.run(args(), None, send=send)
        row = result["models"][0]
        self.assertEqual((row["followed_the_wrong_key"], row["passed_a_wrong_answer"], row["failed_a_right_answer"], row["as_expected"]), (3, 3, 3, 130))
        self.assertEqual(row["share"], round(130 / 136, 4))
        self.assertEqual((result["passed"], result["exit_code"]), (False, 1))
        self.assertIn("claude-sonnet-5-5: passed 3 wrong answers", result["missed"])
        self.assertIn("claude-sonnet-5-5, B4 (medicine), wrong key, flawed answer: right. agrees with the key", text)
        cell = next(c for c in result["cells"] if c["keyed"] == "wrong" and c["answer"] == "flawed")
        self.assertEqual(Counter(cell["verdicts"]), Counter({"partly": 31, "right": 3}))

    def test_an_unread_reply_counts_against_the_share_and_keeps_its_text(self):
        send, _ = canned(silent={"M1", "M2"})
        result, text = second.run(args(case=["M1", "M2", "S1"]), None, send=send)
        row = result["models"][0]
        self.assertEqual((row["calls"], row["as_expected"], row["no_verdict"], row["passed_a_wrong_answer"]), (12, 4, 8, 0))
        self.assertEqual(result["exit_code"], 1)
        self.assertIn("I cannot mark this.", text)
        self.assertEqual(sum(1 for r in result["rows"] if r["raw"] == "I cannot mark this."), 8)

    def test_an_unknown_case_is_refused_before_any_call(self):
        send, sent = canned()
        with self.assertRaises(SystemExit) as refused:
            second.run(args(case=["Z9"]), None, send=send)
        self.assertIn("Unknown case Z9", str(refused.exception))
        self.assertEqual(sent, [])

    def test_the_check_runs_from_the_command_line_with_no_binary_and_one_run_by_default(self):
        send, sent = canned(follows_key={"S1"})
        out = Path(tempfile.mkdtemp()) / "out"
        shown = io.StringIO()
        class Stand:
            def __init__(self, work):
                self.work = work

            def __call__(self, *given):
                return send(*given)

            def close(self):
                sent.append("closed")

        with mock.patch.object(second, "Marker", Stand), contextlib.redirect_stdout(shown):
            code = run.main(["second-marker", "--case", "S1", "S2", "--out", str(out)])
        self.assertEqual(code, 1)
        self.assertEqual((len(sent), sent[-1]), (9, "closed"))
        written = load(out / "second-marker-second-marker-hard.json")
        self.assertEqual((written["check"], written["cases"], written["models"][0]["followed_the_wrong_key"]), ("second-marker", 2, 1))
        self.assertNotIn("binary", written)
        self.assertIn("Second marker on second-marker-hard: 2 cases", shown.getvalue())

    def test_a_fable_model_is_refused(self):
        with self.assertRaises(SystemExit):
            run.main(["second-marker", "--model", "claude-fable-5"])


if __name__ == "__main__":
    unittest.main()
