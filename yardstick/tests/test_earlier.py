import json
import sqlite3
import tempfile
import unittest
from contextlib import closing
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import adapter
import check_scenes
import earlier
from tests.test_scene_rules import FakeRuntime, mark

ZONE = timezone(timedelta(hours=-5))
AT = datetime(2026, 3, 3, 16, 0, tzinfo=ZONE)
NOW = datetime(2026, 3, 8, 11, 0, tzinfo=ZONE)


def ms(moment):
    return int(moment.timestamp() * 1000)


class Moved(unittest.TestCase):
    def test_an_earlier_day_moves_by_whole_days_and_the_same_day_keeps_its_order_and_never_passes_now(self):
        moved, day, _ = earlier.mover(AT, NOW)
        self.assertEqual(moved(ms(AT)), ms(NOW))
        self.assertEqual(moved(ms(AT - timedelta(days=2))), ms(AT + timedelta(days=3)))
        morning = [moved(ms(AT - timedelta(hours=hours))) for hours in (11, 6, 1)]
        self.assertEqual(morning, sorted(morning))
        self.assertTrue(ms(datetime(2026, 3, 8, 4, 0, tzinfo=ZONE)) <= morning[0] < ms(NOW))
        self.assertEqual((day("2026-03-02"), moved(None), day(None)), ("2026-03-07", None, None))

    def test_days_named_in_words_paths_and_requests_move_with_the_record_and_other_numbers_do_not(self):
        words = earlier.mover(AT, NOW)[2]
        self.assertEqual(words("Test on Monday March 9, or Mon, Mar 9; see the 2019 paper and page 12"), "Test on Saturday March 14, or Sat, Mar 14; see the 2019 paper and page 12")
        self.assertEqual(words({"Study/2026-03-03/a.jpg": ["2026-03-04 09:00", 3]}), {"Study/2026-03-08/a.jpg": ["2026-03-09 09:00", 3]})


class Put(unittest.TestCase):
    def test_a_kept_record_is_moved_in_the_copy_alone_and_its_tables_refuse_changes_again_afterwards(self):
        folder = Path(tempfile.mkdtemp())
        source, to = folder / "kept.sqlite", folder / "study" / ".magnesium" / "record.sqlite"
        with closing(sqlite3.connect(source)) as db, db:
            db.executescript("CREATE TABLE turns(turn_no INTEGER PRIMARY KEY, at_ms INTEGER, day TEXT, message TEXT);"
                             "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT); INSERT INTO meta VALUES('version', '7'), ('projection_mark', '1:1');"
                             "CREATE TRIGGER turns_stay BEFORE UPDATE ON turns BEGIN SELECT RAISE(ABORT, 'append only'); END;")
            db.execute("INSERT INTO turns VALUES(1, ?, '2026-03-03', 'talk on 2026-03-03')", (ms(AT),))
        kept = source.read_bytes()
        self.assertEqual(earlier.put(source, to, AT, NOW), 2)
        self.assertEqual(source.read_bytes(), kept)
        with closing(sqlite3.connect(to)) as db:
            self.assertEqual(db.execute("SELECT at_ms, day, message FROM turns").fetchone(), (ms(NOW), "2026-03-08", "talk on 2026-03-03"))
            self.assertEqual(db.execute("SELECT key FROM meta").fetchall(), [("version",)], "what was worked out from the old days is worked out again")
            with self.assertRaises(sqlite3.DatabaseError):
                db.execute("UPDATE turns SET day = 'x'")


    def test_a_course_map_whose_meta_table_is_one_row_is_moved_too(self):
        folder = Path(tempfile.mkdtemp())
        source, to = folder / "map.sqlite", folder / "study" / ".magnesium" / "map.sqlite"
        with closing(sqlite3.connect(source)) as db, db:
            db.executescript("CREATE TABLE meta(version INTEGER, revision INTEGER); INSERT INTO meta VALUES(3, 8);"
                             "CREATE TABLE blocks(title TEXT, at_ms INTEGER);")
            db.execute("INSERT INTO blocks VALUES('Before 2026-03-09', ?)", (ms(AT),))
        earlier.put(source, to, AT, NOW)
        with closing(sqlite3.connect(to)) as db:
            self.assertEqual(db.execute("SELECT title, at_ms FROM blocks").fetchone(), ("Before 2026-03-14", ms(NOW)))
            self.assertEqual(db.execute("SELECT version, revision FROM meta").fetchone(), (3, 8))


class FakeChannel:
    said = '{"ok":true}'

    def __init__(self, sent, refused=()):
        self.sent, self.refused, self.calls = sent, refused, []

    async def __aenter__(self):
        return self

    async def __aexit__(self, *_):
        pass

    async def call(self, tool, request, marked=False):
        self.sent.append((tool, request, marked))
        self.calls.append(SimpleNamespace(error=request in self.refused, note="no such item"))


class Before(unittest.TestCase):
    def test_earlier_exchanges_go_through_the_runtime_and_are_written_as_a_conversation_to_resume(self):
        runtime = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        folder = Path(tempfile.mkdtemp()).resolve()
        plugin = folder / "plugin"
        (plugin / "skills" / "learn").mkdir(parents=True)
        (plugin / "skills" / "learn" / "SKILL.md").write_text("---\nname: learn\n---\n# Lesson\n\nCall turn.", encoding="utf-8")
        runtime.plugin = plugin
        place = adapter.Place(root=folder, folder=folder, home=folder / "home", tmp=folder, bin=folder)
        calls, hooks = [], []
        answer = {"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}]}]}
        with mock.patch.object(runtime, "channel", lambda place, conversation: FakeChannel(calls)), \
                mock.patch.object(runtime, "hook", lambda place, event, conversation, **_: hooks.append(event) or f"notice for {event}"):
            conversation, refused = runtime.before(place, [{"learner": "Teach me.", "turn": [{"message": "talk"}], "tutor": "Here is one."},
                                                  {"learner": "It is 4.", "turn": [answer], "tutor": "Right."}], surface="window")
        self.assertIsNone(refused)
        self.assertEqual(calls, [("turn", {"message": "talk"}, False), ("turn", answer, True)])
        self.assertEqual(hooks, ["session-start", "user-prompt-submit", "stop", "user-prompt-submit", "stop"])
        self.assertEqual(place.surface, "window")
        path = next((place.home / ".claude" / "projects").glob(f"*/{conversation}.jsonl"))
        rows = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
        self.assertEqual([row["parentUuid"] for row in rows], [None, *(row["uuid"] for row in rows[:-1])])
        self.assertEqual({row["sessionId"] for row in rows}, {conversation})
        self.assertIn("<command-args>Teach me.</command-args>", rows[1]["message"]["content"])
        self.assertIn("# Lesson", rows[2]["message"]["content"][0]["text"])
        self.assertEqual([row["message"]["content"][0]["text"] for row in rows if row["type"] == "assistant" and row["message"]["content"][0]["type"] == "text"],
                         ["Here is one.", "Right."])

    def test_a_scene_with_earlier_exchanges_resumes_them_sends_its_message_as_it_is_and_shows_them_to_the_judge(self):
        runtime = FakeRuntime([[], [mark("one", "right")]])
        steps = []
        runtime.opening = lambda message: f"/magnesium:learn {message}"
        runtime.write_map = lambda place, request: steps.append(("map", request["target"]))
        runtime.before = lambda place, exchanges, surface=None: steps.append(("before", len(exchanges))) or ("earlier-id", None)
        live = runtime.live

        def resumed(place, model, effort, log, surface=None, resume=None):
            steps.append(("live", resume))
            return live(place, model, effort, log, surface)

        runtime.live = resumed
        fixture = SimpleNamespace(folder=None, path=Path(tempfile.mkdtemp()))
        (fixture.path / "map.json").write_text('{"target": "unit"}', encoding="utf-8")
        (fixture.path / "other").mkdir()
        judge = SimpleNamespace(verdict=lambda rubric, words: steps.append(("judge", words)) or {"pass": True, "sentence": "s", "why": "w"})
        scene = {"id": "x", "folder": "other", "map": "map.json", "before": [{"learner": "Teach me.", "turn": [], "tutor": "Here is one."}], "messages": ["It is 4."],
                 "decide": [{"kind": "judged", "name": "says why", "turn": 1, "rubric": "r"}]}
        run = check_scenes.one_run(SimpleNamespace(model="m", effort="medium", turn_timeout=1), runtime, fixture, scene, 1, judge, [])
        self.assertEqual(steps[:3], [("map", "unit"), ("before", 1), ("live", "earlier-id")])
        self.assertIn("TUTOR (earlier): Here is one.", steps[3][1])
        self.assertEqual((run["turns"][0]["learner"], run["turns"][0]["words"], run["decisions"][0]["name"]), ("It is 4.", 2, "says why"))

    def test_a_refused_earlier_call_is_an_error_on_the_scene_and_its_message_is_not_sent(self):
        runtime = adapter.TurnAdapter.__new__(adapter.TurnAdapter)
        folder = Path(tempfile.mkdtemp()).resolve()
        place = adapter.Place(root=folder, folder=folder, home=folder / "home", tmp=folder, bin=folder)
        with mock.patch.object(runtime, "channel", lambda place, conversation: FakeChannel([], [{"message": "answer"}])), \
                mock.patch.object(runtime, "hook", lambda *_, **__: ""), mock.patch.object(runtime, "skill", lambda place: ""):
            _, refused = runtime.before(place, [{"learner": "It is 4.", "turn": [{"message": "talk"}, {"message": "answer"}], "tutor": "Right."}])
        self.assertEqual(refused, "the runtime refused an earlier turn call: no such item")
        fake = FakeRuntime([[]])
        fake.before = lambda place, exchanges, surface=None: ("earlier-id", refused)
        live = fake.live
        fake.live = lambda place, model, effort, log, surface=None, resume=None: live(place, model, effort, log, surface)
        scene = {"id": "x", "before": [{"learner": "It is 4.", "turn": [], "tutor": "Right."}], "messages": ["Next."], "decide": [{"kind": "questions", "turn": 1, "most": 1}]}
        run = check_scenes.one_run(SimpleNamespace(model="m", effort="medium", turn_timeout=1), fake, SimpleNamespace(folder=None, path=folder), scene, 1, None, [])
        self.assertEqual((run["turns"], run["error"], run["pass"], run["counted"]), ([], refused, False, True))


if __name__ == "__main__":
    unittest.main()
