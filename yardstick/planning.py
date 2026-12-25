#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
import shutil
import statistics
import sys
import tempfile
import time
import urllib.request
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import frozen_web
import model
import reader
import served
from common import HERE, PRIVATE, copied, json_lines, load, opened, save
from course_world import PLUGIN, Folder, blocks_in

PLANS = HERE / "plans"
LESSON, QUICKEST = 1.4, 3.0
TURN, INDEX = 2400, 900
FOLLOW_UPS = ("Use your defaults for anything I have not answered, and write the plan now.", "Please write the plan file now. I will answer anything else later.",
              "Go ahead and finish the plan with what you have.", "Go on.", "Go on.")

PAPER = """Below is a test paper, perhaps with its solutions. Write down every part that carries its own marks.

- `id`: the question and part, short, such as "2b".
- `marks`: the marks printed for that part. When only the whole question has marks, give the question as one part, unless it is a list of separate statements or short questions: then give each its own part and an equal share.
- `asks`: what a student has to do, in one or two plain sentences that a teacher could tell apart from any other question: what is given, what is asked, and the method or idea that decides it. Leave out numbers that do not matter.

Leave out bonus parts that are optional. The marks must add up to the paper's total.

{paper}"""
PARTS = model.shape(total={"type": "number"}, parts=model.rows(id={"type": "string"}, marks={"type": "number"}, asks={"type": "string"}))


class Fixture:
    def __init__(self, path: Path):
        self.path = Path(path).resolve()
        self.data = load(self.path / "fixture.json")
        if self.data.get("hidden"):
            raise SystemExit(f"{self.data['name']} is kept hidden to see whether a gain holds on a course nobody worked on, and a report would show its test. Choose another.")
        test = self.data.get("test") or {}
        self.name, self.hours, self.target, self.goal = self.data["name"], self.data.get("hours"), self.data.get("target"), self.data.get("goal")
        self.folder, self.as_of, self.test_at = self.path / self.data["folder"], self.data.get("as_of"), test.get("at")
        self.about = test.get("label") or self.goal or self.name
        if not self.hours or not self.data.get("plan_request"):
            raise SystemExit(f"{self.name} needs `hours`, how long the learner has, and `plan_request`, what they ask for")
        self.aims = [load(self.aim(name)) for name in self.data.get("tests", []) + self.data.get("ideas", [])]
        if not self.aims:
            raise SystemExit(f"{self.name} names no `tests` and no `ideas`, so there is nothing to hold a plan against")

    def aim(self, name: str) -> Path:
        path = next((p for p in (self.path / name, PLANS / name, PRIVATE / "courses/exams" / name) if p.is_file()), None)
        if path is None:
            raise SystemExit(f"{self.name} names {name}, which is not beside it, in {PLANS} or in {PRIVATE / 'courses/exams'}")
        return path

    @property
    def days(self) -> int | None:
        if not (self.test_at and self.as_of):
            return None
        return max(1, round((datetime.fromisoformat(self.test_at) - datetime.fromisoformat(self.as_of)).total_seconds() / 86400))


def of_the_course(map_file: Path) -> int:
    with opened(map_file) as db:
        own = {ref for ref, in db.execute("SELECT id FROM items WHERE kind IN ('exercise', 'question')")}
        linked = {item for item, used in db.execute("SELECT item, uses FROM uses") if used in own}
    tasks = [task for block in blocks_in(map_file) for task in block["tasks"]]
    return round(100 * sum(task in own or task in linked for task in tasks) / len(tasks)) if tasks else 0


def minutes_of(tasks: list[reader.Task], read: dict[str, dict]) -> dict[str, float]:
    usual = statistics.median([r["minutes"] for r in read.values() if r["found"]] or [15])
    return {task.id: max(QUICKEST, LESSON * (read[task.id]["minutes"] if read[task.id]["found"] else usual)) for task in tasks}


def counts_of(map_file: Path, own: Path, fixture: Fixture, binary: Path | None) -> dict:
    blocks = blocks_in(map_file)
    refs = list(dict.fromkeys(task for block in blocks for task in block["tasks"]))
    tasks = reader.tasks_in(map_file, refs)
    kinds = Counter(task.kind for task in tasks)
    takes = minutes_of(tasks, reader.read(tasks, fixture.folder, own, PRIVATE / "plan-check/read"))
    guessed = {"hours by the plan's own count": round(sum(b["minutes"] or 0 for b in blocks) / 60, 1), "hours by a reader's guess": round(sum(takes.values()) / 60, 1),
               "hours the learner has": float(fixture.hours)}
    if binary and takes:
        for label, misses in (("tasks reached by a learner who is always right", 0.0), ("tasks reached by a learner who misses a third", served.MISSES)):
            guessed[label] = len(served.reached(map_file, binary, 60 * fixture.hours, fixture.days, takes, sorted(takes.values())[len(takes) // 2], misses))
    return {"facts": {"tasks": len(refs), "exercises from the course": kinds["exercise"], "questions from past tests": kinds["question"],
                      "percent that are the course's own or linked to one": of_the_course(map_file)}, "estimates": guessed}


def leaked(place: Folder, fixture: Fixture, web: Path | None) -> list[str]:
    marks = {m.lower() for aim in fixture.aims for m in aim.get("leaks", [])}
    if web:
        texts = [str(r.get("url")).lower() for r in json_lines(web) if r["tool"] == "web_fetch" and r["found"]]
    else:
        texts = [p.read_text(encoding="utf-8", errors="replace").lower() for p in place.root.rglob("*.jsonl") if ".magnesium" not in p.parts]
    return sorted(m for m in marks if any(m in text for text in texts))


def frozen(place: Folder, fixture: Fixture) -> Path | None:
    names = fixture.data.get("web")
    if names is None:
        return None
    corpora = [PRIVATE / "plans/web" / name for name in names or []]
    missing = [str(corpus) for corpus in corpora if not (corpus / "pages.json").is_file()]
    if missing:
        raise SystemExit(f"{fixture.name} searches {', '.join(missing)}, which is not there")
    path = place.folder / ".claude/settings.local.json"
    value = load(path) if path.is_file() else {}
    rules = value.setdefault("permissions", {})
    rules["deny"] = sorted({*rules.get("deny", []), "WebSearch", "WebFetch"})
    rules["allow"] = sorted({*rules.get("allow", []), *(frozen_web.NAMES if corpora else ())})
    save(path, value)
    if not corpora:
        return None
    log = place.root / "web.jsonl"
    log.touch()
    frozen_web.put_in(place.home / PLUGIN, corpora, log)
    return log


def saved_as(out: Path, side: str, fixture: Fixture, n: int) -> tuple[Path, Path]:
    stem = Path(out) / side / f"plan-build-{fixture.name}-built-{n}"
    return stem, stem.with_name(stem.name + "-map.sqlite")


def map_of(place: Folder) -> list[dict]:
    path = place.store / "map.sqlite"
    return blocks_in(path) if path.is_file() else []


def indexed(place: Folder):
    ends = time.monotonic() + INDEX
    while place.read("_internal", "index")["outcome"] != "settled" and time.monotonic() < ends:
        time.sleep(1)


def build(out: Path, side: str, binary: Path, fixture: Fixture, n: int, name: str, effort: str) -> dict:
    stem, map_file = saved_as(out, side, fixture, n)
    place = Folder(Path(tempfile.gettempdir()) / "magnesium-plans" / f"{side}-{fixture.name}-{n}", binary)
    place.make(fixture.folder)
    place.read("init", "--json")
    if fixture.target:
        shutil.rmtree(place.folder / fixture.target, ignore_errors=True)
    before = {plan: plan.read_bytes() for plan in place.folder.glob("Study/*/plan.md")}
    web, errors, began = frozen(place, fixture), [], time.monotonic()
    indexed(place)
    place.sign_in()
    try:
        talk = place.talk(name, effort)
        try:
            for words in (f"/magnesium:{'papers' if fixture.test_at else 'learn'} {fixture.data['plan_request']}", *FOLLOW_UPS):
                errors = [reply.error for reply in (talk.say(words, TURN), talk.wait_background(TURN)) if reply.error]
                built = [plan for plan in place.folder.glob("Study/*/plan.md") if before.get(plan) != plan.read_bytes()]
                if errors or built and map_of(place):
                    break
        finally:
            talk.close()
    finally:
        place.sign_out()
    if not built or not map_of(place):
        raise RuntimeError("; ".join(errors) or "no plan was written")
    shutil.rmtree(stem, ignore_errors=True)
    for plan in built:
        shutil.copytree(plan.parent, stem / plan.parent.relative_to(place.folder))
    copied(place.store / "map.sqlite", map_file)
    return {"side": side, "fixture": fixture.name, "n": n, "minutes": round((time.monotonic() - began) / 60, 1), "cost_usd": round(talk.spent, 3), "leaked": leaked(place, fixture, web), "errors": errors}


def paper(args) -> int:
    path = Path(args.paper)
    text = reader.pdf_text(path, 1, reader.pages_in(path)) if path.suffix.lower() == ".pdf" else path.read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="yardstick-paper-") as into:
        blind = path.suffix.lower() == ".pdf" and reader.garbled(text)
        pictures = reader.pdf_pictures(path, 1, reader.pages_in(path), Path(into)) if blind else []
        told = model.ask(PAPER.replace("{paper}", "" if blind else text), PARTS, model.OPUS, "medium", pictures)
    marks = sum(p["marks"] for p in told["parts"])
    value = {"name": args.name, "label": args.label, "holdout": args.holdout, "basis": f"read from {path.name}", "leaks": args.leaks, "marks": marks, "minutes": args.minutes, "parts": told["parts"]}
    save(Path(args.to), value)
    print("\n".join(f"{p['id']:8} {p['marks']:>5}  {p['asks']}" for p in told["parts"]))
    print(f"\n{marks} marks in {len(told['parts'])} parts; the paper says {told['total']}. Check these against the paper before you use them.")
    return 0 if abs(marks - told["total"]) <= 0.01 * len(told["parts"]) else 1


def fetch(args) -> int:
    failed = []
    for one in load(PLANS / "public.json"):
        root = Path(args.to) / one["fixture"]["name"]
        if (root / "fixture.json").is_file():
            print(f"{root} is there already")
            continue
        try:
            bring(one["files"], root / "folder")
        except (Exception, SystemExit) as why:
            failed.append(f"{root.name}: {why}")
            continue
        save(root / "fixture.json", one["fixture"])
        print(f"{root}: {len(one['files'])} files, {one['licence']}")
    if failed:
        print("\nNot fetched. Run this again to try only these:\n" + "\n".join(failed))
    return 1 if failed else 0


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


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="yardstick/planning.py", description="Make the fixtures that compare.py builds study plans for.")
    sub = p.add_subparsers(dest="do", required=True)
    one = sub.add_parser("paper", help="turn a test paper into the parts a plan is read beside")
    one.add_argument("paper", type=Path)
    one.add_argument("--name", required=True)
    one.add_argument("--label", required=True)
    one.add_argument("--to", type=Path, required=True)
    one.add_argument("--minutes", type=float, required=True, help="how long the test lasts")
    one.add_argument("--leaks", nargs="*", default=[], help="words that show a planner found this paper")
    one.add_argument("--holdout", action="store_true", help="mark the paper as hidden, for a course that nobody may work on")
    one = sub.add_parser("fetch", help="fetch the public courses and books")
    one.add_argument("--to", type=Path, default=PRIVATE / "plans")
    args = p.parse_args(argv)
    return {"paper": paper, "fetch": fetch}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
