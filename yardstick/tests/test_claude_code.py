import json
import queue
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


class Waiting(unittest.TestCase):
    def test_the_long_wait_is_only_for_a_final_answer_that_has_not_come(self):
        result = {"type": "result", "total_cost_usd": 1.0, "usage": {}, "session_id": "s"}
        ended = {"type": "system", "subtype": "task_notification", "status": "completed", "task_id": "t"}
        clock = [0.0]

        def nothing_more(timeout):
            clock[0] += timeout
            raise queue.Empty

        for lines, least, most in (([ended, result], 10, 30), ([result, ended], 180, 200)):
            talk = conversation([])
            talk.background, told = {"t"}, list(lines)
            talk.lines = mock.Mock(get=lambda timeout: told.pop(0) if told else nothing_more(timeout))
            clock[0] = 0.0
            with mock.patch.object(claude_code.time, "monotonic", lambda: clock[0]):
                talk._collect(timeout=3600, quiet_after_background=180)
            self.assertTrue(least <= clock[0] <= most, clock[0])
        talk = conversation([])
        talk.ended, talk.lines = True, mock.Mock(get=nothing_more)
        clock[0] = 0.0
        with mock.patch.object(claude_code.time, "monotonic", lambda: clock[0]):
            talk.wait_background()
        self.assertLessEqual(clock[0], 30)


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


if __name__ == "__main__":
    unittest.main()
