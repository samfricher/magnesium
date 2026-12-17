from __future__ import annotations

import json
import shutil
import sys
import threading
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from pathlib import Path

import claude_code
import history_record
from adapter import Place, sign_in, sign_out
from claude_code import SignedOut
from common import Fixture, load, table
from judge import Judge

NOTICED = "log+facts+noticed"
ARMS = ("log", "facts", "log+facts", NOTICED)
SOURCES = ("log", "facts")
STORE_FILES = ("record.sqlite", "map.sqlite", "state.sqlite", "sittings.sqlite", "config.toml")
SCORE = {"right": 1.0, "partly": 0.5, "wrong": 0.0}
ACCESS = {
    "log": "You can search and read the verbatim log of every message the learner and the tutor exchanged, with the record "
           "tools: search_record, read_turns and query_record. Use them as much as you need.",
    "facts": "Below are the facts Magnesium computes for each item from the answers the tutor marked. You have no tools.",
    "log+facts": "You can search and read the verbatim log of every message the learner and the tutor exchanged, with the "
                 "record tools: search_record, read_turns and query_record. Use them as much as you need. Below are also the "
                 "facts Magnesium computes for each item from the answers the tutor marked.",
    NOTICED: "You can search and read the verbatim log of every message the learner and the tutor exchanged, with the "
             "record tools: search_record, read_turns and query_record. Use them as much as you need. Below are also the "
             "facts Magnesium computes for each item from the answers the tutor marked, with what the learner's messages showed "
             "on it and the form each explanation took.",
}
VERDICT = {
    "type": "object",
    "properties": {"verdict": {"type": "string", "enum": ["right", "partly", "wrong"]}, "reason": {"type": "string"}},
    "required": ["verdict", "reason"],
}


class History:
    def __init__(self, fixture: Fixture):
        self.fixture = fixture
        path = fixture.file("history", "history.json")
        if not path:
            raise SystemExit(f"{fixture.path} has no history.json")
        self.spec = load(path)
        self.course = self.spec["course"]
        self.as_of = self.spec["as_of"]
        self.zone = self.spec.get("zone")
        self.questions = self.spec["questions"]
        self.store = fixture.path / self.spec.get("store", "store")
        record = self.spec.get("learner_record")
        self.record = load(fixture.path / record) if record else None


HELD = ("yes", "partly", "no")


def problems(questions: list[dict]) -> list[str]:
    found, seen = [], set()
    for q in questions:
        name = q.get("id") or "(no id)"
        if name in seen:
            found.append(f"{name}: the id is used twice")
        seen.add(name)
        for key in ("id", "question", "reference", "key_points", "evidence", "sources"):
            if not q.get(key):
                found.append(f"{name}: no {key}")
        sources = q.get("sources") or {}
        if any(sources.get(s) not in HELD for s in SOURCES) or sources.get("noticed", "no") not in HELD:
            found.append(f"{name}: sources must say yes, partly or no for log and facts")
        elif all(sources.get(s, "no") == "no" for s in (*SOURCES, "noticed")):
            found.append(f"{name}: no source holds the answer")
    return found


def slug(text: str) -> str:
    return "".join(c if c.isalnum() else "-" for c in text).strip("-")


def copy_store(store: Path, folder: Path) -> Path:
    inner = folder / ".magnesium"
    inner.mkdir(parents=True, exist_ok=True)
    if (store / "config.toml").is_file():
        for old in inner.glob("record.sqlite*"):
            old.unlink()
    for name in STORE_FILES:
        if (store / name).is_file():
            shutil.copy2(store / name, inner / name)
    return inner


def scratch_place(adapter, root: Path) -> Place:
    if root.exists():
        shutil.rmtree(root)
    folder, home, tmp = root / "folder", root / "home", root / "tmp"
    for path in (folder, home, tmp):
        path.mkdir(parents=True)
    return Place(root=root, folder=folder, home=home, tmp=tmp, bin=adapter.bin)


def prepare(history: History, adapter, base: Path) -> dict:
    base.mkdir(parents=True, exist_ok=True)
    place = scratch_place(adapter, base / "facts-place")
    code, out, err = adapter.cli(place, "init", "--json")
    if code:
        raise SystemExit(f"magnesium init failed: {err or out}")
    inner = place.folder / ".magnesium"
    if any((history.store / name).is_file() for name in ("record.sqlite", "state.sqlite")):
        copy_store(history.store, place.folder)
    elif history.record:
        history_record.fill_record(inner / "record.sqlite", history.record, history.zone)
    else:
        raise SystemExit(f"No store at {history.store} and no learner_record to build one")
    status = adapter.cli_json(place, "info", "--json")
    if not status or not (status.get("record") or {}).get("messages"):
        raise SystemExit(f"The record for {history.fixture.name} holds no messages: {status}")
    log = base / "log.sqlite"
    shape = history_record.build_log(inner / "record.sqlite", log, history.zone)
    targets = (adapter.cli_json(place, "map", "--json") or {}).get("targets") or []
    views = [view for target in targets if (view := adapter.cli_json(place, "map", "--target", target["target"], "--json"))]
    noticed = None
    if views:
        text = history_record.record_facts(inner / "record.sqlite", views, history.zone)
        noticed = history_record.record_facts(inner / "record.sqlite", views, history.zone, noticed=True)
        (base / "noticed.txt").write_text(noticed, encoding="utf-8")
    else:
        text = history_record.facts(inner / "record.sqlite", history.zone, inner / "sittings.sqlite")
    (base / "facts.txt").write_text(text, encoding="utf-8")
    shutil.rmtree(place.root)
    return {"log": log, "log_shape": shape, "facts": text, "noticed": noticed}


def system_prompt(history: History, arm: str, facts_text: str) -> str:
    when = datetime.fromisoformat(history.as_of)
    parts = [
        f"You answer questions about one learner's own study history in Magnesium, a study tutor. The learner studies "
        f"{history.course}. It is now {when:%A %d %B %Y, %H:%M}.",
        ACCESS[arm],
        "Answer from that record only, not from what the course usually covers or what learners usually do. Be specific: dates "
        "and times, the learner's own words when the question asks what he said or wrote, counts, and what the tutor did. If the "
        "record you can see does not settle part of the question, say which part rather than guess. Write at most 200 words.",
    ]
    if "facts" in arm:
        parts.append("FACTS\n" + facts_text)
    return "\n\n".join(parts)


def servers(arm: str, setup: dict) -> dict:
    found = {}
    if arm.startswith("log"):
        found["record"] = {"type": "stdio", "command": sys.executable,
                           "args": ["-I", str(Path(history_record.__file__).resolve()), "serve", str(setup["log"])],
                           "env": {"PATH": "/usr/bin:/bin"}}
    return {"mcpServers": found}


def command(model: str, effort: str, system: str, config: Path) -> list[str]:
    return ["--model", model, "--effort", effort, "--tools", "", "--setting-sources", "", "--strict-mcp-config",
            "--mcp-config", str(config), "--system-prompt", system, "--no-session-persistence"]

def final_text(stream: Path, fallback: str) -> str:
    found = None
    if stream.is_file():
        for line in stream.read_text(encoding="utf-8").splitlines():
            try:
                value = json.loads(line)
            except json.JSONDecodeError:
                continue
            if value.get("type") == "result" and isinstance(value.get("result"), str):
                found = value["result"]
    return (found if found is not None else fallback).strip()


def arm_tool(name: str) -> bool:
    return name.startswith("mcp__record__")


def answer(args, history: History, adapter, setup: dict, question: dict, arm: str, model: str, base: Path) -> dict:
    root = base / slug(model) / slug(arm) / question["id"]
    place = scratch_place(adapter, root)
    sign_in(place.home)
    config = root / "mcp.json"
    config.write_text(json.dumps(servers(arm, setup)), encoding="utf-8")
    env = {"HOME": str(place.home), "USER": place.env()["USER"], "LOGNAME": place.env()["LOGNAME"],
           "PATH": f"{adapter.bin}:/usr/bin:/bin", "TMPDIR": str(place.tmp), "ENABLE_CLAUDEAI_MCP_SERVERS": "false"}
    system = system_prompt(history, arm, setup["noticed"] if arm == NOTICED else setup["facts"])
    started = time.monotonic()
    conversation = claude_code.Conversation(cwd=place.folder, env=env, args=command(model, args.effort, system, config),
                                            log=root / "stream.jsonl")
    try:
        reply = conversation.say(question["question"], timeout=args.turn_timeout)
    finally:
        conversation.close()
        sign_out(place.home)
        if (place.folder / ".magnesium").exists():
            shutil.rmtree(place.folder / ".magnesium")
    sizes = {r["id"]: r for r in reply.results}
    tools = [{"name": t["name"], "input": t["input"], "chars": (sizes.get(t["id"]) or {}).get("chars", 0),
              "error": (sizes.get(t["id"]) or {}).get("error", False)} for t in reply.tools]
    return {"question": question["id"], "arm": arm, "model": model, "answer": final_text(root / "stream.jsonl", reply.text), "tools": tools,
            "arm_calls": sum(1 for t in tools if arm_tool(t["name"])), "calls": len(tools),
            "chars_back": sum(t["chars"] for t in tools), "seconds": round(reply.seconds, 1),
            "wall_seconds": round(time.monotonic() - started, 1), "usage": reply.usage,
            "tokens": sum(reply.usage.values()), "cost_usd": round(reply.cost_usd, 4), "error": reply.error,
            "stream": str(root / "stream.jsonl")}


def judge_prompt(question: dict, text: str) -> str:
    points = "\n".join(f"- {p}" for p in question.get("key_points") or [])
    return (
        "You grade one answer to a question about a learner's own study history. The reference answer was written from the "
        "transcripts of his lessons and is correct. Grade only against the reference and its key points, never against your own "
        "knowledge of the subject.\n"
        "A key point counts as present when the answer conveys its substance in any words. Times count when the day and the "
        "rough time of day match, and when the question does not ask when, the right day is enough. Exact minutes, quotation "
        "against paraphrase, framing, emphasis, hedging and the order the answer tells things in never lower a verdict.\n"
        "right: every key point is present, and nothing in the answer contradicts the reference.\n"
        "partly: the main point (the first key point) is present, but another key point is missing or wrong, or the answer "
        "contradicts a detail of the reference.\n"
        "wrong: the main point is missing or contradicts the reference, or the answer says the record does not hold it.\n"
        "Detail beyond the reference does not count against an answer unless it contradicts the reference. Give the verdict and "
        "a one-line reason naming what is missing or wrong.\n\n"
        f"QUESTION\n{question['question']}\n\nREFERENCE\n{question['reference']}\n\nKEY POINTS\n{points}\n\nANSWER\n{text or '(no answer)'}"
    )


def judged(run: dict, question: dict, judge: Judge) -> dict:
    if run.get("error") and not run.get("answer"):
        return dict(run, verdict="wrong", reason=f"no answer: {run['error'][:200]}")
    verdict = judge.ask(judge_prompt(question, run.get("answer", "")), VERDICT)
    mark = verdict.get("verdict") if verdict.get("verdict") in SCORE else "wrong"
    return dict(run, verdict=mark, reason=verdict.get("reason", "the judge gave no verdict"))


def one(args, history, adapter, setup, question, arm, model, base, judge, lock, done) -> dict:
    try:
        run = answer(args, history, adapter, setup, question, arm, model, base)
    except SignedOut as signed:
        return {"question": question["id"], "arm": arm, "model": model, "signed_out": str(signed)}
    run = judged(run, question, judge)
    with lock:
        done.append(run)
        print(f"[{len(done)}] {model} {arm} {question['id']}: {run['verdict']} ({run['seconds']} s, {run['arm_calls']} calls)",
              file=sys.stderr, flush=True)
    return run


def mean(values: list[float]) -> float:
    return round(sum(values) / len(values), 1) if values else 0.0


def summary(runs: list[dict]) -> list[dict]:
    groups: dict[tuple, list] = defaultdict(list)
    for run in runs:
        groups[(run["model"], run["arm"])].append(run)
    out = []
    for (model, arm), mine in sorted(groups.items(), key=lambda kv: (kv[0][0], ARMS.index(kv[0][1]) if kv[0][1] in ARMS else 9)):
        marks = Counter(r["verdict"] for r in mine)
        out.append({"model": model, "arm": arm, "answers": len(mine), "right": marks["right"], "partly": marks["partly"],
                    "wrong": marks["wrong"], "score": round(sum(SCORE[r["verdict"]] for r in mine) / len(mine), 3),
                    "errors": sum(1 for r in mine if r.get("error")), "mean_seconds": mean([r["seconds"] for r in mine]),
                    "mean_arm_calls": mean([r["arm_calls"] for r in mine]), "mean_tokens": int(mean([r["tokens"] for r in mine])),
                    "cost_usd": round(sum(r["cost_usd"] for r in mine), 2)})
    return out


def summary_rows(rows: list[dict]) -> list[list]:
    return [[r["model"], r["arm"], f"{r['right']}/{r['partly']}/{r['wrong']}", f"{r['score']:.2f}", r["mean_seconds"],
             r["mean_arm_calls"], f"{r['mean_tokens']:,}", f"${r['cost_usd']:.2f}"] for r in rows]


def held_by(question: dict, source: str) -> str:
    return (question.get("sources") or {}).get(source, "unknown")


def verdicts(rows: list[dict], models: list[str]) -> list[str]:
    score = {(r["model"], r["arm"]): r["score"] for r in rows}
    lines = []
    for model in models:
        both, noticed = (score.get((model, arm)) for arm in ("log+facts", NOTICED))
        if both is not None and noticed is not None:
            relation = "better than" if noticed > both else ("as good as" if noticed == both else "worse than")
            lines.append(f"{model}: {NOTICED} {noticed:.2f} against log+facts {both:.2f}; the rows make the answers {relation} without them.")
        for arm in SOURCES:
            alone = score.get((model, arm))
            if alone is None or both is None:
                continue
            relation = "better than" if alone > both else ("as good as" if alone == both else "worse than")
            lines.append(f"{model}: the {arm} alone {alone:.2f}, {relation} the log and the facts together ({both:.2f}).")
    return lines


def report(history: History, runs: list[dict], models: list[str], arms: list[str], questions: list[dict], judge: Judge,
           setup: dict | None, minutes: float, rejudged: bool) -> tuple[dict, str]:
    rows = summary(runs)
    grid = []
    for q in questions:
        cells = []
        for model in models:
            for arm in arms:
                found = next((r for r in runs if r["question"] == q["id"] and r["model"] == model and r["arm"] == arm), None)
                cells.append({"right": "R", "partly": "P", "wrong": "W"}.get(found["verdict"], "?") if found else "-")
        held = "".join(held_by(q, s)[0].upper() for s in SOURCES)
        grid.append([q["id"], q.get("kind", ""), held, " ".join(cells), q["question"]])
    subsets = []
    for label, keep in (("facts hold the answer (yes or partly)", lambda q: held_by(q, "facts") in ("yes", "partly")),
                        ("facts do not hold it", lambda q: held_by(q, "facts") == "no")):
        ids = {q["id"] for q in questions if keep(q)}
        if ids:
            subsets.append({"subset": label, "questions": len(ids), "rows": summary([r for r in runs if r["question"] in ids])})
    record_calls = Counter(t["name"].split("__")[-1] for r in runs for t in r["tools"] if t["name"].startswith("mcp__record__"))
    cost = round(sum(r["cost_usd"] for r in runs), 2)
    header = ["Model", "Arm", "R/P/W", "Score", "Mean s", "Mean calls", "Mean tokens", "Cost"]
    order = " ".join(f"{m.split('-')[1][0].upper()}:{a}" for m in models for a in arms)
    lines = [
        f"Check 6, history questions on {history.fixture.name} ({history.course}), as of {history.as_of}: {len(questions)} "
        f"questions, arms {', '.join(arms)}, models {', '.join(models)}.",
        "",
        table(header, summary_rows(rows)),
        "",
        "Score counts right as 1 and partly as 0.5. Calls are the arm's own tool calls.",
        "",
        *verdicts(rows, models),
        "",
    ]
    for subset in subsets:
        lines += [f"Where {subset['subset']} ({subset['questions']} questions):", table(header, summary_rows(subset["rows"])), ""]
    lines += [
        f"Per question, verdicts in the order {order}. 'Held' is where the reference says the answer lives: log, facts "
        "(Y yes, P partly, N no).",
        table(["Q", "Kind", "Held", "Verdicts", "Question"], grid, {4: 70}),
        "",
        f"Record tool calls: {dict(record_calls) or 'none'}.",
        ("Rejudged from saved answers. " if rejudged else "") + f"Minutes: {minutes} wall clock. Answer cost: ${cost}. "
        f"Judge: {judge.model} at {judge.effort}, {judge.calls} calls, {sum(judge.usage.values()):,} tokens, "
        f"${getattr(judge, 'cost_usd', 0.0):.2f}.",
    ]
    if setup:
        lines.append(f"Log: {setup['log_shape']['turns']} turns from {setup['log_shape']['first']} to {setup['log_shape']['last']}; "
                     f"facts: {len(setup['facts']):,} characters.")
    result = {"check": "history", "fixture": history.fixture.name, "course": history.course, "as_of": history.as_of,
              "models": models, "arms": arms, "effort": None, "summary": rows, "subsets": subsets, "minutes": minutes,
              "cost_usd": cost, "judge": judge.cost(), "record_calls": dict(record_calls),
              "log_shape": (setup or {}).get("log_shape"), "facts": (setup or {}).get("facts"),
              "questions": questions, "runs": runs}
    return result, "\n".join(lines)


def run(args, adapter) -> tuple[dict, str]:
    fixture = Fixture(args.fixture)
    history = History(fixture)
    models = [m.strip() for m in args.model.split(",") if m.strip()]
    arms = list(args.arms or ARMS)
    unknown = [a for a in arms if a not in ARMS]
    if unknown:
        raise SystemExit(f"Unknown arms {unknown}. Known: {', '.join(ARMS)}")
    wrong = problems(history.questions)
    if wrong:
        raise SystemExit("The question set needs fixing:\n" + "\n".join(wrong))
    questions = [q for q in history.questions if not args.question or q["id"] in args.question]
    if not questions:
        raise SystemExit(f"No questions match {args.question}")
    base = adapter.work / f"history-{fixture.name}"
    judge = Judge(adapter.work, args.judge_model, args.effort)
    started = time.monotonic()
    try:
        setup = None
        if args.rejudge:
            earlier = load(args.rejudge)
            by_id = {q["id"]: q for q in questions}
            runs = [judged(r, by_id[r["question"]], judge) for r in earlier["runs"]
                    if r["question"] in by_id and r["model"] in models and r["arm"] in arms]
        else:
            setup = prepare(history, adapter, base)
            if NOTICED in arms and setup["noticed"] is None:
                if args.arms:
                    raise SystemExit(f"The arm {NOTICED} needs a course map, and {fixture.name} has none")
                arms.remove(NOTICED)
            lock, done = threading.Lock(), []
            jobs = [(q, arm, model) for model in models for q in questions for arm in arms]
            with ThreadPoolExecutor(max_workers=args.parallel) as pool:
                futures = [pool.submit(one, args, history, adapter, setup, q, arm, model, base, judge, lock, done) for q, arm, model in jobs]
                runs = [f.result() for f in futures]
            signed = [r for r in runs if r.get("signed_out")]
            if signed:
                return ({"check": "history", "signed_out": signed[0]["signed_out"], "runs": runs},
                        "Check 6, history: Claude Code reported it is signed out, so the check stopped.\n" + signed[0]["signed_out"])
        minutes = round((time.monotonic() - started) / 60, 1)
        result, text = report(history, runs, models, arms, questions, judge, setup, minutes, bool(args.rejudge))
        result["effort"] = args.effort
        return result, text
    finally:
        judge.close()
