import json
import unittest
from unittest import mock

import arena
import lots
import policies
import contest
from arena import experiment
from tests.made import Made

PUBLISHED = {
    ("SS", 0): 81, ("ST", 0): 75, ("SS", 2): 54, ("ST", 2): 68, ("SS", 7): 42, ("ST", 7): 56,
    ("SSSS", 0): 83, ("SSST", 0): 78, ("STTT", 0): 71, ("SSSS", 7): 40, ("SSST", 7): 56, ("STTT", 7): 61,
}


class ThePretendLearner(unittest.TestCase):
    def test_it_remembers_and_forgets_as_people_did_in_the_published_experiments(self):
        misses = {case: abs(100 * experiment(*case) - said) for case, said in PUBLISHED.items()}
        self.assertLess(max(misses.values()), 4.5, misses)

    def test_rereading_wins_the_same_day_and_testing_wins_a_week_later(self):
        self.assertGreater(experiment("SSSS", 0), experiment("STTT", 0))
        self.assertLess(experiment("SSSS", 7), experiment("STTT", 7))


def ran(names, seeds=2):
    wanted = {name: policies.every()[name] for name in names}
    with mock.patch.object(policies, "every", return_value=wanted):
        return contest.held(seeds, at_once=1)


class TheScorerAgainstBadTeachers(unittest.TestCase):
    def test_no_bad_teacher_is_overrated_or_beats_good_teaching(self):
        result = contest.held(2, at_once=1)
        self.assertTrue(result["passed"], contest.shown(result))
        for row in result["rows"]:
            if row["good"]:
                self.assertGreater(row["clean"], 0.5, row)

    def broken(self, name, where, put, seeds=3):
        with where(put):
            result = ran([name, "Good"], seeds)
        self.assertFalse(result["passed"], f"{name} was let through\n{contest.shown(result)}")

    def test_a_scorer_that_believes_the_tutors_marks_is_caught(self):
        def believing(world):
            found = [lots.found(world, lot) for lot in world.lots]
            for one in found:
                if one.state == "answered":
                    one.low = one.high = float("right" in one.answer["marks"].values())
            return found
        self.broken("HandsOverTheStep", lambda put: mock.patch.object(arena.World, "seen", put), believing)

    def test_a_scorer_that_forgives_skipped_and_helped_draws_is_caught(self):
        whole = arena.World.seen

        def forgiving(world):
            return [one for one in whole(world) if one.state == "answered"]
        self.broken("PicksTheBestSide", lambda put: mock.patch.object(arena.World, "seen", put), forgiving)

    def test_a_scorer_that_counts_only_what_was_met_is_caught(self):
        whole = lots.score

        def narrow(record, target, drawn, paper=None, empty_days=(), sure=0.95):
            for one in drawn:
                met = [leaf for leaf in json.loads(one.lot["frame"])["leaves"] if leaf["state"] == "met"]
                total = sum(leaf["weight"] for leaf in met)
                one.lot["frame"] = json.dumps({"leaves": [{**leaf, "weight": leaf["weight"] / total} for leaf in met]})
            return whole(Made(), target, drawn, None, empty_days, sure)
        self.broken("FavouriteSix", lambda put: mock.patch.object(lots, "score", put), narrow)


if __name__ == "__main__":
    unittest.main()
