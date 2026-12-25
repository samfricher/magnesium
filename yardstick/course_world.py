from __future__ import annotations

import hashlib
import json
import os
import pwd
import shutil
import subprocess
import time
import uuid
from datetime import datetime, timedelta
from pathlib import Path

import earlier
import model
from common import load, now_local, opened

LEAVES = {"form", "idea", "foundation", "bridge"}
START, AT_ONCE = datetime.fromisoformat("2027-02-01T09:00:00-05:00").astimezone(), 6
HOOKS = {"user-prompt-submit": "UserPromptSubmit", "session-start": "SessionStart", "stop": "Stop"}
PLUGIN = "Library/Application Support/magnesium/claude-plugin"
TURN_TOOL = "mcp__plugin_magnesium_magnesium__turn"
WINDOW_TOOLS = "Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash"
LESSON_TOOLS = f"{WINDOW_TOOLS},Agent"
DRAWS = (
    "This lesson is shown in Magnesium's study window, which draws your replies as Markdown and draws "
    "mathematics with KaTeX. Write every formula in TeX, even a short one inside a sentence: inline as "
    "`$\\frac{1}{1+e^{-s}}$` (no space after the opening dollar), display as `$$...$$` on its own lines. "
    "Maths written as plain text, such as 1/(1 + e^(−s)), is shown as typed, never as a formula. "
    "A diagram is a fenced `mermaid` block."
)


def outside_instructions(root: Path):
    for folder in Path(root).resolve().parents:
        for name in ("CLAUDE.md", "AGENTS.md", "CLAUDE.local.md"):
            if (folder / name).exists():
                raise SystemExit(f"{folder / name} would load into every lesson played under {root}. Play outside any folder with agent instructions.")


def blocks_in(map_file: Path) -> list[dict]:
    with opened(map_file) as db:
        rows = db.execute("SELECT n, title, tasks, minutes FROM blocks ORDER BY n").fetchall()
    return [{"n": n, "title": title, "minutes": minutes, "tasks": [t["id"] if isinstance(t, dict) else t for t in json.loads(tasks or "[]")]} for n, title, tasks, minutes in rows]


def items_in(map_file: Path) -> dict[str, dict]:
    with opened(map_file) as db:
        found = {i: {"id": i, "kind": k, "title": t, "parent": p, "uses": []} for i, k, t, p in db.execute("SELECT id, kind, title, parent FROM items")}
        for item, used in db.execute("SELECT item, uses FROM uses ORDER BY rowid"):
            found[item]["uses"].append(used)
    return found


def asks_of(items: dict[str, dict], ref: str, carries: list[str] = ()) -> list[str]:
    used = [u for u in (items.get(ref) or {"uses": []})["uses"] if u in items]
    asked = [u for u in used if items[u]["kind"] in LEAVES] or used or [ref]
    return list(dict.fromkeys([*carries, *asked]))[:max(AT_ONCE, len(carries))]


class Folder:
    def __init__(self, root: Path, binary: Path):
        self.root, self.binary = Path(root).resolve(), Path(binary).resolve()
        self.folder, self.home, self.ahead = self.root / "folder", self.root / "home", self.root / "ahead"
        self.store = self.folder / ".magnesium"
        self.conversation, self.calls, self.window = "start", 0, False

    def make(self, source: Path | None = None):
        shutil.rmtree(self.root, ignore_errors=True)
        if source:
            shutil.copytree(source, self.folder, ignore=shutil.ignore_patterns(".magnesium", ".DS_Store"))
        self.folder.mkdir(parents=True, exist_ok=True)
        (self.root / "bin").mkdir()
        (self.root / "bin/magnesium").symlink_to(self.binary)
        self.home.mkdir()

    def env(self) -> dict:
        me = pwd.getpwuid(os.getuid()).pw_name
        env = {"HOME": str(self.home), "USER": me, "LOGNAME": me, "LANG": os.environ.get("LANG", "en_CA.UTF-8"), "TMPDIR": str(self.root), "PATH": f"{self.root / 'bin'}:/usr/bin:/bin"}
        return env | ({"MAGNESIUM_TEST_AHEAD": str(self.ahead)} if self.ahead.is_file() else {}) | ({"MAGNESIUM_SURFACE": "window"} if self.window else {})

    def run(self, *args: str, feed: dict | None = None) -> subprocess.CompletedProcess:
        self.calls += 1
        env = self.env() | {"CLAUDE_CODE_SESSION_ID": self.conversation}
        return subprocess.run([str(self.binary), *args], cwd=self.folder, env=env, input=feed and json.dumps(feed), capture_output=True, text=True)

    def read(self, *args: str, feed: dict | None = None) -> dict:
        out = self.run(*args, feed=feed)
        if out.returncode:
            raise RuntimeError(f"magnesium {' '.join(args)}: {out.stderr or out.stdout}")
        return json.loads(out.stdout)

    def flags(self) -> list[str]:
        server = load(self.home / PLUGIN / ".mcp.json")["mcpServers"]["magnesium"]
        return server["args"][2:]

    def tool(self, name: str, request: dict) -> subprocess.CompletedProcess:
        return self.run("adapter", "call", name, *(["--protocol-version", "2", "--json-input", "-"] if self.flags() else []), feed=request)

    def hook(self, event: str, **said) -> str:
        flags = self.flags()
        out = self.run("_internal", "hook", *([event, *flags] if flags else []), feed={"session_id": self.conversation, "cwd": str(self.folder), "hook_event_name": HOOKS[event], **said}).stdout
        return (json.loads(out).get("hookSpecificOutput") or {}).get("additionalContext") or "" if out.strip() else ""

    def says(self, words: str) -> str:
        return self.hook("user-prompt-submit", prompt=words, prompt_id=f"p{self.calls}")

    def sign_in(self):
        (self.home / "Library").mkdir(parents=True, exist_ok=True)
        (self.home / "Library/Keychains").symlink_to(Path(pwd.getpwuid(os.getuid()).pw_dir) / "Library/Keychains")

    def sign_out(self):
        (self.home / "Library/Keychains").unlink(missing_ok=True)

    def talk(self, name: str, effort: str, resume: bool = False) -> model.Conversation:
        outside_instructions(self.root)
        env = self.env() | {"ENABLE_CLAUDEAI_MCP_SERVERS": "false", "PWD": str(self.folder)}
        args = ["--setting-sources", "project,local", "--tools", WINDOW_TOOLS if self.window else LESSON_TOOLS, "--permission-mode", "auto", "--model", name, "--effort", effort, "--plugin-dir", str(self.home / PLUGIN)]
        if self.window:
            told = json.loads(self.tool("context", {"action": "instructions", "host": "claude", "stage": "window"}).stdout)["text"].strip()
            env["MAGNESIUM_GUIDANCE"] = "system"
            args += ["--append-system-prompt", f"{DRAWS}\n\n{told}"]
        if resume:
            args.append(f"--resume={self.conversation}")
        rules = {"deny": [f"{tool}(/{self.store}/**)" for tool in ("Write", "Edit")],
                 "allow": [f"{tool}(/{self.folder}/Study/*/{name})" for name in (("plan.md",) if self.window else ("drills.md", "drills-key.md", "papers/**")) for tool in ("Edit", "Write")]}
        sandbox = {"enabled": True, "autoAllowBashIfSandboxed": False, "allowUnsandboxedCommands": False}
        args += ["--settings", json.dumps({"sandbox": sandbox, "permissions": rules, "enableAllProjectMcpServers": False})]
        return model.Conversation(self.folder, env, args, self.root / "stream.jsonl")

    def had(self, exchanges: list[dict]):
        self.conversation = str(uuid.uuid4())
        chat, skill = earlier.Chat(self.conversation, self.folder), self.home / PLUGIN / "skills/learn"
        lesson = f"Base directory for this skill: {skill}\n\n{(skill / 'SKILL.md').read_text(encoding='utf-8').split('---', 2)[-1].strip()}"
        chat.context("SessionStart", self.hook("session-start", source="startup"))
        for n, step in enumerate(exchanges):
            words = begun(step["learner"]) if n == 0 else step["learner"]
            context = self.hook("user-prompt-submit", prompt=words, prompt_id=f"p{n}")
            chat.learner(words, lesson)
            chat.context("UserPromptSubmit", context)
            for request in step["turn"] if isinstance(step["turn"], list) else [step["turn"]]:
                out = self.tool("turn", request)
                if out.returncode:
                    raise RuntimeError(f"the runtime refused an earlier turn: {(out.stderr or out.stdout)[:300]}")
                chat.call(TURN_TOOL, request, out.stdout.strip())
            chat.tutor(step["tutor"])
            self.hook("stop", prompt_id=f"p{n}", stop_hook_active=False, last_assistant_message=step["tutor"])
        chat.save(self.home)


def begun(words: str) -> str:
    return words if words.startswith("/magnesium:") else f"/magnesium:learn {words}"


class Course:
    def __init__(self, path: Path):
        self.path = Path(path).resolve()
        self.data = load(self.path / "course.json")
        self.name, self.target = self.data["name"], self.data["target"]
        self.as_of, self.test_at = (datetime.fromisoformat(self.data[key]).astimezone() for key in ("as_of", "test_at"))
        self.map, self.record = self.path / "start/map.sqlite", self.path / "start/record.sqlite"
        self.materials = Path(self.data["materials"]) if self.data.get("materials") else None


def courses(root: Path) -> dict[str, Course]:
    return {p.parent.name: Course(p.parent) for p in sorted(Path(root).glob("*/course.json"))}


class World(Folder):
    def __init__(self, course: Course, root: Path, binary: Path):
        super().__init__(root, binary)
        self.course, self.target = course, course.target
        self.refused: list[dict] = []
        self.left_out: list[str] = []
        self.at = now_local() + timedelta(milliseconds=int(self.ahead.read_text()) if self.ahead.is_file() else 0)

    def begin(self, start: datetime, test_at: datetime | None, materials: bool = False) -> World:
        self.make()
        if materials and self.course.materials:
            self.left_out = self.place_materials()
        self.set(start)
        self.read("init", "--json")
        earlier.put(self.course.map, self.store / "map.sqlite", self.course.as_of, start)
        if self.course.record.is_file():
            earlier.put(self.course.record, self.store / "record.sqlite", self.course.as_of, start)
        self.move_test(test_at)
        return self

    def place_materials(self) -> list[str]:
        left_out = []
        with opened(self.course.map) as db:
            named = db.execute("SELECT path, content_sha256 FROM files").fetchall()
        for path, was in named:
            source, copy = self.course.materials / path, self.folder / path
            if not source.is_file() or not self.as_it_was(source, was):
                left_out.append(path)
                continue
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, copy)
        return left_out

    def as_it_was(self, source: Path, was: str | None) -> bool:
        if was:
            return hashlib.sha256(source.read_bytes()).hexdigest() == was
        return source.stat().st_mtime <= self.course.as_of.timestamp()

    def set(self, moment: datetime):
        self.at = moment
        beside = self.ahead.with_suffix(".new")
        beside.write_text(str(int((moment.timestamp() - time.time()) * 1000)))
        beside.replace(self.ahead)

    def pass_minutes(self, minutes: float):
        self.set(self.at + timedelta(minutes=minutes))

    @property
    def now_ms(self) -> int:
        return int(self.at.timestamp() * 1000)

    def schedule(self) -> dict:
        value = self.read("schedule", "--json", "--target", self.target)
        if value["today"] != earlier.study_day(self.at).isoformat():
            raise RuntimeError(f"the engine's day is {value['today']}, the simulated day is {self.at}")
        return value

    def turn(self, request: dict) -> dict:
        out = self.tool("turn", request)
        if out.returncode:
            self.refused.append({"at": self.at.isoformat(), "request": request, "said": (out.stdout + out.stderr)[:900]})
            return {"refused": True}
        return json.loads(out.stdout)

    def move_test(self, moment: datetime | None):
        self.test_at = moment
        if moment:
            earlier.change(self.store / "map.sqlite", "UPDATE targets SET at = ? WHERE slug = ?", (moment.strftime("%Y-%m-%d %H:%M"), self.target))
