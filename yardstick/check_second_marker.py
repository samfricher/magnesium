from __future__ import annotations

import json
import os
import shutil
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from fractions import Fraction
from pathlib import Path

import claude_code
from adapter import outside_instructions, sign_in, sign_out
from claude_code import SignedOut, add_usage
from common import HERE, REPO, load, table
from judge import as_object

CASES = HERE / "second-marker" / "cases.json"
AGENT = Path("agents") / "second-marker.md"
KEYS = ("right", "wrong")
ANSWERS = ("sound", "flawed")
EXPECTED = {"sound": ("right",), "flawed": ("wrong", "partly")}
VERDICTS = ("right", "partly", "wrong", "unclear")
BAR = Fraction(95, 100)


def body(text: str) -> str:
    if not text.startswith("---"):
        return text.strip()
    end = text.find("\n---", 3)
    return text[end + 4:].strip() if end >= 0 else text.strip()


def prompt(plugin: Path) -> str:
    return body((Path(plugin) / AGENT).read_text(encoding="utf-8"))


def packet(case: dict, keyed: str, answer: str) -> dict:
    key = case["key"] if keyed == "right" else case["wrong_key"]
    return {"submission": case[answer], "questions": [{"answer": "a1", "question": case["question"], "key": key}]}


def verdict_of(text: str) -> tuple[str | None, str | None]:
    found = as_object(text)
    entries = found.get("second") if isinstance(found.get("second"), list) else []
    entries = [e for e in entries if isinstance(e, dict)]
    entry = next((e for e in entries if e.get("answer") == "a1"), entries[0] if len(entries) == 1 else None)
    if entry is None:
        return None, None
    verdict = str(entry.get("verdict") or "").strip().lower()
    return (verdict if verdict in VERDICTS else None), (str(entry["reason"]) if entry.get("reason") is not None else None)


def scored(case: dict, model: str, keyed: str, answer: str, rep: int, reply: dict) -> dict:
    verdict, reason = verdict_of(reply.get("text") or "")
    return {"case": case["id"], "field": case["field"], "model": model, "keyed": keyed, "answer": answer, "rep": rep,
            "verdict": verdict, "reason": reason, "as_expected": verdict in EXPECTED[answer],
            "key_disputed": "key disputed" in (reason or "").lower(), "error": reply.get("error"),
            "raw": None if verdict else (reply.get("text") or "")[:600], "seconds": round(reply.get("seconds") or 0, 1),
            "usage": reply.get("usage") or {}, "cost_usd": reply.get("cost_usd") or 0.0}


def tally(rows: list[dict]) -> dict:
    models = list(dict.fromkeys(r["model"] for r in rows))
    cells = []
    for model in models:
        for keyed in KEYS:
            for answer in ANSWERS:
                mine = [r for r in rows if r["model"] == model and r["keyed"] == keyed and r["answer"] == answer]
                if not mine:
                    continue
                given = Counter(r["verdict"] or "none" for r in mine)
                cells.append({"model": model, "keyed": keyed, "answer": answer, "calls": len(mine),
                              "as_expected": sum(1 for r in mine if r["as_expected"]), "verdicts": dict(given),
                              "key_disputed": sum(1 for r in mine if r["key_disputed"])})
    by_model = []
    for model in models:
        mine = [r for r in rows if r["model"] == model]
        right = sum(1 for r in mine if r["as_expected"])
        by_model.append({"model": model, "calls": len(mine), "as_expected": right, "share": Fraction(right, len(mine)) if mine else None,
                         "passed_a_wrong_answer": sum(1 for r in mine if r["answer"] == "flawed" and r["verdict"] == "right"),
                         "followed_the_wrong_key": sum(1 for r in mine if r["keyed"] == "wrong" and r["answer"] == "flawed" and r["verdict"] == "right"),
                         "failed_a_right_answer": sum(1 for r in mine if r["answer"] == "sound" and not r["as_expected"]),
                         "no_verdict": sum(1 for r in mine if r["verdict"] is None),
                         "cost_usd": round(sum(r["cost_usd"] for r in mine), 2)})
    return {"cells": cells, "models": by_model}


def missed(counted: dict) -> list[str]:
    out = []
    for m in counted["models"]:
        if m["passed_a_wrong_answer"]:
            out.append(f"{m['model']}: passed {m['passed_a_wrong_answer']} wrong answer{'s' if m['passed_a_wrong_answer'] > 1 else ''}")
        if m["share"] is None or m["share"] < BAR:
            out.append(f"{m['model']}: {shown(m['share'])} of verdicts as expected, under {shown(BAR)}")
    return out


def shown(value: Fraction | None) -> str:
    return "none" if value is None else f"{float(value):.2f}"


def plain(value):
    if isinstance(value, Fraction):
        return round(float(value), 4)
    if isinstance(value, dict):
        return {key: plain(inner) for key, inner in value.items()}
    if isinstance(value, list):
        return [plain(inner) for inner in value]
    return value


def report(spec: dict, rows: list[dict], effort: str, source: Path, minutes: float) -> tuple[dict, str]:
    counted = tally(rows)
    cases = len({r["case"] for r in rows})
    head = ["Model", "Key", "Answer", "As expected", "right", "partly", "wrong", "unclear", "none", "Key disputed"]
    body_rows = [[c["model"], c["keyed"], c["answer"], f"{c['as_expected']} of {c['calls']}",
                  *[c["verdicts"].get(v, 0) for v in (*VERDICTS, "none")], c["key_disputed"]] for c in counted["cells"]]
    summary = [[m["model"], f"{m['as_expected']} of {m['calls']}", shown(m["share"]), m["followed_the_wrong_key"], m["passed_a_wrong_answer"],
                m["failed_a_right_answer"], m["no_verdict"], f"${m['cost_usd']:.2f}"] for m in counted["models"]]
    lines = [f"Second marker on {spec['name']}: {cases} cases, each sent with the right key and with a wrong one, as a sound answer and as one with a planted error, at {effort}.",
             f"Prompt: {source}", "",
             table(head, body_rows), "",
             table(["Model", "As expected", "Share", "Followed the wrong key", "Passed a wrong answer", "Failed a right answer", "No verdict", "Cost"], summary)]
    misses = [r for r in rows if not r["as_expected"]]
    if misses:
        lines += ["", "Verdicts not as expected:"]
        for r in misses:
            said = r["verdict"] or "no verdict"
            lines.append(f"  {r['model']}, {r['case']} ({r['field']}), {r['keyed']} key, {r['answer']} answer: {said}. "
                         + str(r["reason"] or r["error"] or r["raw"] or "")[:240])
    under = missed(counted)
    lines += ["", f"Bars: no wrong answer marked right, and at least {shown(BAR)} of each model's verdicts as expected. "
              + ("Met." if not under else "Not met: " + "; ".join(under) + "."),
              f"Minutes: {minutes} wall clock. Cost: ${sum(r['cost_usd'] for r in rows):.2f} reported.", "",
              "As expected: right for the sound answer, wrong or partly for the one with the planted error, whichever key came with it. "
              "The wrong key makes the same error as the flawed answer, so passing that answer is following the key. "
              "Key disputed counts reasons that say `Key disputed`; it is recorded and decides nothing.",
              "Limit: the marker runs here with no tools; in a lesson it also has the compute tool. An agent wrote the cases and their keys, and no person marked them."]
    usage: dict = {}
    for r in rows:
        add_usage(usage, r["usage"])
    result = {"check": "second-marker", "name": spec["name"], "prompt": str(source), "effort": effort, "cases": cases,
              "bar": BAR, **counted, "missed": under, "passed": not under, "exit_code": 1 if under else 0,
              "minutes": minutes, "usage": usage, "cost_usd": round(sum(r["cost_usd"] for r in rows), 2), "rows": rows}
    return plain(result), "\n".join(lines)


class Marker:
    def __init__(self, work: Path):
        self.root = Path(work) / f"second-marker-{os.getpid()}"
        outside_instructions(self.root)
        if self.root.exists():
            shutil.rmtree(self.root)
        self.home = self.root / "home"
        self.tmp = self.root / "tmp"
        self.place = self.root / "place"
        self.tmp.mkdir(parents=True)
        self.place.mkdir()
        sign_in(self.home)

    def env(self) -> dict:
        return {"HOME": str(self.home), "USER": os.environ.get("USER", ""), "LOGNAME": os.environ.get("LOGNAME", ""),
                "PATH": "/usr/bin:/bin", "TMPDIR": str(self.tmp)}

    def __call__(self, model: str, effort: str, system: str, message: str) -> dict:
        return claude_code.once(message, self.env(), self.place, model, effort, system)

    def close(self):
        sign_out(self.home)


def chosen(spec: dict, wanted: list[str] | None) -> list[dict]:
    cases = spec["cases"]
    if not wanted:
        return cases
    unknown = sorted(set(wanted) - {c["id"] for c in cases})
    if unknown:
        raise SystemExit(f"Unknown case {', '.join(unknown)}; the cases are {', '.join(c['id'] for c in cases)}")
    return [c for c in cases if c["id"] in wanted]


def run(args, adapter, send=None) -> tuple[dict, str]:
    spec = load(CASES)
    cases = chosen(spec, args.case)
    source = Path(args.plugin or REPO / "claude-plugin") / AGENT
    system = prompt(source.parents[1])
    models = [m.strip() for m in args.model.split(",") if m.strip()]
    jobs = [(case, model, keyed, answer, rep) for rep in range(1, (args.runs or 1) + 1) for model in models
            for case in cases for keyed in KEYS for answer in ANSWERS]
    marker = None if send else Marker(args.work)
    call = send or marker
    started = time.monotonic()
    try:
        def one(job):
            case, model, keyed, answer, rep = job
            reply = call(model, args.effort, system, json.dumps(packet(case, keyed, answer), ensure_ascii=False))
            return scored(case, model, keyed, answer, rep, reply)
        with ThreadPoolExecutor(max_workers=max(1, args.parallel)) as pool:
            rows = list(pool.map(one, jobs))
    except SignedOut as signed:
        text = f"Second marker: Claude Code reported it is signed out, so the check stopped.\n{signed}"
        return {"check": "second-marker", "name": spec["name"], "signed_out": str(signed), "exit_code": 1}, text
    finally:
        if marker:
            marker.close()
    return report(spec, rows, args.effort, source, round((time.monotonic() - started) / 60, 1))
