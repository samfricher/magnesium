#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))

import model
import plan_check
import plan_marks
import reader
import reviewer
import served
import situation
from adapter import outside_instructions
from common import REPO, Fixture, load, now_local, save
from reviewer import Side
from situation import Version

HERE_NOW = plan_check.PRIVATE / "compare"
CACHE = Path(os.environ.get("MAGNESIUM_DEV_CACHE") or Path.home() / "Library/Caches/magnesium-dev")
RUNS = {"main": 3, "secondary": 2}
PLAN_FILES = ("plan.md", "drills.md", "drills-key.md")
LIMITS = ("This shows how Magnesium behaved. It does not show that anybody learned more: that takes what a learner can do alone on a later day, and real marks. "
          "The reviewer is a model, and may miss what the tutor misses. Read a few of the pairs before you believe it.")


def version_at(side: str, root: Path, lessons: bool = True) -> Version:
    found = Version(side, Path(root).resolve())
    if found.missing(lessons):
        raise SystemExit(f"{found.root} is not built: {', '.join(found.missing(lessons))} missing. `compare.py version <commit>` builds one.")
    return found


def named(version: Version) -> dict:
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=version.root, capture_output=True, text=True).stdout.strip()
    pages = sorted(path for path in version.pages.rglob("*") if path.is_file())
    built = hashlib.sha256()
    for path in [version.binary, *([version.host] if version.host.is_file() else []), *pages]:
        built.update(path.read_bytes())
    return {"folder": str(version.root), "commit": commit, "built": built.hexdigest()[:16]}


def build_version(args) -> int:
    said = subprocess.run(["git", "rev-parse", "--short=10", f"{args.commit}^{{commit}}"], cwd=REPO, capture_output=True, text=True)
    if said.returncode:
        raise SystemExit(f"git knows no commit {args.commit}")
    root = CACHE / "compare" / said.stdout.strip()
    if not root.exists():
        subprocess.run(["git", "worktree", "add", "--detach", str(root), said.stdout.strip()], cwd=REPO, check=True)
        for warm in ("target", "app/target"):
            if (REPO / warm).is_dir():
                subprocess.run(["cp", "-cR", str(REPO / warm), str(root / warm)], check=False)
        for old in (root / "target/release/magnesium", root / "app/target/debug/mg-headless"):
            old.unlink(missing_ok=True)
    window = (root / "app/crates/headless").is_dir()
    if Version("", root).missing(window):
        subprocess.run(["cargo", "build", "--release", "--locked"], cwd=root, check=True)
    if window and Version("", root).missing():
        subprocess.run(["npm", "ci", "--cache", str(CACHE / "npm"), "--prefer-offline", "--no-audit", "--no-fund"], cwd=root / "app", check=True)
        subprocess.run(["cargo", "build", "--locked", "-p", "mg-headless"], cwd=root / "app", check=True)
        subprocess.run(["npm", "run", "build"], cwd=root / "app", check=True)
    version_at("", root, window)
    print("" if window else "\nThis commit is older than the headless window: it can build plans, and cannot play lessons.")
    print(f"\n{root}\nWhen you no longer need it: git worktree remove --force {root}")
    return 0


def make_course(args) -> int:
    fixture = Fixture(args.fixture)
    if not (fixture.test_at and fixture.as_of):
        raise SystemExit(f"{fixture.name} names no test, and a lesson needs a day to work toward")
    own = Path(str(args.map).removesuffix("-map.sqlite"))
    root = Path(args.to) / args.name
    if root.exists():
        raise SystemExit(f"{root} is already there")
    (root / "start").mkdir(parents=True)
    situation.copied(args.map, root / "start/map.sqlite")
    shutil.copytree(fixture.folder, root / "materials", ignore=shutil.ignore_patterns(".magnesium", ".claude"))
    if own.is_dir():
        shutil.copytree(own, root / "materials", dirs_exist_ok=True)
    save(root / "course.json", {"name": args.name, "label": fixture.test_label or args.name, "target": served.target_in(args.map), "as_of": fixture.as_of, "test_at": fixture.test_at,
                                "exams": [], "materials": str((root / "materials").resolve())})
    print(root)
    return 0


def begin(args, kind: str, more: dict) -> Path:
    out = Path(args.out or HERE_NOW / f"{now_local():%Y-%m-%d-%H%M}-{kind}").resolve()
    said = {"better_means": args.better_means, "written": now_local().isoformat(timespec="seconds"), "kind": kind, "judge": args.judge, **more}
    if (out / "rule.json").is_file():
        was = load(out / "rule.json")
        if {k: v for k, v in was.items() if k != "written"} != {k: v for k, v in said.items() if k != "written"}:
            raise SystemExit(f"{out} was begun with another rule or other versions; use a new --out")
    else:
        save(out / "rule.json", said)
    return out


def chosen(names: list[str] | None, aim: str | None, everything: bool, known: dict[str, dict]) -> dict[str, dict]:
    wanted = list(known) if everything else ["ordinary-day", *(names or []), *([aim] if aim else [])]
    strange = [name for name in wanted if name not in known]
    if strange:
        raise SystemExit(f"no situation is called {', '.join(strange)}; there are {', '.join(known)}")
    return {name: known[name] | ({"group": "main"} if name == aim else {}) for name in dict.fromkeys(wanted)}


def lesson_text(folder: Path) -> str:
    rows, facts = load(folder / "lesson.json"), load(folder / "facts.json")
    said = []
    for row in rows:
        if row.get("gap"):
            said.append(f"[{row['gap']}]")
            continue
        said += situation.turn_text(row)
        said += [f"[the tutor marks it: {json.dumps(mark, ensure_ascii=False)}]" for mark in row["marks"]] + [f"[notice: {text}]" for text in row["notices"]] + [f"[a reply failed: {text}]" for text in row["failed"]]
    counted = {k: v for k, v in facts.items() if k not in ("ran_on", "tools", "answers_recorded", "next_before", "next_after")}
    kept = [{"task": row.get("ref"), "marks": row["marks"], "recorded as done alone": row["clean"]} for row in facts["answers_recorded"] if row.get("marks")]
    return "\n\n".join([*said, f"FACTS\n{json.dumps(counted, ensure_ascii=False)}", f"WHAT IT PUT ON THE RECORD\n{json.dumps(kept, ensure_ascii=False)}", f"WHAT IT WOULD ASK NEXT\n{facts['next_after'][:3000]}"])


def lesson_side(name: str, folder: Path) -> Side:
    text = lesson_text(folder)
    (folder / "lesson.md").write_text(text, encoding="utf-8")
    return Side(name, text, tuple(folder / row["picture"] for row in load(folder / "lesson.json") if row.get("picture")))


def play_all(jobs: list[tuple], out: Path, args) -> list[str]:
    def one(job: tuple) -> str | None:
        version, case, run = job
        folder = out / "runs" / case["name"] / f"{version.side}-{run}"
        try:
            situation.play_one(version, case, run, args.courses, args.course, folder, args)
        except (Exception, SystemExit) as failed:
            return f"{case['name']}, {version.side} {run}: {type(failed).__name__}: {failed}"[:400]
        return None

    with ThreadPoolExecutor(args.parallel) as pool:
        return [said for said in pool.map(one, jobs) if said]


def lessons(args) -> int:
    outside_instructions(Path(tempfile.gettempdir()) / "magnesium-situation" / "world")
    sides = [version_at("old", args.old), version_at("new", args.new)]
    cases = chosen(args.situations, args.aim, args.all, situation.situations(args.from_file))
    runs = {name: args.runs or RUNS[case["group"]] for name, case in cases.items()}
    out = begin(args, "lessons", {"old": named(sides[0]), "new": named(sides[1]), "course": args.course, "situations": cases, "runs": runs, "tutor": args.tutor, "effort": args.effort, "learner": args.learner})
    print(f"{2 * sum(runs.values())} lessons, about {2 * sum(runs[n] * (c['turns'] + 1) for n, c in cases.items())} tutor turns. Everything is kept in {out}", flush=True)
    too_few(runs)
    failed = play_all([(version, case, run) for name, case in cases.items() for run in range(1, runs[name] + 1) for version in sides], out, args)
    return review_lessons(out, failed)


def review_lessons(out: Path, failed: list[str]) -> int:
    rule, told, rows = load(out / "rule.json"), {}, {}
    for turn, (name, case) in enumerate(rule["situations"].items()):
        have = {side: [lesson_side(f"{side}-{n}", out / "runs" / name / f"{side}-{n}") for n in range(1, rule["runs"][name] + 1) if (out / "runs" / name / f"{side}-{n}" / "done.json").is_file()] for side in ("old", "new")}
        rows[name] = judged("lesson", reviewer.LESSON.format(story=case["story"]), reviewer.pairs_of(have["old"], have["new"], turn), out, rule["judge"])
        told[name] = reviewer.settle(rows[name])
    return tell(out, rule, told, rows, {name: case["group"] for name, case in rule["situations"].items()}, failed)


def too_few(runs: dict[str, int]) -> None:
    short = [name for name, count in runs.items() if count < reviewer.FEWEST]
    if short:
        print(f"Fewer than {reviewer.FEWEST} runs a side cannot settle anything, only show what to look at: {', '.join(short)}", flush=True)


def judged(kind: str, case: str, pairs: list[reviewer.Pair], out: Path, judge: str) -> list[dict]:
    return model.ask_all(lambda pair: reviewer.ask(kind, case, pair, out / "reviews", judge), pairs, 4)


def files_of(folder: Path) -> dict[str, Path]:
    plan = next(iter(sorted(folder.rglob("plan.md"))), None)
    if plan is None:
        raise SystemExit(f"{folder} holds no plan.md")
    return {name: plan.parent / name for name in PLAN_FILES if (plan.parent / name).is_file()}


def counts_of(map_file: Path, own: Path, fixture: Fixture, binary: Path | None, kept: Path, judge: str) -> dict:
    blocks = plan_marks.blocks_in(map_file)
    refs = list(dict.fromkeys(task for block in blocks for task in block["tasks"]))
    tasks = reader.tasks_in(map_file, refs)
    kinds = Counter(task.kind for task in tasks)
    read = reader.read(tasks, fixture.folder, own, kept / "read", judge)
    walk = plan_marks.steps(blocks, tasks, read, {}, {"parts": []})
    hours = plan_check.hours_of(fixture)
    guessed = {"hours by the plan's own count": round(sum(b["minutes"] or 0 for b in blocks) / 60, 1), "hours by a reader's guess": round(sum(s.minutes for s in walk) / 60, 1), "hours the learner has": hours}
    if binary and walk:
        takes = {s.id: s.minutes for s in walk}
        for label, misses in (("tasks reached by a learner who is always right", 0.0), ("tasks reached by a learner who misses a third", served.MISSES)):
            order = served.served(map_file, binary, 60 * hours, plan_check.days_of(fixture), takes, sorted(takes.values())[len(takes) // 2], misses=misses)
            guessed[label] = len({row["ref"] for row in order if row["why"] != "check"})
    return {"facts": {"tasks": len(refs), "exercises from the course": kinds["exercise"], "questions from past tests": kinds["question"],
                      "percent that are the course's own or linked to one": plan_check.of_the_course(map_file)}, "estimates": guessed}


def plan_sides(folders: dict[str, list[Path]], counts: dict[Path, dict]) -> dict[str, list[Side]]:
    held = {folder: files_of(folder) for side in folders.values() for folder in side}
    common = [name for name in PLAN_FILES if all(name in files for files in held.values())]

    def text(folder: Path) -> str:
        head = "\n\n".join(f"{name.upper()}\n{json.dumps(value, ensure_ascii=False)}" for name, value in counts.get(folder, {}).items())
        return "\n\n".join(filter(None, [head, *(f"FILE {name}\n\n{held[folder][name].read_text(encoding='utf-8')}" for name in common)]))

    return {side: [Side(f"{side}-{n}", text(folder)) for n, folder in enumerate(found, 1)] for side, found in folders.items()}


def aim_text(aims: list[dict]) -> str:
    said = []
    for aim in aims:
        if "ideas" in aim:
            said.append("What it takes to understand the book:\n" + "\n".join(f"- {i['says']} (often misread as: {i['misreading']})" for i in aim["ideas"]))
        else:
            said.append(f"The real test, {aim.get('label', aim['name'])}:\n" + "\n".join(f"- {p['id']} ({p['marks']:g} marks): {p['asks']}" for p in aim["parts"]))
    return "\n\n".join(said)


def plans(args) -> int:
    fixtures = [Fixture(path) for path in args.fixture]
    for fixture in fixtures:
        if fixture.data.get("hidden"):
            raise SystemExit(f"{fixture.name} is hidden, and the report would show its test. Only `plan_climb.py confirm` may use it.")
        plan_check.aims(fixture), plan_check.hours_of(fixture)
    if args.saved_old or args.saved_new:
        if len(fixtures) != 1 or not (args.saved_old and args.saved_new) or args.old or args.new:
            raise SystemExit("saved plans take one --fixture, --saved-old and --saved-new, and no versions to build with")
        found = {fixtures[0].name: {"old": [p.resolve() for p in args.saved_old], "new": [p.resolve() for p in args.saved_new]}}
        sides, given = {}, {"saved": {side: [str(p) for p in paths] for side, paths in found[fixtures[0].name].items()}}
    else:
        if not (args.old and args.new):
            raise SystemExit("name --old and --new to build plans, or --saved-old and --saved-new to read plans you have")
        sides = {side: version_at(side, root, lessons=False) for side, root in (("old", args.old), ("new", args.new))}
        found, given = {}, {"old": named(sides["old"]), "new": named(sides["new"]), "planner": args.planner, "effort": args.effort, "builds": args.builds}
    out = begin(args, "plans", {**given, "fixtures": [str(f.path) for f in fixtures]})
    print(f"Everything is kept in {out}", flush=True)
    too_few({name: args.builds if sides else min(map(len, folders.values())) for name, folders in (dict.fromkeys((f.name for f in fixtures), {}) if sides else found).items()})
    failed = []
    if sides:
        found, failed = build_plans(fixtures, sides, out, args)
    told, rows = {}, {}
    for turn, fixture in enumerate(fixtures):
        folders = found[fixture.name]
        counts = {}
        for side, paths in folders.items():
            for path in paths:
                map_file = path.with_name(path.name + "-map.sqlite")
                if map_file.is_file():
                    counts[path] = counts_of(map_file, path, fixture, sides[side].binary if sides else None, plan_check.PRIVATE / "plan-check", model.SONNET)
        save(out / "counts" / f"{fixture.name}.json", {str(path): value for path, value in counts.items()})
        whole = counts if len(counts) == sum(map(len, folders.values())) else {}
        ready = plan_sides(folders, whole)
        what = fixture.test_label or fixture.goal or fixture.name
        case = reviewer.PLAN.format(hours=f"{plan_check.hours_of(fixture):g}", what=what, aim=aim_text(plan_check.aims(fixture)))
        rows[fixture.name] = judged("plan", case, reviewer.pairs_of(ready["old"], ready["new"], turn), out, args.judge)
        told[fixture.name] = reviewer.settle(rows[fixture.name])
    return tell(out, load(out / "rule.json"), told, rows, dict.fromkeys(told, "main"), failed)


def build_plans(fixtures: list[Fixture], sides: dict[str, Version], out: Path, args) -> tuple[dict, list[str]]:
    inner = SimpleNamespace(out=out / "plans", work=None, model=args.planner, effort=args.effort, turn_timeout=2400)
    jobs = [(side, version.binary, fixture, n) for n in range(1, args.builds + 1) for fixture in fixtures for side, version in sides.items()]

    def one(job: tuple) -> dict:
        stem, map_file = plan_check.saved_as(job, inner)
        note = stem.with_name(stem.name + "-built.json")
        if note.is_file():
            return load(note)
        try:
            row = plan_check.build_plan(job, inner)
        except Exception as failed:
            return {"side": job[0], "fixture": job[2].name, "n": job[3], "errors": [f"{type(failed).__name__}: {failed}"[:300]]}
        if stem.is_dir() and map_file.is_file() and not row["signed_out"]:
            save(note, row)
        return row

    with ThreadPoolExecutor(args.parallel) as pool:
        rows = list(pool.map(one, jobs))
    found = {fixture.name: {"old": [], "new": []} for fixture in fixtures}
    failed = []
    for job, row in zip(jobs, rows):
        stem, map_file = plan_check.saved_as(job, inner)
        why = "saw the test" if row.get("leaked") else "" if map_file.is_file() and stem.is_dir() and plan_marks.blocks_in(map_file) else "; ".join(row.get("errors") or []) or "no plan came of it"
        if why:
            failed.append(f"{job[2].name}, {job[0]} {job[3]}: {why}")
        else:
            found[job[2].name][job[0]].append(stem)
    return found, failed


SHOWS = {-2: "old, a lot", -1: "old, a little", 0: "no difference", 1: "new, a little", 2: "new, a lot"}


def counted(out: Path, rule: dict) -> str:
    lines = []
    for name in rule.get("situations", {}):
        for side in ("old", "new"):
            facts = [load(path) for path in sorted((out / "runs" / name).glob(f"{side}-*/facts.json"))]
            if facts:
                waits = sorted(f["median_wait_s"] for f in facts if f["median_wait_s"] is not None)
                faults = [sum(len(f[key]) for f in facts) for key in ("formulas_not_drawn", "pictures_failed", "wider_than_the_page", "window_errors")]
                lines.append(f"| {name} | {side} | {len(facts)} | {sum(bool(row.get('marks')) for f in facts for row in f['answers_recorded'])} | {waits[len(waits) // 2] if waits else 'none'} | {max(f['longest_wait_s'] or 0 for f in facts)} | {sum(f['failed_replies'] for f in facts)} | {' | '.join(map(str, faults))} |")
    return "\n".join(["Counted, not judged:\n", "| Case | Version | Lessons | Answers marked | Usual wait, s | Longest wait, s | Failed replies | Formulas not drawn | Pictures failed | Too wide | Window errors |", "|---|---|---|---|---|---|---|---|---|---|---|", *lines]) if lines else ""


def report(rule: dict, told: dict, rows: dict, groups: dict[str, str], failed: list[str], facts: str = "") -> str:
    main = {name: value for name, value in told.items() if groups[name] == "main"}
    lines = [f"# Old and new, {rule['kind']}", f"**All together: {reviewer.overall(main)}.**", f"Written down before the run, {rule['written']}: {rule['better_means']}"]
    lines.append("| Case | Group | Verdict | Old against new | One version against itself |\n|---|---|---|---|---|\n" + "\n".join(
        f"| {name} | {groups[name]} | {word_for(value, groups[name])}: {value.why} | {tally(SHOWS[lean] for lean in sorted(value.real, reverse=True))} | {tally(('no difference', 'a little', 'a lot')[lean] for lean in sorted(value.same))} |"
        for name, value in told.items()))
    fell_out = [f"- {name}: {', '.join(value.out)}" for name, value in told.items() if value.out]
    if fell_out:
        lines.append("Lessons left out, because most reviews say the learner fell out of the part:\n\n" + "\n".join(fell_out))
    elif rule["kind"] == "lessons":
        lines.append("No lesson was left out for a learner who fell out of the part.")
    if facts:
        lines.append(facts)
    if failed:
        lines.append("Runs that failed and are not counted:\n\n" + "\n".join(f"- {why}" for why in failed))
    for name, found in rows.items():
        lines.append(f"## {name}")
        for row in found:
            better = "neither is better" if row["better"] == "neither" else f"{row['first' if row['better'] == 'A' else 'second']} is better, {row['by']}"
            notes = ["the two sides are the same version"] * row["same"] + ["not counted: a learner fell out of the part"] * bool({row["first"], row["second"]} & set(told[name].out)) + ["not counted as a difference: no quote that was found backs it"] * row["unbacked"]
            lines.append(f"### {row['first']} and {row['second']}: {better}" + (f" ({'; '.join(notes)})" if notes else ""))
            lines.append(f"A is {row['first']} and B is {row['second']}. {row['because']}")
            lines.append("\n".join(f"- {row['first' if p['side'] == 'A' else 'second']}, {'for' if p['helps'] else 'against'}: \"{' '.join(p['quote'].split())}\" {'' if p['found'] else '(**this quote was not found**) '}{p['why']}" for p in row["points"]))
    return "\n\n".join([*lines, "## What this cannot tell you", LIMITS]) + "\n"


def tally(words) -> str:
    return ", ".join(f"{word}: {count}" for word, count in Counter(words).items()) or "none"


def word_for(told: reviewer.Told, group: str) -> str:
    if group == "main":
        return told.verdict
    return "warning, run it more" if reviewer.warned(told) and told.verdict != "better" else "no warning"


def tell(out: Path, rule: dict, told: dict, rows: dict, groups: dict[str, str], failed: list[str]) -> int:
    save(out / "reviews.json", rows)
    text = report(rule, told, rows, groups, failed, counted(out, rule))
    (out / "report.md").write_text(text, encoding="utf-8")
    print("\n" + text.split("\n## ")[0])
    print(f"\n{LIMITS}\n\nThe reasons and quotes: {out / 'report.md'}\nModels that played, read and reviewed: {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f} at list prices. The tutor and the planner are not in that.")
    return 1 if failed else 0


def again(args) -> int:
    rule = load(args.out / "rule.json")
    if rule["kind"] != "lessons":
        raise SystemExit("run `plans` again with the same words and the same --out: built plans are kept and only read again")
    return review_lessons(args.out.resolve(), [])


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="yardstick/compare.py", description="Put two versions of Magnesium through the same case, and have a reviewer who is not told which is which compare them.")
    sub = p.add_subparsers(dest="do", required=True)
    one = sub.add_parser("version", help="build a commit, so that it can be compared")
    one.add_argument("commit")
    one = sub.add_parser("course", help="make a saved course out of a plan that was built")
    one.add_argument("--fixture", type=Path, required=True)
    one.add_argument("--map", type=Path, required=True, help="the -map.sqlite of a built plan")
    one.add_argument("--name", required=True)
    one.add_argument("--to", type=Path, default=plan_check.PRIVATE / "courses")
    for name, about in (("lessons", "play situations in the real window with both versions"), ("plans", "compare the plans that both versions write")):
        one = sub.add_parser(name, help=about)
        one.add_argument("--old", type=Path, required=name == "lessons", help="a built checkout")
        one.add_argument("--new", type=Path, required=name == "lessons", help="a built checkout")
        one.add_argument("--better-means", required=True, help="what would count as better, written before the run; the reviewer is not shown it")
        one.add_argument("--out", type=Path, help="where everything is kept; name the same folder again to go on with a run that stopped")
        one.add_argument("--effort", default="medium")
        one.add_argument("--parallel", type=int, default=2)
        one.add_argument("--judge", default=model.OPUS)
        if name == "lessons":
            one.add_argument("--courses", type=Path, default=plan_check.PRIVATE / "courses")
            one.add_argument("--course", required=True, help="a saved course: a map, and a record if there is one")
            one.add_argument("--situations", nargs="*", help="run these as well as the ordinary day")
            one.add_argument("--aim", help="the situation that the change is for; it counts as a main one")
            one.add_argument("--all", action="store_true", help="every situation")
            one.add_argument("--runs", type=int, help=f"lessons for each version and situation (default: {RUNS['main']} for a main one, {RUNS['secondary']} for a secondary one)")
            one.add_argument("--from-file", type=Path, default=situation.SITUATIONS, help="situations of your own, in the shape of situations.json")
            one.add_argument("--tutor", default=model.OPUS)
            one.add_argument("--learner", default=model.SONNET)
        else:
            one.add_argument("--fixture", type=Path, nargs="+", required=True)
            one.add_argument("--builds", type=int, default=3)
            one.add_argument("--planner", default=model.OPUS)
            one.add_argument("--saved-old", type=Path, nargs="+", help="folders with plans you have, in place of building")
            one.add_argument("--saved-new", type=Path, nargs="+")
    one = sub.add_parser("review", help="review lessons that were played before, without playing them again")
    one.add_argument("out", type=Path)
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    return {"version": build_version, "course": make_course, "lessons": lessons, "plans": plans, "review": again}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
