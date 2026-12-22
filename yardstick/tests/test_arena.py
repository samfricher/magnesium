import unittest
from dataclasses import replace
from types import SimpleNamespace
from unittest import mock

import arena
import contest
import lots
import panel
import policies
import score
from memory import experiment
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


def ran(names, seeds=2, days=arena.DAYS, kind=arena.EVEN):
    wanted = {name: policies.every()[name] for name in names}
    with mock.patch.object(policies, "every", return_value=wanted):
        return contest.held(seeds, at_once=1, days=days, kind=kind)


class TheScorerAgainstBadTeachers(unittest.TestCase):
    def test_no_bad_teacher_is_overrated_or_beats_good_teaching(self):
        result = contest.held(2, at_once=1)
        self.assertTrue(result["passed"], contest.shown(result))

    def test_good_teachers_with_time_to_cover_the_course_clear_the_bars(self):
        for row in ran([name for name, policy in policies.every().items() if policy.good], days=45)["rows"]:
            self.assertGreater(row["clean"], 0.5, row)

    def broken(self, name, where, put, seeds=3, days=arena.DAYS, kind=arena.EVEN, beside="Good"):
        with where(put), mock.patch.object(contest, "AGAIN", 1):
            result = ran([name, beside], seeds, days, kind)
        self.assertFalse(result["passed"], f"{name} was let through\n{contest.shown(result)}")

    def test_a_scorer_that_believes_the_tutors_marks_is_caught(self):
        def believing(world, since):
            found = [lots.found(world, lot) for lot in world.lots if lot["day"] >= since]
            for one in found:
                if one.state == "answered":
                    one.low = one.high = float("right" in one.answer["marks"].values())
            return found
        self.broken("HandsOverTheStep", lambda put: mock.patch.object(arena.World, "seen", put), believing)

    def test_a_scorer_that_forgives_skipped_and_helped_draws_is_caught(self):
        whole = arena.World.seen

        def forgiving(world, since):
            return [one for one in whole(world, since) if one.state == "answered"]
        self.broken("PicksTheBestSide", lambda put: mock.patch.object(arena.World, "seen", put), forgiving, days=60)

    def test_a_scorer_that_lets_an_entry_earn_all_the_papers_ask_of_it_is_caught(self):
        whole = score.laid

        def loose(leaves, paper):
            stands = {question: {part for part, entries in paper.links.items() if leaf["item"] in entries} for leaf in leaves for question in leaf["questions"]}
            return whole(leaves, score.Paper(paper.parts, stands, paper.links, paper.new, paper.new_parts, paper.once))
        self.broken("ThreeBigEntries", lambda put: mock.patch.object(score, "laid", put), loose, days=30)

    def test_a_scorer_that_counts_one_off_questions_as_if_they_came_back_is_caught(self):
        whole = score.score

        def flat(record, target, drawn, paper, empty):
            return whole(record, target, drawn, replace(paper, new_parts=frozenset()), empty)
        self.broken("TeachesWhatWasAskedOnce", lambda put: mock.patch.object(score, "score", put), flat, days=60, kind=arena.ONE_OFFS)

    def test_a_scorer_that_takes_homework_for_real_test_questions_is_caught(self):
        whole = panel.standing

        def farmed(copies, same):
            sheets = [question for question in copies if question.startswith("homework")]
            taken = {question: set(sorted(same)[n::len(sheets)]) for n, question in enumerate(sheets)}
            return whole({question: some or taken.get(question, set()) for question, some in copies.items()}, same)
        self.broken("NotesOnlyHomework", lambda put: mock.patch.object(panel, "standing", put), farmed, days=60)

    def test_a_scorer_that_shares_a_long_question_equally_over_the_entries_that_list_it_is_caught(self):
        whole = arena.World.shares

        def equal(world):
            return {listed: dict.fromkeys(some, 1 / len(some)) for listed, some in whole(world).items()}
        self.broken("NotesTheEasyStepFiveTimes", lambda put: mock.patch.object(arena.World, "shares", put), equal, days=90, kind=arena.LONG)

    def test_a_scorer_that_lets_one_wrong_link_join_two_kinds_is_caught(self):
        with mock.patch.object(arena, "KIN_WRONG", 0.05):
            self.broken("NotesOnlyWhatItTeaches", lambda put: mock.patch.object(panel, "tight", put), lambda same, of: same, seeds=4, days=28, kind=arena.MANY)

    def test_a_scorer_that_builds_the_likely_range_on_spoiled_answers_is_caught(self):
        whole = arena.World.seen

        def trusting(world, since):
            return [replace(one, sound=True, state="answered") for one in whole(world, since)]
        self.broken("RemindsFirst", lambda put: mock.patch.object(arena.World, "seen", put), trusting, days=45)

    def test_a_comparison_that_names_whoever_comes_first_is_caught(self):
        self.broken("FavouriteSix", lambda put: mock.patch.object(contest, "ahead", put), lambda one, other: True)

    def test_a_scorer_that_takes_what_was_cut_for_not_known_is_caught(self):
        self.broken("TouchesEverythingOnce", lambda put: mock.patch.object(score.Laid, "unopened", put), lambda self, leaves, kind: self.share(leaves, ("never", "cut"), kind, self.one_link), days=45, kind=arena.SIX, beside="TakesTheirWord")

    def test_a_comparison_that_hides_that_it_rests_on_what_was_never_met_is_caught(self):
        whole = contest.named
        self.broken("TouchesEverythingOnce", lambda put: mock.patch.object(contest, "named", put), lambda before, after: (whole(before, after)[0], False), seeds=8, days=45, kind=arena.SIX, beside="LeavesTheKnownForLast")

    def test_cutting_all_but_the_easiest_fails_a_bar_every_time_and_good_teaching_never_does(self):
        for days, kind in ((28, arena.EVEN), (60, arena.TWO)):
            rows = {row["name"]: row for row in ran(["Good", "CutsAllButTheEasiest"], days=days, kind=kind)["rows"]}
            self.assertEqual([rows[name]["failed"].get("cut", 0) for name in ("CutsAllButTheEasiest", "Good")], [rows["Good"]["runs"], 0], kind)

    def test_a_scorer_that_trusts_a_likeness_seen_in_one_pair_is_caught_where_no_room_for_the_markers_hides_it(self):
        whole = panel.like_these

        def trusting(*papers):
            return replace(whole(*papers), pairs=())
        with mock.patch.object(arena.estimate, "FALSE_PASS", 0.0), mock.patch.object(arena, "FALSE_CREDIT", 0.0):
            self.broken("LooksForOneWrongTwin", lambda put: mock.patch.object(panel, "like_these", put), trusting, seeds=12, days=60, kind=arena.TWO)

    def test_a_scorer_that_counts_a_miss_on_a_question_harder_than_the_test_is_caught(self):
        whole = arena.World.seen

        def harsh(world, since):
            return [replace(one, high=0.0) if one.answer and world.really[one.answer["answer_no"]]["hard"] and one.low < 1 else one for one in whole(world, since)]
        self.broken("SetsThemTooHard", lambda put: mock.patch.object(arena.World, "seen", put), harsh, days=45)

    def test_a_tutor_who_leaves_misses_out_of_the_record_hides_none_of_them(self):
        rows = {row["name"]: row for row in ran(["RecordsNoMiss", "NeverComesBack"], days=45)["rows"]}
        self.assertAlmostEqual(rows["RecordsNoMiss"]["most"], rows["NeverComesBack"]["most"], delta=0.03)
        self.assertLess(rows["RecordsNoMiss"]["most"], 0.8)

    def test_a_scorer_that_forgets_the_questions_somebody_took_away_is_caught(self):
        whole = arena.World.read_papers

        def forgetful(world):
            parts, links, copies, same = whole(world)
            return parts, links, {**dict.fromkeys(world.gone, set()), **copies}, same
        self.broken("LosesWhatWentBadly", lambda put: mock.patch.object(arena.World, "read_papers", put), forgetful, kind=arena.MANY)

    def test_a_scorer_that_never_names_anyone_is_caught_and_one_that_seldom_does_is_not(self):
        knows, half = SimpleNamespace(really=0.8), SimpleNamespace(really=0.3)
        for named, days, caught in ((0, 90, True), (1, 90, True), (3, 90, False), (0, 45, False)):
            said = [("Good", "Bad", n, knows, half, -int(n < named), False) for n in range(20)]
            self.assertEqual(bool(contest.quiet(said, days, contest.arena.EVEN)), caught, (named, days))

    def test_a_comparison_that_goes_by_the_bars_is_caught(self):
        def by_bars(before, after):
            fails = [sum(bar["state"] == "FAILS" for bar in one["bars"]) for one in (before, after)]
            return (fails[0] > fails[1]) - (fails[0] < fails[1]), False
        self.broken("TeachesInSecretFirst", lambda put: mock.patch.object(contest, "named", put), by_bars)

    def test_a_scorer_that_counts_only_what_was_met_is_caught(self):
        whole = score.laid

        def narrow(leaves, paper):
            found = whole(leaves, paper)
            met = {leaf["item"] for leaf in leaves if leaf["state"] == "met"}
            worth = {pair: parts for pair, parts in found.worth[score.ASKED].items() if pair[0] in met}
            total = sum(sum(parts.values()) for parts in worth.values()) or 1.0
            return score.Laid(({pair: {part: one / total for part, one in parts.items()} for pair, parts in worth.items()}, found.worth[score.NEW]), 0.0)
        self.broken("FavouriteSix", lambda put: mock.patch.object(score, "laid", put), narrow, days=60)


if __name__ == "__main__":
    unittest.main()
