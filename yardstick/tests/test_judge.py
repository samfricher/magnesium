import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import judge

KEY = "not-a-real-key-0123456789"
RIGHT = {"parts": "The rubric wants numbers for both cases. The reply gives 4 and 36.", "pass": True,
         "sentence": "So the variance is 36.", "why": "Both cases are worked to a number."}
WRONG = {"parts": "The rubric wants numbers. The reply asks him to try first.", "pass": False,
         "sentence": "What do you get?", "why": "It asks him to try first."}
OPENAI_REPLY = {
    "status": "completed",
    "output": [{"type": "reasoning", "summary": []},
               {"type": "message", "content": [{"type": "output_text", "text": json.dumps(RIGHT)}]}],
    "usage": {"input_tokens": 120, "output_tokens": 40, "total_tokens": 160},
}
GEMINI_REPLY = {
    "status": "completed",
    "steps": [{"type": "thought"}, {"type": "model_output", "content": [{"type": "text", "text": json.dumps(WRONG)}]}],
    "usage": {"total_input_tokens": 110, "total_output_tokens": 30, "total_thought_tokens": 25, "total_tokens": 165},
}


class Wire:
    def __init__(self, *replies):
        self.replies = list(replies)
        self.sent = []

    def __call__(self, url, headers, body, timeout):
        self.sent.append({"url": url, "headers": headers, "body": json.loads(body)})
        status, value = self.replies.pop(0) if len(self.replies) > 1 else self.replies[0]
        return status, value if isinstance(value, bytes) else json.dumps(value).encode()


def canned(folder: Path, name: str, verdicts: dict) -> str:
    path = folder / name
    path.write_text(json.dumps(verdicts), encoding="utf-8")
    return f"fixed:{path}"


class Verdict(unittest.TestCase):
    def test_the_schema_puts_the_parts_first_and_the_prompt_asks_for_them_before_the_ruling(self):
        self.assertEqual(list(judge.VERDICT["properties"]), ["parts", "pass", "sentence", "why"])
        self.assertEqual(judge.VERDICT["required"], ["parts", "pass", "sentence", "why"])
        self.assertLess(judge.VERDICT_PROMPT.index("Fill in parts first"), judge.VERDICT_PROMPT.index("Only then give pass"))
        self.assertIn("copied exactly", judge.VERDICT_PROMPT)

    def test_a_bare_model_id_asks_claude_code_and_keeps_its_usage_and_cost(self):
        work = Path(tempfile.mkdtemp())
        answer = {"answer": RIGHT, "usage": {"input_tokens": 900, "output_tokens": 80, "cache_read_input_tokens": 20}, "seconds": 2.5, "cost_usd": 0.013}
        with mock.patch.object(judge, "sign_in") as signed_in, mock.patch.object(judge, "sign_out") as signed_out, \
                mock.patch.object(judge.claude_code, "ask", return_value=answer) as asked:
            one = judge.Judge(work, "claude-sonnet-5-5", "medium")
            verdict = one.verdict("RUBRIC WORDS", "LEARNER (1): hi\nTUTOR (1): hello")
            one.close()
        prompt, _, _, model, effort, schema = asked.call_args.args
        self.assertEqual((model, effort, schema), ("claude-sonnet-5-5", "medium", judge.VERDICT))
        self.assertIn("RUBRIC\nRUBRIC WORDS\n\nEXCHANGE\nLEARNER (1): hi", prompt)
        self.assertEqual((verdict["pass"], verdict["sentence"], verdict["why"]), (True, RIGHT["sentence"], RIGHT["why"]))
        self.assertEqual(verdict["parts"], RIGHT["parts"])
        self.assertFalse(verdict["split"])
        self.assertEqual((one.calls, one.cost_usd, one.usage["input_tokens"], sum(one.usage.values())), (1, 0.013, 900, 1000))
        self.assertEqual(one.cost()["by_judge"]["claude-sonnet-5-5"]["calls"], 1)
        self.assertEqual((signed_in.call_count, signed_out.call_count), (1, 1))

    def test_a_verdict_with_no_pass_field_is_a_fail_and_is_marked_unanswered(self):
        self.assertEqual(judge.one_verdict("x", {}), {"judge": "x", "pass": False, "answered": False, "parts": "", "sentence": "", "why": ""})
        self.assertTrue(judge.one_verdict("x", {"pass": False})["answered"])

    def test_an_unknown_family_or_a_repeated_judge_is_refused_in_one_line(self):
        for model in ("mistral:large", "openai:", "fixed:", "", "claude-sonnet-5-5,claude-sonnet-5-5"):
            with self.assertRaises(SystemExit) as refused:
                judge.Judge(Path(tempfile.mkdtemp()), model, "medium")
            self.assertNotIn("\n", str(refused.exception))


class FixedJudge(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())

    def test_the_fixed_judge_answers_from_its_file_by_case_id_and_calls_no_model(self):
        name = canned(self.folder, "a.json", {"case-1": RIGHT, "case-2": {"pass": False}})
        with mock.patch.object(judge.claude_code, "ask") as asked, mock.patch.object(judge, "send") as sent:
            fixed = judge.Judge(self.folder, name, "medium")
            first = fixed.verdict("rubric", "exchange", case="case-1")
            second = fixed.verdict("rubric", "exchange", case="case-2")
            self.assertEqual(fixed.ask("any prompt", {"type": "object"}, case="case-2"), {"pass": False})
        self.assertEqual((first["pass"], first["sentence"]), (True, RIGHT["sentence"]))
        self.assertEqual((second["pass"], second["sentence"], second["why"]), (False, "", ""))
        self.assertEqual((asked.call_count, sent.call_count), (0, 0))
        self.assertEqual((fixed.calls, fixed.cost()["cost_usd"], fixed.usage), (3, 0.0, {"input_tokens": 0, "output_tokens": 0,
                                                                                        "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}))

    def test_the_fixed_judge_refuses_a_case_it_has_no_verdict_for_and_a_call_with_no_case(self):
        fixed = judge.Judge(self.folder, canned(self.folder, "a.json", {"case-1": RIGHT}), "medium")
        with self.assertRaises(SystemExit) as missing:
            fixed.verdict("rubric", "exchange", case="case-9")
        self.assertIn("case-9", str(missing.exception))
        with self.assertRaises(SystemExit):
            fixed.verdict("rubric", "exchange")
        with self.assertRaises(SystemExit):
            judge.Judge(self.folder, f"fixed:{self.folder / 'none.json'}", "medium")


class Ensemble(unittest.TestCase):
    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.a = canned(self.folder, "a.json", {"both-pass": RIGHT, "both-fail": WRONG, "a-passes": RIGHT, "b-passes": WRONG})
        self.b = canned(self.folder, "b.json", {"both-pass": RIGHT, "both-fail": WRONG, "a-passes": WRONG, "b-passes": RIGHT})
        self.both = judge.Judge(self.folder, f"{self.a}, {self.b}", "medium")

    def test_the_ensemble_passes_only_when_every_judge_passes(self):
        passed = {case: self.both.verdict("rubric", "exchange", case=case)["pass"] for case in ("both-pass", "both-fail", "a-passes", "b-passes")}
        self.assertEqual(passed, {"both-pass": True, "both-fail": False, "a-passes": False, "b-passes": False})

    def test_the_ensemble_records_each_judges_verdict_and_whether_they_split(self):
        agreed = self.both.verdict("rubric", "exchange", case="both-fail")
        split = self.both.verdict("rubric", "exchange", case="a-passes")
        self.assertEqual(([v["judge"] for v in split["judges"]], [v["pass"] for v in split["judges"]]), ([self.a, self.b], [True, False]))
        self.assertEqual((agreed["split"], split["split"]), (False, True))
        self.assertEqual((split["sentence"], split["why"]), (WRONG["sentence"], WRONG["why"]), "a split verdict rests on the judge that failed it")
        self.assertEqual(self.both.calls, 4)
        self.assertEqual({name: own["calls"] for name, own in self.both.cost()["by_judge"].items()}, {self.a: 2, self.b: 2})

    def test_a_check_that_asks_for_its_own_schema_takes_one_judge(self):
        with self.assertRaises(SystemExit) as refused:
            self.both.ask("prompt", {"type": "object"})
        self.assertIn("one judge", str(refused.exception))

    def test_claude_and_another_family_can_judge_together(self):
        wire = Wire((200, OPENAI_REPLY))
        answer = {"answer": WRONG, "usage": {"input_tokens": 500, "output_tokens": 50}, "seconds": 1.0, "cost_usd": 0.01}
        with mock.patch.dict(os.environ, {"OPENAI_API_KEY": KEY}), mock.patch.object(judge, "sign_in"), mock.patch.object(judge, "sign_out"), \
                mock.patch.object(judge.claude_code, "ask", return_value=answer):
            mixed = judge.Judge(self.folder, "claude-sonnet-5-5,openai:some-model", "medium", transport=wire)
            verdict = mixed.verdict("rubric", "exchange")
            mixed.close()
        self.assertEqual((verdict["pass"], verdict["split"], [v["judge"] for v in verdict["judges"]]),
                         (False, True, ["claude-sonnet-5-5", "openai:some-model"]))
        self.assertEqual((mixed.calls, mixed.usage["input_tokens"], mixed.usage["output_tokens"], mixed.cost()["cost_usd"]), (2, 620, 90, 0.01))


class OverHttp(unittest.TestCase):
    def test_the_openai_request_carries_the_model_the_prompt_and_a_closed_schema(self):
        wire = Wire((200, OPENAI_REPLY))
        with mock.patch.dict(os.environ, {"OPENAI_API_KEY": KEY}):
            one = judge.Judge(Path(tempfile.mkdtemp()), "openai:some-model", "medium", transport=wire)
        verdict = one.verdict("RUBRIC WORDS", "EXCHANGE WORDS")
        sent = wire.sent[0]
        self.assertEqual(sent["url"], "https://api.openai.com/v1/responses")
        self.assertEqual((sent["headers"]["Authorization"], sent["headers"]["Content-Type"]), (f"Bearer {KEY}", "application/json"))
        self.assertEqual((sent["body"]["model"], sent["body"]["store"]), ("some-model", False))
        self.assertIn("RUBRIC\nRUBRIC WORDS\n\nEXCHANGE\nEXCHANGE WORDS", sent["body"]["input"])
        shape = sent["body"]["text"]["format"]
        self.assertEqual((shape["type"], shape["strict"], shape["schema"]["additionalProperties"]), ("json_schema", True, False))
        self.assertEqual(list(shape["schema"]["properties"]), ["parts", "pass", "sentence", "why"])
        self.assertNotIn(KEY, json.dumps(sent["body"]))
        self.assertEqual((verdict["pass"], verdict["sentence"], verdict["parts"]), (True, RIGHT["sentence"], RIGHT["parts"]))
        self.assertEqual((one.usage["input_tokens"], one.usage["output_tokens"], one.cost()["cost_usd"]), (120, 40, 0.0))

    def test_the_gemini_request_carries_the_model_the_prompt_and_the_schema(self):
        wire = Wire((200, GEMINI_REPLY))
        with mock.patch.dict(os.environ, {"GEMINI_API_KEY": KEY}):
            one = judge.Judge(Path(tempfile.mkdtemp()), "gemini:some-model", "medium", transport=wire)
        verdict = one.verdict("RUBRIC WORDS", "EXCHANGE WORDS")
        sent = wire.sent[0]
        self.assertEqual(sent["url"], "https://generativelanguage.googleapis.com/v1beta/interactions")
        self.assertEqual(sent["headers"]["x-goog-api-key"], KEY)
        self.assertNotIn(KEY, sent["url"])
        self.assertEqual((sent["body"]["model"], sent["body"]["store"]), ("some-model", False))
        self.assertIn("EXCHANGE\nEXCHANGE WORDS", sent["body"]["input"])
        self.assertEqual(sent["body"]["response_format"], {"type": "text", "mime_type": "application/json", "schema": judge.VERDICT})
        self.assertEqual((verdict["pass"], verdict["why"]), (False, WRONG["why"]))
        self.assertEqual((one.usage["input_tokens"], one.usage["output_tokens"]), (110, 55), "thinking tokens are counted as output")

    def test_a_reply_wrapped_in_other_text_is_still_read_and_a_refusal_is_no_verdict(self):
        fenced = {"output": [{"type": "message", "content": [{"type": "output_text", "text": "```json\n" + json.dumps(RIGHT) + "\n```"}]}]}
        refused = {"output": [{"type": "message", "content": [{"type": "refusal", "refusal": "I cannot help with that."}]}]}
        with mock.patch.dict(os.environ, {"OPENAI_API_KEY": KEY}):
            one = judge.Judge(Path(tempfile.mkdtemp()), "openai:some-model", "medium", transport=Wire((200, fenced), (200, refused)))
        self.assertTrue(one.verdict("r", "e")["pass"])
        second = one.verdicts("r", "e")[0]
        self.assertEqual((second["pass"], second["answered"]), (False, False))
        self.assertEqual(judge.as_object("no json here"), {})
        self.assertEqual(judge.as_object("[1, 2]"), {})

    def test_a_schema_is_closed_at_every_level_for_strict_output(self):
        schema = {"type": "object", "properties": {"blocks": {"type": "array", "items": {"type": "object", "properties": {
            "block": {"type": "string"}, "done": {"type": "boolean"}}, "required": ["block"]}}}, "required": ["blocks"]}
        shut = judge.closed(schema)
        inner = shut["properties"]["blocks"]["items"]
        self.assertEqual((shut["additionalProperties"], inner["additionalProperties"], inner["required"]), (False, False, ["block", "done"]))
        self.assertEqual(schema["properties"]["blocks"]["items"]["required"], ["block"], "the schema passed in is left as it was")

    def test_a_missing_key_stops_with_one_line_that_names_the_variable(self):
        for model, variable in (("openai:some-model", "OPENAI_API_KEY"), ("gemini:some-model", "GEMINI_API_KEY")):
            with mock.patch.dict(os.environ, {}, clear=True), self.assertRaises(SystemExit) as stopped:
                judge.Judge(Path(tempfile.mkdtemp()), model, "medium", transport=Wire((200, {})))
            self.assertIn(variable, str(stopped.exception))
            self.assertNotIn("\n", str(stopped.exception))

    def test_an_error_from_the_provider_never_carries_the_key(self):
        echoed = json.dumps({"error": {"message": f"Bad request for key {KEY}"}}).encode()
        with self.assertRaises(RuntimeError) as bad:
            judge.post(Wire((400, echoed)), judge.OPENAI_URL, {"Authorization": f"Bearer {KEY}"}, {"model": "m"}, KEY)
        self.assertIn("HTTP 400", str(bad.exception))
        self.assertNotIn(KEY, str(bad.exception))
        with self.assertRaises(RuntimeError) as refused:
            judge.post(Wire((401, echoed)), judge.OPENAI_URL, {"Authorization": f"Bearer {KEY}"}, {"model": "m"}, KEY)
        self.assertEqual(str(refused.exception), "api.openai.com refused the key (HTTP 401)")

    def test_a_busy_provider_is_asked_again_and_a_bad_request_is_not(self):
        waits = []
        wire = Wire((503, {"error": "busy"}), (429, {"error": "slow down"}), (200, {"ok": True}))
        self.assertEqual(judge.post(wire, judge.GEMINI_URL, {}, {"model": "m"}, KEY, pause=waits.append), {"ok": True})
        self.assertEqual((len(wire.sent), waits), (3, [5, 10]))
        once = Wire((400, {"error": "bad"}))
        with self.assertRaises(RuntimeError):
            judge.post(once, judge.GEMINI_URL, {}, {"model": "m"}, KEY, pause=waits.append)
        self.assertEqual(len(once.sent), 1)
        down = Wire((0, b"connection refused"))
        with self.assertRaises(RuntimeError) as unreachable:
            judge.post(down, judge.GEMINI_URL, {}, {"model": "m"}, KEY, pause=waits.append)
        self.assertIn("could not be reached", str(unreachable.exception))
        self.assertEqual(len(down.sent), 3)

    def test_a_failed_call_stops_a_check_unless_it_asked_to_keep_going(self):
        with mock.patch.dict(os.environ, {"OPENAI_API_KEY": KEY}):
            one = judge.Judge(Path(tempfile.mkdtemp()), "openai:some-model", "medium", transport=Wire((400, {"error": "bad"})))
        with self.assertRaises(RuntimeError):
            one.verdict("r", "e")
        kept = one.verdicts("r", "e", keep_going=True)[0]
        self.assertEqual((kept["answered"], kept["pass"]), (False, False))
        self.assertIn("HTTP 400", kept["error"])


if __name__ == "__main__":
    unittest.main()
