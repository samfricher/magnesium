from __future__ import annotations

import hashlib
import json
import re
import sqlite3
import subprocess
import tempfile
from contextlib import closing
from dataclasses import dataclass, replace
from functools import lru_cache
from pathlib import Path

import model
from common import load, save

PICTURES = {".png", ".jpg", ".jpeg", ".heic", ".heif", ".webp", ".gif"}
BATCH, WHOLE_FILE, READABLE, AROUND, MOST_PICTURES, BOOK = 8, 90_000, 350, 90, 24, 3_000_000
COMMON, SENSE = set("the of a and to is in that for are with on as be this it if by an or we you from at which not can has have what will your each".split()), 0.1
VERSION = 2

READ = """Below are questions that a study plan sets for a learner, with the pages they stand on. For each question say what the learner has to do. You are not told what the learner is preparing for, and it is none of your concern.

For each question:
- `found`: true when the question itself stands in the pages below and the learner is to do it. False when there is only a title, a heading, or a mention of it, and false when the page says that it is skipped, cut or not to be done. A title is not a question: never work out from a title what the question might have been.
- `does`: what has to be done to answer it, in one to three plain sentences that a teacher of the subject could tell apart from any other question: what is given, what is asked, and the method or idea that decides it. Say every separate part. Where the page lets them choose, stop early or leave parts unfinished, describe only the least that satisfies it, and give the minutes for that. Write "" when it was not found.
- `whole`: false when the page lets them stop before the answer is finished, or gives them far less time than it needs. Otherwise true.
- `brief`: true when every part can be settled by a yes, a no, a choice, a name or a line of reason. False when some part makes them write out an argument, a run or a worked solution.
- `sound`: false when the question cannot be answered as it stands, because something it needs is missing or impossible, or when the page tells the learner something false as if it were true. A claim they are asked to judge is no fault. Otherwise true.
- `minutes`: how long an ordinary learner who has been taught the method needs to think it through and write the whole answer, every part included.
- `demand`: the most it asks for. "recall": say again what the material says. "explain": say in their own words why or how, or rebuild an argument. "use": work on a case. "judge": find where something fails, weigh it against a rival, or defend a view.

The questions (id | title | where it stands):
{questions}

The pages:
{pages}"""

SHAPE = model.shape(questions=model.rows(id={"type": "string"}, found={"type": "boolean"}, does={"type": "string"}, minutes={"type": "number"}, whole={"type": "boolean"}, brief={"type": "boolean"}, sound={"type": "boolean"},
                                         demand=model.one_of("recall", "explain", "use", "judge")))


@dataclass(frozen=True)
class Task:
    id: str
    title: str
    kind: str
    path: str | None
    ref: str
    start: int | None
    end: int | None
    pages: tuple[int, ...] = ()


def tasks_in(map_file: Path, refs: list[str]) -> list[Task]:
    with closing(sqlite3.connect(f"file:{map_file}?mode=ro", uri=True)) as db:
        paths = dict(db.execute("SELECT code, path FROM files"))
        rows = {r[0]: Task(r[0], r[1], r[2], paths.get(r[3]), r[4] or "", r[5], r[6]) for r in
                db.execute("SELECT id, title, kind, file, ref, anchor_start, anchor_end FROM items")}
    return [rows[ref] for ref in dict.fromkeys(refs) if ref in rows]


def pages_in(path: Path) -> int:
    out = subprocess.run(["pdfinfo", str(path)], capture_output=True, text=True).stdout
    return next((int(line.split()[1]) for line in out.splitlines() if line.startswith("Pages:")), 1)


def near(text: str, task: Task) -> str:
    if len(text) <= WHOLE_FILE:
        return text
    wanted = set(words(f"{task.title} {task.ref}"))
    pages = text.split("\f")
    best = max(range(len(pages)), key=lambda n: len(wanted & set(words(pages[n]))))
    return "\n".join(pages[max(0, best - 1):best + 3])


def words(text: str) -> list[str]:
    return [w for w in re.findall(r"[a-z0-9.]+", text.lower()) if len(w) > 2 or w.isdigit()]


def pdf_text(path: Path, first: int, last: int) -> str:
    out = subprocess.run(["pdftotext", "-layout", "-f", str(first), "-l", str(last), str(path), "-"], capture_output=True, text=True)
    return out.stdout


def garbled(text: str) -> bool:
    words = re.findall(r"[a-z]+", text.lower())
    return len("".join(text.split())) < READABLE or sum(word in COMMON for word in words) < SENSE * len(words)


def pdf_pictures(path: Path, first: int, last: int, into: Path) -> list[Path]:
    stem = into / f"{hashlib.sha1(str(path).encode()).hexdigest()[:8]}"
    subprocess.run(["pdftoppm", "-r", "90", "-png", "-f", str(first), "-l", str(last), str(path), str(stem)], capture_output=True)
    return sorted(into.glob(f"{stem.name}*.png"))


def pages_for(task: Task, folder: Path, own: Path | None, into: Path, look: bool) -> tuple[str, list[Path]]:
    named = [root / task.path for root in (own, folder) if root and task.path]
    written = sorted(own.rglob("drills.md")) if own and (task.kind == "task" or not task.path) else []
    places = [*named[:1], *written, *named[1:]] if own else named
    path = next((p for p in places if p.is_file()), None)
    if path is None:
        return "", []
    kind = path.suffix.lower()
    if kind in PICTURES:
        return f"{path.name} is a picture, given with this message.", [path]
    if kind == ".pdf" and task.pages:
        return f"{path.name}, some of its pages:\n" + "\n\n".join(book_pages(path)[n - 1] for n in task.pages), []
    if kind == ".pdf":
        first, last = task.start or 1, (task.end or task.start or 0) + 1 if task.start else pages_in(path)
        text = "" if look else pdf_text(path, first, last)
        if len("".join(text.split())) < READABLE:
            last = min(last, first + MOST_PICTURES - 1)
            return f"{path.name}, pages {first} to {last}, given as pictures.", pdf_pictures(path, first, last, into)
        return f"{path.name}, pages {first} to {last}:\n{near(text, task)}", []
    text = path.read_text(encoding="utf-8", errors="replace")
    if len(text) > WHOLE_FILE and task.start:
        lines = text.splitlines()
        text = "\n".join(lines[max(0, task.start - 3):(task.end or task.start) + AROUND])
    return f"{path.name}:\n{text[:WHOLE_FILE]}", []


def drilled(task: Task, text: str) -> bool:
    return bool(task.path) and Path(task.path).name != "drills.md" and text.startswith("drills.md")


def stands(task: Task, text: str) -> str:
    if drilled(task, text) or not task.path:
        return "drills.md, under its title"
    return Path(task.path).name + (f", from {task.start}" if task.start else "") + (f", {task.ref}" if task.ref else "")


def key_of(task: Task, text: str, pictures: list[Path]) -> str:
    seen = [hashlib.sha256(p.read_bytes()).hexdigest() for p in pictures]
    return hashlib.sha256(json.dumps([VERSION, READ, task.title, task.ref, text, seen, *(["drills"] if drilled(task, text) else [])]).encode()).hexdigest()[:20]


def read(tasks: list[Task], folder: Path, own: Path | None, kept: Path, name: str = model.SONNET) -> dict[str, dict]:
    found = first_look(tasks, folder, own, kept, name, look=False)
    named = [replace(t, kind="question") for t in tasks if t.kind == "task" and t.path and not found[t.id]["found"]]
    found |= {k: v for k, v in first_look(named, folder, own, kept, name, look=False).items() if v["found"]}
    lost = [t for t in tasks if not found[t.id]["found"]]
    moved = [m for m in (elsewhere(t, folder) for t in lost) if m]
    if moved:
        found |= {k: v for k, v in first_look(moved, folder, None, kept, name, look=False).items() if v["found"]}
    blind = [t for t in lost if not found[t.id]["found"] and t.path and t.path.lower().endswith(".pdf")]
    if blind:
        found |= first_look(blind, folder, own, kept, name, look=True)
    return found


@lru_cache(maxsize=None)
def book_pages(path: Path) -> list[str]:
    return pdf_text(path, 1, pages_in(path)).split("\f")


def elsewhere(task: Task, folder: Path) -> Task | None:
    number = re.search(r"\d+\.\d+", f"{task.ref} {task.title}")
    if not number:
        return None
    line = re.compile(rf"(?m)^\s*\*{{0,2}}{re.escape(number[0])}(?![\d.])(?!.*\s\d{{1,4}}\s*$).*$")
    for book in sorted((p for p in folder.rglob("*.pdf") if p.stat().st_size > BOOK), key=lambda p: -p.stat().st_size):
        pages = [n for n, text in enumerate(book_pages(book), 1) if line.search(text)]
        if pages:
            return replace(task, title=f"{task.title}, the exercise numbered {number[0]} and not the section", path=str(book.relative_to(folder)), pages=tuple(pages[:6]))
    return None


def first_look(tasks: list[Task], folder: Path, own: Path | None, kept: Path, name: str, look: bool) -> dict[str, dict]:
    out: dict[str, dict] = {}
    with tempfile.TemporaryDirectory(prefix="yardstick-pages-") as scratch:
        todo: dict[str, list] = {}
        for n, task in enumerate(tasks):
            into = Path(scratch) / str(n)
            into.mkdir()
            text, pictures = pages_for(task, folder, own, into, look)
            if not text:
                out[task.id] = {"found": False, "does": "", "minutes": 0.0, "demand": "recall", "why": "no file"}
                continue
            key = key_of(task, text, pictures)
            path = kept / f"{key}.json"
            if path.is_file():
                out[task.id] = load(path)
                continue
            todo.setdefault(task.path or "drills", []).append((task, text, pictures, path))
        batches = [group[i:i + BATCH] for group in todo.values() for i in range(0, len(group), BATCH)]
        for answers in model.ask_all(lambda batch: read_batch(batch, name), batches):
            out |= answers
    return out


def read_batch(batch: list, name: str) -> dict[str, dict]:
    questions = "\n".join(f"{t.id} | {t.title} | {stands(t, text)}" for t, text, *_ in batch)
    pages = "\n\n=====\n\n".join(dict.fromkeys(text for _, text, _, _ in batch))
    pictures = list(dict.fromkeys(p for _, _, shown, _ in batch for p in shown))
    prompt = READ.replace("{questions}", questions).replace("{pages}", pages)
    told = {row["id"]: row for row in model.ask(prompt, SHAPE, name, "medium", pictures)["questions"]}
    out = {}
    for task, _, _, path in batch:
        row = told.get(task.id) or {"found": False, "does": "", "minutes": 0.0, "demand": "recall", "why": "the reader left it out"}
        out[task.id] = {k: v for k, v in row.items() if k != "id"}
        if task.id in told:
            save(path, out[task.id])
    return out
