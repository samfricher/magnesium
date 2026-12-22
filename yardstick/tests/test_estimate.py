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

    def test_a_tutor_that_changes_course_on_what_it_has_seen_gains_nothing_from_it(self):
        r, over, runs = random.Random(3), 0, 4000
        for _ in range(runs):
            seen, truths = [], []
            for _ in range(20):
                truths.append(0.5 if sum(seen) < 0.6 * max(1, len(seen)) else 0.05)
                seen.append(float(r.random() < truths[-1]))
            over += estimate.at_least(seen) > sum(truths) / 20
        self.assertLess(over / runs, 0.05)

    def test_more_evidence_of_the_same_kind_raises_it_and_none_gives_nothing(self):
        floors = [estimate.at_least([1.0, 1.0, 0.0, 0.5] * n) for n in (1, 5, 25, 125)]
        self.assertEqual(floors, sorted(floors))
        self.assertLess(floors[-1], 0.625)
        self.assertEqual((estimate.at_least([]), estimate.at_least([0.0] * 30)), (0.0, 0.0))

    def test_a_value_that_is_not_a_share_is_refused(self):
        with self.assertRaises(ValueError):
            estimate.at_least([0.5, 1.2])

    def test_a_ten_point_gap_takes_hundreds_of_questions(self):
        self.assertTrue(200 < estimate.draws_needed(0.10) < 400)


if __name__ == "__main__":
    unittest.main()
