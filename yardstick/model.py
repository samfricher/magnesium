from __future__ import annotations

import json
import os
import queue
import re
import shutil
import signal
import subprocess
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

SONNET, OPUS = "claude-sonnet-5-6", "claude-opus-5-6"
AT_ONCE = 8
SPENT = {"calls": 0, "usd": 0.0}
LOCK = threading.Lock()
SIGNED_OUT = ("not logged in", "please run /login", "invalid api key", "authentication_error", "oauth token has expired")
SPENT_UP = re.compile(r"usage limit|hit your [^.\n]*limit|limit reached", re.I)
PAUSE = 5
NO_FORMS = "The learner cannot answer a question form here. Ask it in your reply."
QUIET, QUIET_AFTER_RESULT = 180, 10
ONCE_LEFT = 'read _; sleep 5; kill -9 -- "-$0"'


class Unanswered(RuntimeError):
    pass


def program() -> str:
    return str(Path(shutil.which("claude") or Path.home() / ".local/bin/claude").resolve())


def signed_out(text: str) -> bool:
    return any(marker in text.lower() for marker in SIGNED_OUT)


def shape(**fields) -> dict:
    return {"type": "object", "additionalProperties": False, "required": list(fields), "properties": fields}


def rows(**fields) -> dict:
    return {"type": "array", "items": shape(**fields)}


def one_of(*words: str) -> dict:
    return {"type": "string", "enum": list(words)}


def placed(path: Path, copy: Path) -> Path:
    if copy.suffix in (".heic", ".heif") and shutil.which("sips"):
        jpeg = copy.with_suffix(".jpg")
        if subprocess.run(["sips", "-s", "format", "jpeg", str(path), "--out", str(jpeg)], capture_output=True).returncode == 0:
            return jpeg
    shutil.copy(path, copy)
    return copy


def answer_in(out: subprocess.CompletedProcess) -> tuple[dict | None, float, str]:
    try:
        value = json.loads(out.stdout)
    except json.JSONDecodeError:
        value = None
    value = value if isinstance(value, dict) else {}
    if value and not out.returncode and not value.get("is_error"):
        try:
            return value.get("structured_output") or json.loads(value["result"]), value.get("total_cost_usd") or 0.0, ""
        except (json.JSONDecodeError, KeyError, TypeError):
            pass
        return None, 0.0, f"no JSON in the reply: {str(value.get('result'))[:300]}"
    said = str(value.get("result") or "").strip() or out.stdout.strip() or out.stderr.strip()
    if signed_out(out.stdout + out.stderr):
        raise RuntimeError(f"Claude Code is signed out: {said[:300]}")
    why = f"exit code {out.returncode}: {said[:300]}"
    if SPENT_UP.search(out.stdout + out.stderr):
        raise Unanswered(why)
    return None, 0.0, why


def ask(prompt: str, schema: dict, model: str = SONNET, effort: str = "medium", pictures: list[Path] = (), timeout: int = 900) -> dict:
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ANTHROPIC", "MAGNESIUM"))}
    with tempfile.TemporaryDirectory(prefix="yardstick-ask-") as cwd:
        named = [placed(Path(path), Path(cwd) / f"{n}-{Path(path).stem[:40]}{Path(path).suffix.lower()}").name for n, path in enumerate(pictures, 1)]
        if named:
            prompt += f"\n\nThese pictures are in the current folder. Read each one before you answer: {', '.join(named)}"
        command = [program(), "-p", "--model", model, "--effort", effort, "--output-format", "json", "--json-schema", json.dumps(schema),
                   "--tools", "Read" if named else "", "--strict-mcp-config", "--no-session-persistence", "--setting-sources", ""]
        if named:
            command += ["--allowedTools", "Read"]
        why = ""
        for tries in range(3):
            time.sleep(PAUSE * tries)
            try:
                answer, usd, why = answer_in(subprocess.run(command, input=prompt, capture_output=True, text=True, cwd=cwd, env=env, timeout=timeout))
            except subprocess.TimeoutExpired:
                why = f"no reply in {timeout} seconds"
                continue
            if answer is not None:
                with LOCK:
                    SPENT["calls"] += 1
                    SPENT["usd"] += usd
                return answer
    raise Unanswered(f"{model} gave no answer: {why}")


def ask_all(work, items: list, at_once: int = AT_ONCE) -> list:
    with ThreadPoolExecutor(at_once) as pool:
        return list(pool.map(work, items))


def words_in(block: dict) -> str:
    said = str(block.get("name")).endswith("__say") and (block.get("input") or {}).get("reply")
    return block.get("text", "") if block.get("type") == "text" else said or ""


@dataclass
class Reply:
    text: str = ""
    error: str = ""


class Conversation:
    def __init__(self, cwd: Path, env: dict, args: list[str], log: Path):
        self.log, self.errors = open(log, "a", encoding="utf-8"), log.with_suffix(".errors")
        command = [program(), "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--permission-prompt-tool", "stdio", *args]
        self.proc = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(self.errors, "a"), text=True, bufsize=1,
                                     start_new_session=True)
        self.guard = subprocess.Popen(["/bin/sh", "-c", ONCE_LEFT, str(self.proc.pid)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self.lines: queue.Queue = queue.Queue()
        self.background: set[str] = set()
        self.ended, self.spent = False, 0.0
        threading.Thread(target=self._read, daemon=True).start()
        self._write({"type": "control_request", "request_id": "begin", "request": {"subtype": "initialize", "hooks": None}})

    def _read(self):
        for line in self.proc.stdout:
            self.log.write(line)
            self.log.flush()
            try:
                self.lines.put(json.loads(line))
            except json.JSONDecodeError:
                continue
        self.lines.put(None)

    def _write(self, value: dict):
        self.proc.stdin.write(json.dumps(value) + "\n")
        self.proc.stdin.flush()

    def _allow(self, asked: dict):
        request = asked.get("request") or {}
        said = {"subtype": "success", "request_id": asked.get("request_id"), "response": {"behavior": "allow", "updatedInput": request.get("input") or {}}}
        if request.get("subtype") != "can_use_tool":
            said = {"subtype": "error", "request_id": asked.get("request_id"), "error": "not handled"}
        elif request.get("tool_name") == "AskUserQuestion":
            said["response"] = {"behavior": "deny", "message": NO_FORMS}
        self._write({"type": "control_response", "response": said})

    def say(self, text: str, timeout: float) -> Reply:
        self._write({"type": "user", "message": {"role": "user", "content": text}, "parent_tool_use_id": None, "session_id": "default"})
        return self._collect(timeout)

    def wait_background(self, timeout: float) -> Reply:
        if not self.background and not self.ended:
            return Reply()
        reply = self._collect(timeout, QUIET if self.background else QUIET_AFTER_RESULT)
        self.ended = False
        return reply

    def _collect(self, timeout: float, quiet: float | None = None) -> Reply:
        reply, ends, idle = Reply(), time.monotonic() + timeout, None
        while time.monotonic() < ends:
            try:
                value = self.lines.get(timeout=1)
            except queue.Empty:
                if self.proc.poll() is None:
                    if quiet is not None and not self.background:
                        idle = idle or time.monotonic()
                        if time.monotonic() - idle > quiet:
                            return reply
                    continue
                value = None
            if value is None:
                reply.error = f"Claude Code exited: {self.errors.read_text(errors='replace')[-1500:]}"
                return reply
            idle = None
            self._note(value, reply)
            if value.get("type") == "result" and quiet is None:
                said = str(value.get("result") or "")
                if value.get("is_error") and (signed_out(said) or signed_out(reply.text)):
                    raise RuntimeError(f"Claude Code is signed out: {(said or reply.text)[:500]}")
                reply.error = said or str(value.get("subtype")) if value.get("is_error") else ""
                return reply
            if value.get("type") == "result" and not self.background:
                quiet = min(quiet, QUIET_AFTER_RESULT)
        reply.error = "timed out"
        return reply

    def _note(self, value: dict, reply: Reply):
        kind, what = value.get("type"), value.get("subtype")
        if kind == "control_request":
            self._allow(value)
        elif kind == "result":
            self.spent = float(value.get("total_cost_usd") or 0)
        elif kind == "assistant" and not value.get("parent_tool_use_id"):
            reply.text += "".join(words_in(block) for block in value["message"].get("content") or [])
        elif kind == "system" and what == "background_tasks_changed":
            self.background = {str(task.get("task_id")) for task in value.get("tasks") or []}
        elif kind == "system" and what in ("task_updated", "task_notification"):
            if ((value.get("patch") or {}).get("status") or value.get("status")) in ("completed", "failed", "killed", "stopped"):
                self.background.discard(str(value.get("task_id")))
                self.ended = True

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout=20)
        except subprocess.TimeoutExpired:
            os.killpg(self.proc.pid, signal.SIGKILL)
            self.proc.wait()
        self.guard.kill()
        self.guard.communicate()
        self.log.close()
