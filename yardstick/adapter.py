from __future__ import annotations

import asyncio
import json
import os
import pwd
import re
import shutil
import sqlite3
import subprocess
import sys
import time
import uuid
from contextlib import closing
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from pathlib import Path

from common import REPO, now_local

sys.path.insert(0, str(REPO))
from ci.native_mcp import NativeMcpClient, TransportLimits

import claude_code
import earlier

SCHEMA = "learner-model/v2"
HOST = ["--plugin-version", "0.2.0", "--adapter-protocol-version", "2", "--host-kind", "claude"]
HOOK_EVENTS = {
    "session-start": "SessionStart",
    "user-prompt-submit": "UserPromptSubmit",
    "stop": "Stop",
    "session-end": "SessionEnd",
    "post-tool-use": "PostToolUse",
}
MAP_WORDS = ("map", "course_map", "items", "turn")
LESSON_TOOLS = ["Read", "Write", "Edit", "Glob", "Grep", "AskUserQuestion", "WebSearch", "WebFetch", "Bash"]
DRAWS = (
    "This lesson is shown in Magnesium's study window, which draws your replies as Markdown and draws "
    "mathematics with KaTeX. Write every formula in TeX, even a short one inside a sentence: inline as "
    "`$\\frac{1}{1+e^{-s}}$` (no space after the opening dollar), display as `$$...$$` on its own lines. "
    "Maths written as plain text, such as 1/(1 + e^(−s)), is shown as typed, never as a formula. "
    "A diagram is a fenced `mermaid` block."
)
TOOL_PREFIX = "mcp__plugin_magnesium_magnesium__"


def real_home() -> Path:
    return Path(pwd.getpwuid(os.getuid()).pw_dir)


def sign_in(home: Path):
    (home / "Library").mkdir(parents=True, exist_ok=True)
    os.symlink(real_home() / "Library" / "Keychains", home / "Library" / "Keychains")


def sign_out(home: Path):
    link = home / "Library" / "Keychains"
    if link.is_symlink():
        link.unlink()


def never_asked(item: dict) -> bool:
    record = item.get("record") or ""
    return record == "never asked" or "not asked on this record yet" in record


def outside_instructions(root: Path):
    for folder in Path(root).resolve().parents:
        for name in ("CLAUDE.md", "AGENTS.md", "CLAUDE.local.md"):
            if (folder / name).exists():
                raise SystemExit(f"Live runs must work outside any folder with agent instructions; {folder / name} would load into the lesson. Pass --work outside it.")


@dataclass
class Place:
    root: Path
    folder: Path
    home: Path
    tmp: Path
    bin: Path
    surface: str | None = None

    def env(self, **extra) -> dict:
        env = {
            "HOME": str(self.home),
            "USER": os.environ.get("USER", pwd.getpwuid(os.getuid()).pw_name),
            "LOGNAME": os.environ.get("LOGNAME", pwd.getpwuid(os.getuid()).pw_name),
            "PATH": f"{self.bin}:/usr/bin:/bin",
            "TMPDIR": str(self.tmp),
        }
        if self.surface:
            env["MAGNESIUM_SURFACE"] = self.surface
        env.update({k: v for k, v in extra.items() if v is not None})
        return env


@dataclass
class Call:
    tool: str
    chars: int
    pretty_chars: int
    marked: bool = False
    record: bool = False
    error: bool = False
    note: str = ""


@dataclass
class Turn:
    text: str
    calls: list[Call] = field(default_factory=list)
    hook_chars: int = 0


class Today:
    name = "today"
    description = "main as it stands: CLI, hooks and MCP tools, several calls per learner message"
    surface: str | None = "window"
    appended: str | None = DRAWS
    planning_tools = ["Agent"]

    def __init__(self, binary: Path, plugin: Path | None, work: Path):
        self.source_binary = Path(binary).resolve()
        if not self.source_binary.is_file():
            raise SystemExit(f"No Magnesium binary at {self.source_binary}")
        self.plugin = Path(plugin).resolve() if plugin else None
        self.work = Path(work).resolve()
        self.work.mkdir(parents=True, exist_ok=True)
        self.bin = self.work / "bin"
        self.bin.mkdir(exist_ok=True)
        self.binary = self.bin / "magnesium"
        if not self.binary.exists() or self.binary.stat().st_mtime < self.source_binary.stat().st_mtime:
            shutil.copy2(self.source_binary, self.binary)

    def version(self) -> str:
        out = subprocess.run([str(self.binary), "--version"], capture_output=True, text=True)
        return out.stdout.strip()

    def place(self, source: Path | None, name: str, live: bool = False, surface: str | None = None) -> Place:
        root = self.work / name
        if live:
            outside_instructions(root)
        if root.exists():
            shutil.rmtree(root)
        folder = root / "folder"
        if source:
            shutil.copytree(source, folder, symlinks=False, ignore=shutil.ignore_patterns(".magnesium", ".DS_Store"))
        else:
            folder.mkdir(parents=True)
        home, tmp = root / "home", root / "tmp"
        home.mkdir(parents=True)
        tmp.mkdir()
        if live:
            sign_in(home)
        place = Place(root=root, folder=folder, home=home, tmp=tmp, bin=self.bin, surface=surface)
        code, out, err = self.cli(place, "init", "--json")
        if code:
            raise SystemExit(f"magnesium init failed in {folder}: {err or out}")
        return place

    def release(self, place: Place):
        sign_out(place.home)

    def place_with_record(self, source: Path, name: str) -> Place | None:
        if not (source / ".magnesium").is_dir():
            return None
        root = self.work / name
        if root.exists():
            shutil.rmtree(root)
        folder = root / "folder"
        shutil.copytree(source, folder, symlinks=False)
        home, tmp = root / "home", root / "tmp"
        home.mkdir(parents=True)
        tmp.mkdir()
        return Place(root=root, folder=folder, home=home, tmp=tmp, bin=self.bin)

    def cli(self, place: Place, *args: str) -> tuple[int, str, str]:
        out = subprocess.run([str(self.binary), *args], cwd=place.folder, env=place.env(), capture_output=True, text=True)
        return out.returncode, out.stdout, out.stderr

    def cli_json(self, place: Place, *args: str):
        code, out, err = self.cli(place, *args)
        if code:
            return None
        try:
            return json.loads(out)
        except json.JSONDecodeError:
            return None

    def attempts(self, place: Place) -> list[dict]:
        value = self.cli_json(place, "attempts", "--json")
        return (value or {}).get("attempts", [])

    def record_for_counts(self, place: Place) -> Path | None:
        path = place.folder / ".magnesium" / "record.sqlite"
        if not path.is_file():
            return None
        self.cli(place, "attempts", "--json")
        return path

    def progress(self, place: Place) -> dict:
        return self.cli_json(place, "progress", "--json") or {}

    def last_learner_message_at(self, place: Place, at_ms: int):
        store = place.folder / ".magnesium" / "sittings.sqlite"
        with closing(sqlite3.connect(store)) as db, db:
            db.execute("UPDATE meta SET last_learner_ms = ?", (at_ms,))

    def index_state(self, place: Place) -> dict | None:
        store = place.folder / ".magnesium" / "index" / "source-search.sqlite"
        if not store.is_file():
            return None
        try:
            with closing(sqlite3.connect(f"file:{store}?mode=ro", uri=True, timeout=5)) as db:
                row = db.execute(
                    "SELECT (SELECT count(*) FROM source_manifest WHERE present = 1 AND index_status = 'indexed'),"
                    " (SELECT count(*) FROM source_manifest WHERE present = 1 AND source_kind IN ('text', 'pdf')),"
                    " (SELECT count(*) FROM source_manifest WHERE present = 1 AND index_status = 'failed'),"
                    " EXISTS(SELECT 1 FROM source_reconciliation_state),"
                    " (SELECT generation FROM source_index_metadata)").fetchone()
        except sqlite3.Error as error:
            return {"error": str(error)}
        return dict(zip(["indexed", "readable", "failed", "scanning", "generation"], row))

    def settle_index(self, place: Place, limit: float = 900) -> dict:
        async def go():
            started = time.monotonic()
            async with self.channel(place, "settle-index") as channel:
                await channel.call("search_sources", {"query": "test", "limit": 1})
                state = None
                while time.monotonic() - started < limit:
                    state = self.index_state(place)
                    if state and not state.get("error") and not state["scanning"] and state["generation"] \
                            and state["indexed"] + state["failed"] >= state["readable"]:
                        break
                    await asyncio.sleep(1)
                return {"seconds": round(time.monotonic() - started, 1), "state": state}

        return asyncio.run(go())

    def lesson(self, place: Place, conversation: str | None = None) -> dict | None:
        args = ["lesson", "--json"] + (["--conversation", conversation] if conversation else [])
        return self.cli_json(place, *args)

    def tool_names(self, place: Place) -> list[str]:
        async def go():
            async with self.channel(place, "probe-tools") as channel:
                listed = await channel.client.request("tools/list", {})
                return [t["name"] for t in listed.get("tools", [])]

        return asyncio.run(go())

    def course_map(self, place: Place, target: str | None) -> dict:
        tools = self.tool_names(place)
        helptext = subprocess.run([str(self.binary), "--help"], capture_output=True, text=True).stdout
        commands = [line.split()[0] for line in helptext.splitlines() if line.startswith("  ") and line.split()]
        tool_hits = [t for t in tools if any(w in t for w in MAP_WORDS)]
        command_hits = [c for c in commands if c in MAP_WORDS]
        page = place.folder / target / "map.md" if target else None
        found = bool(tool_hits or command_hits or (page and page.is_file()))
        return {
            "state": "present" if found else "none",
            "tools": tools,
            "map_tools": tool_hits,
            "map_commands": command_hits,
            "map_page": str(page.relative_to(place.folder)) if page else None,
            "map_page_exists": bool(page and page.is_file()),
        }

    def slug(self, target: str | None) -> str | None:
        return Path(target).name if target else None

    def map_view(self, place: Place, target: str | None) -> dict | None:
        slug = self.slug(target)
        value = self.cli_json(place, "map", "--target", slug, "--json") if slug else None
        if value and value.get("map") != "none" and value.get("items"):
            return value
        listed = self.cli_json(place, "map", "--json") or {}
        others = [t.get("target") for t in listed.get("targets") or [] if t.get("target") and t.get("target") != slug]
        if len(others) != 1:
            return None
        value = self.cli_json(place, "map", "--target", others[0], "--json")
        if not value or value.get("map") == "none" or not value.get("items"):
            return None
        return value

    def write_map(self, place: Place, request: dict) -> dict:
        async def go():
            async with self.channel(place, "map-write") as channel:
                return await channel.call("course_map", request)

        return asyncio.run(go())

    def map_scope(self, place: Place, target: str | None, scope: list[str], label: str | None = None) -> dict:
        slug = self.slug(target)
        request = {"action": "write", "target": slug, "facts": {"label": label or slug},
                   "scope": [{"ref": ref, "state": "in"} for ref in scope]}
        return self.write_map(place, request)

    def map_matches(self, view: dict, material: list[dict]) -> list[dict]:
        found = []
        items = view.get("items") or []
        for ref in material:
            path = ref.get("path")
            where = ref.get("where") or ""
            quoted = [q.lower() for q in re.findall(r"'([^']+)'", where)]
            stem = str(Path(path).with_suffix("")) if path else None
            in_file = [i for i in items if i.get("file") == path
                       or (stem and i.get("file") and str(Path(i["file"]).with_suffix("")) == stem)]
            if not in_file:
                continue
            if not quoted or "whole" in where.lower():
                found.extend(in_file)
                continue
            exact = []
            for item in in_file:
                title = (item.get("title") or "").lower()
                if any(q == title or (len(q) > 6 and q in title) for q in quoted):
                    exact.append(item)
            if not exact:
                raw = re.findall(r"'([^']+)'", where)
                acronyms = {w for q in raw for w in re.findall(r"\b[A-Z][A-Z0-9]{1,}\b", q)}
                words = {w.lower() for q in raw for w in re.findall(r"[A-Za-z][A-Za-z-]{5,}", q)}
                for item in in_file:
                    title = item.get("title") or ""
                    lowered = title.lower()
                    if any(re.search(rf"\b{re.escape(a)}\b", title) for a in acronyms) \
                            or sum(1 for w in words if w in lowered) >= 2:
                        exact.append(dict(item, matched_by="words"))
            found.extend(exact)
        seen, out = set(), []
        for item in found:
            if item["id"] not in seen:
                seen.add(item["id"])
                out.append(item)
        return out

    def flagged_untaught(self, place: Place, target: str | None, asked: list[dict] | None = None) -> dict | None:
        view = self.map_view(place, target)
        if view is None:
            return None
        out = {}
        for item in asked or []:
            matched = self.map_matches(view, item.get("material") or [])
            leaves = [m for m in matched if m.get("leaf")] or matched
            out[item["id"]] = {
                "on_map": len(matched),
                "never_asked": sum(1 for m in leaves if never_asked(m)),
                "asked_by_plan": sum(1 for m in leaves if m.get("asked_by_plan")),
                "leaves": len(leaves),
                "items": [m["id"] for m in matched][:12],
                "matched_by_words": sum(1 for m in matched if m.get("matched_by") == "words"),
                "flagged": bool(leaves) and any(never_asked(m) and not m.get("asked_by_plan") for m in leaves),
            }
        return out

    def use_links(self, place: Place, target: str | None) -> list | None:
        view = self.map_view(place, target)
        if view is None:
            return None
        return [{"item": i["id"], "uses": i.get("uses") or [], "reach": i.get("reach")} for i in view["items"] if i.get("uses")]

    def hook(self, place: Place, event: str, conversation: str, **payload) -> str:
        body = {"session_id": conversation, "cwd": str(place.folder), "hook_event_name": HOOK_EVENTS[event], **payload}
        out = subprocess.run(
            [str(self.binary), "_internal", "hook", event, *HOST],
            cwd=place.folder,
            env=place.env(CLAUDE_CODE_SESSION_ID=conversation),
            input=json.dumps(body),
            capture_output=True,
            text=True,
        )
        text = out.stdout.strip()
        if not text:
            return ""
        try:
            value = json.loads(text)
        except json.JSONDecodeError:
            return text
        return (value.get("hookSpecificOutput") or {}).get("additionalContext") or ""

    def channel(self, place: Place, conversation: str):
        return Channel(self, place, conversation)

    def seed(self, place: Place, turns: list[dict], conversation: str = "seed", end_sitting: bool = False,
             base: datetime | None = None) -> list[dict]:
        return asyncio.run(self._seed(place, turns, conversation, end_sitting, base))

    async def _seed(self, place: Place, turns: list[dict], conversation: str, end_sitting: bool = False,
                    base: datetime | None = None) -> list[dict]:
        done = []
        async with self.channel(place, conversation) as channel:
            session = None
            for n, turn in enumerate(turns):
                stamp = when(turn, base)
                events = [{"external_event_key": f"{conversation}-{n}", "speaker": "learner", "kind": "message",
                           "text": turn["learner"], "occurred_at_ms": stamp}]
                request = {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-r{n}", "reported_events": events}
                if session is None:
                    request["session"] = {"operation": "start", "client_ref": "lesson", "goal": turn.get("goal", "Seeded record")}
                else:
                    request["session"] = channel.use(session)
                result = await channel.call("learning_step", request)
                session = session or result["references"]["lesson"]
                channel.note(result)
                event = result["captured_event_ids"][0]
                if turn.get("attempt"):
                    record = {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-a{n}",
                              "observations": [observation(f"w{n}", event, turn)],
                              "event_dispositions": [{"event_id": event, "outcome": "processed"}],
                              "session": channel.use(session)}
                    result = await channel.call("learning_step", record)
                    channel.note(result)
                else:
                    await channel.call("learning_step", {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-n{n}",
                                                         "event_dispositions": [{"event_id": event, "outcome": "no_change"}],
                                                         "session": channel.use(session)})
                done.append({"turn": n, "event": event, "at_ms": stamp})
            if end_sitting:
                await channel.call("learning_step", {"schema": SCHEMA, "action": "end_sitting", "request_id": f"{conversation}-end"})
        return done

    def scripted_lesson(self, place: Place, script: dict, conversation: str = "scripted") -> list[Turn]:
        return asyncio.run(self._scripted(place, script, conversation))

    async def _scripted(self, place: Place, script: dict, conversation: str) -> list[Turn]:
        turns: list[Turn] = []
        self.hook(place, "session-start", conversation, source="startup")
        async with self.channel(place, conversation) as channel:
            session = None
            for n, step in enumerate(script["turns"]):
                prompt_id = f"p{n}"
                text = step["learner"]
                turn = Turn(text=text)
                context = self.hook(place, "user-prompt-submit", conversation, prompt_id=prompt_id, prompt=text)
                turn.hook_chars += len(context)
                channel.calls = turn.calls
                if session is None:
                    ticket = re.search(r"native_capture\.ticket=([0-9a-f]+)", context)
                    for stage in script.get("stages", ["teach_and_practice"]):
                        await channel.call("context", {"action": "instructions", "host": "claude", "stage": stage})
                    start = {"schema": SCHEMA, "action": "update", "request_id": f"start-{conversation}",
                             "session": {"operation": "start", "client_ref": "lesson", "goal": script["goal"]}}
                    if ticket:
                        start["native_capture"] = {"ticket": ticket.group(1), "text": text}
                    else:
                        start["reported_events"] = [{"external_event_key": f"{conversation}-0", "speaker": "learner", "kind": "message", "text": text}]
                    result = await channel.call("learning_step", start)
                    session = result["references"]["lesson"]
                    channel.note(result)
                    event = (result.get("captured_event_ids") or [None])[0]
                    closed = False
                else:
                    found = re.search(r"current event (e-[0-9a-f]+)", context)
                    event = found.group(1) if found else None
                    closed = False
                    if step.get("attempt") and event:
                        record = {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-a{n}",
                                  "observations": [observation(f"w{n}", event, step)],
                                  "event_dispositions": [{"event_id": event, "outcome": "processed"}],
                                  "session": channel.use(session)}
                        result = await channel.call("learning_step", record, marked=True)
                        channel.note(result)
                        closed = True
                task = step.get("task")
                if not task and not closed and event:
                    result = await channel.call("learning_step", {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-d{n}",
                                                                  "event_dispositions": [{"event_id": event, "outcome": "no_change"}],
                                                                  "session": channel.use(session)})
                    channel.note(result)
                    closed = True
                reply_text = step["tutor"]
                reply = await channel.call("reply", {"text": reply_text, "save_after": bool(task)})
                self.hook(place, "post-tool-use", conversation, tool_name=TOOL_PREFIX + "reply",
                          tool_input={"text": reply_text}, tool_response=reply)
                if task:
                    checkpoint = {"current_problem": step.get("problem", script["goal"]),
                                  "working_diagnosis": step.get("diagnosis", "Working on the task."),
                                  "next_action": "Mark the answer to the task."}
                    if step.get("task_recorded", True):
                        checkpoint["pending_task"] = {"proposal_event_ref": reply.get("event_id"), "conditions": task}
                    request = {"schema": SCHEMA, "action": "update", "request_id": f"{conversation}-c{n}",
                               "checkpoint": checkpoint, "session": channel.use(session)}
                    if not closed and event:
                        request["event_dispositions"] = [{"event_id": event, "outcome": "no_change"}]
                    result = await channel.call("learning_step", request)
                    channel.note(result)
                self.hook(place, "stop", conversation, prompt_id=prompt_id, stop_hook_active=False, last_assistant_message=reply_text)
                turns.append(turn)
        return turns

    def lesson_command(self, place: Place, model: str, effort: str, planning: str = "lesson") -> list[str]:
        folders = [place.folder]
        real = place.folder.resolve()
        if real != place.folder:
            folders.append(real)
        deny = [f"{tool}(/{f}/.magnesium/**)" for f in folders for tool in ("Write", "Edit")]
        allow = [f"{tool}(/{f}/Study/*/{name})" for f in folders for name in ("drills.md", "drills-key.md", "papers/**") for tool in ("Edit", "Write")]
        settings = {
            "sandbox": {"enabled": True, "autoAllowBashIfSandboxed": False, "allowUnsandboxedCommands": False},
            "permissions": {"deny": deny, "allow": allow},
            "enableAllProjectMcpServers": False,
        }
        tools = LESSON_TOOLS + (self.planning_tools if planning == "own-run" else [])
        args = ["--setting-sources", "project,local", "--tools", ",".join(tools)]
        appended = self.appended or (DRAWS if place.surface == "window" else None)
        if appended:
            args += ["--append-system-prompt", appended]
        args += ["--permission-mode", "auto", "--model", model, "--effort", effort]
        plugin = self.plugin or (place.home / "Library/Application Support/magnesium/claude-plugin")
        args += ["--plugin-dir", str(plugin), "--settings", json.dumps(settings)]
        return args

    def live(self, place: Place, model: str, effort: str, log: Path, planning: str = "lesson",
             surface: str | None = None, resume: str | None = None) -> "claude_code.Conversation":
        place.surface = surface or self.surface
        guidance = self.window_guidance(place) if place.surface == "window" else None
        env = place.env(ENABLE_CLAUDEAI_MCP_SERVERS="false", PWD=str(place.folder), MAGNESIUM_GUIDANCE="system" if guidance else None)
        args = self.lesson_command(place, model, effort, planning) + ([f"--resume={resume}"] if resume else [])
        if guidance:
            at = args.index("--append-system-prompt") + 1
            args[at] = f"{args[at]}\n\n{guidance}"
        return claude_code.Conversation(cwd=place.folder, env=env, args=args, log=log)

    def window_guidance(self, place: Place) -> str | None:
        return None

    def before(self, place: Place, exchanges: list[dict], surface: str | None = None) -> tuple[str, str | None]:
        raise SystemExit(f"The {self.name} adapter cannot set up earlier exchanges; run this scene with --adapter turn.")

    def keep(self, place: Place, record: Path, at: str, map_file: Path | None = None) -> int:
        raise SystemExit(f"The {self.name} adapter cannot start from a kept record; run this scene with --adapter turn.")

    def opening(self, message: str) -> str:
        return message

    def exempt_before_reply(self, before: list[str]) -> int:
        return 0

    def start_line(self, goal: str) -> str:
        return f"/magnesium:learn {goal.strip()}"

    def papers_line(self, request: str) -> str:
        return f"/magnesium:papers {request.strip()}"

    def transcript_of(self, place: Place, session_id: str) -> Path | None:
        projects = place.home / ".claude" / "projects"
        for path in projects.rglob(f"{session_id}.jsonl"):
            return path
        return None

    def tutor_text(self, tool: str, tool_input: dict) -> str | None:
        if tool == TOOL_PREFIX + "reply":
            return tool_input.get("text")
        return None

    def is_runtime_tool(self, tool: str) -> bool:
        return tool.startswith(TOOL_PREFIX)

    def is_reply_tool(self, tool: str) -> bool:
        return tool == TOOL_PREFIX + "reply"

    def is_record_tool(self, tool: str) -> bool:
        return tool == TOOL_PREFIX + "learning_step"

    def is_compute_tool(self, tool: str) -> bool:
        return tool in (TOOL_PREFIX + "compute", "compute")

    def carries_mark(self, tool: str, tool_input: dict) -> bool:
        if not self.is_record_tool(tool):
            return False
        return any(o.get("attempt") or o.get("attempts") for o in tool_input.get("observations") or [])

    def key_facts(self, calls: list[dict]) -> dict:
        facts = {"compute_calls": 0, "key": None, "check_written": False, "answer_sent_to_check": False}
        for call in calls:
            if self.is_compute_tool(call["name"]):
                facts["compute_calls"] += 1
            if not self.is_record_tool(call["name"]):
                continue
            sent = call.get("input") or {}
            task = (sent.get("reply") or {}).get("task") or {}
            facts["key"] = task.get("key") or facts["key"]
            written = [task, *(sent.get("opening") or [])]
            facts["check_written"] = facts["check_written"] or any(w.get("check_expr") or w.get("check_script") for w in written)
            facts["answer_sent_to_check"] = facts["answer_sent_to_check"] or any(a.get("expr") for a in sent.get("answers") or [])
        return facts

    def marks(self, place: Place) -> list[dict]:
        return [{"id": a.get("attempt_id"), "item": a.get("item") or a.get("label"), "mark": a.get("mark"), "help": a.get("help"),
                 "error": a.get("error"), "confidence": a.get("confidence"), "source": a.get("source")} for a in self.attempts(place)]

    def problems(self, place: Place) -> list[dict]:
        path = place.folder / ".magnesium" / "problems.jsonl"
        if not path.is_file():
            return []
        found = []
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                value = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(value, dict):
                found.append(value)
        return found

    def posed_check(self, reply: str, state: dict | None = None) -> bool:
        return re.search(r"quick check \d+(?!\d)", reply.lower()) is not None


class Channel:
    def __init__(self, adapter: Today, place: Place, conversation: str):
        self.adapter, self.place, self.conversation = adapter, place, conversation
        self.client = None
        self.calls: list[Call] = []
        self.said = ""
        self.revisions: dict[str, int] = {}

    async def __aenter__(self):
        env = self.place.env(CLAUDE_CODE_SESSION_ID=self.conversation, MAGNESIUM_SESSION="on")
        self.client = NativeMcpClient([str(self.adapter.binary), "_internal", "mcp-server", *HOST], cwd=str(self.place.folder), env=env,
                                      limits=TransportLimits(request_timeout=60.0, max_frame_bytes=8 * 1024 * 1024))
        await self.client.__aenter__()
        return self

    async def __aexit__(self, *exc):
        await self.client.__aexit__(*exc)

    def use(self, session: str) -> dict:
        return {"operation": "use", "session_id": session, "expected_revision": self.revisions.get(session, 1)}

    def note(self, result: dict):
        for key, value in (result.get("revisions") or {}).items():
            self.revisions[key] = value

    async def call(self, tool: str, arguments: dict, marked: bool = False) -> dict:
        raw = await self.client.request("tools/call", {"name": tool, "arguments": arguments})
        content = (raw.get("content") or [{}])[0].get("text", "")
        error = raw.get("isError") is True
        try:
            value = json.loads(content)
        except json.JSONDecodeError:
            value = {"text": content}
        self.said = content
        pretty = len(json.dumps(value, indent=2, ensure_ascii=False)) if isinstance(value, dict) else len(content)
        self.calls.append(Call(tool=tool, chars=len(content), pretty_chars=pretty, marked=marked, record=tool in ("learning_step", "turn"), error=error,
                               note=content[:300] if error else ""))
        if error:
            raise RuntimeError(f"{tool} failed: {content[:1500]}")
        return value


def record_schema() -> str:
    text = (REPO / "src" / "record" / "store.rs").read_text()
    found = re.search(r'const SCHEMA: &str = r#"(.*?)"#;', text, re.S)
    if not found:
        raise SystemExit("could not read the record schema from src/record/store.rs")
    return found.group(1)


def when(turn: dict, base: datetime | None = None) -> int:
    day = (base or now_local()).replace(hour=0, minute=0, second=0, microsecond=0) + timedelta(days=turn.get("day", 0))
    hour, minute = (int(x) for x in turn.get("time", "12:00").split(":"))
    moment = day.replace(hour=hour, minute=minute)
    latest = now_local() - timedelta(minutes=5)
    if moment > latest:
        moment = latest
    return int(moment.timestamp() * 1000)


def observation(ref: str, event: str, turn: dict) -> dict:
    attempt = dict(turn["attempt"])
    attempt.setdefault("question", turn.get("task_asked") or turn["learner"][:200])
    return {"client_ref": ref, "kind": "learner_work", "description": turn.get("shows", "The learner's answer to the task."),
            "events": [{"event_id": event, "role": "learner_response"}], "attempt": attempt}



MARKS = {"right": "right", "partly": "partly", "wrong": "wrong", "declined": "blank"}


def item_of(label: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", label.lower()).strip("-") or "goal"


def turn_request(step: dict, following: dict | None, n: int, goal: str) -> dict:
    attempt = step.get("attempt")
    if attempt:
        answer = {"items": [{"item": item_of(attempt["label"]), "mark": MARKS[attempt["first_try"]]}], "help": attempt.get("help", "none"),
                  "source": attempt.get("source", "closed")}
        if attempt.get("confidence"):
            answer["confidence"] = attempt["confidence"]
        request = {"message": "answer", "answers": [answer]}
    elif "explain" in step["learner"].lower():
        request = {"message": "explain"}
    else:
        request = {"message": "talk"}
    reply = {}
    if step.get("explains"):
        reply["explained"] = [item_of(label) for label in step["explains"]]
    if step.get("task"):
        label = ((following or {}).get("attempt") or {}).get("label") or goal
        reply.setdefault("explained", [])
        reply["task"] = {"ref": f"t{n}", "items": [item_of(label)], "posed": step.get("posed", "as_source")}
    if reply:
        request["reply"] = reply
    return request


class TurnAdapter(Today):
    name = "turn"
    description = "the turn path in a terminal lesson: one turn call per learner message, guidance in its first result"
    surface = None
    appended = None
    planning_tools = []

    def lesson_command(self, place: Place, model: str, effort: str, planning: str = "lesson") -> list[str]:
        args = super().lesson_command(place, model, effort, planning)
        tools = args.index("--tools") + 1
        if "Agent" not in args[tools].split(","):
            args[tools] += ",Agent"
        return args

    def window_guidance(self, place: Place) -> str | None:
        async def load() -> dict:
            async with self.channel(place, str(uuid.uuid4())) as channel:
                return await channel.call("context", {"action": "instructions", "host": "claude", "stage": "window"})
        return asyncio.run(load())["text"].strip()

    def opening(self, message: str) -> str:
        return message if message.lstrip().startswith("/magnesium:") else f"/magnesium:learn {message}"

    def exempt_before_reply(self, before: list[str]) -> int:
        return sum(1 for t in before if self.is_record_tool(t))

    def tutor_text(self, tool: str, tool_input: dict) -> str | None:
        return None

    def is_reply_tool(self, tool: str) -> bool:
        return False

    def is_record_tool(self, tool: str) -> bool:
        return tool in (TOOL_PREFIX + "turn", "turn")

    def carries_mark(self, tool: str, tool_input: dict) -> bool:
        return self.is_record_tool(tool) and bool(tool_input.get("answers"))

    def record_path(self, place: Place) -> Path:
        return place.folder / ".magnesium" / "record.sqlite"

    def schedule(self, place: Place) -> dict:
        return self.cli_json(place, "schedule", "--json") or {}

    def due_now(self, place: Place) -> list[str]:
        value = self.schedule(place)
        today = value.get("today") or ""
        return [row["item"] for row in value.get("items") or [] if row.get("due") and row["due"] <= today]

    def progress(self, place: Place) -> dict:
        return {"due": self.due_now(place)}

    def last_learner_message_at(self, place: Place, at_ms: int):
        store = place.folder / ".magnesium" / "sittings.sqlite"
        if not store.is_file():
            return
        with closing(sqlite3.connect(store)) as db, db:
            if db.execute("SELECT 1 FROM sqlite_master WHERE name = 'meta'").fetchone():
                db.execute("UPDATE meta SET last_learner_ms = ?", (at_ms,))

    def lesson(self, place: Place, conversation: str | None = None) -> dict | None:
        path = self.record_path(place)
        task = None
        if path.is_file():
            with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True, timeout=5)) as db:
                row = db.execute(
                    "SELECT k.task_no, k.ref, k.posed, t.at_ms FROM tasks k JOIN turns t ON t.turn_no = k.turn_no "
                    "WHERE k.closed_turn IS NULL ORDER BY k.task_no DESC LIMIT 1").fetchone()
                if row:
                    items = [r[0] for r in db.execute("SELECT item FROM task_items WHERE task_no = ? ORDER BY item", (row[0],))]
                    task = {"text": f"{row[1]} ({', '.join(items)}), posed {row[2]}", "ref": row[1], "items": items,
                            "posed": row[2], "posed_at_ms": row[3]}
        return {"lesson": {"open_task": task}, "due": self.due_now(place)}

    def posed_check(self, reply: str, state: dict | None = None) -> bool:
        task = ((state or {}).get("lesson") or {}).get("open_task") or {}
        return bool(set(task.get("items") or []) & set((state or {}).get("due") or []))

    def seed(self, place: Place, turns: list[dict], conversation: str = "seed", end_sitting: bool = False,
             base: datetime | None = None) -> list[dict]:
        path = self.record_path(place)
        fresh = not path.exists()
        done = []
        with closing(sqlite3.connect(path)) as db, db:
            if fresh:
                db.executescript(record_schema())
            for n, turn in enumerate(turns):
                stamp = when(turn, base)
                day = datetime.fromtimestamp(stamp / 1000).date().isoformat()
                attempt = turn.get("attempt")
                cursor = db.execute(
                    "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_reported, record_json) "
                    "VALUES(?, ?, NULL, ?, ?, ?, 1, '{}')",
                    (f"{conversation}-{n}", conversation, stamp, day, "answer" if attempt else "talk"))
                turn_no = cursor.lastrowid
                if attempt:
                    help_given = attempt.get("help", "none")
                    mark = MARKS[attempt["first_try"]]
                    cursor = db.execute(
                        "INSERT INTO answers(answer_id, turn_no, kind, posed, help, confidence, source, at_ms, day) "
                        "VALUES(?, ?, 'practice', 'as_source', ?, ?, 'closed', ?, ?)",
                        (f"{conversation}-a{n}", turn_no, help_given, attempt.get("confidence"), stamp, day))
                    answer_no = cursor.lastrowid
                    item = item_of(attempt["label"])
                    if help_given != "none":
                        outcome, why = "helped", f"help given: {help_given}"
                    elif mark != "right":
                        outcome, why = "missed", mark
                    elif attempt.get("cold"):
                        outcome, why = "pass", "from a blank page"
                    else:
                        outcome, why = "practised", "not on a later day"
                    db.execute("INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?, ?, ?, ?, ?)",
                               (answer_no, item, mark, outcome, why))
                    if mark != "right" and turn.get("shows"):
                        db.execute("INSERT INTO notes(answer_no, item, text) VALUES(?, ?, ?)", (answer_no, item, turn["shows"]))
                done.append({"turn": n, "turn_no": turn_no, "at_ms": stamp})
            if end_sitting and done:
                db.execute("INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?, ?)", (done[-1]["turn_no"], done[-1]["at_ms"]))
        path.chmod(0o600)
        return done

    def scripted_lesson(self, place: Place, script: dict, conversation: str = "scripted") -> list[Turn]:
        place.surface = None
        return asyncio.run(self._turns(place, script, conversation))

    def keep(self, place: Place, record: Path, at: str, map_file: Path | None = None) -> int:
        store = place.folder / ".magnesium"
        moment = datetime.fromisoformat(at).astimezone()
        if map_file:
            earlier.put(map_file, store / "map.sqlite", moment, now_local())
        return earlier.put(record, self.record_path(place), moment, now_local())

    def redated(self, value, at: str):
        return earlier.mover(datetime.fromisoformat(at).astimezone(), now_local())[2](value)

    def skill(self, place: Place) -> str:
        plugin = self.plugin or (place.home / "Library/Application Support/magnesium/claude-plugin")
        text = (plugin / "skills" / "learn" / "SKILL.md").read_text(encoding="utf-8")
        return f"Base directory for this skill: {plugin / 'skills' / 'learn'}\n\n{text.split('---', 2)[-1].strip()}"

    def before(self, place: Place, exchanges: list[dict], surface: str | None = None) -> tuple[str, str | None]:
        place.surface = surface or self.surface
        conversation = str(uuid.uuid4())
        return conversation, asyncio.run(self._before(place, exchanges, conversation))

    async def _before(self, place: Place, exchanges: list[dict], conversation: str) -> str | None:
        chat = earlier.Chat(conversation, place.folder.resolve())
        chat.context("SessionStart", self.hook(place, "session-start", conversation, source="startup"))
        async with self.channel(place, conversation) as channel:
            for n, step in enumerate(exchanges):
                said = self.opening(step["learner"]) if n == 0 else step["learner"]
                context = self.hook(place, "user-prompt-submit", conversation, prompt_id=f"p{n}", prompt=said)
                chat.learner(said, self.skill(place))
                chat.context("UserPromptSubmit", context)
                for request in step["turn"] if isinstance(step["turn"], list) else [step["turn"]]:
                    await channel.call("turn", request, marked=bool(request.get("answers")))
                    chat.call(TOOL_PREFIX + "turn", request, channel.said)
                chat.tutor(step["tutor"])
                self.hook(place, "stop", conversation, prompt_id=f"p{n}", stop_hook_active=False, last_assistant_message=step["tutor"])
        chat.save(place.home)
        return next((f"the runtime refused an earlier turn call: {call.note}" for call in channel.calls if call.error), None)

    async def _turns(self, place: Place, script: dict, conversation: str) -> list[Turn]:
        turns: list[Turn] = []
        self.hook(place, "session-start", conversation, source="startup")
        steps = script["turns"]
        async with self.channel(place, conversation) as channel:
            for n, step in enumerate(steps):
                prompt_id = f"p{n}"
                turn = Turn(text=step["learner"])
                context = self.hook(place, "user-prompt-submit", conversation, prompt_id=prompt_id, prompt=step["learner"])
                turn.hook_chars += len(context)
                channel.calls = turn.calls
                following = steps[n + 1] if n + 1 < len(steps) else None
                request = turn_request(step, following, n, script["goal"])
                await channel.call("turn", request, marked=bool(step.get("attempt")))
                self.hook(place, "stop", conversation, prompt_id=prompt_id, stop_hook_active=False, last_assistant_message=step["tutor"])
                turns.append(turn)
        return turns


ADAPTERS = {"today": Today, "turn": TurnAdapter}


def make(name: str, binary: Path, plugin: Path | None, work: Path):
    if name not in ADAPTERS:
        raise SystemExit(f"Unknown adapter {name}. Known: {', '.join(ADAPTERS)}")
    return ADAPTERS[name](binary, plugin, work)
