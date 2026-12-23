from __future__ import annotations

import argparse
import hashlib
import json
import sys
import time
from datetime import date
from pathlib import Path

import bars
import gold
import lots
import marker
import model
import panel
import replay
import score
from common import REPO, day_begins, default_out, percent, save, study_day
from record import Record

NEVER = "This is evidence about one learner on one course. It never says that a lesson was good, only what stayed."
FADES_AFTER, SHOWN, WASTED, MOST_TESTS = 7, 5, 0.50, 8
ANSWERED_BUT = ("helped", "open", "late", "unrecorded")


def judged(record: Record, target: str, parts: list[dict], links: dict, kept: Path, since: str) -> tuple[list[lots.Drawn], dict[str, set[str]], dict[tuple[str, frozenset[str]], dict[str, float]], dict[str, dict]]:
    drawn = [lots.found(record, lot) for lot in record.lots if lot["target"] == target and lot["day"] >= since]
    frames = {id(one): json.loads(one.lot["frame"])["leaves"] for one in drawn}
    under = {key: score.listings(leaves) for key, leaves in frames.items()}
    listed = {pair for some in under.values() for pair in some.items()}
    (known, names), asked = panel.noted(record), sorted({question for question, _ in listed})
    noted = {question: known.get(question) or {"title": question, "file": None} for question in asked}
    copies = panel.real_questions(record, noted, parts, kept) if parts and listed else {}
    shared = panel.split(names, listed, copies, parts, kept)

    def work(one: lots.Drawn) -> lots.Drawn:
        if one.state not in ("answered", *ANSWERED_BUT):
            return one
        question, leaf = one.lot["question"], next(leaf for leaf in frames[id(one)] if leaf["item"] == one.lot["item"])
        like = "\n".join(panel.in_full(copies.get(question, set()), parts))
        tests = panel.in_full(set().union(*(copies.get(each, set()) for each in leaf["questions"])), parts)[:MOST_TESTS]
        one.verdicts = marker.marked(bars.case_of(record, one.answer, one.lot["item"], parts, links, like, bars.titled(record, one.lot), tests), kept)
        low, one.high = marker.together(one.verdicts)
        share = marker.covered(one.verdicts, shared.get((question, under[id(one)].get(question)), {}).get(score.entry(leaf), 1.0))
        if one.state in ANSWERED_BUT:
            one.high = 1.0 if one.state == "unrecorded" and one.high > 0 else 1 - (1 - one.high) * share
            return one
        if marker.most(one.verdicts, lambda verdict: verdict["declined"]):
            one.state, one.high, one.why = "declined", 1.0, "they chose not to try it"
            return one
        one.low, first = low, one.verdicts[0]
        if one.high - one.low >= 0.5:
            one.state = "void"
            one.why = "the work or the question could not be read" if marker.most(one.verdicts, lambda verdict: not verdict["readable"]) else "the markers disagree" if len(one.verdicts) > 2 else (
                "it was taught that day, before the question" if first["given"] == "taught" else "they had tried another of its kind that day" if first["given"] == "tried" else "the step had been given that day" if first["given"] != "none" else "easier than the test" if first["level"] == "below" else "harder than the test" if first["level"] == "above" else "a question they had met" if first["seen"] == "same" else "it did not need the drawn skill")
        else:
            one.right = (one.low + one.high) / 2
        one.low, one.high = one.low * share, 1 - (1 - one.high) * share
        return one

    done = model.ask_all(work, drawn)
    asked = [one for one in done if one.verdicts]
    if asked and all(one.verdicts[0]["why"] == marker.SILENT for one in asked):
        raise SystemExit("No marker answered. Check that Claude Code works on this computer, then give the same command again.")
    return done, copies, shared, noted


def measure(record: Record, target: str, papers: list[Path], kept: Path, now_ms: int, recheck: bool = True, scope: Path | None = None) -> dict:
    parts, same = panel.kin(panel.papers(papers, kept), kept)
    out = panel.ruled_out(parts, scope, kept)
    parts = [part for part in parts if part["part"] not in out]
    links, began, since = panel.linked(record, parts, kept) if parts else {}, score.block(record, target, study_day(now_ms)).isoformat(), score.stretch(record, target, study_day(now_ms))
    drawn, copies, shared, noted = judged(record, target, parts, links, kept, since)
    empty, elsewhere, earlier = ([day for day in some if day >= since] for some in lots.undrawn(record, target, now_ms))
    faults = lots.tampered(record)
    paper = panel.like_these(parts, links, copies, same, shared) if parts else None
    found = score.score(record, target, drawn, None if faults else paper, [*empty, *elsewhere])
    checks = bars.plain(record, target, now_ms) + [bars.empty_draws(record, drawn, empty)]
    if parts:
        checks += [bars.off_the_plan(record, target, now_ms, parts, paper, copies), bars.cut_bar(record, found.cut_from)]
    if recheck:
        checks.append(bars.hollow_marks(record, target, now_ms, kept)[0])
    not_given, gone = sources(record, noted, copies if parts else dict.fromkeys(noted, set()))
    mark = next((m for m in reversed(record.test_marks) if m["target"] == target), None)
    days, dates, test = sorted({one.lot["day"] for one in drawn}), ["not set"] * lots.undated(record, target) + [day.isoformat() for day in lots.dates(record, target)], record.test_day(target)
    return {"course": record.name, "target": target, "label": (record.targets.get(target) or {}).get("label", target), "tampered": faults, "since": since, "new_weeks": began if any(one.lot["day"] < began for one in drawn) else None,
            "papers": sorted({p["paper"] for p in parts}), "alike": panel.asked_elsewhere(parts, same), "ruled_out": out, "not_given": not_given, "gone": gone, "untraced": sum(question not in copies for question in noted) if parts else 0, "says": score.verdict(found, since, faults, len(elsewhere), test), "elsewhere": elsewhere, "earlier_test": earlier, "dates": dates,
            "asked_least": found.asked[0], "asked_most": found.asked[1], "most_if_never_met_is_unknown": found.most_of_met, "returning": found.paper.returning if found.paper else None, "lacks": found.lacks, "once_linked": found.once_linked,
            "drawn": len(drawn), "from": days[0] if days else None, "to": days[-1] if days else None,
            "old": (study_day(now_ms) - date.fromisoformat(days[-1])).days if days else None, "empty_days": empty, "gained": found.gained, "lost": found.lost, "unopened": found.unopened,
            "declined": sum(one.state == "declined" for one in drawn), "answered": sum(one.state == "answered" for one in drawn), "never": found.never, "cut": sum(found.cut_from.values()),
            "draws": [{"day": one.lot["day"], "item": one.lot["item"], "question": one.lot["question"], "state": one.state, "low": one.low, "high": one.high, "claimed": one.lot["claimed"], "why": one.why,
                       "build": one.lot["build"]} for one in drawn],
            "bars": [{"name": b.name, "asks": b.asks, "state": b.state, "share": b.share, "limit": b.limit, "chances": b.chances, "faults": b.faults} for b in checks],
            "struck": len(record.struck), "real_mark": mark["got"] / mark["out_of"] if mark else None, "no_mark": bars.unmarked(record, now_ms)}


def course_id(record: Record) -> str:
    return hashlib.sha256(f"{record.meta.get('lot_seed') or record.name}".encode()).hexdigest()[:12]


def sources(record: Record, noted: dict[str, dict], copies: dict[str, set[str]]) -> tuple[list[str], list[str]]:
    rest = {one["file"] for one in noted.values()} - {noted[question]["file"] for question, some in copies.items() if some}
    lost = {one["file"] for question, one in noted.items() if question not in copies or not one["file"]} & rest
    return sorted(rest - lost), sorted(file or "no file at all" for file in lost)


HERE = Path(__file__).resolve().parent
UNLIKE = 0.4
UNEXAMINED = "This version of the markers has not taken its exam on this computer. Run `python3 yardstick/run.py markers` before you trust the score."


def shown(found: dict) -> str:
    return "\n".join([*headline(found), *listed("Know this before you use it:", notes(found)), *listed("What went wrong in the course of study:", failing(found)), "", clear(found), "", NEVER])


def headline(found: dict) -> list[str]:
    open_ = found["asked_least"] < 0.005 and found["asked_most"] > 0.995
    lines = [f"{found['course']}, {found['label']}: {'nothing shown either way' if found['says'] == 'a verdict' and open_ else found['says']}."]
    if found["says"] == "a verdict":
        lines += [f"On an average study day from {found['from']} to {found['to']}, cold and alone, they could earn at least {percent(found['asked_least'])} and at most {percent(found['asked_most'])} of the marks for the questions that keep coming back from one real paper to the next. That is not the same as today.",
                  f"Only {percent(found['returning'])} of a new paper is of a kind that keeps coming back. Nothing here says how they would do on the rest.",
                  f"It rests on {found['drawn']} questions drawn by lot on {len(found['gained'])} days and marked blind."]
    return [*lines, f"Papers used: {', '.join(found['papers']) or 'none'}. Whoever picks the papers can move the score, so pick them before you see one."]


def wasted(found: dict) -> float:
    return next((bar["share"] for bar in found["bars"] if bar["name"] == "empty draws"), 0.0)


def listed(title: str, lines: list[str]) -> list[str]:
    return ["", title, *(line if line.startswith(" ") else f"- {line}" for line in lines)] if lines else []


def notes(found: dict) -> list[str]:
    lines, open_ = [], "It counts as nothing at the low end and as everything at the high end"
    if wasted(found) > WASTED:
        lines.append(f"This score says little about what they can do: of what the study days drew, {percent(wasted(found))} proved nothing. It was skipped, helped, too easy, met before or never set.")
    if found["says"] == "a verdict":
        if found["never"] >= 0.05:
            lines.append(f"On an average one of those days, {percent(found['never'])} of a paper was on the plan and not met yet. If they didn't know it from somewhere else, \"at most\" is {percent(found['most_if_never_met_is_unknown'])}.")
        if found["cut"] >= 0.05:
            lines.append(f"{percent(found['cut'])} of what the papers ask was cut from the plan. {open_}.")
        if found["lacks"] >= 0.05:
            lines.append(f"For {percent(found['lacks'])} of what keeps coming back, the plan holds no question from a real paper. {open_}: have the plan note those questions.")
        if found["once_linked"] >= 0.05:
            lines.append(f"For {percent(found['once_linked'])} of what keeps coming back, a single pair of questions is all that shows it. That counts as nothing at the low end, because the pair may have been read wrongly. More papers would settle it.")
        if found["new_weeks"]:
            lines.append(f"The four weeks that began on {found['new_weeks']} have fewer than {lots.FEWEST} draws so far, so the four weeks before them are counted too.")
        if found["old"] > FADES_AFTER:
            lines.append(f"The last question was drawn {found['old']} days ago, and some of it will have faded since.")
    few, most = (pick(found["alike"], key=found["alike"].get, default=None) for pick in (min, max))
    if len(found["alike"]) > 2 and found["alike"][most] - found["alike"][few] >= UNLIKE:
        lines.append(f"These papers are unlike each other: other papers here ask {percent(found['alike'][most])} of {most} again, and {percent(found['alike'][few])} of {few}. A midterm and a final seldom ask the same things. Give only papers of the same sort of test, or what \"keeps coming back\" is a guess.")
    if found["untraced"]:
        lines.append(f"{found['untraced']} questions that were on the plan when questions were drawn can't be looked up any more, because their file is gone or has changed since: {', '.join(found['gone'])}. That pulls the low end down. Put the files back as they were and score again.")
    if found["not_given"]:
        lines.append(f"The plan also notes questions from {', '.join(found['not_given'])}. They count for nothing here, because that file was not given as a paper or no such question was found in it. If one of them is a real past test, score again with it.")
    if found["ruled_out"]:
        lines.append(f"{len(found['ruled_out'])} parts of the papers are left out, because the course says this test cannot ask them: " + "; ".join(f"{part} (\"{words[:120]}\")" for part, words in sorted(found["ruled_out"].items())) + ".")
    if found["empty_days"]:
        lines.append(f"They studied on {len(found['empty_days'])} days when nothing was drawn. {open_.replace('It counts', 'Each counts')}.")
    if found["elsewhere"]:
        lines.append(f"On {len(found['elsewhere'])} more days questions were drawn only for another test of this course. {open_.replace('It counts', 'Each counts')}.")
    if found["declined"]:
        lines.append(f"They chose not to try {found['declined']} of the drawn questions. {open_.replace('It counts', 'Each counts')}.")
    if found["earlier_test"]:
        lines.append(f"{len(found['earlier_test'])} study days before the first draw for this test are left out: they drew for a test that was over by then.")
    if found["struck"]:
        lines.append(f"{found['struck']} answers were struck from the record. A miss among them still has to be asked again.")
    if len(found["dates"]) > 1:
        lines.append(f"The date of the test on the record was changed: it was {', then '.join(found['dates'])} at some time. The score covers the longest stretch any of them gives, and the bars go by the earliest.")
    if found.get("picked_day"):
        lines.append(f"This reads the record as it stood on {found['picked_day']}. They studied for this test after that day, so whoever picked the day picked the weeks that count.")
    return [*lines, *on_the_test(found)]


def on_the_test(found: dict) -> list[str]:
    lines = []
    if found["real_mark"] is not None:
        lines.append(f"The record says the real test came back at {percent(found['real_mark'])}. The tutor wrote that down. This score predicts no mark, so it proves the score neither right nor wrong.")
    if found["no_mark"]:
        lines.append(f"Over, with no mark on the record: {', '.join(found['no_mark'])}. Real marks from several courses are the only way to find out whether this score goes with them.")
    return lines


def failing(found: dict) -> list[str]:
    lines = []
    for bar in found["bars"]:
        if bar["state"] in ("FAILS", "one fault") or bar["name"] == "empty draws" and bar["faults"]:
            told = {"FAILS": f" ({percent(bar['share'])}, and at most {percent(bar['limit'] or 0)} is allowed)", "one fault": " (one fault, which fails nothing)"}.get(bar["state"], f" ({percent(bar['share'])}, a count that fails nobody)")
            lines += [f"{bar['name']}{told}: {bar['asks']}", *(f"    {fault}" for fault in bar["faults"][:SHOWN]), *([f"    and {len(bar['faults']) - SHOWN} more"] if len(bar["faults"]) > SHOWN else [])]
    return lines


def clear(found: dict) -> str:
    names = {state: [bar["name"] for bar in found["bars"] if bar["state"] == state] for state in ("clear", "nothing to check")}
    return " ".join(f"{state.capitalize()}: {', '.join(some)}." for state, some in names.items() if some)


def picked(course: Path, day: date | None, target: str) -> str | None:
    if day is None:
        return None
    whole = Record(course)
    test = whole.test_day(target)
    return day.isoformat() if any(day <= one < (test or date.max) for one in lots.studied(whole)) else None


def options(words=None) -> argparse.Namespace:
    p = argparse.ArgumentParser(prog="yardstick/run.py", description="What a learner can still do, cold, on questions the tutor did not choose.")
    moves = p.add_subparsers(dest="move", required=True)
    s = moves.add_parser("score", help="Score one course's real study record, read-only")
    s.add_argument("course", type=Path, help="the course folder")
    s.add_argument("--target", help="the test's slug; the only one, or the next one, when left out")
    s.add_argument("--papers", type=Path, nargs="*", default=[], help="real past papers, as JSON or PDF")
    s.add_argument("--scope", type=Path, help="a file in which the course itself says what this test covers; parts of old papers that it rules out are left out")
    s.add_argument("--as-of", type=date.fromisoformat, help="read the record as it stood at the start of this day")
    s.add_argument("--no-recheck", action="store_true", help="do not re-mark a sample of the engine's passes")
    r = moves.add_parser("replay", help="Check a build's recall claims against real later-day answers, before it is merged")
    r.add_argument("courses", type=Path, nargs="+")
    r.add_argument("--binary", type=Path, default=Path("target/release/magnesium"))
    t = moves.add_parser("trial", help="Teach the same pretend learners with two builds and say whether the second lost something")
    t.add_argument("--before", type=Path, default=Path("/Applications/Magnesium.app/Contents/MacOS/magnesium"), help="the build to compare with; the installed one when left out")
    t.add_argument("--after", type=Path, required=True, help="the changed build")
    t.add_argument("--pages", type=Path, default=REPO / "app/dist", help="the app's built pages")
    t.add_argument("--before-pages", type=Path, help="the app's built pages for the first build, when the app itself has changed")
    t.add_argument("--before-host", type=Path, help="the hidden window's program for the first build, when the app itself has changed")
    t.add_argument("--host", type=Path, default=REPO / "app/target/debug/mg-headless", help="the hidden window's program")
    t.add_argument("--at-once", type=int, default=4)
    m = moves.add_parser("markers", help="Give the markers and the trial's readers their own exams; run it after a model or a prompt changes")
    m.add_argument("--seed", type=int, default=int(time.time()) // 86_400)
    a = moves.add_parser("arena", help="Run every known bad teacher against good ones through this scorer")
    a.add_argument("--seeds", type=int, default=6)
    for one, where in ((s, gold.passes().with_name("scores")), (m, default_out()), (t, default_out())):
        one.add_argument("--out", type=Path, default=where)
    return p.parse_args(words)


def main():
    args = options()
    if args.move == "score":
        examined = gold.allowed()
        if examined is False:
            passed, failed = gold.sat()
            which = f"The markers of this version failed their exam {failed} time{'s' * (failed > 1)} on this computer and passed it {passed}" if passed or failed else "The last markers to take their exam on this computer failed it, and these have not taken it since they were changed"
            raise SystemExit(f"{which}, so there is no score. Fix them and run `markers` again. Unchanged, they need {gold.PASSES_FOR_A_FAILURE} passes for every failure.")
        record = Record(args.course, day_begins(args.as_of) if args.as_of else None)
        now_ms = day_begins(args.as_of) if args.as_of else int(time.time() * 1000)
        target = args.target or record.next_target(study_day(now_ms))
        found = measure(record, target, args.papers, args.out / "kept", now_ms, not args.no_recheck, args.scope) | {"picked_day": picked(args.course, args.as_of, target), "examined": bool(examined)}
        path = save(args.out / f"{record.name}-{course_id(record)}-{target}-{study_day(now_ms)}.json", found)
        print(f"{shown(found)}\n\n{'' if examined else UNEXAMINED + chr(10) * 2}Kept in {path}")
    elif args.move == "replay":
        rows = []
        for course in args.courses:
            record = Record(course)
            rows += replay.claims(record, args.binary)
        print(replay.shown(replay.reading(rows)))
    elif args.move == "trial":
        import trial
        windows = ((args.before_pages or args.pages).resolve(), (args.before_host or args.host).resolve()), (args.pages.resolve(), args.host.resolve())
        for path in (args.before, args.after, *windows[0], *windows[1]):
            if not path.exists():
                raise SystemExit(f"{path} is not there; build it first")
        result = trial.held(args.before.resolve(), args.after.resolve(), args.out.resolve(), windows, args.at_once)
        print(trial.shown(result))
        sys.exit(result["code"])
    elif args.move == "markers":
        import published
        import readers
        kept = args.out / f"kept-{args.seed}"
        result, read = gold.result(gold.exam(args.seed, kept), gold.links_exam(args.seed, kept), gold.alike_exam(args.seed, kept), gold.copies_exam(args.seed, kept), gold.reading_exam(kept), gold.pairs_exam(args.seed, kept)), readers.exam(args.seed)
        learner = published.exam()
        print(f"{gold.shown(result)}\n\n{readers.shown(read)}\n\n{published.shown(learner)}")
        gold.note(result["passed"], args.seed)
        passed, failed = gold.sat()
        print(f"\nThis version has now passed {passed} of {passed + failed} exams on this computer.{'' if gold.allowed() else ' `score` stays closed.'}")
        sys.exit(0 if result["passed"] and read["passed"] and all(row["agrees"] for row in learner) else 1)
    else:
        import contest
        results = contest.both(args.seeds)
        print("\n\n".join(contest.shown(result) for result in results))
        sys.exit(0 if all(result["passed"] for result in results) else 1)


if __name__ == "__main__":
    main()
