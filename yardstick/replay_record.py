from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
import subprocess
import sys
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HELP = {"none": "none", "hint": "hint", "step": "step", "solution": "solution"}


def schema() -> str:
    text = (ROOT / "src" / "record" / "store.rs").read_text()
    found = re.search(r'const SCHEMA: &str = r#"(.*?)"#;', text, re.S)
    if not found:
        raise SystemExit("could not read the record schema from src/record/store.rs")
    return found.group(1)


def outcome(attempt: dict) -> tuple[str, str]:
    help_given = HELP.get(attempt.get("help") or "none", "solution")
    if help_given != "none":
        return "helped", f"help given: {help_given}"
    if attempt.get("mark") != "right":
        return "missed", attempt.get("mark") or "blank"
    if attempt.get("cold"):
        return "pass", "from a blank page (old record: cold)"
    return "practised", "not cold in the old record"


def fill(record: Path, attempts: list[dict], before: datetime | None) -> int:
    db = sqlite3.connect(record)
    db.executescript(schema())
    kept = 0
    for n, attempt in enumerate(sorted(attempts, key=lambda a: a["answered_at_iso"])):
        at = datetime.fromisoformat(attempt["answered_at_iso"])
        if before and at >= before:
            continue
        at_ms = int(at.timestamp() * 1000)
        day = attempt["answered_at"][:10]
        item = (attempt.get("label") or attempt.get("kind") or "unlabelled").lower()
        db.execute(
            "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_reported, record_json) "
            "VALUES(?, 'replay', NULL, ?, ?, 'answer', 1, '{}')",
            (f"replay-{n}", at_ms, day),
        )
        turn = db.execute("SELECT last_insert_rowid()").fetchone()[0]
        db.execute(
            "INSERT INTO answers(answer_id, turn_no, kind, posed, help, confidence, at_ms, day) "
            "VALUES(?, ?, 'practice', 'as_source', ?, ?, ?, ?)",
            (attempt.get("attempt_id") or f"replay-a-{n}", turn, HELP.get(attempt.get("help") or "none", "solution"),
             attempt.get("confidence") if attempt.get("confidence") in ("sure", "unsure", "guess") else None, at_ms, day),
        )
        answer = db.execute("SELECT last_insert_rowid()").fetchone()[0]
        result, why = outcome(attempt)
        mark = attempt.get("mark") if attempt.get("mark") in ("right", "partly", "wrong", "blank") else "blank"
        db.execute("INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?, ?, ?, ?, ?)",
                   (answer, item, mark, result, why))
        kept += 1
    db.commit()
    db.close()
    return kept


def test_request(test_at: str) -> dict:
    test = datetime.fromisoformat(test_at)
    return {"action": "write", "target": "replay", "facts": {"label": "The replayed test", "at": test.strftime("%Y-%m-%d %H:%M")}}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Replay an old attempts list into a scratch record and print the schedule as it stood.")
    parser.add_argument("--attempts", required=True, type=Path, help="attempts.json from `magnesium attempts --json`")
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--work", required=True, type=Path, help="a scratch folder outside any real study folder")
    parser.add_argument("--as-of", required=True, help="RFC 3339 time; answers at or after it are left out")
    parser.add_argument("--test-at", help="RFC 3339 time of the test the answers were for; without it the schedule has no test day")
    parser.add_argument("--item", action="append", default=[], help="an item to report the rank of")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args(argv)
    args.binary = args.binary.resolve()
    if args.work.exists() and any(args.work.iterdir()):
        raise SystemExit(f"{args.work} is not empty")
    args.work.mkdir(parents=True, exist_ok=True)
    subprocess.run([str(args.binary), "init", str(args.work)], check=True, capture_output=True)
    data = json.loads(args.attempts.read_text())
    attempts = data["attempts"] if isinstance(data, dict) else data
    before = datetime.fromisoformat(args.as_of)
    kept = fill(args.work / ".magnesium" / "record.sqlite", attempts, before)
    target = []
    if args.test_at:
        request = test_request(args.test_at)
        subprocess.run([str(args.binary), "adapter", "call", "course_map", "--protocol-version", "2", "--json-input", "-"],
                       cwd=args.work, check=True, capture_output=True, text=True, input=json.dumps(request),
                       env={**os.environ, "CLAUDE_CODE_SESSION_ID": "replay", "MAGNESIUM_SESSION": "on"})
        target = ["--target", "replay"]
    shown = subprocess.run([str(args.binary), "schedule", "--json", "--as-of", args.as_of, *target],
                           cwd=args.work, check=True, capture_output=True, text=True)
    value = json.loads(shown.stdout)
    ranked = [row["item"] for row in value["ranked"]]
    report = {"answers": kept, "as_of": args.as_of, "test_day": value.get("test_day"), "on_list": len(ranked), "ranks": {}}
    for item in args.item:
        report["ranks"][item] = ranked.index(item) + 1 if item in ranked else None
    report["first"] = value["ranked"][:10]
    report["sitting"] = value["sitting"]
    if args.out:
        args.out.write_text(json.dumps({"report": report, "schedule": value}, indent=1))
    print(json.dumps(report, indent=1))
    return 0


if __name__ == "__main__":
    sys.exit(main())
