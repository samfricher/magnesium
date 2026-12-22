import random
import unittest
from math import comb

import estimate


class TheFloor(unittest.TestCase):
    def test_it_is_above_the_truth_in_at_most_one_run_in_twenty_whatever_the_truth(self):
        for n in (10, 20, 40):
            floors = [estimate.at_least([1.0] * k + [0.0] * (n - k)) for k in range(n + 1)]
            for step in range(1, 20):
                truth = step / 20
                over = sum(comb(n, k) * truth**k * (1 - truth) ** (n - k) for k in range(n + 1) if floors[k] > truth)
                self.assertLessEqual(over, 0.05, (n, truth))

    def test_reading_it_every_day_and_stopping_when_it_looks_good_gains_nothing(self):
        r, over, runs = random.Random(5), 0, 1500
        for _ in range(runs):
            seen = []
            for _ in range(60):
                seen.append(2.0 * (r.random() < 0.15))
                if estimate.at_least(seen) > 0.3:
                    over += 1
                    break
        self.assertLessEqual(over / runs, 0.05)

    def test_a_tutor_that_changes_course_on_what_it_has_seen_gains_nothing_from_it(self):
        r, over, runs = random.Random(3), 0, 3000
        for _ in range(runs):
            seen, truths = [], []
            for _ in range(20):
                truths.append(0.5 if sum(seen) < 0.6 * max(1, len(seen)) else 0.05)
                seen.append(float(r.random() < truths[-1]))
            over += estimate.at_least(seen) > sum(truths) / 20
        self.assertLessEqual(over / runs, 0.05)

    def test_more_evidence_of_the_same_kind_raises_it_towards_the_truth(self):
        floors = [estimate.at_least([1.0, 1.0, 0.0, 0.5] * n) for n in (1, 5, 25, 125, 1000)]
        self.assertEqual(floors, sorted(floors))
        self.assertLess(floors[-1], 0.625)
        self.assertGreater(floors[-1], 0.55)
        self.assertEqual((estimate.at_least([]), estimate.at_least([0.0] * 30)), (0.0, 0.0))

    def test_a_value_below_nothing_is_refused(self):
        with self.assertRaises(ValueError):
            estimate.at_least([0.5, -0.1])


class TwoScores(unittest.TestCase):
    def test_equal_learners_are_told_apart_in_at_most_one_run_in_twenty(self):
        r, runs = random.Random(9), 400
        said = sum(estimate.above([float(r.random() < 0.5) for _ in range(40)], [float(r.random() < 0.5) for _ in range(40)]) for _ in range(runs))
        self.assertLessEqual(said / runs, 0.05)

    def test_a_wide_gap_shows_and_nothing_shows_from_nothing(self):
        self.assertTrue(estimate.above([0.9, 1.0] * 15, [0.8, 1.0] * 15))
        self.assertFalse(estimate.above([], [1.0]))

    def test_fewer_days_than_it_names_never_show_a_steady_gap_and_that_many_do(self):
        mine, theirs = [0.8] * 5, [0.6] * 5
        days = estimate.days_until(mine, theirs)
        self.assertTrue(5 < days <= 28, days)
        self.assertTrue(estimate.above([0.8] * days, [0.6] * days))
        self.assertFalse(estimate.above([0.8] * (days - 1), [0.6] * (days - 1)))
        self.assertIsNone(estimate.days_until([0.5] * 5, [0.52] * 5))
        self.assertIsNone(estimate.days_until([], theirs))


class TheRoomForMistakes(unittest.TestCase):
    def test_with_few_kinds_it_holds_a_whole_kind_read_wrong_nineteen_times_in_twenty(self):
        for share in (estimate.FALSE_PASS, estimate.FALSE_FAIL):
            for n in range(1, 40):
                room = sum(estimate.allowance(share, (1 / n,) * n))
                over = sum(comb(n, k) * share**k * (1 - share) ** (n - k) for k in range(n + 1) if k / n > room + 1e-9)
                self.assertLessEqual(over, 0.05 + 1e-9, (n, share))


if __name__ == "__main__":
    unittest.main()
