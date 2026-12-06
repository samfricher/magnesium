from __future__ import annotations

import sqlite3
from contextlib import closing
from pathlib import Path

from common import Fixture, table

MARKS = """
SELECT a.kind, i.mark AS first, m.mark AS now,
       EXISTS(SELECT 1 FROM corrections c WHERE c.answer_no = i.answer_no AND c.item = i.item) AS corrected,
       EXISTS(SELECT 1 FROM disputes d WHERE d.answer_no = i.answer_no AND d.item = i.item) AS disputed
  FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
  JOIN marks m ON m.answer_no = i.answer_no AND m.item = i.item
"""


def share(part: int, whole: int) -> str:
    return "none marked" if whole == 0 else f"{100 * part / whole:.1f}%"


def marking(record: Path) -> dict:
    with closing(sqlite3.connect(f"file:{record}?mode=ro", uri=True)) as db:
        rows = db.execute(MARKS).fetchall()
    kinds = {}
    for kind, first, now, corrected, disputed in rows:
        entry = kinds.setdefault(kind, {"marks": 0, "disputed": 0, "corrected": 0, "disputed_then_corrected": 0, "changes": {}})
        entry["marks"] += 1
        entry["disputed"] += int(bool(disputed))
        entry["corrected"] += int(bool(corrected))
        entry["disputed_then_corrected"] += int(bool(disputed and corrected))
        if corrected:
            change = f"{first} to {now}"
            entry["changes"][change] = entry["changes"].get(change, 0) + 1
    return kinds


def run(args, adapter) -> tuple[dict, str]:
    fixture = Fixture(args.fixture) if args.fixture else None
    source = Path(args.folder).resolve() if args.folder else fixture.folder
    name = fixture.name if fixture and not args.folder else source.name
    place = adapter.place_with_record(source, f"use-{name}")
    record = adapter.record_for_counts(place) if place else None
    if record is None:
        result = {"check": "use", "fixture": name, "adapter": adapter.name, "marking": None}
        return result, f"Counts from use: {name}. This folder has no record of turns, so there are no marks to count."
    kinds = marking(record)
    rows = [[kind, k["marks"], k["disputed"], k["corrected"], share(k["corrected"], k["marks"]), k["disputed_then_corrected"],
             ", ".join(f"{n} {change}" for change, n in sorted(k["changes"].items())) or "none"]
            for kind, k in sorted(kinds.items())]
    total = sum(k["marks"] for k in kinds.values())
    corrected = sum(k["corrected"] for k in kinds.values())
    result = {"check": "use", "fixture": name, "adapter": adapter.name, "marking": kinds,
              "marks": total, "corrected": corrected, "corrected_share": (corrected / total) if total else None}
    lines = [
        f"Counts from use: {name}, read from a copy of its record.",
        "",
        table(["Answers", "Marks", "The learner disputed", "Later corrected", "Share corrected", "Disputed, then corrected", "What changed"], rows),
        "",
        f"All marks: {total}. Later corrected: {corrected} ({share(corrected, total)}).",
        "A mark is one item of one answer. Corrected means the tutor sent a later mark for it; the first mark stays in the record.",
        "This share is the measure of whether a second marking is worth building again.",
    ]
    return result, "\n".join(lines)
