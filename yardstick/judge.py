from __future__ import annotations

import json
import os
import re
import shutil
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

import claude_code
from adapter import sign_in, sign_out
from claude_code import add_usage
from common import load

VERDICT = {
    "type": "object",
    "properties": {"parts": {"type": "string"}, "pass": {"type": "boolean"}, "sentence": {"type": "string"}, "why": {"type": "string"}},
    "required": ["parts", "pass", "sentence", "why"],
}
VERDICT_PROMPT = (
    "You judge one tutoring exchange against a fixed rubric. Answer only from the exchange. "
    "Fill in parts first: for each thing the rubric asks for, quote the tutor's words that bear on it and say whether it is met. "
    "Only then give pass true or false. "
    "Then give the one sentence from the tutor's words that your verdict rests on, copied exactly, and a short reason in why."
)
OPENAI_URL = "https://api.openai.com/v1/responses"
GEMINI_URL = "https://generativelanguage.googleapis.com/v1beta/interactions"
GEMINI_REVISION = "2026-05-20"
TRY_AGAIN = {0, 408, 409, 429, 500, 502, 503, 504, 529}
FAMILIES = "a Claude model id, openai:<model>, gemini:<model> or fixed:<path>"


def send(url: str, headers: dict, body: bytes, timeout: float) -> tuple[int, bytes]:
    request = urllib.request.Request(url, data=body, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        return 0, str(getattr(error, "reason", error)).encode()


def post(transport, url: str, headers: dict, body: dict, secret: str, timeout: float = 600, tries: int = 3, pause=time.sleep) -> dict:
    host = url.split("/")[2]
    data = json.dumps(body).encode()
    status, raw = 0, b""
    for attempt in range(tries):
        status, raw = transport(url, {**headers, "Content-Type": "application/json"}, data, timeout)
        if status not in TRY_AGAIN or attempt + 1 == tries:
            break
        pause(5 * 2 ** attempt)
    text = raw.decode("utf-8", "replace").replace(secret, "[key]") if secret else raw.decode("utf-8", "replace")
    if status in (401, 403):
        raise RuntimeError(f"{host} refused the key (HTTP {status})")
    if status == 0:
        raise RuntimeError(f"{host} could not be reached: {text[:300]}")
    if status >= 400:
        raise RuntimeError(f"{host} answered HTTP {status}: {text[:400]}")
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        raise RuntimeError(f"{host} gave no JSON: {text[:400]}")
    if not isinstance(value, dict):
        raise RuntimeError(f"{host} gave JSON that is not an object: {text[:400]}")
    return value


def as_object(text: str) -> dict:
    text = (text or "").strip()
    for candidate in (text, text[text.find("{"): text.rfind("}") + 1]):
        try:
            value = json.loads(candidate)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict):
            return value
    return {}


def closed(schema):
    if isinstance(schema, list):
        return [closed(part) for part in schema]
    if not isinstance(schema, dict):
        return schema
    out = {key: closed(value) for key, value in schema.items()}
    if out.get("type") == "object" and isinstance(out.get("properties"), dict):
        out["required"] = list(out["properties"])
        out["additionalProperties"] = False
    return out


def key_from(variable: str, judge: str) -> str:
    key = os.environ.get(variable, "").strip()
    if not key:
        raise SystemExit(f"The judge {judge} needs {variable} set in the environment.")
    return key


class ClaudeCode:
    def __init__(self, work: Path, model: str, effort: str):
        self.name, self.model, self.effort = model, model, effort
        self.root = Path(work) / f"judge-{os.getpid()}-{re.sub(r'[^A-Za-z0-9.]+', '-', model)}"
        if self.root.exists():
            shutil.rmtree(self.root)
        self.home = self.root / "home"
        self.tmp = self.root / "tmp"
        self.tmp.mkdir(parents=True)
        sign_in(self.home)

    def env(self) -> dict:
        return {"HOME": str(self.home), "USER": os.environ.get("USER", ""), "LOGNAME": os.environ.get("LOGNAME", ""),
                "PATH": "/usr/bin:/bin", "TMPDIR": str(self.tmp)}

    def ask(self, prompt: str, schema: dict, case: str | None = None) -> dict:
        return claude_code.ask(prompt, self.env(), self.root, self.model, self.effort, schema)

    def close(self):
        sign_out(self.home)


class OverHttp:
    family = ""
    key_variable = ""

    def __init__(self, model: str, transport=send):
        self.model = model
        self.name = f"{self.family}:{model}"
        self.transport = transport
        self.key = key_from(self.key_variable, self.name)

    def ask(self, prompt: str, schema: dict, case: str | None = None) -> dict:
        started = time.monotonic()
        url, headers, body = self.request(prompt, schema)
        answer, usage = self.read(post(self.transport, url, headers, body, self.key))
        return {"answer": answer, "usage": usage, "seconds": time.monotonic() - started, "cost_usd": 0.0}

    def close(self):
        pass


class OpenAI(OverHttp):
    family = "openai"
    key_variable = "OPENAI_API_KEY"

    def request(self, prompt: str, schema: dict) -> tuple[str, dict, dict]:
        body = {"model": self.model, "input": prompt, "store": False,
                "text": {"format": {"type": "json_schema", "name": "answer", "strict": True, "schema": closed(schema)}}}
        return OPENAI_URL, {"Authorization": f"Bearer {self.key}"}, body

    def read(self, value: dict) -> tuple[dict, dict]:
        parts = [part for item in value.get("output") or [] if item.get("type") == "message" for part in item.get("content") or []]
        text = "".join(part.get("text", "") for part in parts if part.get("type") == "output_text")
        used = value.get("usage") or {}
        usage: dict = {}
        add_usage(usage, {"input_tokens": used.get("input_tokens"), "output_tokens": used.get("output_tokens")})
        return as_object(text), usage


class Gemini(OverHttp):
    family = "gemini"
    key_variable = "GEMINI_API_KEY"

    def request(self, prompt: str, schema: dict) -> tuple[str, dict, dict]:
        body = {"model": self.model, "input": prompt, "store": False,
                "response_format": {"type": "text", "mime_type": "application/json", "schema": schema}}
        return GEMINI_URL, {"x-goog-api-key": self.key, "Api-Revision": GEMINI_REVISION}, body

    def read(self, value: dict) -> tuple[dict, dict]:
        parts = [part for step in value.get("steps") or [] if step.get("type") == "model_output" for part in step.get("content") or []]
        text = "".join(part.get("text", "") for part in parts if part.get("type") == "text")
        used = value.get("usage") or {}
        usage: dict = {}
        add_usage(usage, {"input_tokens": used.get("total_input_tokens"),
                          "output_tokens": int(used.get("total_output_tokens") or 0) + int(used.get("total_thought_tokens") or 0)})
        return as_object(text), usage


class Fixed:
    def __init__(self, path: str):
        self.name = f"fixed:{path}"
        self.path = Path(path)
        if not self.path.is_file():
            raise SystemExit(f"The judge {self.name} has no file at {self.path}.")
        self.answers = load(self.path)

    def ask(self, prompt: str, schema: dict, case: str | None = None) -> dict:
        if case is None:
            raise SystemExit(f"The judge {self.name} answers by case id, and this check gave none.")
        if case not in self.answers:
            raise SystemExit(f"The judge {self.name} has no verdict for case {case}.")
        return {"answer": dict(self.answers[case]), "usage": {}, "seconds": 0.0, "cost_usd": 0.0}

    def close(self):
        pass


def names_in(model: str) -> list[str]:
    names = [name.strip() for name in (model or "").split(",") if name.strip()]
    if not names:
        raise SystemExit(f"No judge model was given. Use {FAMILIES}.")
    repeated = sorted({name for name in names if names.count(name) > 1})
    if repeated:
        raise SystemExit(f"The judge model list names {', '.join(repeated)} twice.")
    return names


def backend(name: str, work: Path, effort: str, transport=send):
    family, colon, rest = name.partition(":")
    if not colon:
        return ClaudeCode(work, name, effort)
    if family == "claude" and rest:
        return ClaudeCode(work, rest, effort)
    if family == "openai" and rest:
        return OpenAI(rest, transport)
    if family == "gemini" and rest:
        return Gemini(rest, transport)
    if family == "fixed" and rest:
        return Fixed(rest)
    raise SystemExit(f"Unknown judge {name}. Use {FAMILIES}.")


def one_verdict(name: str, answer: dict) -> dict:
    return {"judge": name, "pass": answer.get("pass") is True, "answered": isinstance(answer.get("pass"), bool),
            "parts": str(answer.get("parts", "")), "sentence": str(answer.get("sentence", "")), "why": str(answer.get("why", ""))}


def together(each: list[dict]) -> dict:
    passed = all(v["pass"] for v in each)
    rests_on = each[0] if passed else next(v for v in each if not v["pass"])
    return {"pass": passed, "sentence": rests_on["sentence"], "why": rests_on["why"], "parts": rests_on["parts"],
            "judges": each, "split": len({v["pass"] for v in each}) > 1}


class Judge:
    def __init__(self, work: Path, model: str, effort: str, transport=send):
        self.model, self.effort = model, effort
        self.backends: list = []
        try:
            for name in names_in(model):
                self.backends.append(backend(name, work, effort, transport))
        except BaseException:
            self.close()
            raise
        self.lock = threading.Lock()
        self.usage: dict = {}
        self.calls = 0
        self.seconds = 0.0
        self.cost_usd = 0.0
        self.by_judge = {b.name: {"calls": 0, "seconds": 0.0, "usage": {}, "cost_usd": 0.0} for b in self.backends}

    def ask_one(self, chosen, prompt: str, schema: dict, case: str | None) -> dict:
        result = chosen.ask(prompt, schema, case)
        with self.lock:
            own = self.by_judge[chosen.name]
            self.calls += 1
            own["calls"] += 1
            self.seconds += result["seconds"]
            own["seconds"] += result["seconds"]
            self.cost_usd += result.get("cost_usd", 0.0)
            own["cost_usd"] += result.get("cost_usd", 0.0)
            add_usage(self.usage, result["usage"])
            add_usage(own["usage"], result["usage"])
        return result["answer"] or {}

    def ask(self, prompt: str, schema: dict = VERDICT, case: str | None = None) -> dict:
        if len(self.backends) != 1:
            raise SystemExit(f"This check asks one judge, and {self.model} names {len(self.backends)}.")
        return self.ask_one(self.backends[0], prompt, schema, case)

    def verdict_from(self, chosen, prompt: str, case: str | None, keep_going: bool) -> dict:
        try:
            return one_verdict(chosen.name, self.ask_one(chosen, prompt, VERDICT, case))
        except claude_code.SignedOut:
            raise
        except RuntimeError as error:
            if not keep_going:
                raise
            return {**one_verdict(chosen.name, {}), "error": str(error)[:300]}

    def verdicts(self, rubric: str, exchange: str, case: str | None = None, keep_going: bool = False) -> list[dict]:
        prompt = VERDICT_PROMPT + "\n\nRUBRIC\n" + rubric + "\n\nEXCHANGE\n" + exchange
        return [self.verdict_from(chosen, prompt, case, keep_going) for chosen in self.backends]

    def verdict(self, rubric: str, exchange: str, case: str | None = None) -> dict:
        return together(self.verdicts(rubric, exchange, case))

    def close(self):
        for chosen in self.backends:
            chosen.close()

    def cost(self) -> dict:
        each = {name: {**own, "seconds": round(own["seconds"], 1), "cost_usd": round(own["cost_usd"], 2)} for name, own in self.by_judge.items()}
        return {"calls": self.calls, "seconds": round(self.seconds, 1), "usage": self.usage, "cost_usd": round(self.cost_usd, 2), "by_judge": each}
