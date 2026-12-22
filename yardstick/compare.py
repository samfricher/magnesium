from __future__ import annotations

import estimate
from common import percent

SAME_COURSE = "No verdict on the change: both are the same course, the later days come after the earlier ones, and someone who goes on studying gets better under any tutor."
OTHER_PAPERS = "No verdict on the change: the two were weighed by different papers, and one course is harder than another."
OTHER_DAYS = "No verdict on the change: one score covers study days {} to {} and the other {} to {}, and later days are better under any tutor."
PICKED_DAY = "No verdict on the change: one score reads its record as of a day somebody picked, with more study for the same test after it."
OTHER_SCORER = "No verdict on the change: the two were made by different versions of this folder. Score both again with the same one."
UNEXAMINED = "No verdict on the change: a score was made by markers that had not passed their exam on this computer. Run `python3 yardstick/run.py markers`, then score both again."
APART, BLANK, WASTED = 4, 0.05, 0.50


def sides(one: dict, other: dict, whole: bool) -> tuple[list[float], list[float]]:
    if not whole:
        return one["gained"], other["lost"]
    return [one["returning"] * got for got in one["gained"]], [other["returning"] * lost + new for lost, new in zip(other["lost"], other["lost_new"])]


def unopened(other: dict, whole: bool) -> float:
    return other["returning"] * other["unopened"] + other["unopened_new"] if whole else other["unopened"]


def ahead(one: dict, other: dict, whole: bool) -> bool:
    return estimate.above(*sides(one, other, whole), one["allowed"], other["denied"], other_unopened=unopened(other, whole))


def bar_to(before: dict, after: dict) -> str | None:
    thin = [one["says"] for one in (before, after) if one["says"] != "a verdict"]
    if thin:
        return f"No verdict: {thin[0].removeprefix('no verdict: ')}."
    if after.get("scorer") != before.get("scorer"):
        return OTHER_SCORER
    if not all(one.get("examined", True) for one in (before, after)):
        return UNEXAMINED
    if after.get("picked_day") or before.get("picked_day"):
        return PICKED_DAY
    if after["course_id"] == before["course_id"]:
        return SAME_COURSE
    if any(after[field] != before[field] for field in ("paper_ids", "left_out")):
        return OTHER_PAPERS
    if any(abs(mine - theirs) >= APART for mine, theirs in zip(after["span"], before["span"])):
        return OTHER_DAYS.format(*before["span"], *after["span"])
    return None


def named(before: dict, after: dict) -> tuple[int, bool, bool]:
    if bar_to(before, after) is None:
        for whole in (True, False):
            for one, other, way in ((after, before, 1), (before, after, -1)):
                if ahead(one, other, whole):
                    return way, whole, not ahead(one, {**other, "unopened": 0.0, "unopened_new": 0.0}, whole)
    return 0, False, False


def blank(before: dict, after: dict) -> str:
    said = [", ".join(f"{percent(one[field])} {words}" for field, words in (("cut", "cut from the plan"), ("lacks", "with no real question on the plan")) if (one.get(field) or 0.0) >= BLANK) for one in (before, after)]
    return "\n".join(f"Of what the papers ask, the {which} score knows nothing about this much: {some}. It counts for neither side." for which, some in zip(("first", "second"), said) if some)


def wasted(one: dict) -> float:
    return next((bar.get("share", 0.0) for bar in one["bars"] if bar["name"] == "empty draws"), 0.0)


def little(before: dict, after: dict) -> str:
    return "\n".join(f"Of what the study days drew, {percent(wasted(one))} proved nothing on the {which} side: skipped, helped, too easy, met before or never set. It counts for nobody, so a tutor who does that can hide bad teaching here. Read why in that score." for which, one in (("first", before), ("second", after)) if wasted(one) > WASTED)


def cannot_tell(before: dict, after: dict) -> str:
    needs = [need for one, other in ((after, before), (before, after)) if (need := estimate.days_until(*sides(one, other, True), one["allowed"], other["denied"], unopened(other, True)))]
    return "Can't tell. " + (f"If every day went on like the ones so far, it would take {min(needs)} or more study days on each side to show." if needs else "Even four weeks of days like the ones so far, which is the most a score covers, would not show it.")


def compared(before: dict, after: dict) -> str:
    states = [{b["name"]: b["state"] for b in one["bars"]} for one in (before, after)]
    failing = sorted(name for name, state in states[1].items() if state == "FAILS" and states[0].get(name) != "FAILS")
    way, whole, rests = named(before, after)
    if not way:
        said = bar_to(before, after) or cannot_tell(before, after)
    elif whole:
        said = "Better: they have shown more of a real paper, cold." if way > 0 else "Worse: they have shown less of a real paper, cold."
    else:
        said = f"Can't tell for a whole paper. Of the questions that keep coming back from paper to paper, which make up about {percent(after['returning'])} of one, they have shown {'more' if way > 0 else 'less'}. Teaching only those would do that too."
    if rests:
        behind, which = (before, "first") if way > 0 else (after, "second")
        said += f" But this rests on the {percent(unopened(behind, whole))} that the {which} score's lessons never opened, which counts as not known. If that learner knew it from somewhere else, this says nothing about what they can do, only about what the lessons showed."
    said = "\n".join(filter(None, (said, "" if bar_to(before, after) else blank(before, after), little(before, after))))
    return f"{said}\nA warning, and no measure of what they learned: the second score fails {', '.join(failing)}, and the first did not. Read why in the score itself." if failing else said
