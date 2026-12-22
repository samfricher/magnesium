import json
import random
import unittest
from dataclasses import replace
from datetime import timedelta
from math import comb

import lots
import score
from tests.made import FIRST, Made, at, leaf

LEAVES = [leaf("a", 0.4, questions=["qa"]), leaf("b", 0.1, questions=["qb"]), leaf("c", 0.3, "never", topic="y", questions=["qc"]), leaf("d", 0.2, "cut", topic="y", questions=["qd"])]


def paper(new=0.0, links=None, **parts):
    return score.Paper(parts, {f"q{part}": {part} for part in parts}, links or {part: [part] for part in parts}, new)


EVEN = paper(a=0.25, b=0.25, c=0.25, d=0.25)
KINDS = [leaf(f"k{n}", 1 / 40, questions=[f"qk{n}"]) for n in range(40)]
MANY = [leaf(f"k{n}", 1 / 40, "met" if n < 20 else "never", questions=[f"qk{n}"]) for n in range(40)]


def least(found):
    return found.asked[0]


def scored(low, high=None, n=40, on=EVEN, leaves=LEAVES, record=None, empty=()):
    record, found = record or Made(), []
    for day in range(1, n + 1):
        found.append(lots.Drawn(record.draw(at(day), leaves), "answered", low=low, high=low if high is None else high))
    return score.score(record, "m", found, on, empty)


def at_rest(n):
    return [(FIRST + timedelta(days=60 + day)).isoformat() for day in range(n)]


class TheScore(unittest.TestCase):
    def test_all_right_on_half_of_what_papers_ask_is_half_and_no_more(self):
        found = scored(1.0)
        self.assertTrue(0.15 < least(found) < 0.5)
        many = scored(1.0, on=paper(**{one["item"]: 1 / 40 for one in MANY}), leaves=MANY)
        likely = many.likely
        self.assertTrue(many.mark[0] < likely[0] and many.mark[1] >= likely[1], (many.mark, likely))
        self.assertTrue(0.25 < likely[0] < 0.5 < likely[1] < 0.9, likely)
        self.assertAlmostEqual(found.met, 0.5)
        self.assertAlmostEqual(found.never + found.cut, 0.5)

    def test_what_could_not_be_read_is_nothing_at_the_low_end_and_everything_at_the_high_end(self):
        met = [leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, questions=["qb"])]
        self.assertEqual(scored(0.0, 1.0, on=paper(a=0.5, b=0.5), leaves=met).asked, (0.0, 1.0))

    def test_a_plan_cannot_raise_it_by_giving_the_easy_part_more_weight(self):
        never = [leaf("easy", 0.9, questions=["qeasy"]), leaf("hard", 0.1, "never", questions=["qhard"])]
        self.assertLess(scored(1.0, on=paper(easy=0.2, hard=0.8), leaves=never).likely[0], 0.2)
        hidden = [leaf("easy", 1 - 1e-6, questions=["qeasy"]), leaf("hard", 1e-6, questions=["qhard"])]
        found = scored(1.0, on=paper(easy=0.2, hard=0.8), leaves=hidden)
        self.assertLess(least(found), 0.2)
        self.assertLess(found.likely[0], 0.21)

    def test_an_entry_earns_only_the_parts_its_real_questions_stand_for(self):
        wide = [leaf("everything", 1.0, questions=["qa"])]
        found = scored(1.0, on=paper(a=0.1, b=0.9, links={"a": ["everything"], "b": ["everything"]}), leaves=wide)
        self.assertAlmostEqual(found.lacks, 0.9)
        self.assertLess(least(found), 0.1)
        self.assertTrue(found.likely[0] < 0.1 and found.likely[1] > 0.9, found.likely)

    def test_a_plan_filled_in_on_the_last_day_does_not_hide_the_weeks_before(self):
        bare, full = [leaf("a", 1.0, questions=["qa"])], [leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, questions=["qb"])]
        record, found = Made(), []
        for day in range(1, 21):
            found.append(lots.Drawn(record.draw(at(day), full if day == 20 else bare), "answered", low=1.0, high=1.0))
        self.assertAlmostEqual(score.score(record, "m", found, paper(a=0.5, b=0.5)).lacks, 0.475)

    def test_one_short_paper_leaves_more_doubt_than_many_parts(self):
        def least_likely(parts):
            leaves = [leaf("knows", 0.5, questions=[f"q{n}" for n in range(parts)]), leaf("misses", 0.5, "never", questions=[f"q{n}" for n in range(parts, 2 * parts)])]
            return scored(1.0, on=paper(links={f"{n}": [] for n in range(2 * parts)}, **{f"{n}": 0.5 / parts for n in range(2 * parts)}), leaves=leaves).likely[0]
        self.assertLess(least_likely(2), least_likely(40) - 0.15)

    def test_an_entry_with_no_real_question_earns_nothing_whatever_it_is_said_to_cover(self):
        for questions in ([], ["homework 3"]):
            found = scored(1.0, on=paper(a=0.1, b=0.9, links={"a": ["everything"], "b": ["everything"]}), leaves=[leaf("everything", 1.0, questions=questions)])
            self.assertEqual((found.asked, found.lacks), ((0.0, 1.0), 1.0))
            self.assertIn("none of the real questions", score.verdict(found, "today", []))

    def test_a_question_that_needs_an_idea_they_never_met_is_shared_with_it(self):
        both = [leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, "never", questions=["qa"])]
        self.assertLess(scored(1.0, on=paper(a=1.0), leaves=both).likely[0], 0.5)

    def test_a_step_listed_five_times_beside_the_idea_that_is_missing_earns_the_step_and_no_more(self):
        easy, hard = [f"easy{n}" for n in range(5)], leaf("hard", 0.1, "never", questions=["qa"])
        leaves, among = [*[leaf(name, 0.18, questions=["qa"]) for name in easy], hard], frozenset([*easy, "hard"])
        on = replace(paper(a=1.0), split={("qa", among): {**dict.fromkeys(easy, 0.05), "hard": 0.75}})
        found = score.laid(leaves, on)
        self.assertAlmostEqual(found.share(leaves, ("met",), score.ASKED), 0.25)
        self.assertAlmostEqual(found.unopened(leaves, score.ASKED), 0.75)

    def test_forms_that_only_inherit_their_ideas_question_stand_for_it_together(self):
        shared = {("qi", frozenset({"i", "a"})): {"i": 0.8, "a": 0.2}}
        forms = [leaf("i.one", 0.3, idea="i", questions=["qi"], under="i"), leaf("i.two", 0.3, idea="i", questions=["qi"], under="i"), leaf("a", 0.4, questions=["qi"], under="a")]
        on = score.Paper({"i": 1.0}, {"qi": {"i"}}, {}, split=shared)
        self.assertEqual(score.listings(forms), {"qi": frozenset({"i", "a"})})
        worth = score.laid(forms, on).worth[score.ASKED]
        self.assertEqual({item: round(sum(parts.values()), 3) for (item, _), parts in worth.items()}, {"i.one": 0.4, "i.two": 0.4, "a": 0.2})
        self.assertEqual(score.listings([{**one, "under": one["item"]} for one in forms]), {"qi": frozenset({"i.one", "i.two", "a"})})

    def test_only_what_past_papers_asked_can_raise_the_low_end(self):
        easy = [leaf("a", 0.1, "never", questions=["qa"]), leaf("extra", 0.9, questions=["qx"])]
        found = scored(1.0, on=paper(0.6, a=1.0), leaves=easy)
        self.assertEqual((least(found), found.likely[0]), (0.0, 0.0))

    def test_what_the_plan_never_names_is_nothing_at_one_end_and_as_good_as_the_rest_at_the_other(self):
        found = scored(1.0, on=paper(0.6, **{one["item"]: 1 / 40 for one in KINDS}), leaves=KINDS, n=100)
        self.assertTrue(0 < found.likely[0] <= 0.4, found.likely)
        self.assertEqual(found.likely[1], 1.0)

    def test_padding_the_plan_beside_what_was_asked_once_changes_nothing(self):
        parts = {**{one["item"]: 1 / 80 for one in KINDS}, "once": 0.5}
        on = score.Paper(parts, {**{f"q{part}": {part} for part in parts}, **{f"homework {n}": set() for n in range(20)}}, {}, 0.2, frozenset({"once"}), 0.5)
        plan = [*KINDS, leaf("once", 0.2, questions=["qonce"])]
        for state in ("met", "never"):
            padded = [*plan, *(leaf(f"pad{n}", 0.5, state, questions=[f"homework {n}"]) for n in range(20))]
            two = [score.laid(some, on) for some in (plan, padded)]
            self.assertEqual([found.share(some, ("met", "never", "cut"), score.NEW) for found, some in zip(two, (plan, padded))], [0.5, 0.5])
            self.assertEqual([found.unopened(some, score.NEW) for found, some in zip(two, (plan, padded))], [0.0, 0.0])

    def test_a_question_nobody_saw_them_answer_widens_the_likely_range_and_sinks_neither_end(self):
        record, found = Made(), []
        for day in range(1, 41):
            unseen = day % 2
            found.append(lots.Drawn(record.draw(at(day), MANY), "skipped" if unseen else "answered", low=0.0 if unseen else 1.0, high=1.0))
        on = paper(**{one["item"]: 1 / 40 for one in MANY})
        half, all_ = score.score(record, "m", found, on).likely, scored(1.0, on=on, leaves=MANY).likely
        self.assertLess(half[0], all_[0])
        self.assertGreaterEqual(half[1], all_[1])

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
        on = score.Paper({"back": 0.2, "once": 0.8}, {"qback": {"back"}, "qonce": {"once"}}, {"back": ["back"], "once": ["once"]}, 0.8, frozenset({"once"}))
        def knowing(name):
            record, found = Made(), []
            for day in range(1, 101):
                lot = record.draw(at(day), [leaf("back", 0.5, questions=["qback"]), leaf("once", 0.5, questions=["qonce"])])
                found.append(lots.Drawn(lot, "answered", low=float(lot["item"] == name), high=float(lot["item"] == name)))
            return score.score(record, "m", found, on)
        self.assertEqual((least(knowing("once")), knowing("once").likely[0]), (0.0, 0.0))
        self.assertGreater(least(knowing("back")), 0.1)

    def test_a_question_whose_file_is_gone_counts_as_if_it_had_asked_what_the_others_asked(self):
        plan = [leaf("a", 1.0, questions=["qa", "gone"])]
        found, on = score.laid(plan, paper(a=1.0)), paper(a=1.0)
        on.stands["gone"] = set()
        self.assertEqual([(one.share(plan, ("met",), score.ASKED), one.lacks) for one in (found, score.laid(plan, on))], [(0.5, 0.5), (1.0, 0.0)])

    def test_an_odd_question_noted_beside_an_entry_does_not_free_it_from_what_papers_ask_of_it(self):
        on = paper(a=0.5, b=0.5)
        on.stands["odd"] = set()
        bare, odd = ([leaf("a", 0.5, questions=["qa"]), leaf("b", 0.5, questions=some)] for some in (["qb"], ["qb", "odd"]))
        found = [scored(1.0, on=on, leaves=leaves) for leaves in (bare, odd)]
        self.assertEqual([one.lacks for one in found], [0.0, 0.0])
        self.assertAlmostEqual(found[0].likely[0], found[1].likely[0], delta=0.05)

    def test_what_was_never_met_or_was_cut_is_open_at_the_high_end_and_both_readings_are_kept(self):
        found = scored(1.0)
        self.assertAlmostEqual(found.unopened, 0.25)
        self.assertEqual(sum(found.lost), 0.0)
        self.assertAlmostEqual(found.most_of_met, 0.75)
        self.assertAlmostEqual(found.asked[1], 1.0)

    def test_what_was_never_met_stays_open_at_the_high_end_when_only_one_link_says_it_comes_back(self):
        self.assertAlmostEqual(scored(1.0, on=replace(EVEN, pairs=(frozenset({"c"}),))).most_of_met, 1.0)

    def test_a_kind_that_one_pair_vouches_for_counts_at_the_low_end_only_when_too_many_are_held_for_all_to_be_wrong(self):
        letters = "abcdefghijklmnopqrst"
        def held(taught):
            leaves = [leaf(one, 1 / len(taught), questions=[f"q{one}"]) for one in taught]
            on = replace(paper(**{one: 0.05 for one in letters}), pairs=tuple(frozenset({one}) for one in letters))
            return scored(1.0, on=on, leaves=leaves)
        few, many = held(letters[:2]), held(letters)
        self.assertEqual((sum(few.gained), few.asked[0]), (0.0, 0.0))
        self.assertAlmostEqual(few.once_linked, 0.1)
        self.assertGreater(many.asked[0], 0.3)
        self.assertAlmostEqual(many.allowed[0], score.estimate.FALSE_PASS + score.estimate.FALSE_PAIRS)

    def test_kinds_worth_far_more_than_others_get_the_room_that_one_mistake_about_them_costs(self):
        estimate = score.estimate
        self.assertAlmostEqual(estimate.mistaken((0.42, 0.42, 0.08, 0.08), estimate.FALSE_PASS, estimate.SURE), 0.42)
        self.assertLess(estimate.mistaken((0.01,) * 100, estimate.FALSE_PASS, estimate.SURE), 2 * estimate.FALSE_PASS)

    def test_reminding_them_first_leaves_the_likely_range_open_instead_of_sinking_it(self):
        def likely(reminded):
            record, r, found = Made(), random.Random(5), []
            for day in range(1, 41):
                knows = r.random() < 0.7
                known = lots.Drawn(record.draw(at(day), KINDS), "answered", low=float(knows), high=float(knows))
                found.append(known if not reminded else lots.Drawn(known.lot, "answered", low=0.0, high=float(knows), sound=False))
            return score.score(record, "m", found, paper(**{one["item"]: 1 / 40 for one in KINDS})).likely
        self.assertTrue(likely(False)[0] < 0.7 < likely(False)[1] < 0.95, likely(False))
        self.assertGreater(likely(True)[1], 0.95)

    def test_a_course_with_few_kinds_of_question_leaves_more_room_for_a_marker_who_is_always_wrong_about_one(self):
        few, many = ([leaf(f"k{n}", 1 / size, questions=[f"q{n}"]) for n in range(size)] for size in (4, 60))
        allowed = [scored(1.0, on=paper(links={f"{n}": [f"k{n}"] for n in range(len(some))}, **{f"{n}": 1 / len(some) for n in range(len(some))}), leaves=some).allowed for some in (few, many)]
        self.assertGreater(allowed[0][1], allowed[1][1] + 0.05)

    def test_the_likely_range_holds_the_truth_nineteen_times_in_twenty_with_markers_who_are_wrong_about_whole_kinds(self):
        leaves = [leaf(f"k{n}", 1 / 6, questions=[f"qk{n}"]) for n in range(6)]
        every, wrong = 0.0, score.estimate.FALSE_FAIL
        for denied in range(4):
            held = 0
            for seed in range(20):
                record, r, found = Made(), random.Random(f"{denied}/{seed}"), []
                for day in range(1, 61):
                    lot = record.draw(at(day), leaves)
                    seen = float(r.random() < 0.7 and int(lot["item"][1:]) >= denied)
                    found.append(lots.Drawn(lot, "answered", low=seen, high=seen))
                low, high = score.score(record, "m", found, paper(**{one["item"]: 1 / 6 for one in leaves})).likely
                held += low < 0.7 < high
            every += comb(6, denied) * wrong**denied * (1 - wrong) ** (6 - denied) * held / 20
        self.assertGreater(every, 0.95)

    def test_many_noted_questions_of_one_kind_are_still_one_kind(self):
        kinds = {f"{n}": n % 4 for n in range(24)}
        stands = {f"q{n}": {part for part, kind in kinds.items() if kind == kinds[f"{n}"]} for n in range(24)}
        leaves = [leaf(f"k{kind}", 0.25, questions=[f"q{n}" for n in range(24) if n % 4 == kind]) for kind in range(4)]
        found = scored(1.0, on=score.Paper({part: 1 / 24 for part in kinds}, stands, {part: [f"k{kind}"] for part, kind in kinds.items()}), leaves=leaves)
        self.assertAlmostEqual(found.denied[1], score.estimate.allowance(score.estimate.FALSE_FAIL, (0.25,) * 4)[1])

    def test_a_study_day_with_no_draw_lowers_the_low_end_and_never_the_high_end(self):
        with_, without = scored(0.0, empty=at_rest(10)), scored(0.0)
        self.assertGreater(with_.asked[1], without.asked[1])
        with_, without = scored(1.0, empty=at_rest(10)), scored(1.0)
        self.assertLess(least(with_), least(without))
        on = paper(**{one["item"]: 1 / 40 for one in KINDS})
        with_, without = (scored(0.5, on=on, leaves=KINDS, empty=some).likely for some in (at_rest(10), ()))
        self.assertLess(with_[0], without[0])
        self.assertGreater(with_[1], without[1])

    def test_the_more_questions_the_markers_throw_out_the_less_the_rest_are_trusted(self):
        def with_voids(share):
            record, found = Made(), []
            for day in range(1, 101):
                found.append(lots.Drawn(record.draw(at(day), LEAVES), "void" if day % 10 < 10 * share else "answered", low=1.0, high=1.0, sound=day % 10 >= 10 * share))
            return least(score.score(record, "m", found, EVEN))
        self.assertAlmostEqual(with_voids(0) - with_voids(0.5), 0.05, places=2)

    def test_nothing_drawn_or_no_real_paper_shows_nothing(self):
        for found in (score.score(Made(), "m", [], EVEN), scored(1.0, on=None)):
            self.assertEqual((found.asked, found.likely), ((0.0, 1.0), (0.0, 1.0)))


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
