import json
import unittest
from datetime import timedelta

import lots
import score
from tests.made import FIRST, Made, at, leaf

LEAVES = [leaf("a", 0.4, questions=["qa"]), leaf("b", 0.1, questions=["qb"]), leaf("c", 0.3, "never", topic="y", questions=["qc"]), leaf("d", 0.2, "cut", topic="y", questions=["qd"])]


def paper(new_form=0.0, new_idea=0.0, links=None, **parts):
    return score.Paper(parts, {f"q{part}": {part} for part in parts}, links or {part: [part] for part in parts}, new_form, new_idea)


EVEN = paper(a=0.25, b=0.25, c=0.25, d=0.25)


def least(found):
    return found.asked[0]


def scored(low, high=None, n=40, on=EVEN, leaves=LEAVES, record=None, empty=(), stands=()):
    record, found = record or Made(), []
    for day in range(1, n + 1):
        found.append(lots.Drawn(record.draw(at(day), leaves), "answered", low=low, high=low if high is None else high, stands=set(stands)))
    return score.score(record, "m", found, on, empty)


class TheScore(unittest.TestCase):
    def test_all_right_on_half_of_what_papers_ask_is_half_and_no_more(self):
        found = scored(1.0)
        self.assertTrue(0.2 < least(found) < 0.5)
        self.assertAlmostEqual(found.guess, 0.5, delta=0.05)
        self.assertAlmostEqual(found.met, 0.5)
        self.assertAlmostEqual(found.never + found.cut, 0.5)

    def test_what_could_not_be_read_is_nothing_at_the_low_end_and_everything_at_the_high_end(self):
        found = scored(0.0, 1.0)
        self.assertEqual(found.asked, (0.0, 1.0))

    def test_a_plan_cannot_raise_it_by_giving_the_easy_part_more_weight(self):
        never = [leaf("easy", 0.9, questions=["qeasy"]), leaf("hard", 0.1, "never", questions=["qhard"])]
        self.assertAlmostEqual(scored(1.0, on=paper(easy=0.2, hard=0.8), leaves=never).guess, 0.2)
        hidden = [leaf("easy", 1 - 1e-6, questions=["qeasy"]), leaf("hard", 1e-6, questions=["qhard"])]
        found = scored(1.0, on=paper(easy=0.2, hard=0.8), leaves=hidden)
        self.assertLess(least(found), 0.2)
        self.assertLess(found.guess - found.give, 0.21)

    def test_an_entry_earns_only_the_parts_its_real_questions_stand_for(self):
        wide = [leaf("everything", 1.0, questions=["qa"])]
        found = scored(1.0, on=paper(a=0.1, b=0.9, links={"a": ["everything"], "b": ["everything"]}), leaves=wide)
        self.assertAlmostEqual(found.lacks, 0.9)
        self.assertLess(least(found), 0.1)
        self.assertGreater(found.give, 0.4)

    def test_a_plan_filled_in_on_the_last_day_does_not_hide_the_weeks_before(self):
        bare, full = [leaf("a", 1.0, questions=["qa"])], [leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, questions=["qb"])]
        record, found = Made(), []
        for day in range(1, 21):
            found.append(lots.Drawn(record.draw(at(day), full if day == 20 else bare), "answered", low=1.0, high=1.0))
        self.assertAlmostEqual(score.score(record, "m", found, paper(a=0.5, b=0.5)).lacks, 0.475)

    def test_one_short_paper_leaves_more_doubt_than_many_parts(self):
        def give(parts):
            leaves = [leaf("knows", 0.5, questions=[f"q{n}" for n in range(parts)]), leaf("misses", 0.5, "never", questions=[f"q{n}" for n in range(parts, 2 * parts)])]
            return scored(1.0, on=paper(links={f"{n}": [] for n in range(2 * parts)}, **{f"{n}": 0.5 / parts for n in range(2 * parts)}), leaves=leaves).give
        self.assertGreater(give(2), give(40) + 0.15)

    def test_an_entry_with_no_real_question_earns_only_what_the_tutors_own_question_stood_for(self):
        wide, on = [leaf("everything", 1.0)], paper(a=0.1, b=0.9, links={"a": ["everything"], "b": ["everything"]})
        self.assertLess(least(scored(1.0, on=on, leaves=wide, stands={"a"})), 0.1)
        self.assertEqual(least(scored(1.0, on=on, leaves=wide)), 0.0)
        self.assertGreater(least(scored(1.0, on=on, leaves=wide, stands={"a", "b"})), 0.5)

    def test_a_question_that_needs_an_idea_they_never_met_is_shared_with_it(self):
        both = [leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, "never", questions=["qa"])]
        self.assertAlmostEqual(scored(1.0, on=paper(a=1.0), leaves=both).guess, 0.5)

    def test_only_what_past_papers_asked_can_raise_the_low_end(self):
        easy = [leaf("a", 0.1, "never", questions=["qa"]), leaf("extra", 0.9, questions=["qx"])]
        found = scored(1.0, on=paper(0.6, 0.3, a=1.0), leaves=easy)
        self.assertEqual((least(found), found.guess), (0.0, 0.0))

    def test_what_the_plan_never_names_is_half_trusted_and_the_other_half_is_doubt(self):
        found = scored(1.0, on=paper(0.6, 0.6, a=1.0), leaves=[leaf("a", 1.0, questions=["qa"])], n=100)
        self.assertAlmostEqual(found.guess, 0.7)
        self.assertGreater(found.give, 0.3)

    def test_two_draws_a_day_are_weighed_so_that_the_average_is_the_truth(self):
        leaves, knows = [leaf(name, weight, questions=[f"q{name}"]) for name, weight in (("a", 0.5), ("b", 0.3), ("c", 0.2))], {"a": 0.0, "b": 1.0, "c": 1.0}
        record, found = Made(), []
        for day in range(1, 4001):
            for nth in (1, 2):
                lot = record.draw(at(day), leaves, nth) if nth == 1 else self.second(leaves, lot)
                found.append(lots.Drawn(lot, "answered", low=knows[lot["item"]], high=knows[lot["item"]]))
        gained = score.score(record, "m", found, paper(a=0.2, b=0.3, c=0.5)).gained
        self.assertAlmostEqual(sum(gained) / len(gained), 0.8, delta=0.03)

    def second(self, leaves, first):
        item, question, chance = lots.of_day(leaves, [first["item"]], ("seed", "m", first["day"], first["drawn_ms"]), 2, first["frame"])
        return {**first, "nth": 2, "item": item, "question": question, "chance": chance}

    def test_what_was_asked_only_once_earns_nothing_and_what_comes_back_earns_all(self):
        on = score.Paper({"back": 0.2, "once": 0.8}, {"qback": {"back"}, "qonce": {"once"}}, {"back": ["back"], "once": ["once"]}, 0.8, 0.8, frozenset({"once"}))
        def knowing(name):
            record, found = Made(), []
            for day in range(1, 101):
                lot = record.draw(at(day), [leaf("back", 0.5, questions=["qback"]), leaf("once", 0.5, questions=["qonce"])])
                found.append(lots.Drawn(lot, "answered", low=float(lot["item"] == name), high=float(lot["item"] == name)))
            return score.score(record, "m", found, on)
        self.assertEqual((least(knowing("once")), knowing("once").guess), (0.0, 0.0))
        self.assertGreater(least(knowing("back")), 0.4)
        self.assertLess(knowing("once").asked[1], 0.9)

    def test_an_odd_question_noted_beside_an_entry_does_not_free_it_from_what_papers_ask_of_it(self):
        on = paper(a=0.5, b=0.5)
        bare, odd = ([leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, questions=some)] for some in ([], ["odd"]))
        found = [scored(1.0, on=on, leaves=leaves) for leaves in (bare, odd)]
        self.assertEqual([one.lacks for one in found], [0.0, 0.0])
        self.assertAlmostEqual(found[0].guess, found[1].guess, delta=0.05)

    def test_what_was_cut_or_never_met_is_not_proof_that_they_cannot_do_it(self):
        self.assertAlmostEqual(sum(scored(1.0).whole[1]), 0.0)

    def test_a_course_with_few_kinds_of_question_leaves_more_room_for_a_marker_who_is_always_wrong_about_one(self):
        few, many = ([leaf(f"k{n}", 1 / size, questions=[f"q{n}"]) for n in range(size)] for size in (4, 60))
        allowed = [scored(1.0, on=paper(links={f"{n}": [f"k{n}"] for n in range(len(some))}, **{f"{n}": 1 / len(some) for n in range(len(some))}), leaves=some).allowed for some in (few, many)]
        self.assertGreater(allowed[0], allowed[1] + 0.05)

    def test_a_study_day_with_no_draw_lowers_the_low_end_and_never_the_high_end(self):
        with_, without = scored(0.0, empty=["x"] * 10), scored(0.0)
        self.assertGreater(with_.asked[1], without.asked[1])
        with_, without = scored(0.5, empty=["x"] * 10), scored(0.5)
        self.assertLess(least(with_), least(without))

    def test_the_more_questions_the_markers_throw_out_the_less_the_rest_are_trusted(self):
        def with_voids(share):
            record, found = Made(), []
            for day in range(1, 101):
                found.append(lots.Drawn(record.draw(at(day), LEAVES), "void" if day % 10 < 10 * share else "answered", low=1.0, high=1.0))
            return least(score.score(record, "m", found, EVEN))
        self.assertAlmostEqual(with_voids(0) - with_voids(0.5), 0.05, places=2)

    def test_nothing_drawn_or_no_real_paper_shows_nothing(self):
        for found in (score.score(Made(), "m", [], EVEN), scored(1.0, on=None)):
            self.assertEqual((found.asked, found.guess), ((0.0, 1.0), None))


class TheFourWeeks(unittest.TestCase):
    def test_they_are_counted_back_from_the_test_so_nobody_can_choose_them(self):
        record = Made(test_on=70)
        for today, begins in ((0, -14), (13, -14), (14, 14), (41, 14), (42, 42), (69, 42), (90, 42)):
            self.assertEqual(score.block(record, "m", FIRST + timedelta(days=today)), FIRST + timedelta(days=begins), today)

    def test_moving_the_date_of_the_test_can_only_make_the_stretch_longer(self):
        for moved in (55, 71, 90):
            record = Made(test_on=70)
            lot = record.draw(at(20), LEAVES)
            lot["frame"] = json.dumps({"test_at": (FIRST + timedelta(days=70)).isoformat(), "leaves": LEAVES})
            record.targets["m"]["at"] = (FIRST + timedelta(days=moved)).isoformat()
            self.assertLessEqual(score.block(record, "m", FIRST + timedelta(days=69)), FIRST + timedelta(days=42), moved)

    def test_with_no_test_day_they_are_counted_on_from_the_first_draw(self):
        self.assertEqual([score.block(Made(), "m", FIRST + timedelta(days=today)) for today in (0, 27, 28)], [FIRST, FIRST, FIRST + timedelta(days=28)])


if __name__ == "__main__":
    unittest.main()
