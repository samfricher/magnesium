import json
import queue
import subprocess
import unittest
from pathlib import Path
from unittest import mock

import claude_code

STREAMS = Path(__file__).resolve().parent / "streams"


def recorded(name: str) -> list[dict]:
    return [json.loads(line) for line in (STREAMS / name).read_text(encoding="utf-8").splitlines() if line.strip()]


class Running:
    def poll(self):
        return None


def conversation(lines: list[dict]) -> claude_code.Conversation:
    talk = object.__new__(claude_code.Conversation)
    talk.lines = queue.Queue()
    for line in lines:
        talk.lines.put(line)
    talk.proc = Running()
    talk.stderr = []
    talk.session_id = None
    talk.init = None
    talk.background = set()
    talk.ended = False
    talk.spent = 0.0
    return talk


class Cost(unittest.TestCase):
    def test_the_recorded_stream_states_a_running_total_and_each_turns_own_usage(self):
        results = [line for line in recorded("scene-five-turns.jsonl") if line["type"] == "result"]
        totals = [r["total_cost_usd"] for r in results]
        self.assertEqual(totals, sorted(totals))
        self.assertEqual([r["modelUsage"]["claude-opus-5-5"]["costUSD"] for r in results], totals)
        output = [r["usage"]["output_tokens"] for r in results]
        self.assertEqual(sum(output), results[-1]["modelUsage"]["claude-opus-5-5"]["outputTokens"])

    def test_each_turn_is_charged_its_own_cost_and_the_session_once(self):
        lines = recorded("scene-five-turns.jsonl")
        talk = conversation(lines)
        replies = [talk._collect(timeout=5) for _ in range(5)]
        totals = [line["total_cost_usd"] for line in lines if line["type"] == "result"]
        own = [totals[0]] + [b - a for a, b in zip(totals, totals[1:])]
        for reply, wanted, total in zip(replies, own, totals):
            self.assertAlmostEqual(reply.cost_usd, wanted, places=9)
            self.assertAlmostEqual(reply.session_cost_usd, total, places=9)
        self.assertAlmostEqual(sum(r.cost_usd for r in replies), 0.3384908, places=7)
        self.assertAlmostEqual(talk.spent, 0.3384908, places=7)
        self.assertGreater(sum(totals), 2.5 * talk.spent)

    def test_results_after_a_background_task_are_charged_once(self):
        lines = recorded("scene-five-turns.jsonl")
        talk = conversation(lines[:2])
        first = talk._collect(timeout=5)
        talk.background = set()
        talk.ended = True
        for line in lines[2:6]:
            talk.lines.put(line)
        waited = talk._collect(timeout=0.2, quiet_after_background=0)
        self.assertAlmostEqual(first.cost_usd + waited.cost_usd, lines[5]["total_cost_usd"], places=9)
        self.assertAlmostEqual(talk.spent, lines[5]["total_cost_usd"], places=9)

    def test_a_running_total_that_starts_again_is_counted_from_zero(self):
        self.assertAlmostEqual(claude_code.own_cost(0.5, 0.2), 0.3)
        self.assertAlmostEqual(claude_code.own_cost(0.1, 0.2), 0.1)
        self.assertEqual(claude_code.own_cost(0.2, 0.2), 0.0)


class Once(unittest.TestCase):
    def ran(self, stdout):
        return subprocess.CompletedProcess([], 0, stdout=stdout, stderr="")

    def test_one_message_is_sent_with_the_system_prompt_and_nothing_else_loaded(self):
        answer = {"type": "result", "is_error": False, "result": '{"second": []}', "total_cost_usd": 0.0123,
                  "usage": {"input_tokens": 3, "output_tokens": 40, "cache_read_input_tokens": 100}}
        with mock.patch.object(claude_code.subprocess, "run", return_value=self.ran(json.dumps(answer))) as called, \
                mock.patch.object(claude_code, "program", return_value="claude"):
            got = claude_code.once("the packet", {"HOME": "/h"}, Path("/w"), "claude-opus-5-5", "medium", "You are a second marker.")
        command = called.call_args.args[0]
        self.assertEqual(command[command.index("--system-prompt") + 1], "You are a second marker.")
        self.assertEqual(command[command.index("--tools") + 1], "")
        self.assertEqual(command[command.index("--setting-sources") + 1], "")
        self.assertIn("--no-session-persistence", command)
        self.assertEqual(called.call_args.kwargs["input"], "the packet")
        self.assertEqual((got["text"], got["cost_usd"], got["usage"]["output_tokens"], got["error"]), ('{"second": []}', 0.0123, 40, None))

    def test_signed_out_stops_and_a_reply_that_is_not_json_is_an_error(self):
        out = json.dumps({"is_error": True, "result": "Not logged in · Please run /login"})
        with mock.patch.object(claude_code.subprocess, "run", return_value=self.ran(out)), mock.patch.object(claude_code, "program", return_value="claude"):
            with self.assertRaises(claude_code.SignedOut):
                claude_code.once("m", {}, Path("/w"), "m", "medium", "s")
        with mock.patch.object(claude_code.subprocess, "run", return_value=self.ran("oops")), mock.patch.object(claude_code, "program", return_value="claude"):
            self.assertTrue(claude_code.once("m", {}, Path("/w"), "m", "medium", "s")["error"].startswith("no JSON"))


if __name__ == "__main__":
    unittest.main()
