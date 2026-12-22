import json
import unittest
from datetime import timedelta

import lots
from tests.made import FIRST, Made, at, leaf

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
        record.amended.append(at(1))
        self.assertEqual(lots.tampered(record), [])
        record.amended.clear()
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

    def test_a_reply_nobody_recorded_is_found_up_to_the_tutors_next_words_that_day(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 8))
        record.turn(at(1, 8.1), learner="I got 12.")
        record.turn(at(1, 8.2), learner="No, 13.", tutor="It is 14.")
        record.turn(at(1, 8.3), learner="Then 14.")
        found = lots.found(record, lot)
        self.assertEqual((found.state, record.said(found.answer)), ("unrecorded", "I got 12.\n\nNo, 13."))
        record.answer(lot["item"], at(1, 8.4), task=task)
        self.assertEqual(self.state(record, lot), "answered")

    def test_teaching_it_that_day_even_in_the_message_that_sets_it_spoils_it(self):
        for hour in (7, 8):
            record = Made()
            lot = drawn(record)
            record.teach(lot["item"], at(1, hour))
            record.answer(lot["item"], at(1, 9), task=record.set(lot["item"], at(1, 8)))
            self.assertEqual(self.state(record, lot), "spoiled", hour)

    def test_warming_up_on_another_form_of_the_same_idea_spoils_it(self):
        for taught, state in (("two", "spoiled"), ("other", "answered")):
            record = Made(("i", "one", "two", "other"))
            for item in ("one", "two"):
                record.items[item] = {"kind": "form", "title": item, "parent": "i", "added_ms": 0}
            lot = record.draw(at(1), [leaf("one", 1.0, idea="i"), leaf("two", 0.5, "never", idea="i"), leaf("other", 0.5, "never")])
            record.teach(taught, at(1, 7))
            record.answer("one", at(1, 9), task=record.set("one", at(1, 8)))
            self.assertEqual(self.state(record, lot), state)

    def test_a_form_added_after_the_draw_and_taught_first_spoils_it_too(self):
        record = Made()
        record.items |= {"i": {"kind": "idea", "title": "i", "parent": None}, "i.one": {"kind": "form", "title": "one", "parent": "i"}, "i.new": {"kind": "form", "title": "new", "parent": "i"}}
        lot = record.draw(at(1), [leaf("i.one", 1.0, idea="i")])
        record.teach("i.new", at(1, 6.5))
        record.answer("i.one", at(1, 8), task=record.set("i.one", at(1, 7)))
        self.assertEqual(self.state(record, lot), "spoiled")

    def test_working_a_real_question_that_needs_it_first_spoils_it(self):
        record = Made()
        lot = drawn(record)
        record.uses = {"old": [lot["item"]]}
        record.answer("old", at(1, 6.5), task=record.set("old", at(1, 6.2)))
        record.answer(lot["item"], at(1, 8), task=record.set(lot["item"], at(1, 7)))
        self.assertEqual(self.state(record, lot), "spoiled")

    def test_striking_a_wrong_answer_does_not_take_it_back(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 7))
        record.answer(lot["item"], at(1, 8), mark="wrong", words="First try.", task=task)
        record.struck.append(record.answers.pop())
        self.assertEqual((self.state(record, lot), record.said(lots.found(record, lot).answer)), ("answered", "First try."))
        record.answer(lot["item"], at(1, 9), words="Second try.", task=task)
        self.assertIn("First try.", record.said(lots.found(record, lot).answer))
        self.assertNotIn("Second try.", record.said(lots.found(record, lot).answer))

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

    def test_a_question_set_under_another_name_and_renamed_once_it_came_out_right_is_not_the_drawn_one(self):
        record = Made()
        lot = drawn(record)
        record.items["spare"] = {"kind": "idea", "title": "A spare", "parent": None, "added_ms": 0}
        record.answer("spare", at(1, 8), "right")
        record.move("spare", lot["item"], at(1, 9))
        self.assertNotEqual(self.state(record, lot), "answered")

    def test_a_question_that_hands_over_a_step_is_help(self):
        record = Made()
        lot = drawn(record)
        task = record.set(lot["item"], at(1, 8))
        record.tasks[task]["posed"] = "step_supplied"
        record.answer(lot["item"], at(1, 9), task=task)
        self.assertEqual(self.state(record, lot), "helped")

    def test_days_drawn_only_for_another_test_are_named_once_this_one_has_begun(self):
        record = Made()
        record.teach("a", at(0))
        for day in range(1, 6):
            drawn(record, day)
        for number in (0, 2, 4):
            record.lots[number]["target"] = "decoy"
        days = lambda *some: [lots.study_day(at(day)).isoformat() for day in some]
        self.assertEqual(lots.undrawn(record, "m", at(30)), ([], days(1, 3, 5), []))
        record.targets["m"]["at"] = (FIRST + timedelta(days=40)).isoformat()
        for theirs, left_out in ((2, True), (6, False), (39, False)):
            for lot in record.lots:
                lot["frame"] = json.dumps({"test_at": (FIRST + timedelta(days=40 if lot["target"] == "m" else theirs)).isoformat(), "leaves": LEAVES})
            self.assertEqual(lots.undrawn(record, "m", at(30)), ([], days(3, 5), days(1)) if left_out else ([], days(1, 3, 5), []), theirs)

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

    def test_a_study_day_with_no_draw_is_named_unless_nothing_could_be_drawn_yet_or_the_test_is_over(self):
        record = Made(test_on=6)
        record.teach("a", at(0))
        for day in (1, 2, 4, 6, 7):
            record.turn(at(day), learner="hi")
        days = lambda *some: [lots.study_day(at(day)).isoformat() for day in some]
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], days(1, 2, 4))
        drawn(record, 2)
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], days(1, 4))
        record.word("learner", "a day the tutor never filed", at(3))
        record.sittings.append(at(5))
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], days(1, 3, 4, 5))
        record.meta["lots_from"] = at(3)
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], days(3, 4, 5))
        del record.meta["lots_from"]
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], [])

    def test_a_day_right_after_the_first_lesson_or_with_nothing_met_is_not_called_empty(self):
        late, blank = Made(), Made()
        late.teach("a", at(0, 23))
        late.turn(at(1, 1), learner="one more thing")
        blank.turn(at(1), learner="what is this")
        blank.turn(at(2), learner="hello again")
        slow = Made()
        for day in range(6):
            slow.turn(at(day), learner="hi")
        slow.teach("a", at(5))
        self.assertEqual(lots.undrawn(slow, "m", at(30))[0], [lots.study_day(at(day)).isoformat() for day in (2, 3, 4, 5)])
        self.assertEqual([lots.undrawn(record, "m", at(30)) for record in (late, blank)], [([], [], []), ([], [], [])])

    def test_a_day_that_drew_for_another_test_is_not_empty_and_moving_the_test_earlier_hides_no_day(self):
        record = Made(test_on=9)
        record.teach("a", at(0))
        lot = drawn(record, 1)
        lot["target"] = "other"
        lot = drawn(record, 2)
        lot["frame"] = json.dumps({"test_at": (FIRST + timedelta(days=9)).isoformat(), "leaves": LEAVES})
        record.turn(at(5), learner="hi")
        record.targets["m"]["at"] = (FIRST + timedelta(days=3)).isoformat()
        self.assertEqual(lots.undrawn(record, "m", at(30))[0], [lots.study_day(at(5)).isoformat()])


if __name__ == "__main__":
    unittest.main()
