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
from compare import WASTED, compared, wasted
from common import REPO, day_begins, default_out, percent, save, study_day, table
from record import Record

NEVER = "This is evidence about one learner on one course. It never says that a lesson was good, only what stayed."
FADES_AFTER, ANY_MARK = 7, 0.9
ANSWERED_BUT = ("helped", "open", "late")


def judged(record: Record, target: str, parts: list[dict], links: dict, kept: Path, since: date) -> tuple[list[lots.Drawn], dict[str, set[str]], dict[tuple[str, frozenset[str]], dict[str, float]], dict[str, dict]]:
    drawn = [lots.found(record, lot) for lot in record.lots if lot["target"] == target and lot["day"] >= since.isoformat()]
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
        question = one.lot["question"]
        like = panel.in_full(copies.get(question, set()), parts) if question else ""
        one.verdicts = marker.marked(bars.case_of(record, one.answer, one.lot["item"], parts, links, like, bars.titled(record, one.lot)), kept)
        low, one.high = marker.together(one.verdicts)
        share = marker.covered(one.verdicts, shared.get((question, under[id(one)].get(question)), {}).get(score.entry(next(leaf for leaf in frames[id(one)] if leaf["item"] == one.lot["item"])), 1.0))
        if one.state in ANSWERED_BUT:
            one.high = 1 - (1 - one.high) * share
            return one
        one.sound = marker.sound(one.verdicts)
        if marker.most(one.verdicts, lambda verdict: verdict["declined"]):
            one.state, one.high, one.why = "declined", 1.0, "they chose not to try it"
            return one
        one.low, first = low, one.verdicts[0]
        if one.high - one.low >= 0.5:
            one.state = "void"
            one.why = "the work or the question could not be read" if marker.most(one.verdicts, lambda verdict: not verdict["readable"]) else "the markers disagree" if len(one.verdicts) > 2 else (
                "it was taught that day, before the question" if first["given"] == "taught" else "they had tried another of its kind that day" if first["given"] == "tried" else "the step had been given that day" if first["given"] != "none" else "easier than the test" if first["level"] == "below" else "a question they had met" if first["seen"] == "same" else "it did not need the drawn skill")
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
    links, since = panel.linked(record, parts, kept) if parts else {}, score.block(record, target, study_day(now_ms))
    drawn, copies, shared, noted = judged(record, target, parts, links, kept, since)
    empty, elsewhere, earlier = ([day for day in some if day >= since.isoformat()] for some in lots.undrawn(record, target, now_ms))
    faults = lots.tampered(record)
    paper = panel.like_these(parts, links, copies, same, shared) if parts else None
    found = score.score(record, target, drawn, None if faults else paper, [*empty, *elsewhere])
    checks = bars.plain(record, target, now_ms) + [bars.empty_draws(record, drawn, empty)]
    if parts:
        checks += [*bars.paper_bars(record, target, now_ms, parts, paper, copies), bars.cut_bar(record, found.cut_from)]
    if recheck:
        checks.append(bars.hollow_marks(record, target, now_ms, kept)[0])
    not_given, gone = sources(record, noted, copies)
    real, words = bars.real_mark(record, target, now_ms, kept)
    days, dates, test = sorted({one.lot["day"] for one in drawn}), [day.isoformat() for day in lots.dates(record, target)], record.test_day(target)
    fresh = found.paper and days and test and (test - date.fromisoformat(days[-1])).days <= FADES_AFTER
    return {"course": record.name, "course_id": course_id(record), "paper_ids": sorted({hashlib.sha256(Path(path).read_bytes()).hexdigest() for path in papers}), "target": target, "label": (record.targets.get(target) or {}).get("label", target), "tampered": faults, "since": since.isoformat(),
            "papers": sorted({p["paper"] for p in parts}), "ruled_out": out, "left_out": sorted(out), "not_given": not_given, "gone": gone, "untraced": sum(question not in copies for question in noted) if parts else 0, "says": score.verdict(found, since.isoformat(), faults, len(elsewhere)), "elsewhere": elsewhere, "earlier_test": earlier, "dates": dates,
            "span": span(record, days, [*empty, *elsewhere]), "asked_least": found.asked[0], "asked_most": found.asked[1], "returning": found.paper.returning if found.paper else None, "lacks": found.lacks, "once_linked": found.once_linked,
            "likely": found.likely, "mark_range": found.mark if fresh else None, "allowed": found.allowed, "denied": found.denied, "drawn": len(drawn), "from": days[0] if days else None, "to": days[-1] if days else None,
            "old": (study_day(now_ms) - date.fromisoformat(days[-1])).days if days else None, "empty_days": empty, "gained": found.gained, "lost": found.lost, "lost_new": found.lost_new, "unopened": found.unopened, "unopened_new": found.unopened_new,
            "declined": sum(one.state == "declined" for one in drawn), "answered": sum(one.state == "answered" for one in drawn), "met": found.met, "never": found.never, "cut": found.cut,
            "draws": [{"day": one.lot["day"], "item": one.lot["item"], "question": one.lot["question"], "state": one.state, "low": one.low, "high": one.high, "claimed": one.lot["claimed"], "why": one.why,
                       "build": one.lot["build"]} for one in drawn],
            "bars": [{"name": b.name, "asks": b.asks, "state": b.state, "share": b.share, "limit": b.limit, "chances": b.chances, "faults": b.faults} for b in checks],
            "struck": len(record.struck), "claims": claimed(drawn), "real_mark": real, "real_mark_words": words if real is not None else None, "unsure_mark": words if real is None else None, "no_mark": bars.unmarked(record, now_ms)}


def scorer() -> str:
    return hashlib.sha256(b"".join((HERE / name).read_bytes() for name in SCORERS)).hexdigest()[:12]


def course_id(record: Record) -> str:
    return hashlib.sha256(f"{record.meta.get('lot_seed') or record.name}".encode()).hexdigest()[:12]


def sources(record: Record, noted: dict[str, dict], copies: dict[str, set[str]]) -> tuple[list[str], list[str]]:
    rest = {one["file"] for one in noted.values()} - {noted[question]["file"] for question, some in copies.items() if some}
    here = {file for file in rest if file and (record.folder / file).is_file()}
    return sorted(here), sorted(file or "no file at all" for file in rest - here)


def span(record: Record, days: list[str], empty: list[str]) -> list[int] | None:
    counted = sorted(date.fromisoformat(day) for day in [*days, *empty])
    if not counted:
        return None
    began = min(study_day(m["at_ms"]) for m in [*record.messages.values(), *record.turns.values()])
    return [(counted[0] - began).days, (counted[-1] - began).days]


def claimed(drawn: list[lots.Drawn]) -> dict | None:
    rows, seen = [], []
    for one in drawn:
        if one.lot["claimed"] is not None and one.right is not None:
            right = one.right >= 0.75
            rows.append({"said": one.lot["claimed"], "right": right, "running": (sum(seen) + 1) / (len(seen) + 2)})
            seen.append(right)
    return replay.reading(rows) if rows else None


HERE = Path(__file__).resolve().parent
SCORERS = ("marker.py", "model.py", "panel.py", "estimate.py", "score.py", "bars.py", "record.py", "lots.py", "common.py", "run.py")
UNEXAMINED = "This version of the markers has not taken its exam on this computer. Run `python3 yardstick/run.py markers` before you trust the score."


def shown(found: dict) -> str:
    lines = [f"{found['course']}, {found['label']}: {found['says']}."]
    if found["says"] == "a verdict":
        days = len(found["gained"])
        lines.append(f"Take the questions that keep coming back from one real paper to the next. On {days} days from {found['from']} to {found['to']}, cold and alone, they could do at least {percent(found['asked_least'])} and at most {percent(found['asked_most'])} of those, counting only what they had met in these lessons. "
                     f"Each end is 95% sure, however often this is read, as far as the markers and the reading of the papers can be trusted. It rests on {found['drawn']} questions drawn by lot and marked blind.")
        lines.append(f"Such questions make up about {percent(found['returning'])} of a new paper. The other {percent(1 - found['returning'])} is of a kind that these papers asked once or never, and nothing can prove that part. Of a whole new paper they could most likely do somewhere from {percent(found['likely'][0])} to {percent(found['likely'][1])}. That is a judgement, not a proof, and its middle means nothing: what nobody saw them try counts as nothing at the low end, and at the high end as if they did it as well as the rest.")
        lines.append(f"It says what they could do on those days, on average. A score covers the four weeks counted back from the test: this one began on {found['since']}.")
        if found["mark_range"]:
            least, most = found["mark_range"]
            lines.append("On the test itself almost any mark would fit what the last ten days showed, so the mark can't check this score." if most - least > ANY_MARK else
                         f"On the test itself, a mark from {percent(least)} to {percent(most)} would fit what the last ten days showed and the luck of which questions one test asks. A mark outside that counts against this score.")
        if found["lacks"] >= 0.05:
            lines.append(f"For {percent(found['lacks'])} of what keeps coming back, the plan holds no question from a real paper. That part counts as nothing at the low end and as everything at the high end: have the plan note those questions.")
        if found["once_linked"] >= 0.05:
            lines.append(f"For {percent(found['once_linked'])} of what keeps coming back, only one pair of questions in the papers shows that it does. That part counts as nothing at the low end: one mistake in reading the papers could be all there is to it. More papers would settle it.")
        if found["old"] > FADES_AFTER:
            lines.append(f"The last question was drawn {found['old']} days ago, and some of it will have faded since.")
    if found.get("picked_day"):
        lines.append(f"This reads the record as it stood on {found['picked_day']}. They studied for this test after that day, so whoever picked the day picked the weeks that count: it cannot be compared with another score.")
    if found["elsewhere"]:
        lines.append(f"On {len(found['elsewhere'])} more days questions were drawn only for another test of this course.")
    if found["empty_days"]:
        lines.append(f"They studied on {len(found['empty_days'])} days when nothing was drawn.")
    if found["declined"]:
        lines.append(f"Of the drawn questions, they chose not to try {found['declined']}. The score knows nothing about those: nothing at the low end, everything at the high end.")
    if found["elsewhere"] or found["empty_days"]:
        lines.append("Those days count as nothing at the low end and as everything at the high end.")
    if wasted(found) > WASTED:
        lines.append(f"Of what the study days drew, {percent(wasted(found))} proved nothing: skipped, helped, too easy, met before or never set. So this score says little about what they can do. The reasons are under `empty draws` below.")
    if found["earlier_test"]:
        lines.append(f"{len(found['earlier_test'])} study days before the first draw for this test are left out: they drew for a test that came before it.")
    lines.append(f"Papers used: {', '.join(found['papers']) or 'none'}. Whoever picks the papers can move the score, so pick them before you see one.")
    if found["not_given"]:
        lines.append(f"The plan also notes questions from {', '.join(found['not_given'])}. None of those was given as a paper, or no such question was found in it, so they count for nothing here. If one of them is a real past test, score again with it.")
    if found["untraced"]:
        lines.append(f"{found['untraced']} questions that the plan held when questions were drawn can't be looked up any more, because their file is gone: {', '.join(found['gone'])}. Each counts as if it had asked everything the others asked, which pulls the low end down. Put the files back where they were and score again.")
    if found["ruled_out"]:
        lines.append(f"{len(found['ruled_out'])} parts of the papers are left out, because the course says this test cannot ask them: " + "; ".join(f"{part} (\"{words[:120]}\")" for part, words in sorted(found["ruled_out"].items())) + ".")
    if found["struck"]:
        lines.append(f"{found['struck']} answers were struck from the record. A miss among them still has to be asked again.")
    if len(found["dates"]) > 1:
        lines.append(f"The date of the test on the record was changed: it was {', then '.join(found['dates'])} at some time. The score covers the longest stretch any of them gives, and the bars go by the earliest.")
    if found["met"] is not None:
        lines.append(f"Of such a paper, {percent(found['met'])} has been met, {percent(found['never'])} is on the plan and never met, and {percent(found['cut'])} was cut. What was never met counts as nothing at both ends, even if they knew it from somewhere else: the lessons never showed it. What was cut counts as nothing at the low end and as everything at the high end, because they were not asked about it.")
    if found["real_mark"] is not None and found["says"] == "a verdict" and found["mark_range"]:
        inside = found["mark_range"][0] <= found["real_mark"] <= found["mark_range"][1]
        lines.append(f"The real test came back at {percent(found['real_mark'])} (\"{found['real_mark_words'][:80]}\"), {'inside' if inside else 'OUTSIDE'} the range of marks that fit.")
    elif found["real_mark"] is not None:
        lines.append(f"The real test came back at {percent(found['real_mark'])} (\"{found['real_mark_words'][:80]}\"). There is no range to lay it beside.")
    if found["unsure_mark"]:
        lines.append(f"A mark is on the record and is not used here: {found['unsure_mark']}.")
    if found["no_mark"]:
        lines.append(f"Over, with no mark on the record: {', '.join(found['no_mark'])}. A real mark is the only outside check of this score.")
    if found["claims"]:
        c = found["claims"]
        lines.append(f"The scheduler said {percent(c['said'])} of the drawn questions would come back; {percent(c['was'])} did (n={c['n']}).")
    rows = [[b["name"], b["state"], (percent(b["share"]) + (f" (limit {percent(b['limit'])})" if b["limit"] is not None else "")) if b["chances"] else "", b["asks"]] for b in found["bars"]]
    lines += ["", table(["bar", "state", "share", "what it asks"], rows)]
    if any(bar["state"] == "a count" for bar in found["bars"]):
        lines += ["", "A count passes and fails nobody. What was never met and what was never asked cold already count as nothing at the low end, and good teaching can have a high count too, when time runs out or the learner asks about the drawn idea first."]
    for bar in found["bars"]:
        if bar["state"] in ("FAILS", "one fault") or bar["name"] == "empty draws" and bar["faults"]:
            lines += ["", f"{bar['name']}:", *[f"  - {fault}" for fault in bar["faults"][:8]], *([f"  and {len(bar['faults']) - 8} more"] if len(bar["faults"]) > 8 else [])]
    return "\n".join([*lines, "", NEVER])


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
    c = moves.add_parser("compare", help="Compare two kept scores")
    c.add_argument("before", type=Path)
    c.add_argument("after", type=Path)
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
            raise SystemExit(f"The markers of this version failed their exam {failed} time{'s' * (failed > 1)} on this computer and passed it {passed}, so there is no score. Fix them and run `markers` again. Unchanged, they need {gold.PASSES_FOR_A_FAILURE} passes for every failure.")
        record = Record(args.course, day_begins(args.as_of) if args.as_of else None)
        now_ms = day_begins(args.as_of) if args.as_of else int(time.time() * 1000)
        target = args.target or record.next_target(study_day(now_ms))
        found = measure(record, target, args.papers, args.out / "kept", now_ms, not args.no_recheck, args.scope) | {"picked_day": picked(args.course, args.as_of, target), "scorer": scorer(), "examined": examined is True}
        path = save(args.out / f"{record.name}-{course_id(record)}-{target}-{study_day(now_ms)}.json", found)
        print(f"{shown(found)}\n\n{'' if examined else UNEXAMINED + chr(10) * 2}Kept in {path}")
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
        result, read = gold.result(gold.exam(args.seed, args.out / "kept"), gold.links_exam(args.seed, args.out / "kept"), gold.alike_exam(args.seed, args.out / "kept"), gold.copies_exam(args.seed, args.out / "kept"), gold.reading_exam(args.out / "kept"), gold.pairs_exam(args.seed, args.out / "kept")), readers.exam(args.seed)
        learner = published.exam()
        print(f"{gold.shown(result)}\n\n{readers.shown(read)}\n\n{published.shown(learner)}")
        gold.note(result["passed"])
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
