#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import model
import page
import planning
import reviewer
import served
import situation
import story
from common import PRIVATE, REPO, copied, load, now_local, save
from course_world import blocks_in, outside_instructions
from planning import Fixture
from reviewer import Side
from situation import Version

CACHE = Path(os.environ.get("MAGNESIUM_DEV_CACHE") or Path.home() / "Library/Caches/magnesium-dev")
RUNS = {"main": 3, "secondary": 2}
PLAN_FILES = ("plan.md", "drills.md", "drills-key.md")
NAMED = f"a word each for the two versions in the report, as in \"the current planner\" (default: {' '.join(story.NAMES)})"
LIMITS = f"{story.LIMIT} That takes what a learner can do alone on a later day, and real marks. The reviewer is a model and can miss things, so read a lesson or a plan yourself before you believe it."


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
    if not args.map.is_file():
        raise SystemExit(f"there is no map at {args.map}")
    target = served.target_in(args.map)
    (root / "start").mkdir(parents=True)
    copied(args.map, root / "start/map.sqlite")
    shutil.copytree(fixture.folder, root / "materials", ignore=shutil.ignore_patterns(".magnesium", ".claude"))
    if own.is_dir():
        shutil.copytree(own, root / "materials", dirs_exist_ok=True)
    save(root / "course.json", {"name": args.name, "label": fixture.about, "target": target, "as_of": fixture.as_of, "test_at": fixture.test_at,
                                "materials": str((root / "materials").resolve())})
    print(root)
    return 0


def begin(args, kind: str, more: dict) -> Path:
    out = Path(args.out or PRIVATE / "compare" / f"{now_local():%Y-%m-%d-%H%M}-{kind}").resolve()
    said = {"better_means": args.better_means, "written": now_local().isoformat(timespec="seconds"), "kind": kind, "judge": args.judge, "names": args.names, **more}
    if (out / "rule.json").is_file():
        was = load(out / "rule.json")
        if {k: v for k, v in was.items() if k not in ("written", "names")} != {k: v for k, v in said.items() if k not in ("written", "names")}:
            raise SystemExit(f"{out} was begun with another rule or other versions; use a new --out")
        if args.names:
            save(out / "rule.json", was | {"names": args.names})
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
    rule, told, rows, runs, counts = load(out / "rule.json"), {}, {}, {}, {}
    for turn, (name, case) in enumerate(rule["situations"].items()):
        folders = {f"{side}-{n}": out / "runs" / name / f"{side}-{n}" for side in ("old", "new") for n in range(1, rule["runs"][name] + 1)}
        sides = [lesson_side(run, folder) for run, folder in folders.items() if (folder / "done.json").is_file()]
        rows[name] = judged("lesson", reviewer.LESSON.format(story=case["story"]), reviewer.pairs_of(*halves(sides), turn), out, rule["judge"])
        told[name] = reviewer.settle(rows[name])
        runs[name] = {side.name: story.Run(name, side.name, side.text, folders[side.name]) for side in sides}
        counts[name] = {side.name: load(folders[side.name] / "facts.json") for side in sides}
    return tell(story.Tale(rule, told, rows, {name: case["group"] for name, case in rule["situations"].items()}, runs, counts, failed, tuple(rule.get("names") or story.NAMES)), out)


def halves(sides: list[Side]) -> tuple[list[Side], list[Side]]:
    return [s for s in sides if s.name.startswith("old")], [s for s in sides if s.name.startswith("new")]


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


def plan_sides(folders: dict[str, Path], counts: dict[str, dict]) -> list[Side]:
    held = {run: files_of(folder) for run, folder in folders.items()}
    common = [name for name in PLAN_FILES if all(name in files for files in held.values())]

    def text(run: str) -> str:
        head = "\n\n".join(f"{name.upper()}\n{json.dumps(value, ensure_ascii=False)}" for name, value in counts.get(run, {}).items())
        return "\n\n".join(filter(None, [head, *(f"FILE {name}\n\n{held[run][name].read_text(encoding='utf-8')}" for name in common)]))

    return [Side(run, text(run)) for run in folders]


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
    if args.saved_old or args.saved_new:
        if len(fixtures) != 1 or not (args.saved_old and args.saved_new) or args.old or args.new:
            raise SystemExit("saved plans take one --fixture, --saved-old and --saved-new, and no versions to build with")
        sides, given = {}, {"saved": {side: [str(path.resolve()) for path in paths] for side, paths in (("old", args.saved_old), ("new", args.saved_new))}}
    else:
        if not (args.old and args.new):
            raise SystemExit("name --old and --new to build plans, or --saved-old and --saved-new to read plans you have")
        sides = {side: version_at(side, root, lessons=False) for side, root in (("old", args.old), ("new", args.new))}
        given = {"old": named(sides["old"]), "new": named(sides["new"]), "planner": args.planner, "effort": args.effort, "builds": args.builds}
    out = begin(args, "plans", {**given, "fixtures": [str(f.path) for f in fixtures]})
    print(f"Everything is kept in {out}", flush=True)
    too_few({fixture.name: args.builds if sides else min(len(args.saved_old), len(args.saved_new)) for fixture in fixtures})
    return review_plans(out, build_plans(fixtures, sides, out, args) if sides else [])


def plans_in(out: Path, rule: dict, fixture: Fixture) -> dict[str, Path]:
    if "saved" in rule:
        return {f"{side}-{n}": Path(path) for side, paths in rule["saved"].items() for n, path in enumerate(paths, 1)}
    found = {}
    for side in ("old", "new"):
        kept = [stem for n in range(1, rule["builds"] + 1) for stem, map_file in [planning.saved_as(out / "plans", side, fixture, n)] if usable(stem, map_file)]
        found |= {f"{side}-{n}": stem for n, stem in enumerate(kept, 1)}
    return found


def usable(stem: Path, map_file: Path) -> bool:
    note = stem.with_name(stem.name + "-built.json")
    return note.is_file() and not load(note).get("leaked") and bool(blocks_in(map_file))


def counts_in(out: Path, rule: dict, fixture: Fixture, folders: dict[str, Path]) -> dict[str, dict]:
    kept = out / "counts" / f"{fixture.name}.json"
    known = load(kept) if kept.is_file() else {}
    for run, folder in folders.items():
        map_file = folder.with_name(folder.name + "-map.sqlite")
        if str(folder) not in known and map_file.is_file():
            root = REPO if "saved" in rule else Path(rule[run.split("-")[0]]["folder"])
            binary = Version("", root).binary
            known[str(folder)] = planning.counts_of(map_file, folder, fixture, binary if binary.is_file() else None)
    save(kept, known)
    return {run: known[str(folder)] for run, folder in folders.items() if str(folder) in known}


def review_plans(out: Path, failed: list[str]) -> int:
    rule, told, rows, runs, counts, titles = load(out / "rule.json"), {}, {}, {}, {}, {}
    for turn, fixture in enumerate(map(Fixture, rule["fixtures"])):
        name = fixture.name
        titles[name] = fixture.about.split(" (")[0]
        folders = plans_in(out, rule, fixture)
        counts[name] = counts_in(out, rule, fixture, folders)
        sides = plan_sides(folders, counts[name] if len(counts[name]) == len(folders) else {})
        case = reviewer.PLAN.format(hours=f"{fixture.hours:g}", what=fixture.about, aim=aim_text(fixture.aims))
        rows[name] = judged("plan", case, reviewer.pairs_of(*halves(sides), turn), out, rule["judge"])
        told[name] = reviewer.settle(rows[name])
        runs[name] = {side.name: story.Run(name, side.name, side.text, folders[side.name]) for side in sides}
    return tell(story.Tale(rule, told, rows, dict.fromkeys(told, "main"), runs, counts, failed, tuple(rule.get("names") or story.NAMES), titles), out)


def build_plans(fixtures: list[Fixture], sides: dict[str, Version], out: Path, args) -> list[str]:
    def one(job: tuple) -> str | None:
        n, fixture, side = job
        stem, map_file = planning.saved_as(out / "plans", side, fixture, n)
        note = stem.with_name(stem.name + "-built.json")
        try:
            row = load(note) if note.is_file() else planning.build(out / "plans", side, sides[side].binary, fixture, n, args.planner, args.effort)
        except (Exception, SystemExit) as failed:
            return f"{fixture.name}, {side} {n}: {type(failed).__name__}: {failed}"[:400]
        save(note, row)
        why = "saw the test" if row["leaked"] else "" if usable(stem, map_file) else "; ".join(row["errors"]) or "no plan came of it"
        return why and f"{fixture.name}, {side} {n}: {why}"

    with ThreadPoolExecutor(args.parallel) as pool:
        return [said for said in pool.map(one, [(n, fixture, side) for n in range(1, args.builds + 1) for fixture in fixtures for side in sides]) if said]


def tell(tale: story.Tale, out: Path) -> int:
    save(out / "reviews.json", tale.rows)
    save(out / "failed.json", tale.failed)
    story.narrate(tale, out / "reviews", tale.rule["judge"])
    text = story.report(tale)
    (out / "report.md").write_text(text, encoding="utf-8")
    (out / "details.md").write_text(story.details(tale), encoding="utf-8")
    page.write(tale, out / "report.html")
    print(f"\n{text}\n{LIMITS}\n\nEverything is in {out}\nModels that played, read and reviewed: {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f} at list prices. The tutor and the planner are not in that.")
    return 1 if tale.failed else 0


def again(args) -> int:
    out = args.out.resolve()
    rule = load(out / "rule.json")
    if args.names:
        save(out / "rule.json", rule | {"names": args.names})
    failed = load(out / "failed.json") if (out / "failed.json").is_file() else []
    return (review_lessons if rule["kind"] == "lessons" else review_plans)(out, failed)


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="yardstick/compare.py", description="Put two versions of Magnesium through the same case, and have a reviewer who is not told which is which compare them.")
    sub = p.add_subparsers(dest="do", required=True)
    one = sub.add_parser("version", help="build a commit, so that it can be compared")
    one.add_argument("commit")
    one = sub.add_parser("course", help="make a saved course out of a plan that was built")
    one.add_argument("--fixture", type=Path, required=True)
    one.add_argument("--map", type=Path, required=True, help="the -map.sqlite of a built plan")
    one.add_argument("--name", required=True)
    one.add_argument("--to", type=Path, default=PRIVATE / "courses")
    for name, about in (("lessons", "play situations in the real window with both versions"), ("plans", "compare the plans that both versions write")):
        one = sub.add_parser(name, help=about)
        one.add_argument("--old", type=Path, required=name == "lessons", help="a built checkout")
        one.add_argument("--new", type=Path, required=name == "lessons", help="a built checkout")
        one.add_argument("--better-means", required=True, help="what would count as better, written before the run; the reviewer is not shown it")
        one.add_argument("--out", type=Path, help="where everything is kept; name the same folder again to go on with a run that stopped")
        one.add_argument("--names", nargs=2, metavar=("OLD", "NEW"), help=NAMED)
        one.add_argument("--effort", default="medium")
        one.add_argument("--parallel", type=int, default=2)
        one.add_argument("--judge", default=model.OPUS)
        if name == "lessons":
            one.add_argument("--courses", type=Path, default=PRIVATE / "courses")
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
    one = sub.add_parser("review", help="write the reports again from what a run kept, without playing or building anything")
    one.add_argument("out", type=Path)
    one.add_argument("--names", nargs=2, metavar=("OLD", "NEW"), help=NAMED)
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    return {"version": build_version, "course": make_course, "lessons": lessons, "plans": plans, "review": again}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
