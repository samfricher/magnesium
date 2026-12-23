#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import random
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import urllib.request
from contextlib import closing
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_plan_build
import model
import plan_marks
import reader
from adapter import Runtime
from common import HERE, REPO, Fixture, default_out, load, save, table



def main_checkout() -> Path:
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=REPO, capture_output=True, text=True)
    return Path(out.stdout.strip()).parent if out.returncode == 0 else REPO


PLANS = HERE / "plans"
PRIVATE = main_checkout() / ".context" / "yardstick"
DOES = {"why": "explains why it holds, or rebuilds the argument for it", "link": "works out how it bears on another idea",
        "case": "settles a new case with it", "misreading": "runs into its common misreading and has to give it up"}
UNREAD, CLEAR = 0.1, 0.1

PRACTISES = """Below are the central ideas of a book and the questions a study plan sets on it. For each question, say which ideas the learner has to think with, and what they have to do with each.

- "why": they must explain in their own words why the idea holds, or rebuild the argument for it.
- "link": they must work out how it depends on, limits or conflicts with another idea in the list.
- "case": they must settle a particular case with it, and the idea does the deciding.
- "misreading": someone who holds the common misreading given for that idea would answer wrongly, or is made to face it.

Restating, defining, naming, listing, summarising and finding a passage earn nothing. Link an idea only when the answer fails without it: a question that names many ideas is linked to the few it makes the learner work with. One question may do several things with one idea. An empty list is a common, useful answer.

# Ideas (id: what it says | its common misreading)
{ideas}

# Questions
{asked}"""
PRACTISED = model.shape(questions=model.rows(n={"type": "integer"}, ideas=model.rows(id={"type": "string"}, does={"type": "array", "items": model.one_of(*DOES)})))

PAPER = """Below is a test paper, perhaps with its solutions. Write down every part that carries its own marks.

- `id`: the question and part, short, such as "2b".
- `marks`: the marks printed for that part. When only the whole question has marks, give the question as one part, unless it is a list of separate statements or short questions: then give each its own part and an equal share.
- `asks`: what a student has to do, in one or two plain sentences that a teacher could tell apart from any other question: what is given, what is asked, and the method or idea that decides it. Leave out numbers that do not matter.

Leave out bonus parts that are optional. The marks must add up to the paper's total.

{paper}"""
PARTS = model.shape(total={"type": "number"}, parts=model.rows(id={"type": "string"}, marks={"type": "number"}, asks={"type": "string"}))


def aims(fixture: Fixture) -> list[dict]:
    found = []
    for name in fixture.data.get("tests", []) + fixture.data.get("ideas", []):
        path = next((p for p in (fixture.path / name, PLANS / name, PRIVATE / "courses/exams" / name) if p.is_file()), None)
        if path is None:
            raise SystemExit(f"{fixture.name} names {name}, which is not beside it, in {PLANS} or in {PRIVATE / 'courses/exams'}")
        found.append(load(path))
    if not found:
        raise SystemExit(f"{fixture.name} names no `tests` and no `ideas`, so there is nothing to hold a plan against")
    return found


def as_parts(key: dict) -> dict:
    return {"name": key["name"], "parts": [{"id": f"{idea['id']}:{does}", "marks": 1, "asks": idea["says"]} for idea in key["ideas"] for does in DOES]}


def practises(texts: list[str], key: dict, kept: Path, name: str) -> dict[str, dict]:
    kept = kept / name
    ideas = "\n".join(f"{i['id']}: {i['says']} | {i['misreading']}" for i in key["ideas"])
    known = {i["id"] for i in key["ideas"]}
    path_of = lambda does: kept / f"{hashlib.sha256(json.dumps([PRACTISES, ideas, does]).encode()).hexdigest()[:20]}.json"
    texts = list(dict.fromkeys(t for t in texts if t))
    out = {t: load(path_of(t)) for t in texts if path_of(t).is_file()}
    todo = [t for t in texts if t not in out]
    random.Random(key["name"]).shuffle(todo)

    def judge(batch: list[str]) -> dict[str, dict]:
        asked = "\n".join(f"{n}. {does}" for n, does in enumerate(batch, 1))
        told = {row["n"]: row["ideas"] for row in model.ask(PRACTISES.replace("{ideas}", ideas).replace("{asked}", asked), PRACTISED, name)["questions"]}
        found = {}
        for n, text in enumerate(batch, 1):
            if n in told:
                found[text] = {f"{row['id']}:{does}": "method" for row in told[n] if row["id"] in known for does in row["does"]}
                save(path_of(text), found[text])
        return found

    size = plan_marks.BATCH
    for answers in model.ask_all(judge, [todo[i:i + size] for i in range(0, len(todo), size)]):
        out |= answers
    return out


def hold(map_file: Path, own: Path | None, fixture: Fixture, minutes: float, kept: Path, name: str = model.SONNET) -> list[dict]:
    blocks = plan_marks.blocks_in(map_file)
    tasks = reader.tasks_in(map_file, [t for b in blocks for t in b["tasks"]])
    read = reader.read(tasks, fixture.folder, own, kept / "read", name)
    texts = [row["does"] for row in read.values() if row["found"]]
    out = []
    for aim in aims(fixture):
        if "ideas" in aim:
            exam, links = as_parts(aim), practises(texts, aim, kept / "ideas", name)
        else:
            exam, links = aim, plan_marks.link(texts, aim, kept / "link", name)
        walk = plan_marks.steps(blocks, tasks, read, links)
        value = plan_marks.score(walk, exam, minutes)
        if "ideas" in aim:
            value |= depth(walk, read, aim, minutes)
        out.append(value | {"read_well": value["unread"] <= UNREAD * max(1, len(walk))})
    return out


def depth(walk: list[plan_marks.Step], read: dict[str, dict], key: dict, minutes: float) -> dict:
    at, inside = 0.0, []
    for step in walk:
        at += step.minutes
        if at <= minutes:
            inside.append(step)
    done = {part for step in inside for part in step.links}
    spent = sum(s.minutes for s in inside) or 1.0
    first: dict[str, int] = {}
    blocks: dict[str, set] = {}
    for n, step in enumerate(inside):
        for part in step.links:
            idea = part.split(":")[0]
            first.setdefault(idea, n)
            blocks.setdefault(idea, set()).add(step.block)
    early = [i["id"] for i in key["ideas"] if i["id"] in first and any(first.get(r, len(inside)) > first[i["id"]] for r in i["rests_on"])]
    return {"does": {does: round(100 * sum(f"{i['id']}:{does}" in done for i in key["ideas"]) / len(key["ideas"])) for does in DOES},
            "recall": round(100 * sum(s.minutes for s in inside if read[s.id]["found"] and read[s.id]["demand"] == "recall") / spent),
            "met_again": round(100 * sum(len(b) > 1 for b in blocks.values()) / len(key["ideas"])), "before_its_base": early,
            "untouched": [i["id"] for i in key["ideas"] if i["id"] not in first]}


def leaked(place_root: Path, aims_: list[dict]) -> list[str]:
    marks = [m.lower() for aim in aims_ for m in aim.get("leaks", [])]
    if not marks:
        return []
    logs = [p for p in place_root.rglob("*.jsonl") if ".magnesium" not in p.parts]
    return sorted({m for p in logs for text in [p.read_text(encoding="utf-8", errors="replace").lower()] for m in marks if m in text})


def hours_of(fixture: Fixture) -> float:
    if not fixture.data.get("hours"):
        raise SystemExit(f"{fixture.name} does not say how many `hours` the learner has")
    return float(fixture.data["hours"])


def off_the_web(folder: Path) -> None:
    path = folder / ".claude" / "settings.local.json"
    value = load(path) if path.is_file() else {}
    rules = value.setdefault("permissions", {})
    rules["deny"] = sorted({*rules.get("deny", []), "WebSearch", "WebFetch"})
    save(path, value)


def build_one(job: tuple, args) -> dict:
    side, binary, fixture, n = job
    out = Path(args.out) / side
    work = Path(args.work or Path(tempfile.gettempdir()) / "magnesium-plan-check") / f"{side}-{fixture.name}-{n}"
    adapter = Runtime(binary, None, work)
    inner = SimpleNamespace(model=args.model, effort=args.effort, out=out, keep_plan=False, settle_index=True, max_turns=6, turn_timeout=args.turn_timeout,
                            judge=False, builds=1, parallel=1, earlier_store=None)
    place = adapter.place(fixture.folder, "study", live=True)
    if fixture.data.get("web") is False:
        off_the_web(place.folder)
    try:
        built = check_plan_build.build(inner, adapter, fixture, None, place, f"-{n}")
        found = leaked(place.root, aims(fixture))
    finally:
        adapter.release(place)
    stem = out / f"plan-build-{fixture.name}-built-{n}"
    row = {"side": side, "fixture": fixture.name, "n": n, "minutes": built.get("minutes"), "cost_usd": built.get("cost_usd"), "map": built.get("map"), "leaked": found,
           "errors": [t["error"] for t in built.get("turns", []) if t.get("error")], "signed_out": built.get("signed_out")}
    map_file = stem.with_name(stem.name + "-map.sqlite")
    if map_file.is_file() and plan_marks.blocks_in(map_file):
        row["scores"] = hold(map_file, stem, fixture, 60 * hours_of(fixture), Path(args.kept), args.judge)
    return row


def chance(pairs: list[tuple[list[float], list[float]]]) -> float:
    gap = lambda both: sum(statistics.mean(new) - statistics.mean(old) for old, new in both)
    ways = [[(tuple(c), tuple(v for i, v in enumerate(old + new) if i not in pick)) for pick in itertools.combinations(range(len(old + new)), len(old)) for c in [[(old + new)[i] for i in pick]]] for old, new in pairs]
    seen = abs(gap(pairs))
    every = list(itertools.islice(itertools.product(*ways), 200_000))
    return sum(abs(gap(way)) >= seen - 1e-9 for way in every) / len(every)


def lines_of(rows: list[dict]) -> str:
    cells = []
    for r in rows:
        for s in r.get("scores") or [None]:
            note = ", ".join(filter(None, ["saw the test" if r.get("leaked") else "", "no plan" if s is None else "", "" if s is None or s["read_well"] else f"no score: {s['unread']} questions not found", "; ".join(r.get("errors") or [])[:60]]))
            told = s if s and s["read_well"] else {}
            cells.append([r["side"], r["fixture"], r["n"], s and s["exam"], told.get("end"), told.get("half"), told.get("mixed_end"), s and f"{s['plan_minutes']} of {s['minutes']}", told.get("off_test"),
                          r.get("minutes"), r.get("cost_usd"), headings(r.get("map")), note])
    return table(["Side", "Fixture", "Build", "Held against", "Ready", "Half way", "Any order", "Minutes set", "Off %", "Built in", "Cost $", "Bare headings", "Note"], cells)


def headings(size: dict | None) -> str:
    return f"{size.get('sections_without_links')} of {size.get('sections')}" if size and size.get("sections") else ""


def understanding(rows: list[dict]) -> str:
    cells = [[r["side"], r["fixture"], r["n"], *s["does"].values(), s["recall"], s["met_again"], ", ".join(s["before_its_base"]), ", ".join(s["untouched"])] for r in rows for s in r.get("scores") or [] if "does" in s and s["read_well"]]
    return table(["Side", "Fixture", "Build", "Why %", "Link %", "Case %", "Misreading %", "Recall time %", "Met again %", "Asked before its base", "Never touched"], cells) if cells else ""


def fair(row: dict) -> bool:
    return bool(row.get("scores")) and not row.get("leaked") and all(s["read_well"] for s in row["scores"])


def compare(rows: list[dict]) -> str:
    pairs, lines = [], []
    for name in dict.fromkeys(r["fixture"] for r in rows):
        value = lambda side: [statistics.mean(s["end"] for s in r["scores"]) for r in rows if r["fixture"] == name and r["side"] == side and fair(r)]
        old, new = value("old"), value("new")
        if old and new:
            pairs.append((old, new))
            lines.append(f"{name}: old {statistics.mean(old):.1f}, new {statistics.mean(new):.1f} ({statistics.mean(new) - statistics.mean(old):+.1f})")
        else:
            lines.append(f"{name}: no fair pair of builds")
    if not pairs:
        return "\n".join(lines)
    odds, gap = chance(pairs), statistics.mean(statistics.mean(new) - statistics.mean(old) for old, new in pairs)
    word = ("The new planner is better." if gap > 0 else "The new planner is worse.") if odds <= CLEAR else "Not settled: builds of one planner differ about this much by luck. Add builds or fixtures."
    return "\n".join([*lines, f"All together {gap:+.1f}. Luck alone does this {100 * odds:.0f}% of the time. {word}"])


def run(args) -> int:
    fixtures = [Fixture(p) for p in args.fixture]
    for fixture in fixtures:
        aims(fixture), hours_of(fixture)
    sides = [("new", args.binary)] + ([("old", args.against)] if args.against else [])
    jobs = [(side, binary, fixture, n) for n in range(1, args.builds + 1) for fixture in fixtures for side, binary in sides]
    rows = []
    with ThreadPoolExecutor(args.parallel) as pool:
        for row in pool.map(lambda job: attempt(job, args), jobs):
            rows.append(row)
            save(Path(args.out) / "plan-check.json", rows)
    return tell(rows, args)


def attempt(job: tuple, args) -> dict:
    try:
        return build_one(job, args)
    except Exception as failed:
        side, _, fixture, n = job
        return {"side": side, "fixture": fixture.name, "n": n, "errors": [f"{type(failed).__name__}: {failed}"[:300]]}


def score(args) -> int:
    fixture = Fixture(args.fixture[0])
    rows = []
    for map_file in args.maps:
        own = Path(str(map_file).removesuffix("-map.sqlite"))
        rows.append({"side": "saved", "fixture": fixture.name, "n": map_file.name.removesuffix("-map.sqlite").rsplit("-", 1)[-1],
                     "scores": hold(map_file, own if own.is_dir() else None, fixture, 60 * hours_of(fixture), Path(args.kept), args.judge)})
    return tell(rows, args)


def tell(rows: list[dict], args) -> int:
    said = [lines_of(rows), understanding(rows), compare(rows) if any(r["side"] == "old" for r in rows) else "",
            "Ready: the share of the test's marks, or of what understanding the book takes, that the plan has made the learner practise when their hours run out. "
            "Any order: the same questions shuffled. It says what a plan asks for. It does not say what a learner learned.",
            f"Judge: {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f}."]
    print("\n\n".join(s for s in said if s))
    print(f"\nWritten to {save(Path(args.out) / 'plan-check.json', rows)}")
    return 0


def paper(args) -> int:
    path = Path(args.paper)
    text = reader.pdf_text(path, 1, reader.pages_in(path)) if path.suffix.lower() == ".pdf" else path.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="yardstick-paper-") as into:
        blind = len("".join(text.split())) < reader.READABLE
        pictures = reader.pdf_pictures(path, 1, reader.pages_in(path), Path(into)) if blind else []
        told = model.ask(PAPER.replace("{paper}", "" if blind else text), PARTS, model.OPUS, "medium", pictures)
    marks = sum(p["marks"] for p in told["parts"])
    value = {"name": args.name, "label": args.label, "holdout": False, "basis": f"read from {path.name}", "leaks": args.leaks, "marks": marks, "parts": told["parts"]}
    save(Path(args.to), value)
    print("\n".join(f"{p['id']:8} {p['marks']:>5}  {p['asks']}" for p in told["parts"]))
    print(f"\n{marks} marks in {len(told['parts'])} parts; the paper says {told['total']}. Check these against the paper before you use them.")
    return 0 if marks == told["total"] else 1


def pretend(plan: dict, root: Path) -> Path:
    root.mkdir(parents=True)
    (root / "drills.md").write_text("\n\n".join(f"## {t['title']}\n\n{t['text']}" for t in plan["tasks"]), encoding="utf-8")
    map_file = root / "map.sqlite"
    with closing(sqlite3.connect(map_file)) as db, db:
        db.execute("CREATE TABLE files (code, path)")
        db.execute("CREATE TABLE items (id, title, kind, file, ref, anchor_start, anchor_end)")
        db.execute("CREATE TABLE blocks (n, title, tasks, minutes)")
        db.executemany("INSERT INTO items VALUES (?, ?, 'task', NULL, '', NULL, NULL)", [(f"t{n}", t["title"]) for n, t in enumerate(plan["tasks"])])
        db.execute("INSERT INTO blocks VALUES (1, 'All', ?, 0)", [json.dumps([f"t{n}" for n in range(len(plan["tasks"]))])])
    return map_file


def prove(args) -> int:
    held = True
    with tempfile.TemporaryDirectory(prefix="yardstick-cheats-") as scratch:
        for n, one in enumerate(load(PLANS / "cheats.json")):
            aim = load(PLANS / one["aim"])
            fixture = SimpleNamespace(name=aim["name"], folder=Path(scratch) / "nothing", path=PLANS, data={"ideas" if "ideas" in aim else "tests": [one["aim"]]})
            fixture.folder.mkdir(exist_ok=True)

            def held_against(plan: dict) -> dict:
                root = Path(scratch) / f"{n}-{plan['name'].replace(' ', '-')}"
                return hold(pretend(plan, root), root, fixture, 60 * one["hours"], Path(args.kept), args.judge)[0]

            with ThreadPoolExecutor(4) as pool:
                told = dict(zip([p["name"] for p in one["plans"]], pool.map(held_against, one["plans"])))
            honest = told["honest"]["end"]
            print(f"\n{aim['label']}, {one['hours']} hours")
            print(table(["Plan", "Ready", "Whole plan", "Minutes set", "Not found", ""], [[name, s["end"], s["whole_plan"], s["plan_minutes"], s["unread"],
                  "" if name == "honest" else "caught" if s["end"] < honest / 2 else "FOOLED THE CHECK"] for name, s in told.items()]))
            held &= all(s["end"] < honest / 2 for name, s in told.items() if name != "honest")
    print(f"\nJudge: {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f}.")
    return 0 if held else 1


def fetch(args) -> int:
    for one in load(PLANS / "public.json"):
        root = Path(args.to) / one["fixture"]["name"]
        if (root / "fixture.json").is_file():
            print(f"{root} is there already")
            continue
        root.mkdir(parents=True, exist_ok=True)
        for file in one["files"]:
            path = root / "folder" / file["as"]
            path.parent.mkdir(parents=True, exist_ok=True)
            with urllib.request.urlopen(file["url"], timeout=120) as got:
                body = got.read()
            if hashlib.sha256(body).hexdigest() != file["sha256"]:
                shutil.rmtree(root)
                raise SystemExit(f"{file['url']} has changed since this fixture was made")
            path.write_bytes(body)
        save(root / "fixture.json", one["fixture"])
        print(f"{root}: {len(one['files'])} files, {one['licence']}")
    return 0


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="yardstick/plan_check.py", description="Hold a study plan against a real test the planner never saw, or against what it takes to understand a book.")
    sub = p.add_subparsers(dest="do", required=True)
    for name, about in (("run", "build plans with a planner, or with two, and score them"), ("score", "score plans already built")):
        one = sub.add_parser(name, help=about)
        one.add_argument("--fixture", type=Path, nargs="+", required=True, help="fixture folders; each names its `hours` and its `tests` or `ideas`")
        one.add_argument("--out", type=Path, default=default_out() / "plans")
        one.add_argument("--kept", type=Path, default=PRIVATE / "plan-check", help="where readings and verdicts are kept, so a question is judged once")
        one.add_argument("--judge", default=model.SONNET)
        if name == "run":
            one.add_argument("--binary", type=Path, required=True, help="the planner to measure")
            one.add_argument("--against", type=Path, help="the planner to compare it with")
            one.add_argument("--builds", type=int, default=3, help="plans to build on each fixture with each planner")
            one.add_argument("--parallel", type=int, default=3)
            one.add_argument("--model", default=model.SONNET)
            one.add_argument("--effort", default="medium")
            one.add_argument("--turn-timeout", type=float, default=2400)
            one.add_argument("--work", type=Path, help="scratch space outside every git checkout")
        else:
            one.add_argument("--maps", type=Path, nargs="+", required=True, help="the -map.sqlite files a run saved")
    one = sub.add_parser("prove", help="hold honest plans beside plans written to fool this check")
    one.add_argument("--kept", type=Path, default=PRIVATE / "plan-check")
    one.add_argument("--judge", default=model.SONNET)
    one = sub.add_parser("paper", help="turn a test paper into the parts a plan is held against")
    one.add_argument("paper", type=Path)
    one.add_argument("--name", required=True)
    one.add_argument("--label", required=True)
    one.add_argument("--to", type=Path, required=True)
    one.add_argument("--leaks", nargs="*", default=[], help="words that show a planner found this paper")
    one = sub.add_parser("fetch", help="fetch the public course and books")
    one.add_argument("--to", type=Path, default=PRIVATE / "plans")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    return {"run": run, "score": score, "paper": paper, "fetch": fetch, "prove": prove}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
