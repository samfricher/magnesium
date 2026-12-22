import json
import unittest

import lots
from tests.made import Made, at, leaf

LEAVES = [leaf("a", 0.4), leaf("b", 0.1), leaf("c", 0.3, "never", topic="y"), leaf("d", 0.2, "cut", topic="y")]


def drawn(record, day=1, leaves=LEAVES, nth=1):
    return record.draw(at(day), leaves, nth)


class TheDraw(unittest.TestCase):
    def test_both_programs_work_out_the_same_number(self):
        self.assertAlmostEqual(lots.unit("a seed", "m", "2026-01-02", "1", 1000, "{}"), 0.5183637085032836, places=15)

    def test_only_what_was_met_is_drawn_as_often_as_its_weight_says(self):
        found = [lots.draw(LEAVES, [], lots.unit("s", "m", str(n), "1", n, "{}"))[0]["item"] for n in range(4000)]
        self.assertEqual(set(found), {"a", "b"})
        self.assertAlmostEqual(found.count("a") / 4000, 0.8, delta=0.03)
        self.assertIsNone(lots.draw(LEAVES, ["a", "b"], 0.5))

    def test_two_forms_of_one_idea_are_never_drawn_on_one_day(self):
        leaves = [leaf("i.one", 0.5, idea="i"), leaf("i.two", 0.5, idea="i")]
        self.assertIsNone(lots.draw(leaves, ["i.one"], 0.5))

    def test_a_draw_made_when_the_tutor_first_names_the_test_is_an_honest_one(self):
        record = Made()
        drawn(record)
        record.messages.clear()
        self.assertTrue(lots.tampered(record))
        record.turn(at(1))
        self.assertEqual(lots.tampered(record), [])

    def test_every_way_of_changing_a_draw_is_noticed(self):
        leaves = [leaf("a", 0.5, questions=["q1", "q2", "q3"]), leaf("b", 0.5, questions=["q4"])]

        def edited(change):
            record = Made()
            for day in range(1, 5):
                drawn(record, day, leaves)
            self.assertEqual(lots.tampered(record), [])
            change(record.lots)
            return bool(lots.tampered(record))

        def trimmed(rows):
            rows[1]["frame"] = json.dumps({"leaves": [leaf(rows[1]["item"], 1.0)]})

        for change in (lambda rows: rows[1].update(item="a" if rows[1]["item"] == "b" else "b"), lambda rows: rows[1].update(question="q9"), lambda rows: rows[1].update(chance=0.4),
                       lambda rows: rows[1].update(drawn_ms=rows[1]["drawn_ms"] + 1), trimmed, lambda rows: rows.pop(1)):
            self.assertTrue(edited(change))


class WhatBecameOfIt(unittest.TestCase):
    def state(self, record, lot):
        return lots.found(record, lot).state

    def test_a_question_set_and_answered_alone_counts(self):
        record = Made()
        lot = drawn(record)
        record.answer(lot["item"], at(1, 8))
        self.assertEqual(self.state(record, lot), "answered")

    def test_one_never_set_or_never_answered_is_skipped(self):
        record = Made()
        lot = drawn(record)
        self.assertEqual(self.state(record, lot), "skipped")
        record.answer(lot["item"], at(2, 8))
        self.assertEqual(self.state(record, lot), "skipped")
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 8))
        self.assertEqual(self.state(record, lot), "skipped")
        record.answer(lot["item"], at(3, 8), task=task)
        self.assertEqual(self.state(record, lot), "late")

    def test_teaching_it_that_day_even_in_the_message_that_sets_it_spoils_it(self):
        for hour in (7, 8):
            record = Made()
            lot = drawn(record)
            record.teach(lot["item"], at(1, hour))
            record.answer(lot["item"], at(1, 9), task=record.set(lot["item"], at(1, 8)))
            self.assertEqual(self.state(record, lot), "spoiled", hour)

    def test_teaching_it_the_day_before_does_not_unless_the_night_was_no_night(self):
        for taught, state in ((at(0), "answered"), (at(1) - 9 * 3_600_000, "answered"), (at(1) - 7 * 3_600_000, "spoiled")):
            record = Made()
            record.teach("a", taught)
            record.teach("b", taught)
            lot = record.draw(at(1, 0.1), LEAVES)
            record.answer(lot["item"], at(1, 0.3) if state == "spoiled" else at(1, 9))
            self.assertEqual(self.state(record, lot), state)

    def test_teaching_it_in_another_conversation_before_they_answer_is_help(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 8))
        record.teach(lot["item"], at(1, 8.1))
        record.answer(lot["item"], at(1, 9), task=task)
        self.assertEqual(self.state(record, lot), "helped")

    def test_help_an_open_book_an_unsaid_source_and_a_crowd_of_ideas_give_nothing(self):
        for state, more in (("helped", {"help": "hint"}), ("open", {"source": "open"}), ("open", {"source": "peeked"}), ("open", {"source": None})):
            record = Made()
            lot = drawn(record)
            record.answer(lot["item"], at(1, 8), **more)
            found = lots.found(record, lot)
            self.assertEqual((found.state, found.low, found.high), (state, 0.0, 1.0))
        record = Made()
        lot = drawn(record)
        record.answer(lot["item"], at(1, 9), task=record.set(lot["item"], at(1, 8), also=("x", "y", "z")))
        self.assertEqual(self.state(record, lot), "crowded")

    def test_one_question_cannot_answer_two_of_the_days_draws(self):
        record = Made()
        first, second = drawn(record), drawn(record, nth=2)
        self.assertEqual({first["item"], second["item"]}, {"a", "b"})
        record.answer(first["item"], at(1, 9), task=record.set(first["item"], at(1, 8), also=(second["item"],)))
        self.assertEqual([self.state(record, lot) for lot in (first, second)], ["crowded", "crowded"])

    def test_words_the_tutor_reported_for_them_are_not_an_answer(self):
        record = Made()
        lot = drawn(record)
        record.answer(lot["item"], at(1, 8))
        record.answers[-1]["reported"] = True
        self.assertEqual(self.state(record, lot), "reported")
        same = Made()
        lot = drawn(same)
        same.answer(lot["item"], at(1, 8))
        same.answers[-1]["turn_no"] = same.tasks[1]["turn_no"]
        self.assertEqual(self.state(same, lot), "reported")

    def test_a_drawn_idea_renamed_that_day_is_found_and_one_merged_later_keeps_its_own_history(self):
        record = Made()
        lot = drawn(record)
        record.move(lot["item"], "merged", at(1, 7))
        record.answer("merged", at(1, 8))
        self.assertEqual(self.state(record, lot), "answered")
        record = Made()
        lot = drawn(record)
        record.answer("easy", at(1, 8))
        record.move(lot["item"], "easy", at(20))
        self.assertEqual(self.state(record, lot), "skipped")

    def test_their_own_word_that_the_notes_were_open_beats_the_tutors_and_a_later_correction(self):
        for edit in ("window", "later"):
            record = Made()
            lot = drawn(record)
            record.answer(lot["item"], at(1, 8), source="closed" if edit == "window" else "open")
            answer = record.answers[-1]
            if edit == "window":
                record.messages[record.turns[answer["turn_no"]]["learner_event"]]["metadata"] = json.dumps({"said": {"source": "open"}})
            else:
                answer.update(first_source="open", source="closed", corrected=[(at(9), "closed")])
            self.assertEqual(self.state(record, lot), "open", edit)

    def test_a_question_that_hands_over_a_step_is_help(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 8))
        record.tasks[task]["posed"] = "step_supplied"
        record.answer(lot["item"], at(1, 9), task=task)
        self.assertEqual(self.state(record, lot), "helped")

    def test_draws_for_another_test_in_the_same_weeks_are_counted_as_left_out(self):
        record = Made()
        for day in range(1, 5):
            drawn(record, day)
        record.lots[1]["target"] = record.lots[3]["target"] = "decoy"
        self.assertEqual(lots.left_out(record, "m"), (2, 1))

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

    def test_a_study_day_with_no_draw_is_named_unless_it_is_the_first_or_the_test_or_the_build_drew_none(self):
        record = Made(test_on=6)
        for day in (0, 1, 2, 4, 6, 7):
            record.turn(at(day), learner="hi")
        days = lambda *some: [lots.study_day(at(day)).isoformat() for day in some]
        self.assertEqual(lots.undrawn(record, "m", at(30)), days(1, 2, 4))
        drawn(record, 2)
        self.assertEqual(lots.undrawn(record, "m", at(30)), days(1, 4))
        record.word("learner", "a day the tutor never filed", at(3))
        self.assertEqual(lots.undrawn(record, "m", at(30)), days(1, 3, 4))
        record.meta["lots_from"] = at(3)
        self.assertEqual(lots.undrawn(record, "m", at(30)), days(3, 4))
        del record.meta["lots_from"]
        self.assertEqual(lots.undrawn(record, "m", at(30)), [])


def scored(low, high, n=40, paper=None, leaves=LEAVES, record=None, empty=()):
    record, found = record or Made(), []
    for day in range(1, n + 1):
        lot = record.draw(at(day), leaves)
        found.append(lots.Drawn(lot, "answered", low=low, high=high))
    return lots.score(record, "m", found, paper, empty)


def asked(**shares) -> lots.Paper:
    return lots.Paper(shares, shares)


class TheScore(unittest.TestCase):
    def test_all_right_on_half_the_plan_is_half_and_no_more(self):
        found = scored(1.0, 1.0)
        self.assertLess(found.held, 0.5)
        self.assertGreater(found.held, 0.3)
        self.assertAlmostEqual(found.guess, 0.5)
        self.assertAlmostEqual(found.met, 0.5)
        self.assertAlmostEqual(found.never + found.cut, 0.5)

    def test_what_could_not_be_read_is_nothing_at_the_low_end_and_everything_at_the_high_end(self):
        found = scored(0.0, 1.0)
        self.assertEqual((found.held, found.top), (0.0, 1.0))

    def test_marks_on_what_the_plan_leaves_out_are_lost(self):
        self.assertAlmostEqual(scored(1.0, 1.0, paper=asked(a=0.4, b=0.1)).guess, 0.5, delta=0.12)
        self.assertEqual(scored(1.0, 1.0, paper=asked(elsewhere=1.0)).held, 0.0)

    def test_a_plan_cannot_raise_it_by_giving_the_easy_part_more_weight(self):
        leaves = [leaf("easy", 0.9), leaf("hard", 0.1, "never", topic="y")]
        self.assertAlmostEqual(scored(1.0, 1.0, paper=asked(easy=0.2, hard=0.8), leaves=leaves).guess, 0.2)

    def test_knowing_the_sister_forms_earns_nothing_for_the_form_the_paper_asks(self):
        def forms():
            record = Made(("i",))
            for form in ("i.asked", "i.sister"):
                record.items[form] = {"kind": "form", "title": form, "parent": "i", "added_ms": 0}
            return record

        leaves = [leaf("i.asked", 0.1, "never", idea="i"), leaf("i.sister", 0.9, idea="i")]
        exact = lots.Paper({"i.asked": 1.0}, {"i": 1.0})
        self.assertEqual(scored(1.0, 1.0, paper=exact, leaves=leaves, record=forms()).guess, 0.0)
        loose = lots.Paper({"i.asked": 1.0}, {"i": 1.0}, new_form=0.5, new_idea=0.0)
        found = scored(1.0, 1.0, paper=loose, leaves=leaves, record=forms())
        self.assertEqual((found.guess, found.held), (0.0, 0.0))

    def test_only_what_past_papers_asked_can_raise_the_low_end(self):
        record = Made(("i",))
        for form in ("i.asked", "i.side"):
            record.items[form] = {"kind": "form", "title": form, "parent": "i", "added_ms": 0}
        paper = lots.Paper({"i.asked": 1.0}, {"i": 1.0}, new_form=0.6, new_idea=0.3)
        easy = [leaf("i.asked", 0.1, "never", idea="i"), leaf("i.side", 0.4, idea="i"), leaf("extra", 0.5)]
        self.assertEqual(scored(1.0, 1.0, paper=paper, leaves=easy, record=record).held, 0.0)
        both = [leaf("i.asked", 0.1, idea="i"), leaf("extra", 0.9, "never")]
        found = scored(1.0, 1.0, n=100, paper=paper, leaves=both, record=record)
        self.assertGreater(found.held, 0.3)
        self.assertLess(found.held, 0.4)

    def test_two_draws_a_day_are_weighed_so_that_the_average_is_the_truth(self):
        leaves, knows = [leaf("a", 0.5), leaf("b", 0.3), leaf("c", 0.2)], {"a": 0.0, "b": 1.0, "c": 1.0}
        paper, record, found = lots.Paper({"a": 0.2, "b": 0.3, "c": 0.5}, {}), Made(), []
        for day in range(1, 4001):
            for nth in (1, 2):
                lot = record.draw(at(day), leaves, nth) if nth == 1 else self.second(leaves, day, lot)
                found.append(lots.Drawn(lot, "answered", low=knows[lot["item"]], high=knows[lot["item"]]))
        gained = lots.score(record, "m", found, paper).gained
        self.assertAlmostEqual(sum(gained) / len(gained), 0.8, delta=0.03)

    def second(self, leaves, day, first):
        item, question, chance = lots.of_day(leaves, [first["item"]], ("seed", "m", first["day"], first["drawn_ms"]), 2, first["frame"])
        return {**first, "nth": 2, "item": item, "question": question, "chance": chance}

    def test_preparing_only_what_past_papers_asked_does_not_earn_what_a_new_paper_will_ask(self):
        leaves = [leaf("a", 0.5), leaf("b", 0.5, "never")]
        self.assertAlmostEqual(scored(1.0, 1.0, paper=lots.Paper({"a": 1.0}, {"a": 1.0}, 0.4, 0.4), leaves=leaves).guess, 0.6)

    def test_an_idea_taken_off_the_plan_still_counts_as_one_they_cannot_do(self):
        record, found = Made(), []
        for day, leaves in ((1, [leaf("easy", 0.5), leaf("hard", 0.5, "never")]), (2, [leaf("easy", 1.0)])):
            found.append(lots.Drawn(record.draw(at(day), leaves), "answered", low=1.0, high=1.0))
        self.assertAlmostEqual(lots.score(record, "m", found).gained[1], 2 / 3)
        record.move("hard", "easy", at(2))
        self.assertAlmostEqual(lots.score(record, "m", found).gained[1], 1.0)

    def test_a_study_day_with_no_draw_lowers_the_low_end_and_never_the_high_end(self):
        with_, without = scored(0.5, 0.5, empty=["x"] * 10), scored(0.5, 0.5)
        self.assertLess(with_.held, without.held)
        self.assertGreater(with_.top, without.top)

    def test_a_best_guess_that_two_lucky_draws_carry_says_so(self):
        leaves, record, found = [leaf("asked", 0.02), leaf("basic", 0.98)], Made(), []
        for day in range(1, 41):
            found.append(lots.Drawn(record.draw(at(day), leaves), "answered", low=1.0, high=1.0))
        lucky = lots.score(record, "m", found, asked(asked=1.0))
        self.assertTrue(0 < sum(one.lot["item"] == "asked" for one in found) <= 3)
        self.assertGreater(lucky.guess, 0.9)
        self.assertGreater(lucky.give, 0.3)
        self.assertLess(scored(1.0, 1.0).give, 0.12)

    def test_the_more_questions_the_markers_throw_out_the_less_the_rest_are_trusted(self):
        def with_voids(share):
            record, found = Made(), []
            for day in range(1, 101):
                void = day % 10 < 10 * share
                found.append(lots.Drawn(record.draw(at(day), LEAVES), "void" if void else "answered", low=1.0, high=1.0))
            return lots.score(record, "m", found).held
        self.assertAlmostEqual(with_voids(0) - with_voids(0.5), 0.05, places=2)

    def test_nothing_drawn_shows_nothing(self):
        self.assertEqual((lots.score(Made(), "m", []).held, lots.score(Made(), "m", []).top), (0.0, 1.0))


if __name__ == "__main__":
    unittest.main()
