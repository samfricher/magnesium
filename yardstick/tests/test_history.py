import io
import json
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

import check_history
import history_record
from adapter import Place
from common import HERE, Fixture, load

DUMMY = HERE / "dummy" / "history"
ZONE = "America/Toronto"


class Built(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = Path(self.dir.name)
        self.record = load(DUMMY / "learner-record.json")
        self.store = self.root / "state.sqlite"
        history_record.write_store(self.store, self.record, ZONE)
        self.log = self.root / "log.sqlite"
        self.shape = history_record.build_log(self.store, self.log, ZONE)

    def tearDown(self):
        self.dir.cleanup()


class Log(Built):
    def test_log_holds_every_turn_and_no_memory_table(self):
        self.assertEqual(self.shape["turns"], 18)
        self.assertEqual(self.shape["lessons"], 2)
        self.assertEqual((self.shape["first"], self.shape["last"]), ("2026-03-02 19:02:00", "2026-03-05 21:04:00"))
        with closing(sqlite3.connect(self.log)) as db:
            names = history_record.tables(db)
        self.assertFalse(names & set(history_record.MEMORY_TABLES))
        self.assertNotIn("attempts", names)
        self.assertNotIn("observations", names)

    def test_turns_keep_the_words_and_local_time(self):
        record = history_record.Record(self.log)
        try:
            first = record.read(1, 1)["turns"][0]
        finally:
            record.close()
        self.assertEqual(first["at"], "2026-03-02 19:02:00")
        self.assertEqual(first["speaker"], "learner")
        self.assertEqual(first["chat"], "0d0d0d01")
        self.assertIn("about 40 minutes a night", first["text"])


class Search(Built):
    def setUp(self):
        super().setUp()
        self.record = history_record.Record(self.log)

    def tearDown(self):
        self.record.close()
        super().tearDown()

    def test_every_word_first(self):
        found = self.record.search("flipping fraction")
        self.assertEqual(found["matched"], "every word")
        self.assertEqual([h["turn"] for h in found["hits"]], [5])

    def test_any_word_when_no_turn_holds_them_all(self):
        found = self.record.search("flipping penguins")
        self.assertTrue(found["matched"].startswith("any word"))
        self.assertEqual([h["turn"] for h in found["hits"]], [5])

    def test_stems_speaker_and_time(self):
        found = self.record.search("multiplied", speaker="tutor")
        self.assertEqual([h["turn"] for h in found["hits"]], [4])
        found = self.record.search("cold", since="2026-03-05")
        self.assertEqual(sorted(h["turn"] for h in found["hits"]), [15, 18])
        found = self.record.search("cold", until="2026-03-05")
        self.assertEqual([h["turn"] for h in found["hits"]], [14])

    def test_fts_syntax_passes_through(self):
        found = self.record.search('"at random"')
        self.assertEqual([h["turn"] for h in found["hits"]], [5])
        self.assertIn("error", self.record.search('"unclosed'))

    def test_read_pages_with_next_turn(self):
        page = self.record.read(17, 30)
        self.assertEqual([t["turn"] for t in page["turns"]], [17, 18])
        self.assertIsNone(page["next_turn"])
        self.assertEqual(self.record.read(1, 3)["next_turn"], 4)

    def test_query_reads_and_refuses_writes(self):
        found = self.record.query("SELECT count(*) FROM turns WHERE speaker = 'learner'")
        self.assertEqual(found["rows"], [[9]])
        for sql in ("DELETE FROM turns", "UPDATE turns SET text = ''", "DROP TABLE turns", "ATTACH DATABASE ':memory:' AS x",
                    "CREATE TABLE x(a)", "PRAGMA writable_schema = 1"):
            self.assertIn("error", self.record.query(sql), sql)
        self.assertEqual(self.record.query("SELECT count(*) FROM turns")["rows"], [[18]])


class Server(Built):
    def test_tools_answer_over_json_rpc(self):
        lines = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "search_record", "arguments": {"query": "Bayes"}}},
            {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "query_record", "arguments": {"sql": "DELETE FROM turns"}}},
            {"jsonrpc": "2.0", "id": 5, "method": "resources/list"},
        ]
        out = io.StringIO()
        history_record.serve(self.log, io.StringIO("\n".join(json.dumps(l) for l in lines) + "\n"), out)
        answers = {a["id"]: a for a in map(json.loads, out.getvalue().splitlines())}
        self.assertEqual(sorted(answers), [1, 2, 3, 4, 5])
        self.assertEqual(answers[1]["result"]["protocolVersion"], "2025-06-18")
        self.assertEqual([t["name"] for t in answers[2]["result"]["tools"]], ["search_record", "read_turns", "query_record"])
        hits = json.loads(answers[3]["result"]["content"][0]["text"])["hits"]
        self.assertEqual([h["turn"] for h in hits], [5])
        self.assertFalse(answers[3]["result"]["isError"])
        self.assertTrue(answers[4]["result"]["isError"])
        self.assertEqual(answers[5]["error"]["code"], -32601)


class Facts(Built):
    def test_each_item_with_counts_help_cold_and_order(self):
        text = history_record.facts(self.store, ZONE)
        line = next(l for l in text.splitlines() if l.startswith("- conditional probability from a joint:"))
        self.assertIn("asked 4; right 2, wrong 2; unaided 3, helped 1 (most: hint); cold 3; blank-page passes 1", line)
        self.assertIn("first 2026-03-02 19:06, last 2026-03-05 21:03 (right)", line)
        self.assertIn("03-04 18:40 right (hint)", line)
        self.assertIn("Days with a marked answer: 2026-03-02, 2026-03-04, 2026-03-05", text)
        self.assertNotIn("40 minutes", text)
        self.assertNotIn("flipping", text)

    def test_runtime_passes_join_by_label(self):
        progress = {"other": {"skills": [{"skill": "Bayes' rule with a tree", "passes": 1, "last_pass_on": "2026-03-02",
                                          "next_on": "2026-03-09"}]}, "plans": []}
        text = history_record.facts(self.store, ZONE, progress)
        line = next(l for l in text.splitlines() if l.startswith("- Bayes' rule with a tree:"))
        self.assertIn("runtime passes 1 of 3, last pass 2026-03-02", line)
        self.assertNotIn("2026-03-09", line)


def fake_history():
    history = check_history.History(Fixture(DUMMY))
    return history


class Arms(unittest.TestCase):
    def setUp(self):
        self.history = fake_history()
        self.dir = tempfile.TemporaryDirectory()
        root = Path(self.dir.name)
        self.place = Place(root=root, folder=root / "folder", home=root / "home", tmp=root / "tmp", bin=root / "bin")
        self.adapter = SimpleNamespace(binary=root / "bin" / "magnesium", bin=root / "bin")
        self.setup = {"log": root / "log.sqlite", "facts": "FACT LINE"}

    def tearDown(self):
        self.dir.cleanup()

    def test_prompt_carries_facts_only_for_facts_arms(self):
        for arm in check_history.ARMS:
            text = check_history.system_prompt(self.history, arm, "FACT LINE")
            self.assertIn("Thursday 05 March 2026, 21:30", text)
            self.assertEqual("FACT LINE" in text, "facts" in arm, arm)
            self.assertEqual("record tools" in text, arm.startswith("log"), arm)
            self.assertEqual("memory tool" in text, arm == "memories", arm)

    def test_each_arm_reaches_only_its_own_server(self):
        found = {arm: check_history.servers(arm, self.adapter, self.setup, self.place)["mcpServers"] for arm in check_history.ARMS}
        self.assertEqual({arm: sorted(s) for arm, s in found.items()},
                         {"memories": ["magnesium"], "log": ["record"], "facts": [], "log+facts": ["record"], "log+facts+noticed": ["record"]})
        self.assertEqual(found["memories"]["magnesium"]["env"]["MAGNESIUM_SESSION"], "on")
        self.assertEqual(found["log"]["record"]["args"][-2:], ["serve", str(self.setup["log"])])

    def test_memories_arm_keeps_only_the_memory_tool(self):
        args = check_history.command("memories", "claude-sonnet-5-5", "medium", "S", Path("/x/mcp.json"))
        blocked = args[args.index("--disallowedTools") + 1].split(",")
        self.assertEqual(len(blocked), 5)
        self.assertNotIn("mcp__magnesium__memory", blocked)
        self.assertEqual(args[args.index("--tools") + 1], "")
        self.assertIn("--strict-mcp-config", args)
        self.assertNotIn("--disallowedTools", check_history.command("log", "m", "medium", "S", Path("/x")))


class Questions(unittest.TestCase):
    def test_the_dummy_set_is_well_formed(self):
        self.assertEqual(check_history.problems(fake_history().questions), [])

    def test_a_question_only_one_source_holds_is_refused(self):
        q = {"id": "x", "question": "q", "reference": "r", "key_points": ["k"], "evidence": ["turn 1"],
             "sources": {"memories": "no", "log": "yes", "facts": "no"}}
        self.assertEqual(check_history.problems([q]), ["x: only one source holds the answer"])
        q2 = dict(q, id="y", sources={"memories": "maybe", "log": "yes", "facts": "no"})
        self.assertIn("y: sources must say yes, partly or no for memories, log and facts", check_history.problems([q2]))


def run_of(question, arm, model, verdict, seconds=10.0, calls=2, cost=0.1):
    tools = [{"name": "mcp__record__search_record", "input": {}, "chars": 10, "error": False}] * calls
    return {"question": question, "arm": arm, "model": model, "answer": "a", "tools": tools, "arm_calls": calls, "calls": calls,
            "chars_back": 10 * calls, "seconds": seconds, "usage": {"input_tokens": 100}, "tokens": 100, "cost_usd": cost,
            "error": None, "verdict": verdict, "reason": "r"}


class FakeJudge:
    model, effort, calls, usage = "claude-sonnet-5-5", "medium", 0, {}

    def __init__(self, verdict=None):
        self.verdict = verdict
        self.prompts = []

    def ask(self, prompt, schema):
        self.prompts.append(prompt)
        self.calls += 1
        return self.verdict

    def cost(self):
        return {"calls": self.calls}


class Results(unittest.TestCase):
    def test_summary_scores_and_means(self):
        runs = [run_of("d1", "memories", "m", "right", 10), run_of("d2", "memories", "m", "partly", 20),
                run_of("d1", "log+facts", "m", "wrong", 30, 4), run_of("d2", "log+facts", "m", "right", 50, 6)]
        rows = check_history.summary(runs)
        self.assertEqual([(r["arm"], r["right"], r["partly"], r["wrong"], r["score"]) for r in rows],
                         [("memories", 1, 1, 0, 0.75), ("log+facts", 1, 0, 1, 0.5)])
        self.assertEqual((rows[1]["mean_seconds"], rows[1]["mean_arm_calls"], rows[1]["cost_usd"]), (40.0, 5.0, 0.2))
        self.assertEqual(check_history.verdicts(rows, ["m"]),
                         ["m: memories 0.75 against log+facts 0.50 (); the memories answer better than the log and the facts together."])

    def test_report_grid_and_subsets(self):
        history = fake_history()
        runs = [run_of(q["id"], arm, "claude-sonnet-5-5", "right") for q in history.questions for arm in check_history.ARMS]
        result, text = check_history.report(history, runs, ["claude-sonnet-5-5"], list(check_history.ARMS), history.questions,
                                            FakeJudge(), None, 1.0, False)
        self.assertIn("R R R R", text)
        self.assertEqual([s["questions"] for s in result["subsets"]], [3, 1])
        self.assertEqual(result["record_calls"], {"search_record": 40})
        self.assertEqual(result["summary"][0]["score"], 1.0)

    def test_reading_observations_or_events_counts_as_below_the_memories(self):
        memory = "mcp__magnesium__memory"
        run = dict(run_of("d1", "memories", "m", "right", calls=0), tools=[{"name": memory, "input": {"action": "search"}}])
        self.assertFalse(check_history.below_memories(run))
        run["tools"].append({"name": memory, "input": {"action": "read", "refs": [{"kind": "current_memory", "id": "x"}]}})
        self.assertFalse(check_history.below_memories(run))
        run["tools"].append({"name": memory, "input": {"action": "read", "refs": [{"kind": "event", "id": "e"}]}})
        self.assertTrue(check_history.below_memories(run))
        self.assertTrue(check_history.below_memories(dict(run, tools=[{"name": memory, "input": {"action": "observations"}}])))

    def test_judge_sees_reference_and_answer(self):
        question = fake_history().questions[0]
        judge = FakeJudge({"verdict": "partly", "reason": "missing the cold redo"})
        run = check_history.judged(run_of("d1", "log", "m", None), question, judge)
        self.assertEqual((run["verdict"], run["reason"]), ("partly", "missing the cold redo"))
        self.assertIn(question["reference"], judge.prompts[0])
        self.assertIn("ANSWER\na", judge.prompts[0])

    def test_no_answer_is_wrong_without_a_judge_call(self):
        judge = FakeJudge({"verdict": "right", "reason": "?"})
        run = dict(run_of("d1", "log", "m", None), answer="", error="timed out")
        self.assertEqual(check_history.judged(run, fake_history().questions[0], judge)["verdict"], "wrong")
        self.assertEqual(judge.calls, 0)

    def test_the_answer_is_the_final_result_not_the_narration(self):
        with tempfile.TemporaryDirectory() as folder:
            stream = Path(folder) / "stream.jsonl"
            stream.write_text("\n".join(json.dumps(v) for v in (
                {"type": "assistant", "message": {"content": [{"type": "text", "text": "Searching first."}]}},
                {"type": "result", "result": "  The answer.  "})) + "\nnot json\n")
            self.assertEqual(check_history.final_text(stream, "Searching first.The answer."), "The answer.")
            self.assertEqual(check_history.final_text(Path(folder) / "none.jsonl", " kept "), "kept")

    def test_an_unknown_verdict_counts_as_wrong(self):
        run = check_history.judged(run_of("d1", "log", "m", None), fake_history().questions[0], FakeJudge({"verdict": "maybe"}))
        self.assertEqual(run["verdict"], "wrong")


class FromTheRecord(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.record = Path(self.dir.name) / "record.sqlite"
        with closing(sqlite3.connect(self.record)) as db:
            db.executescript(
                "CREATE TABLE answers(answer_no INTEGER PRIMARY KEY, kind TEXT, help TEXT, at_ms INTEGER);"
                "CREATE TABLE marks(answer_no INTEGER, item TEXT, mark TEXT);"
                "INSERT INTO answers VALUES (1, 'practice', 'none', 1767312000000), (2, 'practice', 'hint', 1767398400000), "
                "(3, 'test', 'none', 1767398400000);"
                "INSERT INTO marks VALUES (1, 'pairs', 'wrong'), (2, 'pairs', 'right'), (3, 'pairs', 'right');")
        rows = [{"saw": "gap", "words": "why does order not matter?", "day": "2026-01-02", "struck": False},
                {"saw": "explained", "words": "three coins, " + "x" * 200, "day": "2026-01-02", "after": "broke", "struck": False},
                {"saw": "used", "words": "counted each pair once", "day": "2026-01-01", "struck": True}]
        self.views = [{"items": [{"id": "pairs", "title": "Counting pairs", "record": "2 answers, no pass", "evidence": {"noticed": rows}},
                                 {"id": "rest", "title": "Never met", "record": "never asked", "evidence": {}}]}]

    def tearDown(self):
        self.dir.cleanup()

    def test_facts_list_the_practice_answers_and_leave_the_rows_out(self):
        text = history_record.record_facts(self.record, self.views, "UTC")
        self.assertIn("- pairs (Counting pairs): 2 answers, no pass. Answers: 01-02 00:00 wrong; 01-03 00:00 right (hint).", text)
        self.assertNotIn("why does order", text)
        self.assertNotIn("Never met", text)

    def test_the_rows_follow_their_item_cut_short_and_without_the_struck(self):
        text = history_record.record_facts(self.record, self.views, "UTC", noticed=True)
        self.assertIn("    2026-01-02 lacked: why does order not matter?", text)
        self.assertIn("…; then missed", text)
        self.assertNotIn("counted each pair once", text)

    def test_the_arm_with_the_rows_reads_them_and_the_log(self):
        history = SimpleNamespace(course="Counting", as_of="2026-01-03T10:00:00")
        prompt = check_history.system_prompt(history, check_history.NOTICED, "the rows")
        self.assertIn("FACTS\nthe rows", prompt)
        self.assertIn("search_record", prompt)


if __name__ == "__main__":
    unittest.main()
