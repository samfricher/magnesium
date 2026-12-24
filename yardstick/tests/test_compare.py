import contextlib
import io
import os
import sqlite3
import sys
import tempfile
import unittest
from contextlib import closing
from itertools import combinations
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import compare
import model
import plan_check
import reviewer
import situation
import story
from common import Fixture, load, save
from reviewer import Pair, Side


def side(name, text="the tutor asks what a wire carries"):
    return Side(name, text)


def verdict(better="B", by="a lot", quote="what a wire carries", where=None, helps=True, **more):
    return {"points": [{"side": where or (better if better != "neither" else "A"), "helps": helps, "quote": quote, "why": "w"}], "better": better, "by": by, "because": "b"} | more


def row(lean, same=False, first="old-1", second="new-1"):
    return {"lean": lean, "same": same, "first": first, "second": second}


class Situations(unittest.TestCase):
    def test_the_ordinary_day_always_runs_and_an_aim_counts_as_main(self):
        known = situation.situations()
        self.assertEqual(list(compare.chosen(["behind"], None, False, known)), ["ordinary-day", "behind"])
        self.assertEqual(compare.chosen(None, "curious", False, known)["curious"]["group"], "main")
        self.assertEqual(known["curious"]["group"], "secondary")
        self.assertEqual(len(compare.chosen(None, None, True, known)), len(known))
        with self.assertRaises(SystemExit):
            compare.chosen(["no-such-day"], None, False, known)

    def test_every_situation_says_what_the_player_needs(self):
        for one in situation.situations().values():
            self.assertTrue({"name", "group", "days", "minutes", "misses", "turns", "story", "act", "opens"} <= set(one), one["name"])
            self.assertIn(one["group"], compare.RUNS)
            self.assertLess((one.get("away") or {"days": 0})["days"], one["days"])

    def test_every_lesson_of_a_situation_has_its_share_of_misses(self):
        known = situation.situations()
        hands = [situation.dealt(known["ordinary-day"], run) for run in range(1, 60)]
        self.assertEqual(hands[0], situation.dealt(known["ordinary-day"], 1))
        self.assertGreater(len({tuple(hand) for hand in hands}), 10)
        self.assertEqual({hand.count("right") for hand in hands}, {2, 3})
        self.assertNotIn("right", situation.dealt(known["still-confused"], 1))
        self.assertTrue(all(situation.dealt(known["well-ahead"], run).count("right") >= 4 for run in range(1, 60)))

    def test_the_learner_is_told_the_part_and_the_lesson_but_no_version(self):
        with mock.patch.object(model, "ask", return_value={"answers": True, "words": "two"}) as ask:
            situation.next_words(situation.situations()["still-confused"], 1, 2, [{"learner": "hi", "tutor": "What is {x}?"}], model.SONNET)
        prompt = ask.call_args.args[0]
        self.assertIn("TUTOR: What is {x}?", prompt)
        self.assertNotRegex(prompt, r"\b(old|new) version\b")

    def test_what_was_said_is_read_from_the_window(self):
        told = situation.heard([{"kind": "send", "text": "hi"}, {"kind": "reply", "text": "Hello.", "ok": True}, {"kind": "marked", "mark": {"a": "wrong"}},
                                {"kind": "reply", "text": "", "ok": False, "error": "cut off"}])
        self.assertEqual((told["tutor"], told["marks"], told["failed"]), ("Hello.", [{"a": "wrong"}], ["cut off"]))


class Reviewing(unittest.TestCase):
    def test_every_run_meets_every_other_and_sides_change_places(self):
        old, new = [side(f"old-{n}") for n in (1, 2, 3)], [side(f"new-{n}") for n in (1, 2, 3)]
        pairs = reviewer.pairs_of(old, new)
        self.assertEqual(len({frozenset((p.first.name, p.second.name)) for p in pairs}), 15)
        self.assertEqual(sum(p.same for p in pairs), 6)
        self.assertIn(sum(p.first.name.startswith("new") for p in pairs if not p.same), (4, 5))
        flipped = {(p.first.name, p.second.name) for p in reviewer.pairs_of(old, new, 1)}
        self.assertEqual(flipped, {(p.second.name, p.first.name) for p in pairs})

    def test_the_reviewer_is_not_told_which_side_is_new(self):
        with tempfile.TemporaryDirectory() as root, mock.patch.object(model, "ask", return_value=verdict(a_in_part=True, b_in_part=True)) as ask:
            reviewer.ask("lesson", reviewer.LESSON.format(story="A story."), Pair(side("old-1"), side("new-1"), False), Path(root))
        for name in ("old-1", "new-1"):
            self.assertNotIn(name, ask.call_args.args[0])

    def test_a_same_version_pair_reads_like_any_other(self):
        prompts = []
        with tempfile.TemporaryDirectory() as root, mock.patch.object(model, "ask", side_effect=lambda prompt, *_: prompts.append(prompt) or verdict(a_in_part=True, b_in_part=True)):
            for same in (True, False):
                reviewer.ask("lesson", "case", Pair(side("x"), side("y"), same), Path(root) / str(same))
        self.assertEqual(prompts[0], prompts[1])

    def test_a_quote_has_to_stand_in_the_side_it_is_said_of(self):
        self.assertTrue(reviewer.stands_in("What a **wire** ... no current", "What a wire\ncarries when no current flows"))
        self.assertFalse(reviewer.stands_in("what a pipe carries", "what a wire carries"))
        self.assertFalse(reviewer.stands_in("...", "what a wire carries"))
        pair = Pair(side("old-1", "alpha beta gamma"), side("new-1", "delta epsilon zeta"), False)
        backed = reviewer.checked(verdict("B", quote="delta epsilon"), pair)
        self.assertEqual((backed["lean"], backed["unbacked"]), (2, False))
        borrowed = reviewer.checked(verdict("B", quote="alpha beta"), pair)
        self.assertEqual((borrowed["lean"], borrowed["unbacked"]), (0, True))
        against = reviewer.checked(verdict("B", quote="alpha beta", where="A", helps=False), pair)
        self.assertEqual(against["lean"], 2)

    def test_a_win_counts_for_the_version_and_not_for_the_place(self):
        self.assertEqual(reviewer.toward({"new-1"}, [row(2)]), [2])
        self.assertEqual(reviewer.toward({"new-2"}, [row(2, first="new-2", second="old-2")]), [-2])


def played(worth, out=()):
    size = lambda gap: max(-2, min(2, gap))
    return [row(size(worth[b] - worth[a]), same=a[:3] == b[:3], first=a, second=b) | {"a_in_part": a not in out, "b_in_part": b not in out} for a, b in combinations(worth, 2)]


class Settling(unittest.TestCase):
    def test_a_gain_that_no_other_sorting_matches_is_better(self):
        self.assertEqual(reviewer.settle(played({"old-1": 0, "old-2": 0, "old-3": 1, "new-1": 2, "new-2": 2, "new-3": 3})).verdict, "better")
        self.assertEqual(reviewer.settle(played({"old-1": 2, "old-2": 2, "old-3": 3, "new-1": 0, "new-2": 0, "new-3": 1})).verdict, "worse")

    def test_a_gain_that_another_sorting_matches_is_luck(self):
        told = reviewer.settle(played({"old-1": 0, "old-2": 2, "old-3": 1, "new-1": 2, "new-2": 0, "new-3": 2}))
        self.assertEqual((told.verdict, told.enough), ("unsettled", True))
        self.assertEqual(reviewer.settle(played(dict.fromkeys(("old-1", "old-2", "old-3", "new-1", "new-2", "new-3"), 0))).verdict, "unsettled")

    def test_a_learner_who_left_the_part_takes_the_lesson_out(self):
        worth = {"old-1": 0, "old-2": 0, "old-3": 0, "new-1": 2, "new-2": 2, "new-3": 2}
        told = reviewer.settle(played(worth, out={"new-3"}))
        self.assertEqual((told.verdict, told.out), ("unsettled", ["new-3"]))
        self.assertFalse(told.enough)

    def test_more_runs_do_not_raise_the_bar(self):
        worth = {"old-1": 1, "old-2": 2, "old-3": 0, "old-4": 2, "old-5": 3, "new-1": 2, "new-2": 3, "new-3": 3, "new-4": 4, "new-5": 4}
        told = reviewer.settle(played(worth))
        self.assertGreater(sum(abs(other) >= abs(sum(told.real)) for other in told.others), 2)
        self.assertLessEqual(told.chance, reviewer.CHANCE)
        self.assertEqual(told.verdict, "better")

    def test_a_gain_in_one_main_situation_does_not_pay_for_a_loss_in_another(self):
        up = {"old-1": 0, "old-2": 0, "old-3": 1, "new-1": 2, "new-2": 2, "new-3": 3}
        gain, loss = reviewer.settle(played(up)), reviewer.settle(played({name: 3 - worth for name, worth in up.items()}))
        still = reviewer.settle(played(dict.fromkeys(up, 0)))
        self.assertEqual((reviewer.overall({"a": gain, "b": loss}).verdict, reviewer.overall({"a": gain, "b": loss}).why), ("unsettled", "split"))
        self.assertEqual(reviewer.overall({"a": gain}).verdict, "better")
        self.assertEqual(reviewer.overall({"a": still}).verdict, "unsettled")

    def test_one_situation_that_moves_among_many_does_not_decide(self):
        gain = reviewer.settle(played({"old-1": 0, "old-2": 0, "old-3": 0, "new-1": 1, "new-2": 1, "new-3": 1}))
        mixed = [{"old-1": 0, "old-2": 2, "old-3": 1, "new-1": 1, "new-2": 0, "new-3": 2}, {"old-1": 2, "old-2": 0, "old-3": 1, "new-1": 0, "new-2": 2, "new-3": 0}]
        others = {str(n): reviewer.settle(played(worth)) for n, worth in enumerate(mixed * 2)}
        self.assertEqual(gain.verdict, "better")
        whole = reviewer.overall({"a": gain, **others})
        self.assertEqual((whole.verdict, whole.why, whole.up), ("unsettled", "alone", ["a"]))

    def test_a_secondary_situation_warns_and_never_decides(self):
        worse = reviewer.settle(played({"old-1": 2, "old-2": 2, "new-1": 0, "new-2": 0}))
        self.assertEqual(worse.verdict, "unsettled")
        still = reviewer.settle(played(dict.fromkeys(("old-1", "old-2", "old-3", "new-1", "new-2", "new-3"), 0)))
        tale = story.Tale({"kind": "lessons", "better_means": "m"}, {"ordinary-day": still, "curious": worse}, {"ordinary-day": [], "curious": []}, {"ordinary-day": "main", "curious": "secondary"},
                          {"ordinary-day": {}, "curious": {}}, {"ordinary-day": {}, "curious": {}})
        text = story.report(tale)
        self.assertTrue(text.startswith("# Too close to call"))
        self.assertIn("| Curious | Side case: looks worse |", text)


FACT = {"median_wait_s": 12.0, "longest_wait_s": 30.0, "failed_replies": 1, "formulas_not_drawn": ["x"], "pictures_failed": [], "wider_than_the_page": [], "window_errors": [], "next_after": "", "answers_recorded": [{"marks": {"a": "right"}, "clean": True}, {"marks": {}, "clean": False}]}


class Reports(unittest.TestCase):
    def told(self, root):
        worth = {"old-1": 0, "old-2": 0, "old-3": 0, "new-1": 2, "new-2": 2, "new-3": 2}
        rule = {"kind": "lessons", "written": "now", "better_means": "The learner does more.", "judge": "m", "runs": {"ordinary-day": 3}, "situations": {"ordinary-day": {"group": "main", "story": "s"}}}
        save(root / "rule.json", rule)
        for name in worth:
            words = "Try the next one <b>yourself</b>." if name.startswith("new") else "Here is the answer: $x^2$."
            save(root / "runs/ordinary-day" / name / "lesson.json", [{"learner": "I am lost", "tutor": words, "marks": [], "notices": [], "failed": [], "gap": None, "picture": None}])
            save(root / "runs/ordinary-day" / name / "facts.json", FACT)
            save(root / "runs/ordinary-day" / name / "done.json", {})
        rows = [r | {"better": "neither" if not r["lean"] else "B" if r["lean"] > 0 else "A", "by": "a lot", "because": "because", "unbacked": False,
                     "points": [{"side": "A" if r["first"].startswith("new") else "B", "helps": True, "quote": "Try the next one", "why": "w", "found": not r["same"]}]} for r in played(worth)]

        def ask(prompt, *_):
            self.assertIn("just before: \"I am lost\"", prompt)
            return {"headline": "it had the learner try", "differences": [{"title": "Who works", "story": "It asked.", "asked": "", "shown": [{"point": 1, "moment": "after the learner says they are lost"}, {"point": 99, "moment": "nowhere"}]}]}

        with mock.patch.object(compare, "judged", return_value=rows), mock.patch.object(model, "ask", side_effect=ask), contextlib.redirect_stdout(io.StringIO()):
            compare.main(["review", str(root), "--names", "Plain", "Asking"])
        return [(root / name).read_text() for name in ("report.md", "details.md", "report.html")]

    def test_the_report_says_who_spoke_and_when_in_plain_words(self):
        with tempfile.TemporaryDirectory() as root:
            short, long, drawn = self.told(Path(root))
        self.assertTrue(short.startswith("# Better: it had the learner try\n"))
        self.assertIn("The asking lesson was better in all 9 comparisons, each by a lot. Even the weakest asking one beat the best plain one.", short)
        self.assertIn("- After the learner says they are lost, **Asking tutor**: \"Try the next one\"", short)
        self.assertIn("replies that failed (plain: 3)", short)
        for page in (short, long, drawn.split("<body>")[1].split("<section")[0]):
            self.assertNotRegex(page, r"\b(old|new)-\d|nowhere")
        self.assertIn("### Plain lesson 1 and Asking lesson 1: Asking lesson 1 is better, by a lot", long)

    def test_the_page_stands_alone_and_shows_every_run(self):
        with tempfile.TemporaryDirectory() as root:
            drawn = self.told(Path(root))[2]
        self.assertNotRegex(drawn, r"<link|<script src|(src|href)=\"https?:|@import|<b>yourself")
        self.assertEqual(drawn.count("data-run=\""), 6)

    def test_plans_say_when_nothing_could_be_counted(self):
        tale = story.Tale({"kind": "plans", "better_means": "m"}, {}, {}, {}, {"fx": {"old-1": None, "new-1": None}}, {"fx": {}})
        self.assertIn("Nothing was counted for fx", story.counted(tale))
        fact = {"facts": {"tasks": 3}, "estimates": {"hours the learner has": 2, "hours by the plan's own count": 4}}
        tale.counts = {"fx": {"old-1": fact, "new-1": fact | {"facts": {"tasks": 5}}}}
        self.assertNotIn("Nothing was counted", story.counted(tale))
        self.assertEqual(story.tables(tale)[0], [("Average plan", "Current", "Changed"), ("Tasks", "3", "5"), ("Hours of work, by the plan's own count", "4", "4"), ("Hours the learner had", "2", "2")])


class Guards(unittest.TestCase):
    def test_a_line_that_was_cut_off_does_not_stop_the_count(self):
        with tempfile.TemporaryDirectory() as root:
            log = Path(root) / ".claude/projects/x/one.jsonl"
            log.parent.mkdir(parents=True)
            log.write_text('{"message": {"content": [{"type": "tool_use", "id": "a", "name": "turn"}]}}\n\n3\n{"message": {"cont', encoding="utf-8")
            self.assertEqual(sum(situation.tools_in(Path(root)).values()), 1)

    def test_pictures_are_cleared_when_a_review_fails(self):
        with tempfile.TemporaryDirectory() as root, tempfile.TemporaryDirectory() as spare, mock.patch.object(tempfile, "tempdir", spare):
            shot = Path(root) / "shot.png"
            shot.write_bytes(b"png")

            def ask(*said):
                self.assertTrue(said[-1] and all(path.is_file() for path in said[-1]))
                raise model.Unanswered("no")

            with mock.patch.object(model, "ask", side_effect=ask), self.assertRaises(model.Unanswered):
                reviewer.ask("lesson", "case", Pair(Side("old-1", "a", [shot]), Side("new-1", "b", [shot]), False), Path(root) / "reviews")
            self.assertEqual((os.listdir(spare), list(Path(root).rglob("reviews/*.png"))), ([], []))


class Plans(unittest.TestCase):
    def folder(self, root, name, files):
        for file in files:
            path = Path(root) / name / "Study/final" / file
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f"{name} {file}", encoding="utf-8")
        return Path(root) / name

    def test_only_files_that_every_plan_has_are_shown(self):
        with tempfile.TemporaryDirectory() as root:
            one, two = self.folder(root, "one", ["plan.md", "drills.md"]), self.folder(root, "two", ["plan.md", "drills.md", "drills-key.md", "map.md"])
            sides = compare.plan_sides({"old-1": one, "new-1": two}, {"new-1": {"facts": {"tasks": 3}}})
        self.assertNotIn("drills-key", sides[1].text)
        self.assertIn("two drills.md", sides[1].text)
        self.assertIn('"tasks": 3', sides[1].text)

    def test_a_hidden_subject_is_refused(self):
        with tempfile.TemporaryDirectory() as root:
            save(Path(root) / "fixture.json", {"name": "fx", "hours": 5, "hidden": True, "folder": "."})
            with self.assertRaisesRegex(SystemExit, "hidden"):
                compare.main(["plans", "--fixture", root, "--saved-old", root, "--saved-new", root, "--better-means", "m"])

    def test_a_version_built_again_is_another_version(self):
        with tempfile.TemporaryDirectory() as root:
            version = situation.Version("new", Path(root))
            version.binary.parent.mkdir(parents=True)
            version.binary.write_bytes(b"one")
            first = compare.named(version)
            version.binary.write_bytes(b"two")
            self.assertNotEqual(first["built"], compare.named(version)["built"])

    def test_counts_and_guesses_are_kept_apart(self):
        with tempfile.TemporaryDirectory() as root:
            map_file = Path(root) / "p-map.sqlite"
            with closing(sqlite3.connect(map_file)) as db, db:
                db.executescript("""CREATE TABLE files (code, path); CREATE TABLE uses (item, uses);
                    CREATE TABLE items (id, title, kind, file, ref, anchor_start, anchor_end); CREATE TABLE blocks (n, title, tasks, minutes);
                    INSERT INTO items VALUES ('t1', 'T', 'task', NULL, '', NULL, NULL), ('q1', 'Q', 'question', NULL, '', NULL, NULL), ('e1', 'E', 'exercise', NULL, '', NULL, NULL);
                    INSERT INTO blocks VALUES (1, 'All', '["t1", "q1", "e1"]', 90);""")
            said = {ref: {"found": True, "does": "d", "minutes": 20, "whole": True} for ref in ("t1", "q1", "e1")}
            with mock.patch.object(compare.reader, "read", return_value=said):
                told = compare.counts_of(map_file, Path(root), SimpleNamespace(folder=Path(root), data={"hours": 2}), None, Path(root), "m")
        self.assertEqual(told["facts"], {"tasks": 3, "exercises from the course": 1, "questions from past tests": 1, "percent that are the course's own or linked to one": 67})
        self.assertEqual((told["estimates"]["hours by the plan's own count"], told["estimates"]["hours by a reader's guess"]), (1.5, 1.4))

    def test_saved_plans_are_compared_without_building(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            save(root / "fx/fixture.json", {"name": "fx", "hours": 5, "tests": ["real.json"], "folder": "."})
            save(root / "fx/real.json", {"name": "real", "parts": [{"id": "1", "marks": 10, "asks": "add two numbers"}]})
            folders = [self.folder(root, name, ["plan.md"]) for name in ("a", "b", "c", "d", "e", "f")]

            def ask(prompt, shape, *_):
                if shape is story.TOLD:
                    return {"headline": "h", "differences": []}
                self.assertIn("add two numbers", prompt)
                a, b = (prompt.split(f" {letter} =====\n")[1][:40] for letter in "AB")
                new = [any(f"{name} plan.md" in text for name in "def") for text in (a, b)]
                return verdict("neither", "nothing") if new[0] == new[1] else verdict("A" if new[0] else "B", quote="FILE plan.md")

            with mock.patch.object(model, "ask", side_effect=ask), contextlib.redirect_stdout(io.StringIO()):
                compare.main(["plans", "--fixture", str(root / "fx"), "--saved-old", *map(str, folders[:3]), "--saved-new", *map(str, folders[3:]), "--better-means", "m", "--out", str(root / "out")])
            self.assertTrue((root / "out/report.md").read_text().startswith("# Better: h"))
            with self.assertRaises(SystemExit):
                compare.main(["plans", "--fixture", str(root / "fx"), "--saved-old", str(folders[0]), "--saved-new", str(folders[3]), "--better-means", "another", "--out", str(root / "out")])


if __name__ == "__main__":
    unittest.main()
