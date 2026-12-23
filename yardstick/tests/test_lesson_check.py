import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import lesson_check
import lesson_faults
from common import load


def row(side, moment, upheld, reply="A reply."):
    faults = [{"kind": "false", "quote": "q", "why": "w", "upheld": n < upheld} for n in range(max(upheld, 1))]
    return {"side": side, "moment": moment, "title": moment, "run": 1, "turns": [{"learner": "hello", "tutor": reply}], "faults": [faults]}


class TheJudges(unittest.TestCase):
    def judged(self, found, told):
        asked = []

        def ask(prompt, answer, judge, effort, pictures):
            asked.append(prompt)
            return {"faults": told if answer == lesson_faults.UPHELD else found}

        with tempfile.TemporaryDirectory() as root, mock.patch.object(lesson_faults.model, "ask", ask):
            folder = Path(root) / "course"
            folder.mkdir()
            (folder / "contents.txt").write_text("6.2 Linearizability 63\n7.2 The Raft consensus algorithm 74\n")
            (folder / "other.txt").write_text("Bread rises because yeast makes gas in warm dough.\n")
            return lesson_faults.faults(folder, [], "what next?", "Read about yeast and bread.", [], Path(root) / "kept"), asked

    def test_a_reply_with_nothing_found_never_reaches_the_second_judge(self):
        found, asked = self.judged([], [])
        self.assertEqual((found, len(asked)), ([], lesson_faults.LOOKS))

    def test_only_upheld_faults_count_and_the_same_slip_counts_once(self):
        fault = {"kind": "false", "quote": "6.2", "why": "Linearizability is section 7.2"}
        told = [{"n": 1, "check": "", "same_as": 0, "upheld": True}, {"n": 2, "check": "", "same_as": 1, "upheld": True}]
        found, _ = self.judged([fault], told)
        self.assertEqual([f["upheld"] for f in found], [True, False])

    def test_the_second_judge_sees_the_page_a_claim_is_about(self):
        _, asked = self.judged([{"kind": "false", "quote": "6.2", "why": "Linearizability is section 7.2, Raft consensus is 6.2"}], [{"n": 1, "check": "", "same_as": 0, "upheld": False}])
        pages = asked[-1].split("nearest to this reply")[1]
        self.assertLess(pages.index("6.2 Linearizability 63"), pages.index("Bread rises"))

    def test_the_pages_of_a_web_course_are_read_too(self):
        with tempfile.TemporaryDirectory() as root:
            (Path(root) / "week.html").write_text("<style>.dropout{}</style><p>Dropout scales by 1/(1 - p) &amp; stops at test time.</p>")
            (Path(root) / "lab.ipynb").write_text(json.dumps({"cells": [{"source": ["Dropout is ", "off when we evaluate."]}]}))
            (Path(root) / "notes.qmd").write_text("Dropout keeps a unit with chance 1 - p.")
            pages = lesson_faults.nearest(Path(root), ["Dropout"])
        for words in ("1/(1 - p) & stops", "Dropout is off when we evaluate.", "keeps a unit"):
            self.assertIn(words, pages)
        self.assertNotIn(".dropout{}", pages)


class TheReport(unittest.TestCase):
    def test_two_tutors_are_compared_on_the_moments_both_answered(self):
        rows = [row("new", "a", 0), row("old", "a", 1), row("new", "b", 2), {"side": "old", "moment": "b", "run": 1, "error": "it stopped"}]
        self.assertEqual({r["moment"] for r in lesson_check.shared(rows)}, {"a"})
        self.assertIn("over 1 moments", lesson_check.compare(rows))

    def test_a_steady_difference_is_named_and_one_moment_settles_nothing(self):
        many = [r for n in range(6) for r in (row("new", f"m{n}", 0), row("old", f"m{n}", 1))]
        self.assertIn("The new tutor makes fewer faults.", lesson_check.compare(many))
        self.assertIn("Not settled.", lesson_check.compare(many[:2]))

    def test_the_pairs_show_the_widest_difference_first(self):
        text = lesson_check.pairs([row("old", "close", 1, "Old close."), row("new", "close", 1, "New close."), row("old", "far", 3, "Old far."), row("new", "far", 0, "New far.")])
        self.assertLess(text.index("Old far."), text.index("New far."))
        self.assertLess(text.index("New far."), text.index("Old close."))

    def test_a_moment_that_breaks_is_reported_and_does_not_stop_the_others(self):
        args = SimpleNamespace(work=None, model="m", effort="low", turn_timeout=1)
        with mock.patch.object(lesson_check.check_scenes, "one_run", side_effect=RuntimeError("no task is open")), mock.patch.object(lesson_check, "Runtime"):
            told = lesson_check.live(("new", Path("magnesium"), (SimpleNamespace(), {"id": "a"}), 1), args)
        self.assertIn("no task is open", told["error"])


class ThePlantedFaults(unittest.TestCase):
    def test_each_changes_a_good_reply_to_a_moment_that_exists(self):
        spec, known = load(lesson_check.PLANTED), {scene["id"] for scene in load(lesson_check.BOOKS)["scenes"]}
        self.assertEqual(set(spec["replies"]), known)
        for one in spec["planted"]:
            self.assertEqual(spec["replies"][one["moment"]].count(one["was"]), 1, json.dumps(one)[:80])
            self.assertIn(one["kind"], lesson_faults.KINDS)


if __name__ == "__main__":
    unittest.main()
