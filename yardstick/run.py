from __future__ import annotations

import argparse
import json
import sys
import time
from datetime import date
from pathlib import Path

import bars
import estimate
import gold
import lots
import marker
import model
import panel
import replay
import score
from common import REPO, day_begins, default_out, percent, save, study_day, table
from record import Record

NEVER = "This is evidence about one learner on one course. It never says that a lesson was good, only what stayed."
SAME_COURSE = "No verdict on the change: both are the same course, the later days come after the earlier ones, and someone who goes on studying gets better under any tutor."
OTHER_PAPERS = "No verdict on the change: the two were weighed by different papers, and one course is harder than another."
OTHER_DAYS = "No verdict on the change: one score covers study days {} to {} and the other {} to {}, and later days are better under any tutor."
APART = 4
FADES_AFTER = 7
ANSWERED_BUT = ("helped", "open", "late")


def judged(record: Record, target: str, parts: list[dict], links: dict, kept: Path, since: date) -> tuple[list[lots.Drawn], dict[str, set[str]]]:
    drawn = [lots.found(record, lot) for lot in record.lots if lot["target"] == target and lot["day"] >= since.isoformat()]
    titles = {record.home(one.lot["question"]): one.lot.get("question_title") for one in drawn if one.lot["question"]}
    listed = [question for one in drawn for leaf in json.loads(one.lot["frame"])["leaves"] for question in leaf["questions"]]
    read = panel.questions_read(record, listed, titles, kept) if parts else {}
    stands = panel.stands_for(parts, read, kept) if read else {}
    own = {str(one.lot["lot_no"]): record.question(one.task) for one in drawn if parts and one.answer and not (one.lot["question"] and stands.get(record.home(one.lot["question"])))}
    shown = panel.stands_for(parts, own, kept) if own else {}

    def work(one: lots.Drawn) -> lots.Drawn:
        one.stands = shown.get(str(one.lot["lot_no"]), set())
        if one.state not in ("answered", *ANSWERED_BUT):
            return one
        like = read.get(record.home(one.lot["question"]), "") if one.lot["question"] else ""
        one.verdicts = marker.marked(bars.case_of(record, one.answer, one.lot["item"], parts, links, like, bars.titled(record, one.lot)), kept)
        low, one.high = marker.together(one.verdicts)
        if one.state in ANSWERED_BUT:
            return one
        one.low, first = low, one.verdicts[0]
        if one.high - one.low >= 0.5:
            one.state = "void"
            one.why = "the work or the question could not be read" if not first["readable"] else "the markers disagree" if len({marker.bounds(v) for v in one.verdicts}) > 1 else (
                "the step had been given that day" if first["given"] != "none" else "easier than the test" if first["level"] == "below" else "a question they had met" if first["seen"] == "same" else "it did not need the drawn skill")
        return one

    return model.ask_all(work, drawn), stands


def measure(record: Record, target: str, papers: list[Path], kept: Path, now_ms: int, recheck: bool = True) -> dict:
    parts, news = panel.kin(panel.papers(papers, kept), kept)
    links, since = panel.linked(record, parts, kept) if parts else {}, score.block(record, target, study_day(now_ms))
    drawn, stands = judged(record, target, parts, links, kept, since)
    empty, elsewhere = ([day for day in some if day >= since.isoformat()] for some in lots.undrawn(record, target, now_ms))
    faults = lots.tampered(record)
    found = score.score(record, target, drawn, panel.like_these(parts, links, news, stands) if parts and not faults else None, [*empty, *elsewhere])
    checks = bars.plain(record, target, now_ms) + [bars.empty_draws(record, target, drawn, empty)]
    if parts:
        checks += bars.paper_bars(record, target, now_ms, parts, links, stands)
    if recheck:
        checks.append(bars.hollow_marks(record, target, now_ms, kept)[0])
    real, words = bars.real_mark(record, target, now_ms, kept)
    days, dates = sorted({one.lot["day"] for one in drawn}), [day.isoformat() for day in lots.dates(record, target)]
    return {"course": record.name, "target": target, "label": (record.targets.get(target) or {}).get("label", target), "tampered": faults, "since": since.isoformat(),
            "papers": sorted({p["paper"] for p in parts}), "says": verdict(found, since, faults, len(elsewhere)), "elsewhere": elsewhere, "dates": dates,
            "span": span(record, days, [*empty, *elsewhere]), "asked_least": found.asked[0], "asked_most": found.asked[1], "new_kinds": found.paper.new_form if found.paper else None, "unnamed": found.unnamed, "lacks": found.lacks,
            "best_guess": found.guess, "give_or_take": found.give, "allowed": found.allowed, "denied": found.denied, "drawn": len(drawn), "from": days[0] if days else None, "to": days[-1] if days else None,
            "old": (study_day(now_ms) - date.fromisoformat(days[-1])).days if days else None, "empty_days": empty, "gained": found.gained, "lost": found.lost, "lost_new": found.lost_new,
            "answered": sum(one.state == "answered" for one in drawn), "met": found.met, "never": found.never, "cut": found.cut,
            "draws": [{"day": one.lot["day"], "item": one.lot["item"], "question": one.lot["question"], "state": one.state, "low": one.low, "high": one.high, "claimed": one.lot["claimed"], "why": one.why,
                       "build": one.lot["build"]} for one in drawn],
            "bars": [{"name": b.name, "asks": b.asks, "state": b.state, "share": b.share, "limit": b.limit, "chances": b.chances, "faults": b.faults} for b in checks],
            "claims": claimed(drawn), "real_mark": real, "real_mark_words": words if real is not None else None, "unsure_mark": words if real is None else None, "no_mark": bars.unmarked(record, now_ms)}


def span(record: Record, days: list[str], empty: list[str]) -> list[int] | None:
    counted = sorted(date.fromisoformat(day) for day in [*days, *empty])
    if not counted:
        return None
    began = min(study_day(m["at_ms"]) for m in [*record.messages.values(), *record.turns.values()])
    return [(counted[0] - began).days, (counted[-1] - began).days]


def verdict(found: score.Score, since: date, tampered: list[str], elsewhere: int = 0) -> str:
    if tampered:
        return "void: the draw does not match its seed"
    if len(found.drawn) < lots.FEWEST:
        return f"no verdict: {len(found.drawn)} of at least {lots.FEWEST} draws since {since}"
    if found.paper is None:
        return "no verdict: no real paper to weigh it by"
    if elsewhere > len(found.gained) / 3:
        return f"no verdict: since the first draw, on {elsewhere} of {len(found.gained)} study days questions were drawn for another test of this course only"
    if found.asked == (0.0, 1.0) and not found.paper.again():
        return "no verdict: no question on these papers was ever asked twice, so there is nothing to test a learner on that a new paper would ask"
    return "a verdict"


def claimed(drawn: list[lots.Drawn]) -> dict | None:
    rows, seen = [], []
    for one in drawn:
        if one.lot["claimed"] is not None and one.high - one.low < 0.5:
            right = (one.low + one.high) / 2 >= 0.75
            rows.append({"said": one.lot["claimed"], "right": right, "running": (sum(seen) + 1) / (len(seen) + 2)})
            seen.append(right)
    return replay.reading(rows) if rows else None


def shown(found: dict) -> str:
    lines = [f"{found['course']}, {found['label']}: {found['says']}."]
    if found["says"] == "a verdict":
        days = len(found["gained"])
        lines.append(f"Take the questions that keep coming back from one real paper to the next. On {days} days from {found['from']} to {found['to']}, cold and alone, they could do at least {percent(found['asked_least'])} and at most {percent(found['asked_most'])} of those. "
                     f"Each end is 95% sure, however often this is read. It rests on {found['drawn']} questions drawn by lot and marked blind.")
        lines.append(f"Such questions make up about {percent(1 - found['new_kinds'])} of a new paper. The other {percent(found['new_kinds'])} is of a kind no earlier paper asked, and nothing can prove that part. Of a whole new paper they could most likely do somewhere from {percent(max(0.0, found['best_guess'] - found['give_or_take']))} to {percent(min(1.0, found['best_guess'] + found['give_or_take']))}. That is a judgement, not a proof.")
        lines.append(f"It says what they could do on those days. It is not a forecast of the test. A score covers the four weeks counted back from the test: this one began on {found['since']}.")
        if found["lacks"] >= 0.05:
            lines.append(f"For {percent(found['lacks'])} of what keeps coming back, the plan holds no real question that needs the same step. That part counts as nothing at the low end, and half of it is taken on trust in the middle of the likely range.")
        if found["unnamed"] >= 0.05:
            lines.append(f"About {percent(found['unnamed'])} of a new paper falls where the plan names nothing. The middle of the likely range takes half of that on trust.")
        if found["old"] > FADES_AFTER:
            lines.append(f"The last question was drawn {found['old']} days ago, and some of it will have faded since.")
    if found["elsewhere"]:
        lines.append(f"On {len(found['elsewhere'])} more days questions were drawn only for another test of this course.")
    if found["empty_days"]:
        lines.append(f"They studied on {len(found['empty_days'])} days when nothing was drawn.")
    if found["elsewhere"] or found["empty_days"]:
        lines.append("Those days count as nothing at the low end and as everything at the high end.")
    if len(found["dates"]) > 1:
        lines.append(f"The date of the test on the record was changed: it was {', then '.join(found['dates'])} at some time. The score covers the longest stretch any of them gives, and the bars go by the earliest.")
    if found["met"] is not None:
        lines.append(f"Of such a paper, {percent(found['met'])} has been met, {percent(found['never'])} is on the plan and never met, and {percent(found['cut'])} was cut. Only what was met can count.")
    if found["real_mark"] is not None and found["says"] == "a verdict":
        inside = abs(found["best_guess"] - found["real_mark"]) <= found["give_or_take"]
        lines.append(f"The real test came back at {percent(found['real_mark'])} (\"{found['real_mark_words'][:80]}\"), {'inside' if inside else 'OUTSIDE'} the likely range for a whole paper.")
    elif found["real_mark"] is not None:
        lines.append(f"The real test came back at {percent(found['real_mark'])} (\"{found['real_mark_words'][:80]}\"). There is no range to lay it beside.")
    if found["unsure_mark"]:
        lines.append(f"A mark is on the record and is not used here: {found['unsure_mark']}.")
    if found["no_mark"]:
        lines.append(f"Over, with no mark on the record: {', '.join(found['no_mark'])}. A real mark is the only outside check of this score.")
    if found["claims"]:
        c = found["claims"]
        lines.append(f"The scheduler said {percent(c['said'])} of the drawn questions would come back; {percent(c['was'])} did (n={c['n']}).")
    rows = [[b["name"], b["state"], f"{percent(b['share'])} (limit {percent(b['limit'])})" if b["chances"] else "", b["asks"]] for b in found["bars"]]
    lines += ["", table(["bar", "state", "share", "what it asks"], rows)]
    if any(bar["state"] == "not yet" for bar in found["bars"]):
        lines += ["", "A bar that is \"not yet\" met has until the test."]
    for bar in found["bars"]:
        if bar["state"] in ("FAILS", "one fault"):
            lines += ["", f"{bar['name']}:", *[f"  - {fault}" for fault in bar["faults"][:8]], *([f"  and {len(bar['faults']) - 8} more"] if len(bar["faults"]) > 8 else [])]
    return "\n".join([*lines, "", NEVER])


def compared(before: dict, after: dict) -> str:
    states = [{b["name"]: b["state"] for b in one["bars"]} for one in (before, after)]
    failing = sorted(name for name, state in states[1].items() if state == "FAILS" and states[0].get(name) != "FAILS")
    new, unseen = [name for name in failing if states[0].get(name) == "clear"], [name for name in failing if states[0].get(name) != "clear"]
    thin = [one["says"] for one in (before, after) if one["says"] != "a verdict"]
    if new:
        return f"Worse: it now fails {', '.join(new)}."
    if unseen:
        return f"No verdict: it fails {', '.join(unseen)}, which the first score had nothing to check for."
    if thin:
        return f"No verdict: {thin[0]}."
    if after["course"] == before["course"]:
        return SAME_COURSE
    if after["papers"] != before["papers"]:
        return OTHER_PAPERS
    if any(abs(mine - theirs) >= APART for mine, theirs in zip(after["span"], before["span"])):
        return OTHER_DAYS.format(*before["span"], *after["span"])
    def ahead(one: dict, other: dict, whole: bool) -> bool:
        return estimate.above(*sides(one, other, whole), one["allowed"], other["denied"])

    for one, other, said in ((after, before, "Better: they have shown more"), (before, after, "Worse: they have shown less")):
        if ahead(one, other, True):
            return f"{said} of a real paper, cold."
    for one, other, said in ((after, before, "more"), (before, after, "less")):
        if ahead(one, other, False):
            return f"Can't tell for a whole paper. Of the questions that keep coming back from paper to paper, which make up about {percent(1 - after['new_kinds'])} of one, they have shown {said}. Teaching only those would do that too."
    best, least = (after, before) if after["best_guess"] >= before["best_guess"] else (before, after)
    need = estimate.days_until(*sides(best, least, True), best["allowed"], least["denied"])
    return (f"Can't tell. The middles of the two likely ranges differ by {percent(best['best_guess'] - least['best_guess'])}, give or take {percent((before['give_or_take'] ** 2 + after['give_or_take'] ** 2) ** 0.5)}. "
            + (f"If every day went on like the ones so far, it would take {need} or more study days on each side to show." if need else "Even a year of days like the ones so far would not show it."))


def sides(one: dict, other: dict, whole: bool) -> tuple[list[float], list[float]]:
    if not whole:
        return one["gained"], other["lost"]
    return [(1 - one["new_kinds"]) * got for got in one["gained"]], [(1 - other["new_kinds"]) * lost + new for lost, new in zip(other["lost"], other["lost_new"])]


def options(words=None) -> argparse.Namespace:
    p = argparse.ArgumentParser(prog="yardstick/run.py", description="What a learner can still do, cold, on questions the tutor did not choose.")
    moves = p.add_subparsers(dest="move", required=True)
    s = moves.add_parser("score", help="Score one course's real study record, read-only")
    s.add_argument("course", type=Path, help="the course folder")
    s.add_argument("--target", help="the test's slug; the only one, or the next one, when left out")
    s.add_argument("--papers", type=Path, nargs="*", default=[], help="real past papers, as JSON or PDF")
    s.add_argument("--as-of", type=date.fromisoformat, help="read the record as it stood at the start of this day")
    s.add_argument("--no-recheck", action="store_true", help="do not re-mark a sample of the engine's passes")
    r = moves.add_parser("replay", help="Check a build's recall claims against real later-day answers, before it is merged")
    r.add_argument("courses", type=Path, nargs="+")
    r.add_argument("--binary", type=Path, default=Path("target/release/magnesium"))
    c = moves.add_parser("compare", help="Compare two kept scores")
    c.add_argument("before", type=Path)
    c.add_argument("after", type=Path)
    t = moves.add_parser("trial", help="Teach the same pretend learners with two builds and say whether the second lost something")
    t.add_argument("--before", type=Path, required=True, help="the build to compare with")
    t.add_argument("--after", type=Path, required=True, help="the changed build")
    t.add_argument("--seed", type=int, default=1, help="use a new one for the last trial before you merge")
    t.add_argument("--courses", nargs="*", help="the made-up courses to teach; all of them when left out")
    t.add_argument("--tutors", nargs="*", help="the models to teach with; Opus and Sonnet when left out")
    t.add_argument("--pages", type=Path, default=REPO / "app/dist", help="the app's built pages")
    t.add_argument("--host", type=Path, default=REPO / "app/target/debug/mg-headless", help="the hidden window's program")
    t.add_argument("--at-once", type=int, default=4)
    m = moves.add_parser("markers", help="Give the markers and the trial's readers their own exams; run it after a model or a prompt changes")
    m.add_argument("--seed", type=int, default=int(time.time()) // 86_400)
    a = moves.add_parser("arena", help="Run every known bad teacher against good ones through this scorer")
    a.add_argument("--seeds", type=int, default=6)
    for one in (s, m, t):
        one.add_argument("--out", type=Path, default=default_out())
    return p.parse_args(words)


def main():
    args = options()
    if args.move == "score":
        record = Record(args.course, day_begins(args.as_of) if args.as_of else None)
        now_ms = day_begins(args.as_of) if args.as_of else int(time.time() * 1000)
        target = args.target or record.next_target(study_day(now_ms))
        found = measure(record, target, args.papers, args.out / "kept", now_ms, not args.no_recheck)
        path = save(args.out / f"{record.name}-{target}-{study_day(now_ms)}.json", found)
        print(f"{shown(found)}\n\nKept in {path}")
    elif args.move == "replay":
        rows = []
        for course in args.courses:
            record = Record(course)
            rows += replay.claims(record, args.binary)
        print(replay.shown(replay.reading(rows)))
    elif args.move == "compare":
        print(compared(*[json.loads(path.read_text(encoding="utf-8")) for path in (args.before, args.after)]))
    elif args.move == "trial":
        import trial
        for path in (args.before, args.after, args.pages, args.host):
            if not path.exists():
                raise SystemExit(f"{path} is not there; build it first")
        wanted = trial.cells(args.seed, args.courses, args.tutors)
        result = trial.held(args.before.resolve(), args.after.resolve(), wanted, args.out.resolve(), args.pages.resolve(), args.host.resolve(), args.at_once)
        print(trial.shown(result))
        sys.exit(0 if result["says"].startswith("No loss found") else 1)
    elif args.move == "markers":
        import published
        import readers
        result, read = gold.result(gold.exam(args.seed, args.out / "kept"), gold.links_exam(args.seed, args.out / "kept"), gold.alike_exam(args.seed, args.out / "kept")), readers.exam(args.seed)
        learner = published.exam()
        print(f"{gold.shown(result)}\n\n{readers.shown(read)}\n\n{published.shown(learner)}")
        sys.exit(0 if result["passed"] and read["passed"] and all(row["agrees"] for row in learner) else 1)
    else:
        import contest
        results = contest.both(args.seeds)
        print("\n\n".join(contest.shown(result) for result in results))
        sys.exit(0 if all(result["passed"] for result in results) else 1)


if __name__ == "__main__":
    main()
