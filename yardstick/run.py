#!/usr/bin/env python3
from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import adapter as adapters
import check_calibration
import check_coverage
import check_earlier
import check_evidence
import check_history
import check_plan_build
import check_scenes
import check_second_marker
import check_turn_cost
import check_use
from common import default_out, emit

CHECKS = {
    "coverage": check_coverage,
    "evidence": check_evidence,
    "turn-cost": check_turn_cost,
    "scenes": check_scenes,
    "plan-build": check_plan_build,
    "history": check_history,
    "use": check_use,
    "earlier": check_earlier,
    "judge-calibration": check_calibration,
    "second-marker": check_second_marker,
}
LIVE = {"scenes", "plan-build", "history", "judge-calibration", "second-marker"}
NO_RUNTIME = {"judge-calibration", "second-marker"}
ONE_JUDGE = {"plan-build", "history"}


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="yardstick/run.py", description="Measure Magnesium with the same checks every phase.")
    p.add_argument("check", choices=sorted(CHECKS))
    p.add_argument("--fixture", type=Path, help="a fixture folder with fixture.json")
    p.add_argument("--binary", type=Path, help="the magnesium binary to measure (every check but judge-calibration and second-marker needs it)")
    p.add_argument("--plugin", type=Path, help="the Claude Code plugin folder for live runs (default: the one init installs)")
    p.add_argument("--out", type=Path, default=default_out(), help="where results are written")
    p.add_argument("--work", type=Path, help="where scratch run folders go (default: a runs folder beside --out)")
    p.add_argument("--adapter", default="today", choices=sorted(adapters.ADAPTERS), help="how the checks reach the runtime")
    p.add_argument("--model", default="claude-sonnet-5-5", help="history and second-marker: one model or several, comma-separated")
    p.add_argument("--effort", default="medium")
    p.add_argument("--mode", default=None, help="turn-cost: transcript or scripted; plan-build: score or live")
    p.add_argument("--transcript", help="turn-cost transcript mode: a lesson .jsonl, instead of the fixture's transcripts")
    p.add_argument("--days", nargs="*", help="turn-cost transcript mode: only these days (YYYY-MM-DD)")
    p.add_argument("--runs", type=int, help="scenes: runs per scene (default 3); second-marker: times each case is sent (default 1)")
    p.add_argument("--scene", nargs="*", help="scenes: only these scene ids")
    p.add_argument("--suite", help="scenes: a named set of scenes from scenes.json, run once each (smoke is three scenes for an occasional run on a stronger model)")
    p.add_argument("--parallel", type=int, default=3, help="scenes and history: live runs at a time")
    p.add_argument("--rejudge", type=Path, help="scenes and history: judge the runs saved in this result file again, with no new live runs")
    p.add_argument("--host", help="turn-cost transcript mode: only the fixture's transcripts from this host (window or claude-code)")
    p.add_argument("--turn-timeout", type=float, default=1800, help="seconds to wait for one live reply")
    p.add_argument("--plan", help="plan-build score mode: score this plan folder instead of the fixture's plans")
    p.add_argument("--map-view", help="plan-build score mode with --plan: the course map JSON saved beside that plan, so a block's tasks count by their kind")
    p.add_argument("--planning", default="lesson", choices=["lesson", "own-run"], help="plan-build: where planning happens")
    p.add_argument("--judge", action="store_true", help="plan-build score mode: also run the judged counts")
    p.add_argument("--keep-plan", action="store_true", help="plan-build live: keep the fixture's own plan folder in the copy")
    p.add_argument("--builds", type=int, default=1, help="plan-build live: how many separate builds, run --parallel at a time")
    p.add_argument("--settle-index", action="store_true", help="plan-build live: let the source index finish before Claude Code starts")
    p.add_argument("--max-turns", type=int, default=8, help="plan-build live: most learner messages before the build is scored as it stands")
    p.add_argument("--map-from", help="coverage, and evidence with --adapter turn: a study folder whose .magnesium/map.sqlite a planning run built (evidence also takes the map file itself)")
    p.add_argument("--arms", nargs="*", choices=list(check_history.ARMS), help="history: only these arms")
    p.add_argument("--question", nargs="*", help="history: only these question ids")
    p.add_argument("--case", nargs="*", help="second-marker: only these case ids")
    p.add_argument("--judge-model", help="the judge: a Claude model id, openai:<model>, gemini:<model> or fixed:<path to canned verdicts>; "
                   "scenes and judge-calibration take several, comma-separated, and a verdict passes only when all pass it "
                   "(default: claude-sonnet-5-5 for history and judge-calibration, --model for scenes and plan-build)")
    p.add_argument("--gold", type=Path, default=check_calibration.GOLD, help="judge-calibration: the gold exchanges to judge")
    p.add_argument("--folder", help="use: count this study folder's record instead of the fixture's; it is copied first and the copy is read")
    p.add_argument("--refresh-attempts", action="store_true", help="evidence: rewrite the fixture's attempts.json from a replay of its scripted record")
    p.add_argument("--earlier-store", type=Path, help="plan-build live: a folder holding a copy of an older store (state.sqlite, sittings.sqlite, config.toml), put into each copy first, so the build starts with answers recorded before the record")
    p.add_argument("--target", help="earlier: the target to read, when the folder has several and no fixture names one")
    p.add_argument("--sample", type=int, default=check_earlier.SAMPLE, help="earlier: how many placements made by a model go on the sheet for checking by hand")
    p.add_argument("--seed", type=int, default=check_earlier.SEED, help="earlier: the seed that picks them")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    if args.mode is None:
        args.mode = {"turn-cost": "transcript", "plan-build": "score"}.get(args.check)
    if args.check == "turn-cost" and args.mode not in ("transcript", "scripted"):
        raise SystemExit("turn-cost --mode is transcript or scripted")
    if args.check == "plan-build" and args.mode not in ("score", "live"):
        raise SystemExit("plan-build --mode is score or live")
    if args.runs is None:
        args.runs = 1 if args.check == "second-marker" else 3
    needs_runtime = args.check not in NO_RUNTIME
    if needs_runtime and not args.binary:
        raise SystemExit("--binary is needed")
    if needs_runtime and not args.fixture and not (args.check == "turn-cost" and args.transcript) and not (args.check in ("use", "earlier") and args.folder):
        raise SystemExit("--fixture is needed")
    if args.judge_model is None:
        args.judge_model = args.model if args.check in ("scenes", "plan-build") else "claude-sonnet-5-5"
    if "fable" in args.model.lower() or "fable" in args.judge_model.lower():
        raise SystemExit("Live runs never use a Fable model")
    if args.check in ONE_JUDGE and "," in args.judge_model:
        raise SystemExit(f"{args.check} takes one judge model, not several")
    args.out = args.out.resolve()
    args.work = (args.work or args.out.parent / "runs").resolve()
    runtime = adapters.make(args.adapter, args.binary, args.plugin, args.work) if needs_runtime else None
    result, text = CHECKS[args.check].run(args, runtime)
    if runtime is not None:
        result.setdefault("binary", str(args.binary))
        result.setdefault("binary_version", runtime.version())
    name = result.get("fixture") or result.get("name") or "result"
    suffix = f"-{args.mode}" if args.check in ("turn-cost", "plan-build") else f"-{args.suite}" if args.check == "scenes" and args.suite else ""
    emit(args.out, args.check + suffix, name, result, text)
    return int(result.get("exit_code") or 0)


if __name__ == "__main__":
    raise SystemExit(main())
