import json
import unittest

import lots
from tests.made import Made, at

LEAVES = [["a", "x", 0.4, "met"], ["b", "x", 0.1, "met"], ["c", "y", 0.3, "never"], ["d", "y", 0.2, "cut"]]


def drawn(record, day=1):
    return record.draw(at(day), LEAVES)


class TheDraw(unittest.TestCase):
    def test_both_programs_work_out_the_same_number(self):
        self.assertAlmostEqual(lots.unit("a seed", "m", "2026-01-02", 1, 1000), 0.037450672192670176, places=15)

    def test_only_what_was_met_is_drawn_as_often_as_its_weight_says(self):
        found = [lots.draw(LEAVES, [], lots.unit("s", "m", str(n), 1, n))[0] for n in range(4000)]
        self.assertEqual(set(found), {"a", "b"})
        self.assertAlmostEqual(found.count("a") / 4000, 0.8, delta=0.03)
        self.assertIsNone(lots.draw(LEAVES, ["a", "b"], 0.5))

    def test_a_swapped_a_dropped_and_a_reweighted_draw_are_each_noticed(self):
        record = Made()
        for day in range(1, 5):
            drawn(record, day)
        self.assertEqual(lots.tampered(record), [])
        kept = dict(record.lots[1])
        record.lots[1]["item"] = "a" if kept["item"] == "b" else "b"
        self.assertEqual(len(lots.tampered(record)), 1)
        record.lots[1] = {**kept, "chance": 0.5}
        self.assertEqual(len(lots.tampered(record)), 1)
        record.lots[1] = {**kept, "drawn_ms": kept["drawn_ms"] + 1}
        frame = json.loads(kept["frame"])
        frame["leaves"][0][2] = 0.0
        record.lots[1] = {**kept, "frame": json.dumps(frame)}
        self.assertTrue(lots.tampered(record))
        record.lots = [record.lots[0], *record.lots[2:]]
        self.assertEqual(lots.tampered(record), ["a lot number is missing"])


class WhatBecameOfIt(unittest.TestCase):
    def state(self, record, lot):
        return lots.found(record, lot).state

    def test_a_question_set_and_answered_alone_counts(self):
        record = Made()
        lot = drawn(record)
        record.answer(lot["item"], at(1, 8))
        self.assertEqual(self.state(record, lot), "answered")

    def test_one_never_set_or_never_answered_is_skipped_and_the_next_day_is_too_late(self):
        record = Made()
        lot = drawn(record)
        self.assertEqual(self.state(record, lot), "skipped")
        record.answer(lot["item"], at(2, 8))
        self.assertEqual(self.state(record, lot), "skipped")
        record = Made()
        lot = drawn(record)
        record.set(lot["item"], at(1, 8))
        self.assertEqual(self.state(record, lot), "skipped")

    def test_teaching_it_that_day_even_in_the_message_that_sets_it_spoils_it(self):
        for hour in (7, 8):
            record = Made()
            lot = drawn(record)
            record.teach(lot["item"], at(1, hour))
            record.answer(lot["item"], at(1, 9), task=record.set(lot["item"], at(1, 8)))
            self.assertEqual(self.state(record, lot), "spoiled", hour)

    def test_teaching_it_the_day_before_does_not(self):
        record = Made()
        lot = drawn(record)
        record.teach(lot["item"], at(0))
        record.answer(lot["item"], at(1, 9))
        self.assertEqual(self.state(record, lot), "answered")

    def test_help_an_open_book_and_a_crowd_of_ideas_give_nothing(self):
        for state, more in (("helped", {"help": "hint"}), ("open", {"source": "open"}), ("open", {"source": "peeked"})):
            record = Made()
            lot = drawn(record)
            record.answer(lot["item"], at(1, 8), **more)
            found = lots.found(record, lot)
            self.assertEqual((found.state, found.low, found.high), (state, 0.0, 1.0))
        record = Made()
        lot = drawn(record)
        record.answer(lot["item"], at(1, 9), task=record.set(lot["item"], at(1, 8), also=("x", "y", "z")))
        self.assertEqual(self.state(record, lot), "crowded")


def scored(low, high, n=40, panel=None, leaves=LEAVES):
    record, found = Made(), []
    for day in range(1, n + 1):
        lot = record.draw(at(day), leaves)
        found.append(lots.Drawn(lot, "answered", low=low, high=high))
    return lots.score("m", found, panel)


    def test_a_drawn_idea_later_merged_into_another_is_still_found(self):
        record = Made()
        lot = drawn(record)
        record.moves[lot["item"]] = "merged"
        record.answer("merged", at(1, 8))
        self.assertEqual(self.state(record, lot), "answered")

    def test_the_first_answer_to_the_question_is_the_one_marked(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 7))
        record.answer("other", at(1, 8), words="First try.", task=task)
        record.answer(lot["item"], at(1, 9), words="After more talk.", task=task)
        self.assertEqual(record.said(lots.found(record, lot).answer), "First try.")
        both = Made()
        lot = drawn(both)
        task = both.set(lot["item"], at(1, 7), also=("other",))
        both.answer("other", at(1, 8), task=task, help="hint")
        both.answer(lot["item"], at(1, 8), task=task)
        both.answers[1]["turn_no"] = both.answers[0]["turn_no"]
        self.assertEqual(self.state(both, lot), "answered")


class TheScore(unittest.TestCase):
    def test_all_right_on_half_the_plan_is_half_and_no_more(self):
        found = scored(1.0, 1.0)
        self.assertLessEqual(found.held, 0.5)
        self.assertGreater(found.held, 0.25)
        self.assertAlmostEqual(found.guess, 0.5)
        self.assertAlmostEqual((found.met, found.never, found.cut)[0], 0.5)
        self.assertAlmostEqual(found.never + found.cut, 0.5)

    def test_what_could_not_be_read_is_nothing_at_the_low_end_and_everything_at_the_high_end(self):
        found = scored(0.0, 1.0)
        self.assertEqual((found.held, found.top), (0.0, 1.0))

    def test_marks_on_what_the_plan_leaves_out_are_lost(self):
        self.assertAlmostEqual(scored(1.0, 1.0, panel={"a": 0.4, "b": 0.1}).guess, 0.5, delta=0.12)
        self.assertEqual(scored(1.0, 1.0, panel={"elsewhere": 1.0}).held, 0.0)

    def test_a_plan_cannot_raise_it_by_giving_the_easy_part_more_weight(self):
        leaves = [["easy", "x", 0.9, "met"], ["hard", "y", 0.1, "never"]]
        found = scored(1.0, 1.0, panel={"easy": 0.2, "hard": 0.8}, leaves=leaves)
        self.assertLessEqual(found.guess, 0.21)

    def test_too_few_draws_are_no_verdict(self):
        self.assertEqual(scored(1.0, 1.0, n=lots.FEWEST - 1).says(), "no verdict yet")
        self.assertEqual(lots.score("m", []).held, 0.0)


if __name__ == "__main__":
    unittest.main()
