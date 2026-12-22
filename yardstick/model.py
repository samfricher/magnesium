from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SONNET, OPUS = "claude-sonnet-5-6", "claude-opus-5-6"
AT_ONCE = 8
SPENT = {"calls": 0, "usd": 0.0}
LOCK = threading.Lock()


class Unanswered(RuntimeError):
    pass


def program() -> str:
    found = shutil.which("claude") or str(Path.home() / ".local/bin/claude")
    if not Path(found).exists():
        raise SystemExit("Claude Code is not on the PATH")
    return found


def placed(path: Path, copy: Path) -> Path:
    if copy.suffix in (".heic", ".heif") and shutil.which("sips"):
        jpeg = copy.with_suffix(".jpg")
        if subprocess.run(["sips", "-s", "format", "jpeg", str(path), "--out", str(jpeg)], capture_output=True).returncode == 0:
            return jpeg
    shutil.copy(path, copy)
    return copy


def ask(prompt: str, schema: dict, model: str = SONNET, effort: str = "medium", files: list[Path] = (), timeout: int = 900) -> dict:
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ANTHROPIC", "MAGNESIUM"))}
    with tempfile.TemporaryDirectory(prefix="yardstick-ask-") as cwd:
        named = []
        for n, path in enumerate(files, 1):
            copy = placed(Path(path), Path(cwd) / f"page-{n}{Path(path).suffix.lower()}")
            named.append(copy.name)
        if named:
            prompt += f"\n\nThese files are in the current folder. Read each one before you answer: {', '.join(named)}"
        command = [program(), "-p", "--model", model, "--effort", effort, "--output-format", "json", "--json-schema", json.dumps(schema),
                   "--tools", "Read" if named else "", "--strict-mcp-config", "--no-session-persistence", "--setting-sources", ""]
        if named:
            command += ["--allowedTools", "Read"]
        why = ""
        for _ in range(3):
            try:
                out = subprocess.run(command, input=prompt, capture_output=True, text=True, cwd=cwd, env=env, timeout=timeout)
                value = json.loads(out.stdout)
                answer = value.get("structured_output") or json.loads(value["result"])
            except (subprocess.TimeoutExpired, json.JSONDecodeError, KeyError, TypeError) as error:
                why = repr(error)[:200]
                continue
            with LOCK:
                SPENT["calls"] += 1
                SPENT["usd"] += value.get("total_cost_usd") or 0.0
            return answer
    raise Unanswered(f"{model} gave no answer: {why}")


def ask_all(work, items: list, at_once: int = AT_ONCE) -> list:
    with ThreadPoolExecutor(at_once) as pool:
        return list(pool.map(work, items))


def shape(**fields) -> dict:
    return {"type": "object", "additionalProperties": False, "required": list(fields), "properties": fields}
