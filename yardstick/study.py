#!/usr/bin/env python3
from __future__ import annotations

import argparse
import multiprocessing
import os
import shutil
import statistics
import sys
import tempfile
import threading
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from common import PRIVATE, load, save, table
from course_world import courses
from learner import load_params
from scenarios import BY_NAME, SCENARIOS
from simulate import Study

LONG = 14
SHOWN = {"reached": "plan reached", "again": "misses asked again", "checks": "time on checks", "answers": "answers"}
MEANS = "Percent, but for the answers. These are counts of what was asked and when, not of what was learned. Compare a row with the same row of an earlier run, not with other rows: courses and learners differ."


def chosen(args, found: dict) -> list[tuple[str, str, int]]:
    names = args.scenario or list(BY_NAME)
    unknown = [n for n in names if n not in BY_NAME] + [n for n in args.course or [] if n not in found]
    if unknown:
        raise SystemExit(f"unknown: {', '.join(unknown)}")
    pool, jobs = [n for n in found if n in (args.course or found)], []
    for name in names:
        if name == "as-it-went":
            picked = [c for c in pool if "as_it_went" in found[c].data]
        else:
            fits = [c for c in pool if bool(found[c].data.get("long")) == (BY_NAME[name].days >= LONG)] or pool
            usual = next((c for c in pool if name in found[c].data.get("scenarios", [])), fits[list(BY_NAME).index(name) % len(fits)])
            picked = fits if args.full or args.course else [usual]
        jobs += [(course, name, seed) for course in picked for seed in range(1, args.seeds + 1)]
    return sorted(jobs, key=lambda job: -length(BY_NAME[job[1]]))


def length(scenario) -> float:
    minutes = sum(m for _, _, m in scenario.diary) or scenario.days * scenario.shows_up * sum(m for _, m in scenario.sittings)
    return minutes / scenario.pace


def end_with_the_study():
    def wait():
        multiprocessing.parent_process().join()
        os._exit(1)

    threading.Thread(target=wait, daemon=True).start()


def one(job: tuple) -> dict:
    folder, binary, work, params, (course, name, seed) = job
    root = Path(work) / f"{course}-{name}-{seed}"
    run = Study(courses(folder)[course], BY_NAME[name], seed, binary, root, params).run()
    shutil.rmtree(root, ignore_errors=True)
    return run


def share(part: float, whole: float) -> int | None:
    return round(100 * part / whole) if whole else None


def counted(run: dict) -> dict:
    marks: dict[str, list[str]] = {}
    spent = Counter()
    for row in run["log"]:
        if row.get("why"):
            spent[row["why"]] += row.get("minutes", 0)
        for item, mark in (row.get("marks") or {}).items():
            marks.setdefault(item, []).append(mark)
    misses = [n + 1 < len(had) for had in marks.values() for n, mark in enumerate(had) if mark != "right"]
    tried = {row["ref"] for row in run["log"] if row.get("why")}
    return {"course": run["course"], "reached": share(sum(task in tried for task in run["planned_tasks"]), len(run["planned_tasks"])), "again": share(sum(misses), len(misses)),
            "checks": share(spent["check"] + spent["check again"], sum(spent.values())), "answers": sum(bool(row.get("marks")) for row in run["log"])}


def averaged(rows: list[dict]) -> dict:
    return {key: round(statistics.mean(v), 1) if (v := [r[key] for r in rows if r[key] is not None]) else None for key in SHOWN}


def on(rows: list[dict]) -> str:
    names = sorted({r["course"] for r in rows})
    return names[0] if len(names) == 1 else f"{len(names)} courses"


def troubles(runs: list[dict]) -> list[str]:
    found = []
    for run in runs:
        who = f"{run['scenario']} on {run['course']} (seed {run['seed']})"
        found += [f"{who}: refused at {refused['at'][:16]}: {refused['said'][:220].strip()}" for refused in run["refused"][:2]]
        found += [f"{who}: {odd['at'][:16]} nothing to set with {odd['minutes_left']} minutes left, {odd['untried']} untried, {odd['later']} checks held back"
                  for odd in run["odd"] if odd["minutes_left"] >= 20 and (odd["untried"] or odd["later"])]
    return found


def text(result: dict, before: dict | None) -> str:
    def show(now: dict, was: dict | None) -> list[str]:
        moved = {key: f" ({now[key] - was[key]:+.1f})" for key in SHOWN if was and None not in (now[key], was[key])}
        return ["-" if now[key] is None else f"{now[key]:g}{moved.get(key, '')}" for key in SHOWN]

    rows = [[name, value["course"], *show(value, (before or {}).get("scenarios", {}).get(name))] for name, value in result["scenarios"].items()]
    rows.append(["all", "", *show(result["all"], before and before["all"])])
    return "\n".join([table(["scenario", "course", *SHOWN.values()], rows), "", MEANS, "", f"Refused or stuck: {len(result['troubles'])}", *[f"  {t}" for t in result["troubles"][:25]]])


def main() -> int:
    p = argparse.ArgumentParser(prog="yardstick/study.py", description="Study whole courses for weeks with a simulated learner, with no model, and count what the scheduler asks.")
    p.add_argument("--courses", type=Path, default=PRIVATE / "courses", help="folder with learner.json and one folder per course")
    p.add_argument("--binary", type=Path, default=Path("target/release/magnesium"))
    p.add_argument("--course", nargs="*", help="only these courses")
    p.add_argument("--scenario", nargs="*", help="only these scenarios")
    p.add_argument("--full", action="store_true", help="every scenario on every course (default: each scenario on one course)")
    p.add_argument("--seeds", type=int, default=1)
    p.add_argument("--parallel", type=int, default=max(1, (os.cpu_count() or 4) - 3))
    p.add_argument("--against", type=Path, help="the study.json of an earlier run, to show what moved")
    p.add_argument("--out", type=Path, help="where to keep the counts and every run (needed unless --list)")
    p.add_argument("--list", action="store_true")
    args = p.parse_args()
    found = courses(args.courses)
    if args.list:
        print("\n".join([*(f"{s.name:24} {s.story}" for s in SCENARIOS), "", f"courses: {', '.join(found)}"]))
        return 0
    if not args.out:
        p.error("name an --out folder")
    began, jobs, work = time.monotonic(), chosen(args, found), Path(tempfile.mkdtemp(prefix="magnesium-study-"))
    try:
        params = load_params(args.courses / "learner.json")
        with ProcessPoolExecutor(args.parallel, initializer=end_with_the_study) as pool:
            runs = list(pool.map(one, [(args.courses, args.binary.resolve(), work, params, job) for job in jobs]))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    lines: dict[str, list[dict]] = {}
    for run in sorted(runs, key=lambda run: list(BY_NAME).index(run["scenario"])):
        lines.setdefault(run["scenario"], []).append(counted(run))
    result = {"binary": str(args.binary.resolve()), "seeds": args.seeds, "scenarios": {n: {"course": on(v), **averaged(v)} for n, v in lines.items()},
              "all": averaged([r for v in lines.values() for r in v]), "troubles": troubles(runs)}
    save(args.out / "study.json", result)
    save(args.out / "study-runs.json", runs)
    print(text(result, load(args.against) if args.against else None))
    print(f"\n{len(runs)} runs in {time.monotonic() - began:.0f} seconds; written to {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
