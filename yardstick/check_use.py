from __future__ import annotations

import sqlite3
from contextlib import closing
from datetime import date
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


EVENTS = """
SELECT m.item, a.kind, m.mark, m.outcome, a.help, a.day, m.error
  FROM marks m JOIN answers a ON a.answer_no = m.answer_no
 ORDER BY a.at_ms, a.turn_no, a.answer_no
"""

TASKS = """
SELECT t.posed, p.at_ms,
       (SELECT min(a.at_ms) FROM answers a WHERE a.task_no = t.task_no) AS answered,
       EXISTS(SELECT 1 FROM task_items n JOIN answer_items i ON i.item = n.item JOIN answers e ON e.answer_no = i.answer_no
               WHERE n.task_no = t.task_no AND e.at_ms < p.at_ms) AS asked_before
  FROM tasks t JOIN turns p ON p.turn_no = t.turn_no
 ORDER BY t.task_no
"""

TURNS = """
SELECT t.at_ms, t.day, t.learner_reported, EXISTS(SELECT 1 FROM sitting_ends e WHERE e.turn_no = t.turn_no)
  FROM turns t ORDER BY t.at_ms, t.turn_no
"""

SITTING_GAP_MS = 3 * 60 * 60 * 1000
SHORTEST, LONGEST = 0.5, 90.0
POSED = {"step_supplied": "a step supplied", "as_source": "as the source has it", "new_setting": "a new setting"}


def read(record: Path, sql: str) -> list[tuple]:
    with closing(sqlite3.connect(f"file:{record}?mode=ro", uri=True)) as db:
        return db.execute(sql).fetchall()


def middle(values: list[float]) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    half = len(ordered) // 2
    return ordered[half] if len(ordered) % 2 else (ordered[half - 1] + ordered[half]) / 2


def after_passes(rows: list[tuple]) -> dict:
    days: dict[str, list[str]] = {}
    out: dict[str, dict] = {}
    for item, kind, mark, outcome, help_given, day, error in rows:
        passed = mark == "right" if kind == "test" else outcome == "pass"
        slip = mark != "right" and help_given == "none" and error == "slip"
        had = days.setdefault(item, [])
        if had and day > had[-1]:
            entry = out.setdefault(str(min(len(had), 3)), {"answers": 0, "held": 0, "missed": 0, "slip": 0, "gap": 0, "no_kind": 0,
                                                             "helped": 0, "other": 0, "items_missed": set()})
            entry["answers"] += 1
            if passed:
                entry["held"] += 1
            elif help_given != "none":
                entry["helped"] += 1
            elif mark != "right":
                entry["missed"] += 1
                entry[error if error in ("slip", "gap") else "no_kind"] += 1
                entry["items_missed"].add(item)
            else:
                entry["other"] += 1
        if passed:
            if day not in had:
                had.append(day)
        elif not slip and (mark != "right" if kind == "test" else outcome in ("helped", "missed")):
            had.clear()
    for entry in out.values():
        entry["items_missed"] = len(entry["items_missed"])
    return out


def misses(rows: list[tuple]) -> dict:
    out = {"misses": 0, "slip": 0, "gap": 0, "no_kind": 0}
    for _, _, mark, _, help_given, _, error in rows:
        if mark != "right" and help_given == "none":
            out["misses"] += 1
            out[error if error in ("slip", "gap") else "no_kind"] += 1
    return out


def task_minutes(rows: list[tuple]) -> dict:
    out: dict[str, dict] = {}

    def count(name: str, posed_ms: int, answered_ms: int | None):
        entry = out.setdefault(name, {"tasks": 0, "answered": 0, "timed": 0, "left_out": 0, "minutes": []})
        entry["tasks"] += 1
        if answered_ms is None:
            return
        entry["answered"] += 1
        minutes = (answered_ms - posed_ms) / 60_000
        if SHORTEST <= minutes <= LONGEST:
            entry["timed"] += 1
            entry["minutes"].append(minutes)
        else:
            entry["left_out"] += 1

    for posed, posed_ms, answered_ms, asked_before in rows:
        count(POSED.get(posed, posed), posed_ms, answered_ms)
        count("a check of an item answered before" if asked_before else "the first task on its items", posed_ms, answered_ms)
    for entry in out.values():
        spent = entry.pop("minutes")
        entry["median_minutes"] = middle(spent)
        entry["shortest"] = min(spent) if spent else None
        entry["longest"] = max(spent) if spent else None
    return out


def sittings(rows: list[tuple]) -> dict:
    own = [(at, day, ended) for at, day, reported, ended in rows if not reported]
    reported_days = {day for _, day, reported, _ in rows if reported} - {day for _, day, _ in own}
    days = sorted({day for _, day, _ in own})
    lengths, start, last, closed = [], None, None, False
    for at, _, ended in own:
        if start is None or closed or at - last >= SITTING_GAP_MS:
            if start is not None:
                lengths.append((last - start) / 60_000)
            start = at
        last, closed = at, bool(ended)
    if start is not None:
        lengths.append((last - start) / 60_000)
    span = None
    if days:
        first, final = (date.fromisoformat(day) for day in (days[0], days[-1]))
        span = (final - first).days + 1
    return {"days_with_a_sitting": len(days), "days_from_first_to_last": span, "first_day": days[0] if days else None,
            "last_day": days[-1] if days else None, "sittings": len(lengths), "median_minutes_a_sitting": middle(lengths),
            "days_with_only_reported_turns": len(reported_days)}


def number(value: float | None) -> str:
    return "none timed" if value is None else f"{value:.1f}"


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
    events = read(record, EVENTS)
    later = after_passes(events)
    missed = misses(events)
    minutes = task_minutes(read(record, TASKS))
    sat = sittings(read(record, TURNS))
    rows = [[kind, k["marks"], k["disputed"], k["corrected"], share(k["corrected"], k["marks"]), k["disputed_then_corrected"],
             ", ".join(f"{n} {change}" for change, n in sorted(k["changes"].items())) or "none"]
            for kind, k in sorted(kinds.items())]
    total = sum(k["marks"] for k in kinds.values())
    corrected = sum(k["corrected"] for k in kinds.values())
    result = {"check": "use", "fixture": name, "adapter": adapter.name, "marking": kinds,
              "marks": total, "corrected": corrected, "corrected_share": (corrected / total) if total else None,
              "after_passes": later, "misses": missed, "task_minutes": minutes, "sittings": sat}
    later_rows = [[{"1": "1", "2": "2", "3": "3 or more"}[had], k["answers"], k["held"], k["missed"],
                   f"{k['slip']} slip, {k['gap']} gap, {k['no_kind']} with no kind said", k["helped"], k["other"], k["items_missed"]]
                  for had, k in sorted(later.items())]
    minute_rows = [[kind, k["tasks"], k["answered"], k["timed"], number(k["median_minutes"]),
                    "" if k["shortest"] is None else f"{k['shortest']:.1f} to {k['longest']:.1f}", k["left_out"]]
                   for kind, k in minutes.items()]
    lines = [
        f"Counts from use: {name}, read from a copy of its record.",
        "",
        table(["Answers", "Marks", "The learner disputed", "Later corrected", "Share corrected", "Disputed, then corrected", "What changed"], rows),
        "",
        f"All marks: {total}. Later corrected: {corrected} ({share(corrected, total)}).",
        "A mark is one item of one answer. Corrected means the tutor sent a later mark for it; the first mark stays in the record.",
        "This share is the measure of whether a second marking is worth building again.",
        "",
        "Answers on a later day than an item's latest pass day, by how many pass days the item had:",
        "",
        table(["Pass days before", "Answers", "Passed again", "Missed", "Of the misses", "Helped", "Right, not a pass", "Items missed"], later_rows)
        if later_rows else "None yet: no item with a pass day has been answered on a later day.",
        "",
        "A pass day and what clears it are counted as the schedule counts them: a pass in practice or a right mark on a real test; "
        "a miss or help clears the pass days, a miss marked a slip does not.",
        f"Misses with no help, all answers: {missed['misses']}. Marked a slip: {missed['slip']}. Marked a gap: {missed['gap']}. "
        f"No kind said: {missed['no_kind']}.",
        "",
        "Minutes from a task being set to its first answer:",
        "",
        table(["Task", "Set", "Answered", "Timed", "Median minutes", "Shortest to longest", "Left out"], minute_rows)
        if minute_rows else "None yet: the record holds no task.",
        "",
        f"The clock starts when the message that the task answers arrived, as the schedule's own pace does, so the time the reply took "
        f"is inside it. Left out: answered in under {SHORTEST} or over {LONGEST:.0f} minutes. A task is counted once by how it was "
        "posed and once by whether its items had been answered before.",
        "",
        (f"Days with a sitting: {sat['days_with_a_sitting']} of the {sat['days_from_first_to_last']} from {sat['first_day']} to {sat['last_day']}. "
         f"Sittings: {sat['sittings']}, median {number(sat['median_minutes_a_sitting'])} minutes from first message to last."
         if sat["days_with_a_sitting"] else "Days with a sitting: none. The record holds no message sent in a lesson.")
        + (f" {sat['days_with_only_reported_turns']} further days hold only answers reported afterwards." if sat["days_with_only_reported_turns"] else ""),
        "A sitting ends after three hours without a message, or when the tutor recorded its end.",
    ]
    return result, "\n".join(lines)
