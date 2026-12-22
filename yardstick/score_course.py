from __future__ import annotations

import hashlib
import json
import sqlite3
import statistics
from collections import Counter
from contextlib import closing
from datetime import datetime
from pathlib import Path

from common import load, save
from learner import Learner

CLOSE = ("same", "near", "idea")
ASKED = {"task", "question", "exercise", "example", "form", "idea", "bridge", "foundation"}
SCHEMA = {"type": "object", "additionalProperties": False, "required": ["parts"], "properties": {"parts": {"type": "array", "items": {
    "type": "object", "additionalProperties": False, "required": ["id", "links"], "properties": {"id": {"type": "string"}, "links": {"type": "array", "items": {
        "type": "object", "additionalProperties": False, "required": ["item", "close"], "properties": {"item": {"type": "string"}, "close": {"enum": list(CLOSE)}}}}}}}}}
PROMPT = """A student prepared for a test with a list of study items. Below are the parts of the real test and the study items.

For each test part, name the study items that practise what the part needs, at most six, best first:
- same: doing the item is doing this part, up to changed numbers, names or wording
- near: the item needs the same method as the part, in another setting
- idea: the item teaches one idea the part cannot be done without, and the method is still missing

Judge by what has to be done, not by shared words. Give a part no links when no item fits: an empty list is a useful answer. Use the item ids exactly as written.

# Test parts
{parts}

# Study items (id | kind | title | made of)
{items}
"""


def digest(items: dict[str, dict], exam: dict) -> str:
    body = json.dumps([sorted((i, v["title"], v["uses"]) for i, v in items.items()), [(p["id"], p["asks"]) for p in exam["parts"]], PROMPT], ensure_ascii=False)
    return hashlib.sha256(body.encode()).hexdigest()[:12]


def items_in(path: Path) -> dict[str, dict]:
    with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True)) as db:
        found = {i: {"id": i, "kind": k, "title": t, "uses": []} for i, k, t in db.execute("SELECT id, kind, title FROM items")}
        for item, used in db.execute("SELECT item, uses FROM uses ORDER BY rowid"):
            found[item]["uses"].append(used)
    return found


def askable(items: dict[str, dict]) -> dict[str, dict]:
    return {i: v for i, v in items.items() if v["kind"] in ASKED}


def kept_link(items: dict[str, dict], exam: dict, kept: Path) -> Path | None:
    path = kept / f"{exam['name']}-{digest(askable(items), exam)}.json"
    return path if path.is_file() else None


def link(items: dict[str, dict], exam: dict, kept: Path, ask) -> dict:
    items = askable(items)
    path = kept / f"{exam['name']}-{digest(items, exam)}.json"
    if path.is_file():
        return load(path)
    parts = "\n".join(f"{p['id']}: {p['asks']}" for p in exam["parts"])
    rows = "\n".join(f"{i} | {v['kind']} | {v['title']}" + (f" | {', '.join(v['uses'])}" if v["uses"] else "") for i, v in items.items())
    told = ask(PROMPT.format(parts=parts, items=rows), SCHEMA)
    links = {p["id"]: [] for p in exam["parts"]}
    unknown = 0
    for part in told["answer"].get("parts") or []:
        for found in part["links"]:
            if part["id"] in links and found["item"] in items:
                links[part["id"]].append(found)
            else:
                unknown += 1
    value = {"exam": exam["name"], "links": links, "unknown_ids": unknown, "cost_usd": told.get("cost_usd")}
    save(path, value)
    return value


def ideas_of(items: dict[str, dict], item: str) -> list[str]:
    used = [u for u in items[item]["uses"] if u in items]
    return used or [item]


def met(run: dict) -> tuple[set[str], set[str], dict[str, str]]:
    asked, read, last = set(), set(), {}
    for row in run["log"]:
        if row.get("marks"):
            asked.update([row["ref"], *row["marks"]])
            for item, mark in row["marks"].items():
                last[item] = mark if row["clean"] else "helped"
            last[row["ref"]] = min(row["marks"].values(), key=["blank", "wrong", "partly", "right"].index) if row["clean"] else "helped"
        elif row.get("read"):
            read.update([row["ref"], *row["items"]])
    return asked, read, last


def reach(met_by: tuple[set[str], set[str], dict[str, str]], exam: dict, links: dict) -> dict:
    asked, read, last = met_by
    whole = sum(p["marks"] for p in exam["parts"])
    got, parts = Counter(), []
    for part in exam["parts"]:
        found = links["links"].get(part["id"]) or []
        on = [f for f in found if f["item"] in asked]
        best = next((c for c in CLOSE if any(f["close"] == c for f in on)), None)
        got["on_map"] += part["marks"] * any(f["close"] != "idea" for f in found)
        got["practised"] += part["marks"] * any(f["close"] != "idea" for f in on)
        got["same"] += part["marks"] * (best == "same")
        got["ready"] += part["marks"] * any(last.get(f["item"]) == "right" for f in on if f["close"] != "idea")
        parts.append({"id": part["id"], "marks": part["marks"], "practised": best, "read_only": best is None and any(f["item"] in read for f in found)})
    return {"exam": exam["name"], **{k: round(100 * got[k] / whole, 1) for k in ("on_map", "practised", "same", "ready")}, "parts": parts}


def slots_in(path: Path, target: str) -> list[dict]:
    with closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True)) as db:
        if not db.execute("SELECT 1 FROM pragma_table_info('targets') WHERE name = 'forecast'").fetchone():
            return []
        row = db.execute("SELECT forecast FROM targets WHERE slug = ?", [target]).fetchone()
        slots = json.loads(row[0])["slots"] if row and row[0] else []
        under = "WITH RECURSIVE down(id) AS (SELECT ?1 UNION SELECT i.id FROM items i JOIN down d ON i.parent = d.id) SELECT d.id, i.kind FROM down d JOIN items i USING (id)"
        forms = {i for i, in db.execute("SELECT id FROM items WHERE kind = 'form'")}
        for slot in slots:
            inside = {item: db.execute(under, [item]).fetchall() for item in slot["items"]}
            slot["wide"] = any(kind == "section" for item, found in inside.items() for i, kind in found if i == item)
            slot["asks"] = {i for found in inside.values() for i, _ in found}
            for item in slot["items"]:
                slot["asks"] |= {used for used, kind in db.execute("SELECT u.uses, i.kind FROM uses u JOIN items i ON i.id = u.item WHERE u.item = ?", [item]) if kind not in ("idea", "form", "foundation", "section")}
                slot["asks"] |= {task for task, kind in db.execute("SELECT i.id, i.kind FROM uses u JOIN items i ON i.id = u.item WHERE u.uses = ?", [item]) if kind not in ("idea", "form", "foundation", "section")}
                slot["asks"] |= {above for above, in db.execute("SELECT p.id FROM items i JOIN items p ON p.id = i.parent WHERE i.id = ? AND i.kind = 'form' AND p.kind = 'idea'", [item])}
            slot["forms"], slot["of"] = slot["asks"] & forms, len(forms)
    return slots


def foretold(slots: list[dict], exam: dict, links: dict) -> dict | None:
    if not slots:
        return None
    whole, got, missed = sum(p["marks"] for p in exam["parts"]), Counter(), []
    for part in exam["parts"]:
        close = {f["item"] for f in links["links"].get(part["id"]) or [] if f["close"] != "idea"}
        named = [slot for slot in slots if not slot["wide"] and slot["asks"] & close]
        if not named:
            missed.append(part["id"])
        got["named"] += part["marks"] * bool(named)
        for sure in ("certain", "likely", "possible"):
            if any(slot["sure"] == sure for slot in named):
                got[sure] += part["marks"]
                break
    nets = {sure: set().union(*[s["forms"] for s in slots if s["sure"] == sure and not s["wide"]]) for sure in ("certain", "likely", "possible")}
    return {"exam": exam["name"], **{k: round(100 * got[k] / whole) for k in ("named", "certain", "likely", "possible")}, "net": {k: round(100 * len(v) / max(1, slots[0]["of"])) for k, v in nets.items()}, "missed": missed}


def mark(run: dict, items: dict[str, dict], exam: dict, links: dict, params: dict) -> dict:
    person = {"level": run["level"], "fade": run["fade"], "known": run["known"], "weak": tuple(run["weak"])}
    learner, fresh = Learner(params, run["seed"], **person), Learner(params, run["seed"], **person)
    learner.events, fresh.events = ({i: [tuple(e) for e in v] for i, v in run[when].items()} for when in ("events", "before"))
    at = int(datetime.fromisoformat(run["test_at"]).timestamp() * 1000)
    whole = sum(p["marks"] for p in exam["parts"])
    told = reach(met(run), exam, links)
    got = Counter()
    for part, shown in zip(exam["parts"], told["parts"]):
        found = [f for f in links["links"].get(part["id"]) or [] if f["close"] != "idea"]
        ways = [(ideas_of(items, f["item"]), 0.0 if f["close"] == "same" else params["turned"]) for f in found] or [([f"{exam['name']}:{part['id']}"], params["turned"])]
        now, before = (max(statistics.mean(who.expected(i, at, harder) for i in ideas) for ideas, harder in ways) for who in (learner, fresh))
        got["expected"] += part["marks"] * now
        got["without"] += part["marks"] * before
        shown["expected"] = round(now, 2)
    return {**told, "expected": round(100 * got["expected"] / whole, 1), "without": round(100 * got["without"] / whole, 1)}


def off_test(run: dict, items: dict[str, dict], links: list[dict]) -> int | None:
    wanted = {f["item"] for one in links for found in one["links"].values() for f in found}
    wanted |= {u for i in wanted if i in items for u in items[i]["uses"]}
    spent = off = 0.0
    for row in run["log"]:
        if row.get("why") and row.get("minutes"):
            spent += row["minutes"]
            touched = {row["ref"], *(row.get("marks") or row.get("items") or [])}
            off += row["minutes"] * (not touched & wanted)
    return round(100 * off / spent) if links and spent else None


def pattern(run: dict, items: dict[str, dict]) -> dict:
    rows = [r for r in run["log"] if r.get("marks")]
    stop = next((r["at"] for r in run["log"] if r.get("stopped_checks")), None)
    out: dict = {"answers": len(rows), "stopped_at": stop, "refused": len(run["refused"]), "odd": len(run["odd"])}
    moments: dict[str, list] = {}
    for r in rows:
        for item, m in r["marks"].items():
            moments.setdefault(item, []).append((r["at"], m, r["clean"]))
    firsts = Counter(v[0][1] for v in moments.values())
    out["first_right"] = round(firsts["right"] / max(1, len(moments)), 2)
    out["ended_on_a_miss"] = round(sum(v[-1][1] != "right" for v in moments.values()) / max(1, len(moments)), 2)
    for name, inside in (("before", lambda at: stop is None or at < stop), ("after", lambda at: stop is not None and at >= stop)):
        misses = again = 0
        for v in moments.values():
            for i, (at, m, _) in enumerate(v):
                if m != "right" and inside(at):
                    misses += 1
                    again += i + 1 < len(v)
        out[f"misses_{name}"], out[f"asked_again_{name}"] = misses, round(again / misses, 2) if misses else None
    spent = Counter()
    for r in run["log"]:
        if r.get("why"):
            spent[r["why"]] += r.get("minutes", 0)
    out["minutes"] = {k: round(v) for k, v in spent.items()}
    old = run["earlier_misses"]
    out["old_misses"], out["old_asked_again"] = len(old), sum(i in moments for i in old)
    tried = {r["ref"] for r in run["log"] if r.get("why")}
    out["planned_tasks_reached"] = round(sum(t in tried for t in run["planned_tasks"]) / max(1, len(run["planned_tasks"])), 2)
    return out
