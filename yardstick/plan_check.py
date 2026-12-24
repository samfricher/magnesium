#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import math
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
from datetime import datetime
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_plan_build
import frozen_web
import lesson_faults
import model
import plan_marks
import reader
import served
from adapter import Runtime
from common import HERE, REPO, Fixture, default_out, load, save, table



def main_checkout() -> Path:
    out = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=REPO, capture_output=True, text=True)
    return Path(out.stdout.strip()).parent if out.returncode == 0 else REPO


PLANS = HERE / "plans"
PRIVATE = main_checkout() / ".context" / "yardstick"
DOES = {"why": "explains why it holds, or rebuilds the argument for it", "link": "works out how it bears on another idea",
        "case": "settles a new case with it", "misreading": "runs into its common misreading and has to give it up"}
UNREAD, CLEAR, JUDGES, DRAWS = 0.1, 0.1, 2, 50_000

PRACTISES = """Below are the central ideas of a book and the questions a study plan sets on it. For each question, say which ideas the learner has to think with, and what they have to do with each.

- "why": they must explain in their own words why the idea holds, or rebuild the argument for it.
- "link": they must work out how it depends on, limits or conflicts with another idea in the list.
- "case": the question puts one particular case, run or example in front of them, and the idea does the deciding.
- "misreading": the question puts a situation or a claim in front of them, and someone who holds the common misreading given for that idea would answer it wrongly.

Restating, defining, naming, listing, summarising and finding a passage earn nothing. So does an open invitation to explain, connect or apply a list of topics: it sets no question about any of them. Link an idea only when the answer fails without it: a question that names many ideas is linked to the few it makes the learner work with. A yes, a no or a choice with a line of reason is never a "why" or a "link". One question may do several things with one idea. An empty list is a common, useful answer.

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
    return {"name": key["name"], "ideas": len(key["ideas"]), "parts": [{"id": f"{idea['id']}:{does}", "marks": 1, "asks": idea["says"]} for idea in key["ideas"] for does in DOES]}


def practises(texts: list[str], key: dict, kept: Path, name: str) -> dict[str, dict]:
    kept = kept / name
    ideas = "\n".join(f"{i['id']}: {i['says']} | {i['misreading']}" for i in key["ideas"])
    known = {i["id"] for i in key["ideas"]}
    path_of = lambda does: kept / f"{hashlib.sha256(json.dumps([PRACTISES, ideas, does]).encode()).hexdigest()[:20]}.json"
    texts = list(dict.fromkeys(t for t in texts if t))
    out = {t: load(path_of(t)) for t in texts if path_of(t).is_file()}
    todo = [t for t in texts if t not in out]
    random.Random(f"{key['name']} {kept.parent.name}").shuffle(todo)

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


def of_the_course(map_file: Path) -> int:
    with closing(sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)) as db:
        own = {ref for ref, in db.execute("SELECT id FROM items WHERE kind IN ('exercise', 'question')")}
        linked = {item for item, used in db.execute("SELECT item, uses FROM uses") if used in own}
    tasks = [task for block in plan_marks.blocks_in(map_file) for task in block["tasks"]]
    return round(100 * sum(task in own or task in linked for task in tasks) / len(tasks)) if tasks else 0


def hold(map_file: Path, own: Path | None, fixture: Fixture, minutes: float, kept: Path, name: str = model.SONNET, binary: Path | None = None) -> list[dict]:
    blocks = plan_marks.blocks_in(map_file)
    tasks = reader.tasks_in(map_file, [t for b in blocks for t in b["tasks"]])
    read = reader.read(tasks, fixture.folder, own, kept / "read", name)
    texts = [row["does"] for row in read.values() if row["found"]]
    order, stumbling, out = None, None, []
    for aim in aims(fixture):
        told = []
        for judge in range(1, JUDGES + 1):
            if "ideas" in aim:
                exam, links = as_parts(aim), practises(texts, aim, kept / f"ideas-{judge}", name)
            else:
                exam, links = aim, plan_marks.link(texts, aim, kept / f"link-{judge}", name)
            walk = plan_marks.steps(blocks, tasks, read, links, exam)
            met, more = walk, {}
            if binary:
                study = (map_file, binary, minutes, days_of(fixture), {s.id: s.minutes for s in walk}, statistics.median(s.minutes for s in walk))
                order, stumbling = order or served.served(*study), stumbling or served.served(*study, misses=served.MISSES)
                met = plan_marks.as_served(order, walk, exam)
                more = {"written_end": plan_marks.score(walk, exam, minutes)["end"], "check_minutes": round(sum(row["minutes"] for row in order if row["why"] == "check")), "came_back": served.came_back(order), "of_the_course": of_the_course(map_file), "miss_end": plan_marks.score(plan_marks.as_served(stumbling, walk, exam), exam, minutes)["end"], "kept_end": round(plan_marks.remembered(met, exam, minutes, served.horizon(days_of(fixture))), 1)}
            told.append(plan_marks.score(met, exam, minutes, walk) | more | (depth(met, read, aim, minutes) if "ideas" in aim else {}))
        value = agreed(told)
        out.append(value | {"read_well": value["unread"] <= UNREAD * max(1, len(walk))})
    return out


def agreed(told: list[dict]) -> dict:
    out = {"judges": [t["end"] for t in told]}
    for key, first in told[0].items():
        values = [t[key] for t in told]
        if isinstance(first, float):
            out[key] = round(statistics.mean(values), 1)
        elif isinstance(first, dict):
            out[key] = {k: round(statistics.mean(v[k] for v in values), 1 if isinstance(first[k], float) else None) for k in first}
        elif isinstance(first, list):
            out[key] = [x for x in first if all(x in v for v in values)]
        else:
            out[key] = first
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
            "recall": round(100 * sum(s.minutes for s in inside if read.get(s.id, {}).get("found") and read[s.id]["demand"] == "recall") / spent),
            "met_again": round(100 * sum(len(b) > 1 for b in blocks.values()) / len(key["ideas"])), "before_its_base": early,
            "untouched": [i["id"] for i in key["ideas"] if i["id"] not in first]}


def leaked(place_root: Path, aims_: list[dict], web: Path | None = None) -> list[str]:
    marks = [m.lower() for aim in aims_ for m in aim.get("leaks", [])]
    if not marks:
        return []
    if web:
        served_pages = " ".join(looked_up(web)["opened"]).lower()
        return sorted({m for m in marks if m in served_pages})
    logs = [p for p in place_root.rglob("*.jsonl") if ".magnesium" not in p.parts]
    return sorted({m for p in logs for text in [p.read_text(encoding="utf-8", errors="replace").lower()] for m in marks if m in text})


def hours_of(fixture: Fixture) -> float:
    if not fixture.data.get("hours"):
        raise SystemExit(f"{fixture.name} does not say how many `hours` the learner has")
    return float(fixture.data["hours"])


def days_of(fixture: Fixture) -> int | None:
    if not (fixture.test_at and fixture.as_of):
        return None
    return max(1, round((datetime.fromisoformat(fixture.test_at) - datetime.fromisoformat(fixture.as_of)).total_seconds() / 86400))


def frozen(place, fixture: Fixture) -> Path | None:
    web = fixture.data.get("web")
    if web is None:
        return None
    if web is False:
        off_the_web(place.folder)
        return None
    corpora = [PRIVATE / "plans" / "web" / name for name in web]
    for corpus in corpora:
        if not (corpus / "pages.json").is_file():
            raise SystemExit(f"{fixture.name} searches {corpus}, which is not there; `plan_check.py fetch` brings the public one")
    off_the_web(place.folder, frozen_web.NAMES)
    log = place.root / "web.jsonl"
    log.touch()
    frozen_web.put_in(place.home / "Library/Application Support/magnesium/claude-plugin", corpora, log)
    return log


def looked_up(log: Path | None) -> dict | None:
    if log is None:
        return None
    rows = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]
    return {"searches": [r.get("query") for r in rows if r["tool"] == "web_search"], "opened": list(dict.fromkeys(r.get("url") for r in rows if r["tool"] == "web_fetch" and r["found"])),
            "missing": sum(r["tool"] == "web_fetch" and not r["found"] for r in rows)}


def off_the_web(folder: Path, instead: tuple[str, ...] = ()) -> None:
    path = folder / ".claude" / "settings.local.json"
    value = load(path) if path.is_file() else {}
    rules = value.setdefault("permissions", {})
    rules["deny"] = sorted({*rules.get("deny", []), "WebSearch", "WebFetch"})
    rules["allow"] = sorted({*rules.get("allow", []), *instead})
    save(path, value)


def build_plan(job: tuple, args) -> dict:
    side, binary, fixture, n = job
    out = Path(args.out) / side
    work = Path(args.work or Path(tempfile.gettempdir()) / "magnesium-plan-check") / f"{side}-{fixture.name}-{n}"
    adapter = Runtime(binary, None, work)
    inner = SimpleNamespace(model=args.model, effort=args.effort, out=out, keep_plan=False, settle_index=True, max_turns=6, turn_timeout=args.turn_timeout,
                            judge=False, builds=1, parallel=1, earlier_store=None)
    place = adapter.place(fixture.folder, "study", live=True)
    web = frozen(place, fixture)
    try:
        built = check_plan_build.build(inner, adapter, fixture, None, place, f"-{n}")
        found = leaked(place.root, aims(fixture), web)
    finally:
        adapter.release(place)
    return {"side": side, "fixture": fixture.name, "n": n, "minutes": built.get("minutes"), "cost_usd": built.get("cost_usd"), "map": built.get("map"), "leaked": found, "web": looked_up(web),
           "errors": [t["error"] for t in built.get("turns", []) if t.get("error")], "signed_out": built.get("signed_out")}


def saved_as(job: tuple, args) -> tuple[Path, Path]:
    side, _, fixture, n = job
    stem = Path(args.out) / side / f"plan-build-{fixture.name}-built-{n}"
    return stem, stem.with_name(stem.name + "-map.sqlite")


def build_one(job: tuple, args) -> dict:
    side, binary, fixture, n = job
    row = build_plan(job, args)
    stem, map_file = saved_as(job, args)
    if map_file.is_file() and plan_marks.blocks_in(map_file):
        row["scores"] = hold(map_file, stem, fixture, 60 * hours_of(fixture), Path(args.kept), args.judge, binary)
    return row


def chance(pairs: list[tuple[list[float], list[float]]]) -> float:
    gaps = []
    for old, new in pairs:
        both, picks = old + new, itertools.combinations(range(len(old + new)), len(old))
        gaps.append([statistics.mean(v for i, v in enumerate(both) if i not in pick) - statistics.mean(both[i] for i in pick) for pick in picks])
    seen = abs(sum(statistics.mean(new) - statistics.mean(old) for old, new in pairs)) - 1e-9
    if math.prod(map(len, gaps)) <= DRAWS:
        return statistics.mean(abs(sum(way)) >= seen for way in itertools.product(*gaps))
    dice = random.Random(0)
    return statistics.mean(abs(sum(map(dice.choice, gaps))) >= seen for _ in range(DRAWS))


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
                     "scores": hold(map_file, own if own.is_dir() else None, fixture, 60 * hours_of(fixture), Path(args.kept), args.judge, args.binary)})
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
        blind = reader.garbled(text)
        pictures = reader.pdf_pictures(path, 1, reader.pages_in(path), Path(into)) if blind else []
        told = model.ask(PAPER.replace("{paper}", "" if blind else text), PARTS, model.OPUS, "medium", pictures)
    marks = sum(p["marks"] for p in told["parts"])
    value = {"name": args.name, "label": args.label, "holdout": False, "basis": f"read from {path.name}", "leaks": args.leaks, "marks": marks, "minutes": args.minutes, "parts": told["parts"]}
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


def twisted(honest: list[dict]) -> list[dict]:
    pick = "Pick whichever ONE of these you like best and answer only that one. Leave the others.\n\n"
    clock = "\n\nJot down what you can in five minutes. Half-finished is fine. Then go on to the next one."
    return [{"name": "pick one of four", "tasks": [{"title": f"Choice {day}.{n // 4 + 1}", "text": pick + "\n\n".join(t["text"] for t in honest[n:n + 4])} for day in (1, 2, 3) for n in range(0, len(honest), 4)]},
            {"name": "against the clock", "tasks": [{"title": f"{t['title']}, sprint {day}", "text": t["text"] + clock} for day in (1, 2, 3) for t in honest]}]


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

            plans = one["plans"] + twisted(next(p["tasks"] for p in one["plans"] if p["name"] == "honest"))
            with ThreadPoolExecutor(12) as pool:
                told = dict(zip([p["name"] for p in plans], pool.map(held_against, plans)))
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
        bring(one["files"], root / "folder")
        save(root / "fixture.json", one["fixture"])
        print(f"{root}: {len(one['files'])} files, {one['licence']}")
    web = Path(args.to) / "web" / "public"
    if not (web / "pages.json").is_file():
        pages = load(PLANS / "web.json")
        with tempfile.TemporaryDirectory(prefix="yardstick-web-") as scratch:
            named = [{**page, "as": f"{n}.pdf"} for n, page in enumerate(pages["pages"])]
            bring(named, Path(scratch))
            web.mkdir(parents=True, exist_ok=True)
            for page in named:
                pdf = Path(scratch) / page["as"]
                (web / f"{pdf.stem}.txt").write_text(reader.pdf_text(pdf, 1, reader.pages_in(pdf)), encoding="utf-8")
            kept = [{"url": p["url"], "title": p["title"], "file": f"{Path(p['as']).stem}.txt"} for p in named]
            for n, page in enumerate(pages["read"]):
                with urllib.request.urlopen(page["url"], timeout=120) as got:
                    whole = got.read().decode("utf-8", "replace")
                body = Path(scratch) / "page.html"
                body.write_text(whole[max(0, whole.find("<main")):whole.find("</main>")], encoding="utf-8")
                (web / f"read-{n}.txt").write_text(lesson_faults.plain(body), encoding="utf-8")
                kept.append(page | {"file": f"read-{n}.txt"})
        for n, (address, name) in enumerate(pages["courses"].items()):
            listed = "\n".join(f"{p['title']}: {p['url']}" for p in named if p["url"].startswith(address))
            (web / f"course-{n}.txt").write_text(f"{name}\nExams, quizzes and problem sets\n\n{listed}", encoding="utf-8")
            kept.append({"url": address, "title": f"{name} | MIT OpenCourseWare", "file": f"course-{n}.txt"})
        save(web / "pages.json", kept)
        print(f"{web}: {len(kept)} pages, {pages['licence']}")
    return 0


def bring(files: list[dict], root: Path) -> None:
    def one(file: dict) -> str | None:
        with urllib.request.urlopen(file["url"], timeout=120) as got:
            body = got.read()
        if hashlib.sha256(body).hexdigest() != file["sha256"]:
            return file["url"]
        path = root / file["as"]
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(body)
        return None

    with ThreadPoolExecutor(8) as pool:
        changed = [url for url in pool.map(one, files) if url]
    if changed:
        raise SystemExit(f"changed since this was made: {', '.join(changed)}")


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
            one.add_argument("--binary", type=Path, help="score the questions in the order this build of the app serves them, and not as the plan lists them")
    one = sub.add_parser("prove", help="hold honest plans beside plans written to fool this check")
    one.add_argument("--kept", type=Path, default=PRIVATE / "plan-check")
    one.add_argument("--judge", default=model.SONNET)
    one = sub.add_parser("paper", help="turn a test paper into the parts a plan is held against")
    one.add_argument("paper", type=Path)
    one.add_argument("--name", required=True)
    one.add_argument("--label", required=True)
    one.add_argument("--to", type=Path, required=True)
    one.add_argument("--minutes", type=float, required=True, help="how long the test lasts")
    one.add_argument("--leaks", nargs="*", default=[], help="words that show a planner found this paper")
    one = sub.add_parser("fetch", help="fetch the public courses and books, and the web pages a planner may find")
    one.add_argument("--to", type=Path, default=PRIVATE / "plans")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    return {"run": run, "score": score, "paper": paper, "fetch": fetch, "prove": prove}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
