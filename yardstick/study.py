from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import judge
import score_course
from common import load, now_local, save, table
from course_world import courses
from learner import load_params
from scenarios import BY_NAME, SCENARIOS
from simulate import Study

LONG = 14
SHOWN = (("expected", "expected"), ("gain", "gain"), ("practised", "practised"), ("ready", "ready"), ("old_back", "old misses back"), ("reached", "plan reached"),
         ("again", "misses asked again"), ("checks", "time on checks"), ("off", "time off the test"), ("answers", "answers"))


def options() -> argparse.Namespace:
    p = argparse.ArgumentParser(prog="yardstick/study.py", description="Study whole courses with a simulated learner and score each run against the real test.")
    p.add_argument("--courses", type=Path, required=True, help="folder with learner.json, exams/ and one folder per course")
    p.add_argument("--binary", type=Path, default=Path("target/release/magnesium"))
    p.add_argument("--course", nargs="*", help="only these courses")
    p.add_argument("--scenario", nargs="*", help="only these scenarios")
    p.add_argument("--full", action="store_true", help="every scenario on every course (default: each scenario on one course)")
    p.add_argument("--seeds", type=int, default=1)
    p.add_argument("--parallel", type=int, default=max(1, (os.cpu_count() or 4) - 3))
    p.add_argument("--judge-model", default="claude-sonnet-5-6", help="matches test questions to study items, once per map and test")
    p.add_argument("--holdouts", action="store_true", help="also score the tests kept back; use it to confirm a change, never to choose one")
    p.add_argument("--against", type=Path, help="an earlier result to compare with")
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--list", action="store_true")
    return p.parse_args()


def chosen(args, found: dict) -> list[tuple[str, str, int]]:
    names = args.scenario or [s.name for s in SCENARIOS]
    unknown = [n for n in names if n not in BY_NAME] + [n for n in args.course or [] if n not in found]
    if unknown:
        raise SystemExit(f"unknown: {', '.join(unknown)}")
    pool = [n for n in found if n in (args.course or [c for c in found if args.holdouts or any(not e["holdout"] for e in found[c].exams)])]
    jobs = []
    for name in names:
        if name == "as-it-went":
            jobs += [(c, name, seed) for c in pool if "as_it_went" in found[c].data for seed in range(1, args.seeds + 1)]
            continue
        long = BY_NAME[name].days >= LONG
        fits = [c for c in pool if bool(found[c].data.get("long")) == long] or pool
        usual = next((c for c in pool if name in found[c].data.get("scenarios", [])), fits[list(BY_NAME).index(name) % len(fits)])
        for course in fits if args.full or args.course else [usual]:
            jobs += [(course, name, seed) for seed in range(1, args.seeds + 1)]
    return sorted(jobs, key=lambda job: -length(BY_NAME[job[1]]))


def length(scenario) -> float:
    minutes = sum(m for _, _, m in scenario.diary) or scenario.days * scenario.shows_up * sum(m for _, m in scenario.sittings)
    return minutes / scenario.pace


def one(job: tuple) -> dict:
    folder, binary, work, params, links, (course_name, name, seed) = job
    course = courses(folder)[course_name]
    root = Path(work) / f"{course_name}-{name}-{seed}"
    study = Study(course, BY_NAME[name], seed, binary, root, params)
    run = study.run()
    items = study.items
    run["pattern"] = score_course.pattern(run, items)
    run["exams"] = [score_course.mark(run, items, exam, links[(course_name, exam["name"])], params) for exam in course.exams if (course_name, exam["name"]) in links]
    run["off_test"] = score_course.off_test(run, items, [links[(course_name, e["exam"])] for e in run["exams"]])
    shutil.rmtree(root, ignore_errors=True)
    return run


def line(run: dict) -> dict:
    exams, seen = run["exams"], run["pattern"]
    spent = sum(seen["minutes"].values()) or 1
    mean = lambda key: round(statistics.mean(e[key] for e in exams), 1) if exams else None
    misses = seen["misses_before"] + seen["misses_after"]
    again = seen["misses_before"] * (seen["asked_again_before"] or 0) + seen["misses_after"] * (seen["asked_again_after"] or 0)
    return {"course": run["course"], "expected": mean("expected"), "gain": round(mean("expected") - mean("without"), 1) if exams else None, "practised": mean("practised"), "ready": mean("ready"),
            "old_back": round(100 * seen["old_asked_again"] / seen["old_misses"]) if seen["old_misses"] else None, "reached": round(100 * seen["planned_tasks_reached"]),
            "again": round(100 * again / misses) if misses else None, "checks": round(100 * (seen["minutes"].get("check", 0) + seen["minutes"].get("check again", 0)) / spent),
            "off": run["off_test"], "answers": seen["answers"]}


def averaged(rows: list[dict]) -> dict:
    return {key: round(statistics.mean(v), 1) if (v := [r[key] for r in rows if r[key] is not None]) else None for key, _ in SHOWN}


def on(rows: list[dict]) -> str:
    names = sorted({r["course"] for r in rows})
    return names[0] if len(names) == 1 else f"{len(names)} courses"


def troubles(runs: list[dict]) -> list[str]:
    found = []
    for run in runs:
        who = f"{run['scenario']} on {run['course']} (seed {run['seed']})"
        for refused in run["refused"][:2]:
            found.append(f"{who}: refused at {refused['at'][:16]}: {refused['said'][:220].strip()}")
        for odd in run["odd"]:
            if odd.get("minutes_left", 0) >= 20 and (odd.get("untried") or odd.get("later")):
                found.append(f"{who}: {odd['at'][:16]} nothing to set with {odd['minutes_left']} minutes left, {odd['untried']} untried, {odd['later']} checks held back")
    return found


def text(result: dict, before: dict | None) -> str:
    head = ["scenario", "course", *[label for _, label in SHOWN]]
    rows = []
    for name, value in result["scenarios"].items():
        old = (before or {}).get("scenarios", {}).get(name)
        rows.append([name, value["course"], *[show(value[key], old and old[key]) for key, _ in SHOWN]])
    rows.append(["all", "", *[show(result["all"][key], before and before["all"][key]) for key, _ in SHOWN]])
    out = [table(head, rows), "", "Expected, gain, practised and ready are shares of the real test's marks, in percent. Gain is what studying added for this learner. Compare a row with the same row of an earlier run, not with other rows: courses and learners differ."]
    out += ["", f"Refused or stuck: {len(result['troubles'])}", *[f"  {t}" for t in result["troubles"][:25]]]
    told = {name: f for name, f in result["forecasts"].items() if f}
    if told:
        out += ["", "Marks of the real test that the plan's forecast named, in percent, and in brackets the percent of the course's question forms it listed to do so:"]
        out += [f"  {name}: {f['named']}, " + ", ".join(f"{k} {f[k]} ({f['net'][k]})" for k in ("certain", "likely", "possible")) + f"; not named: {', '.join(f['missed']) or 'nothing'}" for name, f in told.items()]
    return "\n".join(out)


def show(value, old) -> str:
    if value is None:
        return "-"
    return f"{value:g}" + (f" ({value - old:+.1f})" if old is not None else "")


def main():
    args = options()
    found = courses(args.courses)
    if args.list:
        for s in SCENARIOS:
            print(f"{s.name:24} {s.story}")
        print("\ncourses:", ", ".join(found))
        return
    began = time.monotonic()
    jobs = chosen(args, found)
    links, marker, predicted = {}, None, {}
    work = Path(tempfile.mkdtemp(prefix="magnesium-study-"))
    try:
        for name in sorted({j[0] for j in jobs}):
            course = found[name]
            for exam in course.exams:
                if exam["holdout"] and not args.holdouts:
                    continue
                items = score_course.items_in(course.map)
                if not score_course.kept_link(items, exam, course.path / "links") and marker is None:
                    marker = judge.ClaudeCode(work, args.judge_model, "medium")
                links[(name, exam["name"])] = score_course.link(items, exam, course.path / "links", marker and marker.ask)
                predicted[f"{name}: {exam['name']}"] = score_course.foretold(score_course.slots_in(course.map, course.target), exam, links[(name, exam["name"])])
        params = load_params(args.courses / "learner.json")
        with ProcessPoolExecutor(args.parallel) as pool:
            runs = list(pool.map(one, [(args.courses, args.binary.resolve(), work, params, links, job) for job in jobs]))
    finally:
        if marker:
            marker.close()
        shutil.rmtree(work, ignore_errors=True)
    lines: dict[str, list[dict]] = {}
    for run in sorted(runs, key=lambda run: list(BY_NAME).index(run["scenario"])):
        lines.setdefault(run["scenario"], []).append(line(run))
    version = subprocess.run([str(args.binary), "--version"], capture_output=True, text=True).stdout.strip()
    result = {"at": now_local().isoformat(timespec="minutes"), "binary": version, "seeds": args.seeds, "holdouts": args.holdouts, "scenarios": {n: {"course": on(v), **averaged(v)} for n, v in lines.items()},
              "all": averaged([r for v in lines.values() for r in v]), "troubles": troubles(runs), "forecasts": predicted, "seconds": round(time.monotonic() - began)}
    save(args.out / "study.json", result)
    save(args.out / "study-runs.json", runs)
    print(text(result, load(args.against) if args.against else None))
    print(f"\n{len(runs)} runs in {result['seconds']} seconds; written to {args.out}")


if __name__ == "__main__":
    sys.exit(main())
