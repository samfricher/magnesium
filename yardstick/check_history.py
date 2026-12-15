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
from adapter import HOST, Place, sign_in, sign_out
from claude_code import SignedOut
from common import Fixture, load, table
from judge import Judge

NOTICED = "log+facts+noticed"
ARMS = ("memories", "log", "facts", "log+facts", NOTICED)
STORE_FILES = ("state.sqlite", "sittings.sqlite", "config.toml", "record.sqlite", "map.sqlite")
MAGNESIUM_TOOLS = ("context", "memory", "learning_step", "search_sources", "sources", "course_map")
SCORE = {"right": 1.0, "partly": 0.5, "wrong": 0.0}
ACCESS = {
    "memories": "You can read the tutor's written memories of this learner with the memory tool: search, browse and read. "
                "Use it as much as you need.",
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
SOURCES = ("memories", "log", "facts")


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
            found.append(f"{name}: sources must say yes, partly or no for memories, log and facts")
        elif sum(1 for s in (*SOURCES, "noticed") if sources.get(s, "no") != "no") < 2:
            found.append(f"{name}: only one source holds the answer")
    return found


def slug(text: str) -> str:
    return "".join(c if c.isalnum() else "-" for c in text).strip("-")


def copy_store(store: Path, folder: Path) -> Path:
    inner = folder / ".magnesium"
    inner.mkdir(parents=True, exist_ok=True)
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


def dummy_store(history: History, adapter, base: Path) -> Path:
    place = scratch_place(adapter, base / "store-build")
    code, out, err = adapter.cli(place, "init", "--json")
    if code:
        raise SystemExit(f"magnesium init failed for the dummy store: {err or out}")
    state = place.folder / ".magnesium" / "state.sqlite"
    history_record.fill_store(state, history.record, history.zone)
    code, out, err = adapter.cli(place, "memory", "reindex")
    if code:
        raise SystemExit(f"magnesium memory reindex failed for the dummy store: {err or out}")
    return place.folder / ".magnesium"


def prepare(history: History, adapter, base: Path) -> dict:
    base.mkdir(parents=True, exist_ok=True)
    store = history.store if (history.store / "state.sqlite").is_file() else None
    if store is None:
        if not history.record:
            raise SystemExit(f"No store at {history.store} and no learner_record to build one")
        store = dummy_store(history, adapter, base)
    log = base / "log.sqlite"
    shape = history_record.build_log(store / "state.sqlite", log, history.zone)
    place = scratch_place(adapter, base / "facts-place")
    copy_store(store, place.folder)
    noticed = None
    if (store / "record.sqlite").is_file():
        targets = (adapter.cli_json(place, "map", "--json") or {}).get("targets") or []
        views = [view for target in targets if (view := adapter.cli_json(place, "map", "--target", target["target"], "--json"))]
        record = place.folder / ".magnesium" / "record.sqlite"
        text = history_record.record_facts(record, views, history.zone)
        noticed = history_record.record_facts(record, views, history.zone, noticed=True)
        (base / "noticed.txt").write_text(noticed, encoding="utf-8")
        read = bool(views)
    else:
        progress = adapter.cli_json(place, "progress", "--json")
        text = history_record.facts(store / "state.sqlite", history.zone, progress, store / "sittings.sqlite")
        read = progress is not None
    (base / "facts.txt").write_text(text, encoding="utf-8")
    shutil.rmtree(place.root)
    return {"store": store, "log": log, "log_shape": shape, "facts": text, "noticed": noticed, "progress_read": read}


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


def servers(arm: str, adapter, setup: dict, place: Place) -> dict:
    found = {}
    if arm == "memories":
        found["magnesium"] = {"type": "stdio", "command": str(adapter.binary),
                              "args": ["_internal", "mcp-server", *HOST],
                              "env": {"MAGNESIUM_SESSION": "on", "HOME": str(place.home), "TMPDIR": str(place.tmp),
                                      "PATH": f"{adapter.bin}:/usr/bin:/bin"}}
    if arm.startswith("log"):
        found["record"] = {"type": "stdio", "command": sys.executable,
                           "args": ["-I", str(Path(history_record.__file__).resolve()), "serve", str(setup["log"])],
                           "env": {"PATH": "/usr/bin:/bin"}}
    return {"mcpServers": found}


def command(arm: str, model: str, effort: str, system: str, config: Path) -> list[str]:
    args = ["--model", model, "--effort", effort, "--tools", "", "--setting-sources", "", "--strict-mcp-config",
            "--mcp-config", str(config), "--system-prompt", system, "--no-session-persistence"]
    if arm == "memories":
        args += ["--disallowedTools", ",".join(f"mcp__magnesium__{t}" for t in MAGNESIUM_TOOLS if t != "memory")]
    return args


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
    return name.startswith("mcp__magnesium__") or name.startswith("mcp__record__")


def answer(args, history: History, adapter, setup: dict, question: dict, arm: str, model: str, base: Path) -> dict:
    root = base / slug(model) / slug(arm) / question["id"]
    place = scratch_place(adapter, root)
    sign_in(place.home)
    if arm == "memories":
        copy_store(setup["store"], place.folder)
    config = root / "mcp.json"
    config.write_text(json.dumps(servers(arm, adapter, setup, place)), encoding="utf-8")
    env = {"HOME": str(place.home), "USER": place.env()["USER"], "LOGNAME": place.env()["LOGNAME"],
           "PATH": f"{adapter.bin}:/usr/bin:/bin", "TMPDIR": str(place.tmp), "ENABLE_CLAUDEAI_MCP_SERVERS": "false"}
    system = system_prompt(history, arm, setup["noticed"] if arm == NOTICED else setup["facts"])
    started = time.monotonic()
    conversation = claude_code.Conversation(cwd=place.folder, env=env, args=command(arm, model, args.effort, system, config),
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


BELOW_MEMORIES = ("observations", "history", "pending_work")


def below_memories(run: dict) -> bool:
    for tool in run["tools"]:
        if tool["name"] != "mcp__magnesium__memory":
            continue
        if tool["input"].get("action") in BELOW_MEMORIES:
            return True
        if any(isinstance(ref, dict) and ref.get("kind") in ("observation", "event") for ref in tool["input"].get("refs") or []):
            return True
    return False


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
        memories, both, noticed = (score.get((model, arm)) for arm in ("memories", "log+facts", NOTICED))
        if both is not None and noticed is not None:
            relation = "better than" if noticed > both else ("as good as" if noticed == both else "worse than")
            lines.append(f"{model}: {NOTICED} {noticed:.2f} against log+facts {both:.2f}; the rows make the answers {relation} without them.")
        if memories is None or both is None:
            continue
        others = ", ".join(f"{arm} {score[(model, arm)]:.2f}" for arm in ("log", "facts") if (model, arm) in score)
        relation = "better than" if memories > both else ("as good as" if memories == both else "worse than")
        lines.append(f"{model}: memories {memories:.2f} against log+facts {both:.2f} ({others}); the memories answer {relation} "
                     f"the log and the facts together.")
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
    for label, keep in (("memories hold the answer (yes or partly)", lambda q: held_by(q, "memories") in ("yes", "partly")),
                        ("memories do not hold it", lambda q: held_by(q, "memories") == "no")):
        ids = {q["id"] for q in questions if keep(q)}
        if ids:
            subsets.append({"subset": label, "questions": len(ids), "rows": summary([r for r in runs if r["question"] in ids])})
    calls = Counter(t["input"].get("action", "?") for r in runs if r["arm"] == "memories" for t in r["tools"]
                    if t["name"] == "mcp__magnesium__memory")
    record_calls = Counter(t["name"].split("__")[-1] for r in runs for t in r["tools"] if t["name"].startswith("mcp__record__"))
    below = {m: (sum(1 for r in runs if r["model"] == m and r["arm"] == "memories" and below_memories(r)),
                 sum(1 for r in runs if r["model"] == m and r["arm"] == "memories")) for m in models}
    cost = round(sum(r["cost_usd"] for r in runs), 2)
    header = ["Model", "Arm", "R/P/W", "Score", "Mean s", "Mean calls", "Mean tokens", "Cost"]
    order = " ".join(f"{m.split('-')[1][0].upper()}:{a}" for m in models for a in arms)
    lines = [
        f"Check 6, history questions on {history.fixture.name} ({history.course}), as of {history.as_of}: {len(questions)} "
        f"questions, arms {', '.join(arms)}, models {', '.join(models)}.",
        "",
        table(header, summary_rows(rows)),
        "",
        "Score counts right as 1 and partly as 0.5. Calls are the arm's own tool calls (memory, or the record tools).",
        "",
        *verdicts(rows, models),
        "",
    ]
    for subset in subsets:
        lines += [f"Where {subset['subset']} ({subset['questions']} questions):", table(header, summary_rows(subset["rows"])), ""]
    lines += [
        f"Per question, verdicts in the order {order}. 'Held' is where the reference says the answer lives: memories, log, facts "
        "(Y yes, P partly, N no).",
        table(["Q", "Kind", "Held", "Verdicts", "Question"], grid, {4: 70}),
        "",
        f"Memory tool actions: {dict(calls) or 'none'}. Record tool calls: {dict(record_calls) or 'none'}.",
        "Memories answers that read below the written memories (observations, history, pending work, or an observation or "
        "event by id): " + ", ".join(f"{m} {n} of {total}" for m, (n, total) in below.items() if total) + ".",
        ("Rejudged from saved answers. " if rejudged else "") + f"Minutes: {minutes} wall clock. Answer cost: ${cost}. "
        f"Judge: {judge.model} at {judge.effort}, {judge.calls} calls, {sum(judge.usage.values()):,} tokens, "
        f"${getattr(judge, 'cost_usd', 0.0):.2f}.",
    ]
    if setup:
        lines.append(f"Log: {setup['log_shape']['turns']} turns from {setup['log_shape']['first']} to {setup['log_shape']['last']}; "
                     f"facts: {len(setup['facts']):,} characters; runtime passes read: {setup['progress_read']}.")
    result = {"check": "history", "fixture": history.fixture.name, "course": history.course, "as_of": history.as_of,
              "models": models, "arms": arms, "effort": None, "summary": rows, "subsets": subsets, "minutes": minutes,
              "cost_usd": cost, "judge": judge.cost(), "memory_actions": dict(calls), "record_calls": dict(record_calls),
              "memories_below": {m: list(v) for m, v in below.items()},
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
    if NOTICED in arms and not (history.store / "record.sqlite").is_file():
        if args.arms:
            raise SystemExit(f"The arm {NOTICED} needs a record.sqlite in {history.store}")
        arms.remove(NOTICED)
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
