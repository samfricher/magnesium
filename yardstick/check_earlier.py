from __future__ import annotations

import random
from pathlib import Path

from common import Fixture, table

SAMPLE = 20
SEED = 8


def counts(view: dict | None) -> dict | None:
    found = (view or {}).get("earlier")
    if not found:
        return None
    worked = view.get("worked_on_earlier") or {}
    total = found.get("total") or 0
    placed = found.get("placed") or 0
    unsorted = found.get("unsorted")
    return {
        "total": total,
        "placed": placed,
        "by_model": found.get("by_model") or 0,
        "by_name": found.get("by_name") or 0,
        "unsorted": len(unsorted) if isinstance(unsorted, list) else (unsorted or 0),
        "share_placed": round(placed / total, 3) if total else None,
        "worked_on_earlier": worked.get("count") or 0,
        "taught_first": [{"id": t.get("id"), "block": t.get("block"), "opens_with": t.get("opens_with")} for t in worked.get("taught_first") or []],
    }


def line(found: dict | None) -> str:
    if not found:
        return "Earlier answers: none in this folder."
    share = "none to place" if found["share_placed"] is None else f"{100 * found['share_placed']:.0f}%"
    taught = len(found["taught_first"])
    return (f"Earlier answers: {found['total']} from before the record; {found['placed']} placed on an item ({share}), "
            f"{found['by_model']} by a model and {found['by_name']} by name; {found['unsorted']} unsorted. "
            f"Items worked on earlier: {found['worked_on_earlier']}; taught before they are checked: {taught}.")


def first_block(view: dict, item: str) -> dict | None:
    uses = {i["id"]: i.get("uses") or [] for i in view.get("items") or []}
    parents = {i["id"]: i.get("parent") for i in view.get("items") or []}
    carried = {(c.get("idea"), c.get("by")) for c in view.get("carried") or []}

    def inside(section: str) -> bool:
        at, seen = item, set()
        while at and at not in seen:
            if at == section:
                return True
            seen.add(at)
            at = parents.get(at)
        return False

    for block in view.get("schedule") or []:
        if block.get("done"):
            continue
        tasks = block.get("tasks") or []
        if any(inside(s) for s in block.get("sections") or []) or any(t == item or item in uses.get(t, []) or (item, t) in carried for t in tasks):
            return block
    return None


def worked_rows(view: dict) -> list[dict]:
    rows = []
    for item in view.get("items") or []:
        earlier = (item.get("evidence") or {}).get("earlier") or {}
        if not earlier.get("worked_on_earlier"):
            continue
        block = first_block(view, item["id"])
        rows.append({"item": item["id"], "first_block": block and block.get("n"), "opens_with": block and block.get("opens_with"),
                     "asked_by_plan": bool(item.get("asked_by_plan")),
                     "checked_first": bool(block) and block.get("opens_with") in ("test", "paper")})
    return rows


def sample(attempts: list[dict], view: dict, size: int = SAMPLE, seed: int = SEED) -> list[dict]:
    items = {i["id"]: i for i in view.get("items") or []}
    placed = [a for a in attempts if a.get("from") == "earlier" and a.get("placed_by") == "model" and a.get("item")]
    placed.sort(key=lambda a: a["attempt_id"])
    picked = random.Random(seed).sample(placed, min(size, len(placed)))
    rows = []
    for a in picked:
        item = items.get(a["item"]) or {}
        rows.append({"answer": a["attempt_id"], "label": a.get("label"), "question": a.get("question"), "item": a["item"],
                     "item_title": item.get("title"), "item_kind": item.get("kind"), "item_file": item.get("file"),
                     "in_scope": a["item"] in items})
    return rows


def sheet(rows: list[dict]) -> str:
    clean = lambda text: " ".join(str(text or "").split()).replace("|", "/")
    lines = ["| # | Answer | Older name | Question | Item | Item title | Source | Right item? |", "|---|---|---|---|---|---|---|---|"]
    for n, row in enumerate(rows, 1):
        lines.append(f"| {n} | {row['answer'][:12]} | {clean(row['label'])} | {clean(row['question'])[:300]} | {row['item']} | "
                     f"{clean(row['item_title']) or 'not in this target'} | {clean(row['item_file'])} |  |")
    return "\n".join(lines) + "\n"


def run(args, adapter) -> tuple[dict, str]:
    fixture = Fixture(args.fixture) if args.fixture else None
    if not args.folder:
        raise SystemExit("earlier needs --folder: a copy of a study folder a planning run has worked in")
    source = Path(args.folder).resolve()
    name = fixture.name if fixture else source.name
    place = adapter.place_with_record(source, f"earlier-{name}")
    if place is None:
        raise SystemExit(f"{source} has no .magnesium folder")
    view = adapter.map_view(place, args.target or (fixture.target if fixture else None))
    if view is None:
        return {"check": "earlier", "fixture": name, "adapter": adapter.name, "earlier": None}, f"Earlier answers, {name}: this folder has no course map for the target."
    found = counts(view)
    worked = worked_rows(view)
    attempts = adapter.attempts(place)
    picked = sample(attempts, view, args.sample, args.seed)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    sheet_path = out / f"earlier-{name}-hand-check.md"
    sheet_path.write_text(sheet(picked), encoding="utf-8")
    taught = [w for w in worked if w["first_block"] and not w["checked_first"]]
    unplanned = [w for w in worked if not w["first_block"]]
    result = {"check": "earlier", "fixture": name, "adapter": adapter.name, "target": view.get("target"), "earlier": found,
              "worked_on_earlier": worked, "sample": [{k: row[k] for k in ("answer", "item", "in_scope")} for row in picked],
              "sheet": str(sheet_path)}
    lines = [f"Earlier answers, {name}, read from a copy of the folder.", "", line(found), ""]
    if worked:
        lines.append(table(["Item worked on earlier", "First block that works it", "It opens with", "A task asks it", "Checked before taught"],
                           [[w["item"], w["first_block"] or "none", w["opens_with"] or "", "yes" if w["asked_by_plan"] else "no",
                             "yes" if w["checked_first"] else "no" if w["first_block"] else "in no block"] for w in worked]))
        lines.append("")
    lines.append(f"Worked on earlier and taught before a check: {len(taught)} of {len(worked)}. In no block of the plan: {len(unplanned)}. "
                 "Checked first means the first block not yet done that works the item opens with a test or a paper.")
    lines.append(f"{len(picked)} placements made by a model, picked with seed {args.seed}, are in {sheet_path.name} for checking by hand: "
                 "read each question and the item it was put on, and write right or wrong.")
    return result, "\n".join(lines)
