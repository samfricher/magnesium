#!/usr/bin/env python3
from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from pathlib import Path
from types import SimpleNamespace

sys.path.insert(0, str(Path(__file__).resolve().parent))

import claude_code
import model
import plan_check
from common import REPO, Fixture, load, save, table

HOME = plan_check.PRIVATE / "climb"
MAKES_A_PLAN = ("src", "claude-plugin", "Cargo.toml", "Cargo.lock")
SERVES = "src/record/"
SURE, LEAST, FALL, FULLER, SLOWER, MOST, OWN = 0.05, 2.0, 10.0, 0.1, 1.5, 2 / 3, 0.5
LIMITED = ("usage limit", "rate limit", "hit your limit", "limit reached", "overloaded", "credit balance")


class Stop(SystemExit):
    pass


def git(*words: str) -> str:
    out = subprocess.run(["git", *words], cwd=REPO, capture_output=True, text=True)
    if out.returncode:
        raise SystemExit(out.stderr.strip() or f"git {' '.join(words)} failed")
    return out.stdout.strip()


def planner_now(home: Path) -> str:
    if git("status", "--porcelain", "--", *MAKES_A_PLAN):
        raise SystemExit(f"Commit your change first: a try is a commit, so that it can be found again. Changed: {', '.join(MAKES_A_PLAN)}")
    name = hashlib.sha256("\n".join(git("rev-parse", f"HEAD:{path}") for path in MAKES_A_PLAN).encode()).hexdigest()[:10]
    binary = home / "planners" / name / "magnesium"
    if not binary.is_file():
        built = subprocess.run(["cargo", "build", "--quiet"], cwd=REPO, capture_output=True, text=True)
        if built.returncode:
            raise SystemExit(f"This planner does not build:\n{built.stderr[-3000:]}")
        binary.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(REPO / "target/debug/magnesium", binary)
        save(binary.parent / "planner.json", {"planner": name, "commit": git("rev-parse", "HEAD"), "subject": git("log", "-1", "--format=%s")})
    return name


def scoring_now() -> str:
    if git("status", "--porcelain", "--", "yardstick"):
        raise SystemExit("yardstick/ has changes that are not committed. A climb does not touch the scoring.")
    return git("rev-parse", "HEAD:yardstick")


def ledger(home: Path) -> list[dict]:
    path = home / "ledger.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.is_file() else []


def note(home: Path, row: dict) -> dict:
    row = {"at": datetime.now().astimezone().isoformat(timespec="seconds"), **row}
    with (home / "ledger.jsonl").open("a", encoding="utf-8") as out:
        out.write(json.dumps(row, ensure_ascii=False) + "\n")
    return row


def place_of(home: Path, planner: str, fixture: str, n: int) -> Path:
    return home / "planners" / planner / "rows" / f"{fixture}-{n}.json"


def kept_rows(home: Path, planner: str, fixtures: list[str]) -> list[dict]:
    return [load(p) for name in fixtures for p in sorted((home / "planners" / planner / "rows").glob(f"{name}-[0-9]*.json"))]


def spent(home: Path) -> float:
    return sum((row.get("cost_usd") or 0) + (row.get("judge_usd") or 0) for row in (load(p) for p in home.glob("planners/*/rows/*.json")))


def why_stop(home: Path, plan: dict, now: float | None = None) -> str | None:
    now = now or time.time()
    tries = [row for row in ledger(home) if row["what"] == "try"]
    since = next((n for n, row in enumerate(reversed(tries)) if row["verdict"] == "kept"), len(tries))
    if now >= datetime.fromisoformat(plan["until"]).timestamp():
        return f"it is past {plan['until']}"
    if spent(home) >= plan["usd"]:
        return f"${spent(home):.0f} of the ${plan['usd']:.0f} allowed is spent"
    if since >= plan["stall"]:
        return f"{since} tries in a row brought nothing"
    best = average(kept_rows(home, plan["best"], plan["fixtures"]))
    if best is not None and best >= plan["target"] and plan["best"] != plan["first"]:
        return f"the target of {plan['target']} is reached: {best:.1f}"
    return None


def counts(row: dict) -> bool:
    return bool(row.get("scores")) and not row.get("leaked")


def ready(row: dict, key: str = "end") -> float:
    return statistics.mean(s.get(key, s["end"] if key == "slow_end" else 0) for s in row["scores"]) if counts(row) else 0.0


def told_by(rows: list[dict], fixtures: list[str], key: str) -> float:
    each = [[ready(r, key) for r in rows if r["fixture"] == name and not r.get("leaked")] for name in fixtures]
    return statistics.mean(statistics.mean(values) for values in each if values)


def average(rows: list[dict]) -> float | None:
    by = {}
    for row in rows:
        if not row.get("leaked"):
            by.setdefault(row["fixture"], []).append(ready(row))
    return statistics.mean(map(statistics.mean, by.values())) if by else None


def fullness(rows: list[dict]) -> float:
    return statistics.mean(s["plan_minutes"] / s["minutes"] for row in rows if counts(row) for s in row["scores"])


def build(home: Path, plan: dict, planner: str, fixtures: list[str], builds: int, make=None) -> list[dict]:
    make = make or make_one
    todo = [(name, n) for n in range(1, builds + 1) for name in fixtures if not place_of(home, planner, name, n).is_file()]
    halted = []

    def one(job: tuple[str, int]) -> None:
        if halted or time.time() >= datetime.fromisoformat(plan["until"]).timestamp() or spent(home) >= plan["usd"]:
            halted.append("the time or the money ran out")
            return
        for last in (False, True):
            row = make(home, plan, planner, *job)
            said = " ".join(row.get("errors") or []).lower()
            if row.get("signed_out") or any(word in said for word in LIMITED):
                halted.append(row.get("signed_out") or said[:200])
                return
            if row.get("scores") or last:
                save(place_of(home, planner, *job), row)
                print(f"  {planner} {job[0]} {job[1]}: {f'{ready(row):.1f}' if row.get('scores') else 'no plan: ' + said[:160]} ({row.get('minutes')} min, ${row.get('cost_usd') or 0:.2f})", flush=True)
                return

    with ThreadPoolExecutor(plan["parallel"]) as pool:
        list(pool.map(one, todo))
    if halted:
        raise Stop(f"STOPPED: {halted[0]}. Every finished plan is kept. Run the same command again to go on.")
    return kept_rows(home, planner, fixtures)


def keep_log(work: Path, into: Path) -> None:
    said = next(iter(sorted(work.rglob("stream.jsonl"))), None)
    if said:
        into.parent.mkdir(parents=True, exist_ok=True)
        with said.open("rb") as text, gzip.open(into, "wb") as out:
            shutil.copyfileobj(text, out)


def make_one(home: Path, plan: dict, planner: str, fixture: str, n: int) -> dict:
    work = Path(tempfile.gettempdir()) / "magnesium-climb"
    args = SimpleNamespace(out=home / "planners", work=work, model=plan["model"], effort=plan["effort"], turn_timeout=2400, kept=plan_check.PRIVATE / "plan-check", judge=model.SONNET)
    where = Fixture(plan_check.PRIVATE / "plans" / fixture)
    before = model.SPENT["usd"]
    row = plan_check.attempt((planner, home / "planners" / planner / "magnesium", where, n), args)
    row["judge_usd"] = round((model.SPENT["usd"] - before) / plan["parallel"], 3)
    keep_log(work / f"{planner}-{fixture}-{n}", home / "planners" / planner / "logs" / f"{fixture}-{n}.jsonl.gz")
    shutil.rmtree(work / f"{planner}-{fixture}-{n}", ignore_errors=True)
    return row


def replay(home: Path, plan: dict, source: str, planner: str) -> list[dict]:
    def one(row: dict) -> dict:
        stem = f"plan-build-{row['fixture']}-built-{row['n']}"
        old, new = home / "planners" / source / stem, home / "planners" / planner / stem
        if source != planner:
            shutil.copy2(f"{old}-map.sqlite", f"{new}-map.sqlite")
            shutil.copytree(old, new, dirs_exist_ok=True)
        fixture = Fixture(plan_check.PRIVATE / "plans" / row["fixture"])
        scores = plan_check.hold(Path(f"{new}-map.sqlite"), new, fixture, 60 * plan_check.hours_of(fixture), plan_check.PRIVATE / "plan-check", model.SONNET, home / "planners" / planner / "magnesium")
        row = row | {"scores": scores} | ({} if source == planner else {"side": planner, "replayed": source, "cost_usd": 0, "judge_usd": 0})
        save(place_of(home, planner, row["fixture"], row["n"]), row)
        return row

    rows = [row for row in kept_rows(home, source, plan["fixtures"] + plan["hidden"] * (source == planner)) if row.get("scores")]
    with ThreadPoolExecutor(plan["parallel"]) as pool:
        return list(pool.map(one, rows))


def only_serves(home: Path, best: str) -> None:
    was = load(home / "planners" / best / "planner.json")["commit"]
    other = [path for path in git("diff", "--name-only", was, "HEAD", "--", *MAKES_A_PLAN).splitlines() if not path.startswith(SERVES)]
    if other:
        raise SystemExit(f"A replay reads plans that were made already, so it can only test code in {SERVES}. This change also touches {', '.join(other)}: leave out --replay.")


def flips(gaps: list[float]) -> float:
    seen, count = abs(sum(gaps)) - 1e-9, len(gaps)
    if count <= 15:
        return statistics.mean(abs(sum(g if way >> i & 1 else -g for i, g in enumerate(gaps))) >= seen for way in range(2 ** count))
    dice = random.Random(0)
    return statistics.mean(abs(sum(g * dice.choice((1, -1)) for g in gaps)) >= seen for _ in range(plan_check.DRAWS))


def waited(rows: list[dict]) -> float:
    return round(statistics.mean(r["minutes"] for r in rows if r.get("minutes")), 1)


def weigh(old: list[dict], new: list[dict], fixtures: list[str], paired: bool = False, first: list[dict] | None = None) -> dict:
    first = first or old
    pairs, each, since, broken = [], {}, {}, []
    for name in fixtures:
        a, b = ([ready(r) for r in rows if r["fixture"] == name and not r.get("leaked")] for rows in (old, new))
        if not any(a) or not any(b):
            broken.append(name)
            continue
        since[name] = round(statistics.mean(b) - statistics.mean([ready(r) for r in first if r["fixture"] == name and not r.get("leaked")]), 1)
        pairs.append((a, b))
        each[name] = round(statistics.mean(b) - statistics.mean(a), 1)
    if broken:
        return {"verdict": "broken", "why": f"no plan that could be scored for {', '.join(broken)}", "each": each}
    return {"gap": round(statistics.mean(statistics.mean(b) - statistics.mean(a) for a, b in pairs), 1), "luck": round(flips([y - x for a, b in pairs for x, y in zip(a, b)]) if paired else plan_check.chance(pairs), 3), "each": each, "since": since, "no_plan": sum(not counts(r) for r in new),
            "slow_gap": round(told_by(new, fixtures, "slow_end") - told_by(old, fixtures, "slow_end"), 1), "miss_gap": round(told_by(new, fixtures, "miss_end") - told_by(old, fixtures, "miss_end"), 1), "own": round(told_by(new, fixtures, "of_the_course")), "own_was": round(told_by(first, fixtures, "of_the_course")), "kept_gap": round(told_by(new, fixtures, "kept_end") - told_by(old, fixtures, "kept_end"), 1), "came_back": round(told_by(new, fixtures, "came_back")), "came_back_was": round(told_by(first, fixtures, "came_back")),
            "ready": round(average(new), 1), "full": round(fullness(new), 2), "full_was": round(fullness(first), 2), "minutes": waited(new), "minutes_was": waited(first)}


def judge(told: dict, last: bool) -> dict:
    if told.get("verdict"):
        return told
    lost = [name for name, gap in told["each"].items() if min(gap, told["since"][name]) <= -FALL]
    if told["gap"] <= 0:
        return told | {"verdict": "dropped", "why": "no better than the best planner so far"}
    if not last:
        return told
    if lost:
        return told | {"verdict": "dropped", "why": f"better on average, but it loses {FALL:.0f} points or more on {', '.join(lost)}"}
    if told["luck"] > SURE or told["gap"] < LEAST:
        return told | {"verdict": "not settled", "why": f"luck alone does this {100 * told['luck']:.0f}% of the time"}
    if told["slow_gap"] <= 0:
        return told | {"verdict": "dropped", "why": "better only for a learner who needs a single try at each thing"}
    if sum(gap > 0 for gap in told["each"].values()) < MOST * len(told["each"]):
        return told | {"verdict": "not settled", "why": "the gain comes from a few subjects and not from most of them"}
    if told["miss_gap"] <= 0:
        return told | {"verdict": "dropped", "why": "better only for a learner who gets everything right"}
    if told["own"] < OWN * told["own_was"]:
        return told | {"verdict": "dropped", "why": "it sets less than half as many of the course's own questions as the first planner"}
    if told["kept_gap"] <= 0:
        return told | {"verdict": "dropped", "why": "better on the day, but no better once forgetting is counted"}
    if told["full"] > told["full_was"] + FULLER and told["full"] > 1:
        return told | {"verdict": "dropped", "why": "better, but its plans hold still more work than the hours the learner has"}
    if told["minutes"] > SLOWER * told["minutes_was"]:
        return told | {"verdict": "dropped", "why": "better, but the learner waits much longer for the plan"}
    return told | {"verdict": "kept", "why": "better, and luck does not explain it"}


def start(args) -> int:
    home = HOME / args.name
    if (home / "climb.json").is_file():
        raise SystemExit(f"{home} is there already. Use another --name, or go on with `status` and `try`.")
    for name in args.fixtures + args.hidden:
        fixture = Fixture(plan_check.PRIVATE / "plans" / name)
        plan_check.aims(fixture), plan_check.hours_of(fixture)
        if bool(fixture.data.get("hidden")) != (name in args.hidden):
            raise SystemExit(f"{name} is {'' if fixture.data.get('hidden') else 'not '}marked hidden in its fixture.json")
    home.mkdir(parents=True)
    first = planner_now(home)
    plan = {"fixtures": args.fixtures, "hidden": args.hidden, "first": first, "best": first, "target": args.target, "until": args.until, "usd": args.usd, "stall": args.stall,
            "scoring": scoring_now(), "builds": args.builds, "confirms": args.confirms, "parallel": args.parallel, "model": args.model, "effort": args.effort}
    save(home / "climb.json", plan)
    return again(SimpleNamespace(name=args.name))


def again(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    build(home, plan, plan["first"], plan["fixtures"], plan["builds"])
    return status(args)


def attempt(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    stop = why_stop(home, plan)
    if stop:
        raise Stop(f"STOPPED: {stop}. Run `confirm` if a better planner was found, and write up what the ledger says.")
    if plan.get("scoring") != scoring_now():
        raise SystemExit("yardstick/ is not what it was when the plans were scored, so old and new cannot be compared. Take that change out, or run `rescore`, which is noted in the ledger.")
    planner = planner_now(home)
    if planner == plan["best"]:
        raise SystemExit("This is the best planner so far, word for word. Change something first.")
    if any(row["planner"] == planner and row["verdict"] != "broken" for row in ledger(home) if row["what"] == "try"):
        raise SystemExit("This exact planner was tried already. See `status`.")
    old, first = (kept_rows(home, plan[side], plan["fixtures"]) for side in ("best", "first"))
    if args.replay:
        only_serves(home, plan["best"])
        told, builds = judge(weigh(old, replay(home, plan, plan["best"], planner), plan["fixtures"], paired=True, first=first), last=True), 0
    for builds in () if args.replay else dict.fromkeys((1, plan["builds"])):
        new = build(home, plan, planner, plan["fixtures"], builds)
        told = judge(weigh(old, new, plan["fixtures"], first=first), last=builds == plan["builds"])
        if told.get("verdict"):
            break
        print(f"  after {builds} plan each: {told['gap']:+.1f}. Worth more plans.", flush=True)
    row = note(home, {"what": "try", "planner": planner, "commit": git("rev-parse", "--short", "HEAD"), "idea": args.idea, "against": plan["best"], "builds": builds, **told})
    if row["verdict"] == "kept":
        save(home / "climb.json", plan | {"best": planner})
    print(f"\n{row['verdict'].upper()}: {row['why']}." + (f" {row['gap']:+.1f}, now {row['ready']} of 100." if "gap" in row else ""))
    return status(args)


def confirm(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    if plan["best"] == plan["first"]:
        raise SystemExit("No better planner was found, so there is nothing to confirm.")
    done = [row for row in ledger(home) if row["what"] == "confirm"]
    if any(row["planner"] == plan["best"] for row in done):
        raise SystemExit("This planner was confirmed already. See `status`.")
    if len(done) >= plan["confirms"]:
        raise SystemExit("The hidden subjects were used as often as this climb allows. Looking again would turn them into practice.")
    rows = [build(home, plan, planner, plan["hidden"], args.builds) for planner in (plan["first"], plan["best"])]
    told = weigh(*rows, plan["hidden"])
    held = "broken" if told.get("verdict") else "holds up" if told["gap"] > 0 and told["luck"] <= plan_check.CLEAR else "points the same way, not settled" if told["gap"] > 0 else "does not hold up"
    row = note(home, {"what": "confirm", "planner": plan["best"], "verdict": held, "gap": told.get("gap"), "luck": told.get("luck")})
    print(f"On subjects no try was tuned on, the gain {row['verdict']}: {row['gap']} points, and luck alone does this {100 * (row['luck'] or 0):.0f}% of the time.")
    return 0


CAUSES = {"never": "no question practises it", "thin": "practised, but not enough", "hours": "the plan does not fit the hours", "order": "it fits, but comes too late"}


def losses(rows: list[dict]) -> dict[str, float]:
    found = [s["lost"] for row in rows if counts(row) for s in row["scores"] if s.get("lost")]
    return {cause: statistics.mean(lost[cause] for lost in found) for cause in CAUSES} if found else {}


def why(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    if args.fixture not in plan["fixtures"]:
        raise SystemExit(f"{args.fixture} is not one of the subjects to practise on: {', '.join(plan['fixtures'])}")
    planner = args.planner or plan["best"]
    rows = [row for row in kept_rows(home, planner, [args.fixture]) if counts(row)]
    for n, aim in enumerate(plan_check.aims(Fixture(plan_check.PRIVATE / "plans" / args.fixture))):
        parts = (plan_check.as_parts(aim) if "ideas" in aim else aim)["parts"]
        scores = [row["scores"][n] for row in rows]
        body = [[p["id"], p["marks"], sum(p["id"] in s["unplanned"] for s in scores), sum(p["id"] in s["missed"] and p["id"] not in s["unplanned"] for s in scores), p.get("asks", "")[:150]] for p in parts]
        print(f"\n{aim.get('label') or aim['name']}, {len(scores)} plans\n")
        print(table(["Part", "Marks", "Never planned", "Too late", "What it asks"], sorted((b for b in body if b[2] + b[3]), key=lambda b: -b[1] * (b[2] + b[3]))))
    print(f"\nPlans to read: {home / 'planners' / planner}/plan-build-{args.fixture}-built-*/")
    return 0


def rescore(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    for planner in dict.fromkeys((plan["first"], plan["best"], planner_now(home))):
        replay(home, plan, planner, planner)
    save(home / "climb.json", plan | {"scoring": scoring_now()})
    note(home, {"what": "rescored", "commit": git("rev-parse", "--short", "HEAD"), "verdict": "scoring changed", "why": f"first {average(kept_rows(home, plan['first'], plan['fixtures'])):.1f}, best {average(kept_rows(home, plan['best'], plan['fixtures'])):.1f} under the new scoring"})
    return status(args)


def status(args) -> int:
    home = HOME / args.name
    plan = load(home / "climb.json")
    first, best = (kept_rows(home, plan[side], plan["fixtures"]) for side in ("first", "best"))
    body = []
    for name in plan["fixtures"]:
        a, b = ([ready(r) for r in rows if r["fixture"] == name and counts(r)] for rows in (first, best))
        body.append([name, *(f"{statistics.mean(v):.1f}" if v else "-" for v in (a, b)), " ".join(f"{v:.0f}" for v in b)])
    print(table(["Subject", "Start", "Best now", "Each plan"], body))
    if first and average(first) is not None:
        print(f"\nAll together: {average(first):.1f} at the start, {average(best):.1f} now, target {plan['target']}. Plans hold {fullness(best):.1f} times their hours; at the start {fullness(first):.1f}.")
    if losses(best):
        print("\nMarks lost, of 100: " + "; ".join(f"{losses(best)[cause]:.0f} {words}" for cause, words in CAUSES.items()) + ".")
    tries = ledger(home)
    if tries:
        print("\n" + table(["When", "Commit", "Idea", "Gain", "Luck", "Verdict", "Why"], [[r["at"][11:16], r.get("commit", ""), r.get("idea", r["what"])[:70], r.get("gap"), r.get("luck"), r["verdict"], r.get("why", "")[:80]] for r in tries]))
    stop = why_stop(home, plan)
    print(f"\n${spent(home):.0f} of ${plan['usd']:.0f} spent. Until {plan['until']}. " + (f"STOP: {stop}." if stop else "Go on."))
    return 0


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="yardstick/plan_climb.py", description="Improve the planner in small tries. Each try is a commit, held against the best planner so far, and kept only when luck does not explain the gain.")
    sub = p.add_subparsers(dest="do", required=True)
    for name, about in (("start", "measure today's planner and set the limits"), ("again", "go on measuring today's planner after a stop"), ("try", "hold the planner in this checkout against the best so far"),
                        ("confirm", "hold the best planner against the first on the hidden subjects"), ("rescore", "score the plans of the first and the best planner again, after a change to the scoring"), ("why", "which parts of the tests the best plans miss, on a subject to practise on"), ("status", "what was tried, what was kept, and whether to go on")):
        one = sub.add_parser(name, help=about)
        one.add_argument("--name", required=True)
        if name == "try":
            one.add_argument("--idea", required=True, help="the change and why it should help, in a sentence")
            one.add_argument("--replay", action="store_true", help=f"for a change in {SERVES} only: score the plans that exist under the new code, in a minute and for nothing")
        if name == "why":
            one.add_argument("--fixture", required=True)
            one.add_argument("--planner", help="another planner than the best one")
        if name == "confirm":
            one.add_argument("--builds", type=int, default=2)
        if name == "start":
            one.add_argument("--fixtures", nargs="+", required=True, help="names of fixture folders to climb on")
            one.add_argument("--hidden", nargs="+", required=True, help="names of fixture folders kept for `confirm`")
            one.add_argument("--until", required=True, help="when to stop, such as 2027-01-05T09:00:00-05:00")
            one.add_argument("--usd", type=float, required=True, help="the most to spend, at list prices")
            one.add_argument("--target", type=float, default=80)
            one.add_argument("--stall", type=int, default=8, help="stop after this many tries in a row that bring nothing")
            one.add_argument("--builds", type=int, default=3)
            one.add_argument("--confirms", type=int, default=2)
            one.add_argument("--parallel", type=int, default=4)
            one.add_argument("--model", default=model.SONNET)
            one.add_argument("--effort", default="medium")
    return p


def main(argv: list[str] | None = None) -> int:
    args = parser().parse_args(argv)
    return {"start": start, "again": again, "try": attempt, "confirm": confirm, "rescore": rescore, "why": why, "status": status}[args.do](args)


if __name__ == "__main__":
    raise SystemExit(main())
