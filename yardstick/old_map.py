from __future__ import annotations

import json
import sqlite3


def has_tables(db: sqlite3.Connection) -> bool:
    return bool(db.execute("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'targets'").fetchone())


def complete(db: sqlite3.Connection):
    if "forecast" not in {column for _, column, *_ in db.execute("PRAGMA table_info(targets)")}:
        db.execute("ALTER TABLE targets ADD COLUMN forecast ANY")
    db.execute("CREATE TABLE IF NOT EXISTS takes(task, minutes)")


def document(db: sqlite3.Connection) -> dict:
    have = {name for name, in db.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}

    def rows(table: str, order: str = "rowid", **of) -> list[dict]:
        if table not in have:
            return []
        found = db.execute(f"SELECT * FROM {table} {'WHERE target = :target' if of else ''} ORDER BY {order}", of)
        names = [column for column, *_ in found.description]
        return [dict(zip(names, row)) for row in found]

    def linked(pairs) -> dict[str, list[str]]:
        found: dict[str, list[str]] = {}
        for one, other in dict.fromkeys(pairs):
            found.setdefault(one, []).append(other)
        return found

    def target(row: dict) -> dict:
        slug = row["slug"]
        written = next(iter(rows("schedules", target=slug)), {})
        return {**{key: row[key] for key in ("slug", "label", "at", "hours", "length_minutes", "goal", "aids")},
                "words": json.loads(row["words"]), "sessions": json.loads(row["sessions"]),
                "forecast": {"habits": [], "slots": [], "marks": None, **json.loads(row.get("forecast") or "{}")},
                "scope": [{"ref": r["ref"], "placed": "in" if r["state"] == "in" else {"cut": {"reason": r["reason"], "agreed": bool(r["confirmed"])}}}
                          for r in rows("scope", "position, ref", target=slug)],
                "blocks": [block(r) for r in rows("blocks", "n", target=slug)],
                "carried": {r["idea"]: {"by": r["by_item"], "reserve": r["reserve"]} for r in rows("carried", target=slug)},
                "planned": {r["task"]: r["planned_ms"] for r in rows("planned", target=slug)},
                "written_ms": written.get("written_ms"), "replan_asked_ms": written.get("replan_asked_ms"), "earlier": []}

    def block(row: dict) -> dict:
        return {**{key: row[key] for key in ("n", "title", "minutes", "note")}, "sections": json.loads(row["sections"]), "tasks": json.loads(row["tasks"]),
                "opens_with": row["opens_with"] if row["opens_with"] in ("worked", "test", "paper") else None,
                "done": {"day": row["done"], "spent": row["spent"]} if row["done"] else None}

    alike = [(r["a"], r["b"]) for r in rows("confusable_with")]
    items = ("id", "file", "parent", "kind", "title", "ref", "knowledge_type", "note", "anchor_start", "anchor_end", "position", "marks")
    return {"revision": db.execute("SELECT revision FROM meta").fetchone()[0],
            "files": [{**{key: r[key] for key in ("code", "path", "content_sha256")}, "readable": bool(r["readable"])} for r in rows("files")],
            "items": [{**{key: r[key] for key in items}, "origin": "extracted" if r["origin"] == "extracted" else "read"} for r in rows("items")],
            "uses": linked([*((r["item"], r["uses"]) for r in rows("uses")), *((r["question"], r["source"]) for r in rows("traces"))]),
            "confusable": linked([*alike, *((b, a) for a, b in alike)]),
            "takes": {r["task"]: r["minutes"] for r in rows("takes")}, "retired": [r["id"] for r in rows("retired")],
            "targets": [target(r) for r in rows("targets", "slug")]}
