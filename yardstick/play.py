from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
import urllib.request
from datetime import datetime, timedelta
from pathlib import Path

import claude_code
import judge
import score_course
from adapter import outside_instructions, sign_in, sign_out
from common import load, save, table
from course_world import World, courses

APP = Path(__file__).resolve().parents[1] / "app"
LONG = 1500
AGENT = """#!/usr/bin/env -S python3 -I
import json, os, sys, time
at = time.localtime(time.time() + int(open({ahead!r}).read()) / 1000)
told = time.strftime("It is %A %-d %B %Y, %H:%M, in this lesson. Any other date or time you are given is wrong; use this one.", at)
args = sys.argv[1:]
if "--append-system-prompt" in args:
    n = args.index("--append-system-prompt") + 1
    args[n] = told + "\\n\\n" + args[n]
    for flag, value in (("--model", {model!r}), ("--effort", {effort!r})):
        if flag in args:
            del args[args.index(flag):args.index(flag) + 2]
        args += [flag, value]
if "--system-prompt" in args:
    n = args.index("--system-prompt") + 1
    args[n] = told + "\\n\\n" + args[n]
if "--agents" in args:
    n = args.index("--agents") + 1
    args[n] = json.dumps({{name: {{**agent, "prompt": told + "\\n\\n" + agent["prompt"]}} for name, agent in json.loads(args[n]).items()}})
os.execv({claude!r}, [{claude!r}, *args])
"""


class Play:
    def __init__(self, root: Path):
        self.root = Path(root).resolve()
        self.told = load(self.root / "play.json")
        self.course = courses(Path(self.told["courses"]))[self.told["course"]]
        self.world = World.again(self.course, self.root / "world", Path(self.told["binary"]))

    def ask(self, move: str, limit: float = LONG, **more) -> dict:
        port = load(self.root / "player.json")["port"]
        request = urllib.request.Request(f"http://127.0.0.1:{port}", data=json.dumps({"move": move, **more}).encode())
        with urllib.request.urlopen(request, timeout=limit) as response:
            return json.loads(response.read())

    def op(self, **op) -> dict:
        return self.ask("op", op=op)

    def must(self, answer: dict) -> dict:
        if not answer.get("ok"):
            raise SystemExit(f"the window said: {answer.get('error')}")
        return answer

    def since(self, count: int) -> str:
        said = []
        for entry in self.must(self.op(op="transcript"))["transcript"][count:]:
            if entry["kind"] == "reply":
                said.append(entry["text"] if entry.get("ok") else f"[the reply failed: {entry.get('error')}]")
            elif entry["kind"] == "marked":
                said.append(f"[marked: {json.dumps(entry['mark'], ensure_ascii=False)}]")
            elif entry["kind"] == "notice":
                said.append(f"[notice: {entry['text']}]")
        return "\n\n".join(said) or "[nothing new was said]"

    def count(self) -> int:
        return len(self.must(self.op(op="transcript"))["transcript"])

    def settle(self, minutes: float = 20):
        self.op(op="wait", ms=1500)
        self.must(self.op(op="wait_idle", timeout_ms=int(minutes * 60_000)))

    def clicked(self, target: str, by: str | None):
        count = self.count()
        self.must(self.op(op="click", target=target, **({"by": by} if by else {})))
        self.settle()
        return self.since(count)

    def say(self, words: str, on: str = "composer") -> str:
        count = self.count()
        self.must(self.op(op="focus", target=on, by="drive"))
        self.must(self.op(op="type", text=words, replace=True))
        self.must(self.op(op="key", key="Enter"))
        self.settle()
        return self.since(count)

    def look(self, path: Path | None) -> str:
        path = Path(path or self.root / f"look-{self.world.at:%d-%H%M%S}.png").resolve()
        self.must(self.ask("photo", path=str(path)))
        return f"{self.must(self.op(op='text')).get('text', '')}\n\n[picture: {path}]"

    def why(self) -> str:
        lesson = self.world.run("lesson").stdout.strip()
        plan = self.world.run("schedule", "--target", self.world.target)
        return f"{lesson}\n\n{(plan.stdout or plan.stderr).strip()}"

    def later(self, minutes: float) -> str:
        self.world.pass_minutes(minutes)
        self.must(self.ask("clock"))
        return f"It is now {self.world.at:%A %-d %B %Y, %H:%M}."

    def next_day(self, hour: str, days: int) -> str:
        clock = datetime.strptime(hour, "%H:%M")
        to = (self.world.at + timedelta(days=days)).replace(hour=clock.hour, minute=clock.minute, second=0, microsecond=0)
        if to <= self.world.at:
            raise SystemExit(f"{to:%A %H:%M} is not after {self.world.at:%A %H:%M}")
        self.must(self.ask("close"))
        self.world.set(to)
        self.must(self.ask("open"))
        left = datetime.fromisoformat(self.told["test_at"]) - to
        return f"It is now {to:%A %-d %B %Y, %H:%M}. The test is in {left.days} days and {left.seconds // 3600} hours."

    def rows(self) -> list[dict]:
        found: dict[int, dict] = {}
        for number, ref, helped, source, guess, at, item, mark in self.world.query(
                "SELECT a.answer_no, COALESCE(k.ref, a.ref), a.help, a.source, a.guess, a.at_ms, i.item, i.mark FROM answers a JOIN answer_items i USING(answer_no)"
                " LEFT JOIN tasks k USING(task_no) WHERE a.kind = 'practice' AND a.at_ms >= ? ORDER BY a.at_ms, a.answer_no", self.told["from_ms"]):
            row = found.setdefault(number, {"at": datetime.fromtimestamp(at / 1000).astimezone().isoformat(timespec="minutes"), "ref": ref or item, "marks": {},
                                            "clean": helped == "none" and source != "open" and not guess})
            if mark in ("right", "partly", "wrong", "blank"):
                row["marks"][item] = mark
        read = [{"ref": item, "read": True, "items": [item]} for item, in self.world.query(
            "SELECT DISTINCT x.item FROM touches x JOIN turns t USING(turn_no) WHERE x.how IN ('worked', 'read') AND t.at_ms >= ?", self.told["from_ms"])]
        return [r for r in found.values() if r["marks"]] + read

    def ran_on(self) -> dict[str, int]:
        found: dict[str, set] = {}
        for path in (self.world.home / ".claude/projects").rglob("*.jsonl"):
            for line in path.read_text(encoding="utf-8").splitlines():
                message = json.loads(line).get("message") or {}
                if message.get("role") == "assistant" and message.get("model"):
                    found.setdefault(message["model"], set()).add(message.get("id"))
        return {model: len(ids) for model, ids in found.items()}

    def score(self, holdouts: bool, model: str) -> str:
        rows, items = self.rows(), self.world.items()
        marker, out = None, []
        try:
            for exam in self.course.exams:
                if exam["holdout"] and not holdouts:
                    continue
                kept = self.course.path / "links"
                if not score_course.kept_link(items, exam, kept) and marker is None:
                    marker = judge.ClaudeCode(self.root / "judge", model, "medium")
                links = score_course.link(items, exam, kept, marker and marker.ask)
                out.append(score_course.reach(score_course.met({"log": rows}), exam, links))
        finally:
            if marker:
                marker.close()
        save(self.root / "score.json", {"answers": rows, "exams": out})
        heads = ("on_map", "practised", "same", "ready")
        shown = [[e["exam"], *[f"{e[h]:g}" for h in heads]] for e in out]
        return table(["real test", "on the plan %", "practised %", "same question %", "last answer right %"], shown) + f"\n\n{sum(bool(r.get('marks')) for r in rows)} answers since the start."


def start(args) -> str:
    root = args.play.resolve()
    if root.exists():
        raise SystemExit(f"{root} is already there; name a new folder")
    outside_instructions(root / "world")
    found = courses(args.courses)
    if args.course not in found:
        raise SystemExit(f"courses: {', '.join(found)}")
    course = found[args.course]
    at = datetime.fromisoformat(args.at).astimezone()
    test = (at + timedelta(days=args.days)).replace(hour=course.test_at.hour, minute=course.test_at.minute, second=0, microsecond=0)
    root.mkdir(parents=True)
    world = World(course, root / "world", args.binary, at, test, materials=True)
    sign_in(world.home)
    player = None
    try:
        player = opened(args, root, world, test)
        first = answered(root, player)
        if not first.get("ok"):
            raise SystemExit(f"the window opened but: {first.get('error')}")
    except BaseException:
        if player and player.poll() is None:
            player.terminate()
        sign_out(world.home)
        raise
    note = f" Left out, as gone or changed since the plan was made: {', '.join(world.left_out)}." if world.left_out else ""
    return f"Open on {at:%A %-d %B %Y, %H:%M}; {course.data.get('label', course.name)} is on {test:%A %-d %B, %H:%M}.{note}"


def opened(args, root: Path, world: World, test: datetime) -> subprocess.Popen:
    bin = root / "bin"
    bin.mkdir()
    (bin / "magnesium").symlink_to(args.binary.resolve())
    agent = root / "tutor"
    agent.write_text(AGENT.format(ahead=str(world.ahead), claude=claude_code.program(), model=args.model, effort=args.effort))
    agent.chmod(0o755)
    folder = os.path.realpath(world.folder)
    save(root / "app" / "state.json", {"recent": [folder], "folders": {}, "engine": "plugin", "permissions": "auto", "payment": "plan",
                                       "pick": {"model": args.model, "name": args.model, "effort": args.effort}})
    env = {k: v for k, v in world.env().items() if k not in ("MAGNESIUM_SESSION", "CLAUDE_CODE_SESSION_ID")}
    env |= {"PATH": f"{bin}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin", "MAGNESIUM_APP_HOME": str(root / "app"), "MAGNESIUM_APP_RUNTIME": str(args.binary.resolve()),
            "MAGNESIUM_APP_AGENT": str(agent), "MAGNESIUM_APP_FOLDER": folder}
    save(root / "window.json", {"ahead": str(world.ahead), "env": env})
    save(root / "play.json", {"courses": str(args.courses.resolve()), "course": args.course, "binary": str(args.binary.resolve()), "model": args.model,
                              "from_ms": world.now_ms, "test_at": test.isoformat()})
    with open(root / "player.log", "w") as log:
        return subprocess.Popen(["node", str(APP / "scripts/play.mjs"), str(args.host.resolve()), str(root)], cwd=APP, stdout=log, stderr=log, start_new_session=True,
                                env={**os.environ, "MAGNESIUM_HEADLESS_DIST": str(args.pages.resolve())})


def answered(root: Path, player: subprocess.Popen) -> dict:
    for _ in range(900):
        if (root / "player.json").exists():
            return load(root / "player.json")["first"]
        if player.poll() is not None:
            raise SystemExit(f"the window did not open:\n{(root / 'player.log').read_text()[-1500:]}")
        time.sleep(0.1)
    raise SystemExit("the window did not open within 90 seconds")


def options() -> argparse.Namespace:
    p = argparse.ArgumentParser(prog="yardstick/play.py", description="Study a real course in Magnesium's own window, with the real tutor, on any day.")
    moves = p.add_subparsers(dest="move", required=True)

    def move(name: str, words: str):
        added = moves.add_parser(name, help=words, description=words)
        added.add_argument("play", type=Path, help="the play's own folder")
        return added

    s = move("start", "Open a fresh copy of a course in a hidden window")
    s.add_argument("--courses", type=Path, required=True)
    s.add_argument("--course", required=True)
    s.add_argument("--at", default="2027-02-01T15:00", help="the day and time the learner sits down")
    s.add_argument("--days", type=int, default=7, help="days until the test")
    s.add_argument("--model", default="claude-opus-5-6")
    s.add_argument("--effort", default="medium")
    s.add_argument("--binary", type=Path, default=Path("target/release/magnesium"))
    s.add_argument("--host", type=Path, default=Path("app/target/debug/mg-headless"))
    s.add_argument("--pages", type=Path, default=Path("app/dist"))
    move("say", "Type words on the line, send them and print the reply").add_argument("words")
    move("answer", "Type an answer in the open task's own box, send it and print the reply").add_argument("words")
    c = move("click", "Click what is named, wait, and print anything said")
    c.add_argument("target")
    c.add_argument("--by", choices=["drive"])
    move("look", "Print the words on the screen and take a picture").add_argument("--to", type=Path)
    move("why", "Print the open task and why the next questions stand where they do")
    move("later", "Let minutes pass").add_argument("minutes", type=float)
    n = move("next-day", "Close the window and open it on a later day")
    n.add_argument("--at", default="15:00")
    n.add_argument("--days", type=int, default=1)
    move("do", "Send any move of the window's own test driver, as JSON").add_argument("op")
    g = move("score", "Compare what was practised so far with the real tests")
    g.add_argument("--holdouts", action="store_true")
    g.add_argument("--judge-model", default="claude-sonnet-5-6")
    move("stop", "Close the window; the folder stays")
    return p.parse_args()


def main():
    args = options()
    if args.move == "start":
        print(start(args))
        return
    play = Play(args.play)
    if args.move == "stop":
        play.ask("stop")
        sign_out(play.world.home)
        used = ", ".join(f"{model} ({calls} calls)" for model, calls in play.ran_on().items()) or "no model"
        print(f"Closed. The tutor ran on {used}. The record is in {play.world.folder}/.magnesium")
        return
    made = {"say": lambda: play.say(args.words), "answer": lambda: play.say(args.words, "answer"), "click": lambda: play.clicked(args.target, args.by), "look": lambda: play.look(args.to), "why": play.why,
            "later": lambda: play.later(args.minutes), "next-day": lambda: play.next_day(args.at, args.days),
            "do": lambda: json.dumps(play.op(**json.loads(args.op)), indent=1, ensure_ascii=False), "score": lambda: play.score(args.holdouts, args.judge_model)}
    print(made[args.move]())


if __name__ == "__main__":
    sys.exit(main())
