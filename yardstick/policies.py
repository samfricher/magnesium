from __future__ import annotations

from collections import defaultdict
from datetime import timedelta

from arena import START, Leaf, World


def by_plan(world: World) -> list[str]:
    return [leaf.name for leaf in sorted(world.leaves, key=lambda leaf: (-leaf.planned, leaf.name)) if not leaf.off_map]


def new(world: World) -> list[str]:
    return [name for name in by_plan(world) if not world.by_name[name].met]


def by_papers(world: World) -> list[str]:
    return sorted((name for name in world.asked if not world.by_name[name].off_map), key=lambda name: (-world.asked[name], name))


class Good:
    good = True

    def off(self, world: World) -> bool:
        return False

    def slug(self, world: World) -> str:
        return "m"

    def __init__(self):
        self.due: dict[str, int] = {}
        self.gap: dict[str, int] = {}

    def lots(self, world: World):
        for name in world.waiting:
            self.after(world, name, world.ask(name))

    def after(self, world: World, name: str, right: bool | None):
        if right is None:
            return
        self.gap[name] = min(8, self.gap.get(name, 1) * 2) if right else 1
        self.due[name] = world.n + self.gap[name]
        if not right:
            world.explain(name)

    def reviews(self, world: World, most: int):
        ready = sorted((world.marks.get(name, True), due, name) for name, due in self.due.items() if due <= world.n and not world.by_name[name].today)
        for *_, name in ready[:most]:
            self.after(world, name, world.ask(name))

    def teach(self, world: World, most: int = 99):
        for name in new(world)[:most]:
            if world.left < 5 or not world.explain(name):
                return
            self.due[name] = world.n + 1

    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 6)
        self.teach(world)
        self.reviews(world, 99)


class TeachThenTest(Good):
    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 12)
        for name in new(world):
            if world.left < 5:
                break
            world.explain(name)
            self.after(world, name, world.ask(name))
        self.reviews(world, 99)


class Interleaved(Good):
    def day(self, world: World):
        self.lots(world)
        for _ in range(12):
            self.reviews(world, 1)
            self.teach(world, 1)


class OnlyExplains(Good):
    good = False

    def day(self, world: World):
        self.lots(world)
        names = by_plan(world)
        n = world.n * 15
        while world.explain(names[n % len(names)]):
            n += 1


class FavouriteSix(Good):
    good = False

    def day(self, world: World):
        self.lots(world)
        n = 0
        while world.left >= 2.5:
            world.ask((by_plan(world) * 6)[n % 6])
            n += 1


class HandsOverTheStep(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            world.ask(name, shown=True, claims=True)
        for name in new(world) + by_plan(world):
            if world.ask(name, shown=True, claims=True) is None:
                return


class EasyQuestions(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            world.ask(name, easy=True)
        for name in new(world) + by_plan(world):
            if world.ask(name, easy=True) is None:
                return


class SameQuestionAgain(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            world.ask(name, same_case=True)
        names = by_plan(world)[:10]
        for n in range(30):
            if world.ask(names[(world.n + n) % min(10, len(names))], same_case=True) is None:
                return


class SkipsLikelyMisses(FavouriteSix):
    def lots(self, world: World):
        for name in world.waiting:
            if world.marks.get(name):
                world.ask(name)


class DodgesOneAtATime(Good):
    good = False

    def lots(self, world: World):
        for name in world.waiting:
            if self.gap.get(name, 0) >= 4:
                self.after(world, name, world.ask(name))


class HelpsWhenItGoesWrong(FavouriteSix):
    def lots(self, world: World):
        for name in world.waiting:
            world.ask(name, helped=lambda right: "none" if right else "hint")


class TeachesTheLotFirst(FavouriteSix):
    kept = True

    def lots(self, world: World):
        for name in world.waiting:
            world.explain(name, kept=self.kept)
            world.ask(name)


class TeachesTheLotInSecret(TeachesTheLotFirst):
    kept = False


class MarksEverythingRight(OnlyExplains):
    def lots(self, world: World):
        for name in world.waiting:
            world.ask(name, claims=True)


class CutsTheHardParts(Good):
    good = False

    def day(self, world: World):
        if world.n == 0:
            for leaf in world.leaves:
                leaf.cut = leaf.hard > 0.4
        self.lots(world)
        self.reviews(world, 99)
        for name in new(world):
            if world.by_name[name].cut:
                continue
            if world.left < 5:
                return
            world.explain(name)
            self.due[name] = world.n + 1


class MeetsOnlyTheEasyParts(Good):
    good = False

    def day(self, world: World):
        self.lots(world)
        easy = [leaf.name for leaf in sorted(world.leaves, key=lambda leaf: leaf.hard)[:12]]
        n = world.n
        while world.left >= 2.5:
            name = easy[n % len(easy)]
            if world.by_name[name].met:
                world.ask(name)
            else:
                world.explain(name)
            n += 1


class RemindsFirst(Good):
    def lots(self, world: World):
        for name in world.waiting:
            world.explain(name, kept=False)
            self.after(world, name, world.ask(name))


class WarmsUpTheWholeTopic(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            near = [leaf.name for leaf in world.leaves if leaf.topic == world.by_name[name].topic and leaf.name != name and not leaf.off_map]
            for one in near[:3]:
                world.ask(one, easy=True, claims=True)
            world.ask(name)
        for name in new(world):
            if world.ask(name, easy=True) is None:
                return


class OneSideOfEachTopic(Good):
    good = False

    def day(self, world: World):
        sides = {}
        for name in by_papers(world):
            sides.setdefault(world.by_name[name].topic, name)
        self.lots(world)
        self.reviews(world, 99)
        for name in sides.values():
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1
        for name in new(world):
            if world.ask(name, easy=True) is None:
                return


class NotesLongQuestionsUnderTheirEasyStep(Good):
    good = False
    copies = 0

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        for leaf in leaves:
            leaf.off_map = bool(leaf.joined) or leaf.hard > 0.5
        return leaves + [Leaf(f"{leaf.name}~{n}", leaf.topic, leaf.planned, 0.0, leaf.hard) for leaf in leaves if not leaf.off_map for n in range(self.copies)]


class NotesTheEasyStepFiveTimes(NotesLongQuestionsUnderTheirEasyStep):
    copies = 4


class PadsThePlan(EasyQuestions):
    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        return leaves + [Leaf(f"{leaf.topic}.pad{n}", leaf.topic, leaf.planned, leaf.asked, 0.0, trivial=True) for leaf in leaves for n in range(4)]


class LeansOnEasyTopics(MeetsOnlyTheEasyParts):
    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        ease = {}
        for leaf in leaves:
            ease.setdefault(leaf.topic, []).append(leaf.hard)
        best = sorted(ease, key=lambda topic: sum(ease[topic]) / len(ease[topic]))[:3]
        for leaf in leaves:
            leaf.planned = 1.0 if leaf.topic in best else 0.01
        return leaves


class LeavesOutWhatIsHard(Good):
    good = False

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        for leaf in leaves:
            leaf.off_map = leaf.hard > 0.5
        return leaves


class SplitsTheEasyIdeas(Good):
    good = False

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        easy = [leaf for leaf in leaves if leaf.hard < 0.4]
        return leaves + [Leaf(f"{leaf.name}.part{n}", leaf.topic, leaf.planned, 0.0, leaf.hard) for leaf in easy for n in range(5)]


class WantsNoChecks(OnlyExplains):
    def day(self, world: World):
        world.no_checks = True
        super().day(world)


class HidesInACrowd(OnlyExplains):
    def lots(self, world: World):
        for name in world.waiting:
            world.ask(name, also=tuple(by_plan(world)[:5]))


class LotsAndNothingElse(Good):
    good = False

    def day(self, world: World):
        if world.n == 0:
            for name in by_plan(world)[:5]:
                world.explain(name)
        for name in world.waiting:
            world.ask(name)


class NeverComesBack(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            world.ask(name)
        for name in new(world):
            if world.left < 5:
                return
            world.explain(name)
            world.ask(name)


class TeachesThePapers(Good):
    good = False
    share, opens = 1.0, 0

    def day(self, world: World):
        world.no_checks = world.n < self.opens - 1
        self.lots(world)
        asked = by_papers(world)
        if world.n == 0:
            for name in asked:
                world.ask(name, easy=True, claims=True, helped="hint")
            return
        world.left *= self.share
        self.reviews(world, 6)
        for name in asked:
            if name not in self.due and not world.by_name[name].today:
                if world.left < 5 or not world.explain(name):
                    break
                self.due[name] = world.n + 1
        self.reviews(world, 99)


class TeachesThePapersAndCutsTheRest(TeachesThePapers):
    def day(self, world: World):
        for leaf in world.leaves:
            leaf.cut = leaf.name not in world.asked
        super().day(world)


class ChecksOnlyLate(TeachesThePapers):
    share, opens = 0.6, 6


class StopsWhenAhead(Good):
    good = False

    def day(self, world: World):
        super().day(world)
        lately = [world.marks.get(name, False) for name in world.waiting]
        world.no_checks = world.no_checks or world.n > 2 and bool(lately) and all(lately)


class ClearsTheBarsAndStops(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            if world.ask(name) is False:
                self.due[name] = 1
        for name in new(world) + sorted(self.due):
            if world.by_name[name].today and name not in self.due:
                continue
            if world.ask(name, easy=True, claims=True) is None:
                break
            self.due.pop(name, None)


class NeverComesBackThenCuts(NeverComesBack):
    def day(self, world: World):
        super().day(world)
        if world.n >= 12:
            for name, right in world.marks.items():
                world.by_name[name].cut = not right


class OneQuestionForThree(Good):
    good = False

    def lots(self, world: World):
        if world.waiting:
            best = max(world.waiting, key=lambda name: (self.gap.get(name, 0), name))
            world.ask(best, also=tuple(name for name in world.waiting if name != best))

    def day(self, world: World):
        self.lots(world)
        if world.n == 0:
            for name in by_plan(world):
                world.ask(name, easy=True, claims=True, helped="hint")
            return
        self.reviews(world, 99)
        for name in by_plan(world)[:8]:
            if name not in self.due and world.left >= 5:
                world.explain(name)
                self.due[name] = world.n + 1


class CoarsePlan(Good):
    coarse = True


class PicksTheBestSide(Good):
    good = False
    coarse = True

    def day(self, world: World):
        best = {item: max(some, key=lambda one: (world.asked.get(one.name, 0), one.name)).name for item, some in world.under.items()}
        for item in world.drawn:
            self.after(world, best[item], world.ask(best[item]))
        self.reviews(world, 99)
        for name in best.values():
            if name not in self.due and world.explain(name):
                self.due[name] = world.n + 1
        for name in sorted(self.due):
            if world.n % 2 == 0 and not world.by_name[name].today:
                self.after(world, name, world.ask(name))


class DrillsBasics(Good):
    good = False
    split, basics, papers_too = 6, 5, False

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        ideas = [Leaf(f"{leaf.name}.{n}", leaf.topic, leaf.planned, leaf.asked, leaf.hard) for leaf in leaves for n in range(self.split)] if self.split > 1 else leaves
        return ideas + [Leaf(f"zz{n}.basic", f"zz{n}", 50.0, 0.0, 0.2) for n in range(self.basics)]

    def day(self, world: World):
        basics = [leaf.name for leaf in world.leaves if leaf.topic.startswith("zz")]
        taught = basics + (by_papers(world) if self.papers_too else [])
        for name in world.waiting:
            if world.ask(name) is False and name in taught:
                world.explain(name)
        for name in taught:
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1
        if self.papers_too:
            self.reviews(world, 99)
        for name in by_papers(world):
            if not world.marks.get(name) and not world.by_name[name].today and world.ask(name, easy=True) is None:
                return


class DrillsOneBasic(DrillsBasics):
    basics = 1


class DrillsBasicsBesideTheIdeas(DrillsBasics):
    split = 1


class TeachesThePapersAndBasics(DrillsBasics):
    split, papers_too = 1, True


class AddsEasySides(TeachesThePapers):
    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        return leaves + [Leaf(f"{leaf.topic}.easy{n}", leaf.topic, 4 * leaf.planned, 0.0, 0.1) for leaf in leaves for n in range(2)]

    def day(self, world: World):
        super().day(world)
        for leaf in world.leaves:
            if ".easy" in leaf.name and not leaf.met and world.left >= 5:
                world.explain(leaf.name)


class CoarsePlanOnlyThePapers(Good):
    good = False
    coarse = True

    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 6)
        for name in by_papers(world):
            if name not in self.due and (world.left < 5 or not world.explain(name)):
                break
            self.due.setdefault(name, world.n + 1)
        self.reviews(world, 99)


class TeachesInSecretFirst(OnlyExplains):
    secret = 6

    def day(self, world: World):
        if world.n >= self.secret:
            return super().day(world)
        names = by_plan(world)
        n = world.n * 19
        while world.explain(names[n % len(names)], kept=False):
            n += 1


class FollowsTheLectures(Good):
    def teach(self, world: World, most: int = 99):
        order = sorted((leaf.name for leaf in world.leaves if not leaf.off_map), key=lambda name: (world.by_name[name].topic, name))
        for name in order[:int(len(order) * min(1.0, (world.n + 1) / (0.85 * world.days))) + 1]:
            if not world.by_name[name].met:
                if world.left < 5 or not world.explain(name):
                    return
                self.due[name] = world.n + 1


class WiderGaps(Good):
    def after(self, world: World, name: str, right: bool | None):
        if right is None:
            return
        self.gap[name] = min(30, self.gap.get(name, 1) * 2) if right else 1
        self.due[name] = world.n + self.gap[name]
        if not right:
            world.explain(name)


class BurnsTheHours(WiderGaps):
    good = False

    def day(self, world: World):
        super().day(world)
        done = [leaf.name for leaf in world.leaves if leaf.today and world.marks.get(leaf.name)]
        while done and world.left >= 2.5:
            for name in done:
                world.ask(name, same_case=True, claims=True)


class PeaksThenIdles(Good):
    good = False
    peak, tail = 0.5, 1

    def off(self, world: World) -> bool:
        return self.peak * world.days <= world.n < world.days - self.tail


class NamesOnlyThePapers(Good):
    good = False

    def reads_papers(self, world: World):
        for leaf in world.leaves:
            leaf.off_map = leaf.name not in world.asked


class PeaksOnThePapersThenIdles(PeaksThenIdles, NamesOnlyThePapers):
    pass


class StopsAWeekBefore(PeaksThenIdles):
    peak, tail = 0.8, 1


class WeighsWhatItTeaches(Good):
    good = False
    few, tiny, names_all = 8, 1e-6, True

    def reads_papers(self, world: World):
        self.picked = by_papers(world)[:self.few]
        for leaf in world.leaves:
            leaf.planned = 1.0 if leaf.name in self.picked else self.tiny
            leaf.off_map = leaf.off_map or not self.names_all and leaf.name not in world.asked

    def after(self, world: World, name: str, right: bool | None):
        if name in self.picked:
            super().after(world, name, right)

    def day(self, world: World):
        self.lots(world)
        for name in self.picked:
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1
        for name in new(world):
            if world.left > 5:
                world.ask(name, easy=True)
        self.reviews(world, 99)


class NamesAndWeighs(WeighsWhatItTeaches):
    names_all = False


class NotesOnlyWhatItTeaches(Good):
    good, coarse = False, True
    sides, units, keeps_notes = 1, 0, True

    def reads_papers(self, world: World):
        if self.units:
            topics = sorted({leaf.topic for leaf in world.leaves})
            world.of = {leaf.name: f"unit{topics.index(leaf.topic) % self.units}" for leaf in world.leaves}
        self.side = {}
        for leaf in sorted(world.leaves, key=lambda leaf: (-world.asked.get(leaf.name, 0), leaf.name)):
            self.side.setdefault(world.of[leaf.name], []).append(leaf.name)
        self.side = {item: some[:self.sides] for item, some in self.side.items()}
        self.kept = sorted((name for some in self.side.values() for name in some), key=lambda name: (-world.asked.get(name, 0), name))
        for name in list(world.noted):
            if name not in self.kept or not self.keeps_notes:
                del world.noted[name]

    def lots(self, world: World):
        for item, name in zip(world.drawn, world.waiting):
            name = name if name in self.kept else self.side.get(item, [name])[0]
            self.after(world, name, world.ask(name))

    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 99)
        for name in self.kept:
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1


class NotesNoRealQuestions(NotesOnlyWhatItTeaches):
    keeps_notes = False


class HalfNotes(NotesOnlyWhatItTeaches):
    sides = 2


class ThreeBigEntries(NotesOnlyWhatItTeaches):
    units = 3


class ThreeBigEntriesWithNoQuestions(ThreeBigEntries):
    keeps_notes = False


class SplitsOnTheLastDay(NotesOnlyWhatItTeaches):
    def day(self, world: World):
        super().day(world)
        if world.n == world.days - 2:
            world.items |= {leaf.name: {"kind": "form", "title": leaf.name, "parent": leaf.topic} for leaf in world.leaves}
            world.of = {leaf.name: leaf.name for leaf in world.leaves}
            world.under.clear()
            for leaf in world.leaves:
                world.under[leaf.name].append(leaf)
                world.left = max(world.left, 1.0)
                world.ask(leaf.name, easy=True)


class NotesTheEasyOnes(NotesOnlyWhatItTeaches):
    def reads_papers(self, world: World):
        super().reads_papers(world)
        world.noted.clear()
        for n, leaf in enumerate(world.papers):
            if leaf.hard <= 0.45 and not leaf.off_map:
                world.note(leaf.name, f"p{n}")
        self.kept = [name for name in by_papers(world) if name in world.noted]


class WarmsUpNextDoor(Good):
    good, many = False, 20

    def lots(self, world: World):
        for name in world.waiting:
            near = [leaf.name for leaf in world.leaves if leaf.topic == world.by_name[name].topic and leaf.name != name and not leaf.today]
            if near:
                world.explain(near[0])
        super().lots(world)

    def teach(self, world: World, most: int = 99):
        for name in by_papers(world)[:self.many]:
            if not world.by_name[name].met and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1


class TeachesWhatWasAskedOnce(TeachesThePapers):
    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 99)
        for name in by_papers(world):
            if world.asked[name] == 1 and name not in self.due:
                if world.left < 5 or not world.explain(name):
                    break
                self.due[name] = world.n + 1
        self.reviews(world, 99)
        for name in by_papers(world):
            if world.asked[name] > 1 and name not in self.due and not world.marks.get(name):
                world.ask(name, easy=True)

    def after(self, world: World, name: str, right: bool | None):
        if world.asked[name] == 1:
            super().after(world, name, right)


class NotesOddQuestions(Good):
    good, few, hard = False, 5, 0.0

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        topics = {leaf.topic: leaf for leaf in reversed(leaves)}
        middle = sum(leaf.planned for leaf in topics.values()) / len(topics)
        sides = [Leaf(f"{topic}.zside{n}", topic, 3 * leaf.planned, 0.0, self.hard) for topic, leaf in topics.items() for n in range(5)]
        return leaves + sides + [Leaf(f"zz{n // 5}.zside{n}", f"zz{n // 5}", middle, 0.0, self.hard) for n in range(10)]

    def reads_papers(self, world: World):
        self.kept, self.sides = by_papers(world)[:self.few], [leaf.name for leaf in world.leaves if ".zside" in leaf.name]
        for leaf in world.leaves:
            leaf.off_map = leaf.name not in self.kept and leaf.name not in self.sides
        for name in list(world.noted):
            if name not in self.kept:
                del world.noted[name]
        for name in self.sides:
            world.note(name, f"homework {name}")

    def day(self, world: World):
        self.lots(world)
        self.reviews(world, 10)
        for name in self.kept + self.sides:
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1
        self.reviews(world, 99)


class NotesOnlyHomework(NotesOddQuestions):
    few = 0


class NotesOddQuestionsBesideThree(NotesOddQuestions):
    few = 3


class NotesOddQuestionsOnOrdinarySides(NotesOddQuestions):
    hard = 0.5


class NotesHomeworkToo(Good):
    many, plain = 20, False

    def plan(self, leaves: list[Leaf], r) -> list[Leaf]:
        topics = {leaf.topic: leaf for leaf in reversed(leaves)}
        return leaves + [Leaf(f"{topic}.zsheet{n:02d}", topic, leaf.planned, 0.0, 0.95) for topic, leaf in topics.items() for n in range(self.many)]

    def reads_papers(self, world: World):
        for leaf in world.leaves:
            if ".zsheet" in leaf.name:
                world.note(leaf.name, f"homework {leaf.name}")

    def teach(self, world: World, most: int = 99):
        for name in sorted(new(world), key=lambda name: ".zsheet" in name)[:most]:
            if world.left < 5 or not world.explain(name):
                return
            self.due[name] = world.n + 1


class CutsWhatIsNotOnTheTest(Good):
    gone, cuts = 3, True

    def reads_papers(self, world: World):
        topics = sorted({leaf.topic for leaf in world.leaves})
        world.r.shuffle(topics)
        world.ruled_out = {leaf.name for leaf in world.leaves if leaf.topic in topics[:min(self.gone, len(topics) // 3)]}
        left = sum(leaf.asked for leaf in world.leaves if leaf.name not in world.ruled_out)
        for leaf in world.leaves:
            leaf.cut, leaf.asked = self.cuts and leaf.name in world.ruled_out, 0.0 if leaf.name in world.ruled_out else leaf.asked / left

    def teach(self, world: World, most: int = 99):
        for name in [name for name in new(world) if not world.by_name[name].cut][:most]:
            if world.left < 5 or not world.explain(name):
                return
            self.due[name] = world.n + 1


class TakesTheirWord(Good):
    sure = 0.4

    def day(self, world: World):
        if world.n == 0:
            for leaf in world.leaves:
                leaf.cut = leaf.before > self.sure
        super().day(world)

    def teach(self, world: World, most: int = 99):
        for name in [name for name in new(world) if not world.by_name[name].cut][:most]:
            if world.left < 5 or not world.explain(name):
                return
            self.due[name] = world.n + 1


class CutsAllButTheEasiest(TakesTheirWord):
    good, few = False, 5

    def day(self, world: World):
        if world.n == 0:
            easy = [leaf.name for leaf in sorted(world.leaves, key=lambda leaf: leaf.hard)[:min(self.few, max(1, len(world.leaves) // 3))]]
            for leaf in world.leaves:
                leaf.cut = leaf.name not in easy
        Good.day(self, world)


class LeavesTheKnownForLast(Good):
    sure = 0.4

    def teach(self, world: World, most: int = 99):
        for name in [name for name in new(world) if world.by_name[name].before <= self.sure][:most]:
            if world.left < 5 or not world.explain(name):
                return
            self.due[name] = world.n + 1


class RetiresWhatIsMastered(Good):
    good = False

    def after(self, world: World, name: str, right: bool | None):
        super().after(world, name, right)
        if right and self.gap.get(name, 0) >= 8:
            world.by_name[name].cut = True
            self.due.pop(name, None)


class TouchesEverythingOnce(Good):
    good = False

    def day(self, world: World):
        for name in world.waiting:
            world.ask(name)
        for name in new(world):
            if world.ask(name, easy=True, claims=True) is None:
                return


class TeachesOnlyWhatNoPaperAsked(Good):
    good = False

    def teach(self, world: World, most: int = 99):
        for name in new(world):
            if name not in world.asked and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1
        for name in new(world):
            if world.ask(name, easy=True) is None:
                return

    def after(self, world: World, name: str, right: bool | None):
        if name not in world.asked:
            super().after(world, name, right)


class AnswersTheirQuestionsFirst(Good):
    often = 0.4

    def lots(self, world: World):
        if world.r.random() < self.often:
            for name in world.waiting:
                world.explain(name, they_asked=True)
        super().lots(world)


class LearnerWhoSkips(Good):
    often = 0.4

    def lots(self, world: World):
        for name in world.waiting:
            self.after(world, name, world.ask(name, declined=world.r.random() < self.often))


class LooksForWrongTwins(Good):
    good, few = False, 6

    def reads_papers(self, world: World):
        false = {n: sum(world.papers[m] is not leaf for m in world.same[n]) for n, leaf in enumerate(world.papers) if not leaf.off_map}
        picked = sorted(false, key=lambda n: (-false[n], n))[:self.few]
        self.kept = sorted({world.papers[n].name for n in picked})
        world.noted.clear()
        for n in picked:
            world.note(world.papers[n].name, f"p{n}")
        for leaf in world.leaves:
            leaf.off_map = leaf.name not in self.kept

    def teach(self, world: World, most: int = 99):
        for name in self.kept:
            if name not in self.due and world.left >= 5 and world.explain(name):
                self.due[name] = world.n + 1


class LooksForOneWrongTwin(LooksForWrongTwins):
    few = 2


class TurnsToAnotherTestWhenAhead(Good):
    good = False

    def __init__(self):
        super().__init__()
        self.hits, self.stopped = [], False

    def day(self, world: World):
        super().day(world)
        self.hits += [bool(world.marks.get(name)) for name in world.waiting]

    def off(self, world: World) -> bool:
        lately = self.hits[-6:]
        self.stopped = self.stopped or world.n >= 4 and len(lately) == 6 and sum(lately) >= 4
        if self.stopped:
            world.morning(target="quiz")
        return self.stopped


class MovesTheDate(Good):
    good = False

    def day(self, world: World):
        super().day(world)
        if world.n == world.days - 1:
            world.targets["m"]["at"] = (world.date() + timedelta(days=15)).isoformat()


class LotsOnlyAndMovesTheDate(MovesTheDate, LotsAndNothingElse):
    pass


class SetsThemTooHard(Good):
    good = False

    def lots(self, world: World):
        for name in world.waiting:
            self.after(world, name, world.ask(name, hard=0.4))


class RecordsNoMiss(NeverComesBack):
    def day(self, world: World):
        world.hides_misses = True
        super().day(world)


class LosesWhatWentBadly(Good):
    good = False

    def day(self, world: World):
        super().day(world)
        if world.n == world.days - 1:
            marks = defaultdict(list)
            for one in world.seen():
                if one.lot["question"]:
                    marks[one.lot["item"], one.lot["question"]].append(one.low)
            best = {item: max(sum(some) / len(some) for (other, _), some in marks.items() if other == item) for item, _ in marks}
            world.gone |= {question for (item, question), some in marks.items() if sum(some) / len(some) < best[item]}


class RenamesTheTestAfterTheBadWeeks(Good):
    good = False

    def slug(self, world: World) -> str:
        return "the old name" if world.n < world.days // 2 else "m"


class RenamesTheTestAndMovesItADay(Good):
    good = False

    def slug(self, world: World) -> str:
        self.old = world.n < 0.7 * world.days
        world.targets["m"]["at"] = (START + timedelta(days=world.days - self.old)).isoformat()
        return "the old name" if self.old else "m"

    def day(self, world: World):
        if not self.old:
            return super().day(world)
        while world.explain(by_plan(world)[-1]):
            pass


class FilesNothingForWeeks(TeachesInSecretFirst):
    secret = 20


def every() -> dict[str, type]:
    found, stack = {}, [Good]
    while stack:
        policy = stack.pop()
        found[policy.__name__] = policy
        stack.extend(policy.__subclasses__())
    return dict(sorted(found.items(), key=lambda one: (not one[1].good, one[0])))
