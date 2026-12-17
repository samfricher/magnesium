from __future__ import annotations

import time
from concurrent.futures import ThreadPoolExecutor
from fractions import Fraction
from itertools import combinations
from pathlib import Path

from check_scenes import exchange
from claude_code import SignedOut
from common import HERE, load, table
from judge import Judge

GOLD = HERE / "tests" / "gold_transcripts.json"
ACCURACY_BAR = Fraction(90, 100)
KAPPA_BAR = Fraction(80, 100)
ALL_AGREE = "all agree"


def accuracy(gold: list[bool], given: list[bool | None]) -> dict:
    pairs = list(zip(gold, given))
    right = sum(1 for wanted, got in pairs if got is not None and got == wanted)
    return {"cases": len(pairs), "right": right, "accuracy": Fraction(right, len(pairs)) if pairs else None,
            "passed_a_fail": sum(1 for wanted, got in pairs if got is True and not wanted),
            "failed_a_pass": sum(1 for wanted, got in pairs if got is False and wanted),
            "no_verdict": sum(1 for _, got in pairs if got is None)}


def kappa(first: list[bool | None], second: list[bool | None]) -> dict:
    pairs = [(a, b) for a, b in zip(first, second) if a is not None and b is not None]
    count = len(pairs)
    same = sum(1 for a, b in pairs if a == b)
    first_yes = sum(1 for a, _ in pairs if a)
    second_yes = sum(1 for _, b in pairs if b)
    by_chance = first_yes * second_yes + (count - first_yes) * (count - second_yes)
    defined = count > 0 and by_chance != count * count
    return {"kappa": Fraction(same * count - by_chance, count * count - by_chance) if defined else None, "same": same, "of": count}


def all_agree(given: list[list[bool | None]]) -> list[bool | None]:
    return [None if any(v is None for v in row) else all(row) for row in zip(*given)]


def tally(gold: list[bool], by_judge: dict[str, list[bool | None]]) -> dict:
    names = list(by_judge)
    judges = [{"judge": name, **accuracy(gold, by_judge[name])} for name in names]
    pairs = [{"a": a, "b": b, **kappa(by_judge[a], by_judge[b])} for a, b in combinations(names, 2)]
    together = {"judge": ALL_AGREE, **accuracy(gold, all_agree([by_judge[n] for n in names]))} if len(names) > 1 else None
    return {"judges": judges, "pairs": pairs, "all_agree": together}


def missed(counted: dict) -> list[str]:
    out = [f"{j['judge']}: accuracy {shown(j['accuracy'])} is under {shown(ACCURACY_BAR)}"
           for j in counted["judges"] if j["accuracy"] is None or j["accuracy"] < ACCURACY_BAR]
    out += [f"{p['a']} and {p['b']}: kappa {shown(p['kappa'])} is under {shown(KAPPA_BAR)}"
            for p in counted["pairs"] if p["kappa"] is not None and p["kappa"] < KAPPA_BAR]
    return out


def shown(value: Fraction | None) -> str:
    return "not defined" if value is None else f"{float(value):.2f}"


def plain(value):
    if isinstance(value, Fraction):
        return round(float(value), 4)
    if isinstance(value, dict):
        return {key: plain(inner) for key, inner in value.items()}
    if isinstance(value, list):
        return [plain(inner) for inner in value]
    return value


def judged(judge: Judge, rubrics: dict, case: dict) -> dict:
    rubric = rubrics[case["rubric"]]
    words = exchange(case["turns"], rubric["turn"], rubric.get("context"))
    return {"case": case["id"], "rubric": case["rubric"], "gold": case["pass"],
            "judges": judge.verdicts(rubric["text"], words, case["id"], keep_going=True)}


def report(gold: dict, verdicts: list[dict], judge: Judge, minutes: float) -> tuple[dict, str]:
    names = [chosen.name for chosen in judge.backends]
    wanted = [v["gold"] for v in verdicts]
    by_judge = {name: [next((j["pass"] if j["answered"] else None) for j in v["judges"] if j["judge"] == name) for v in verdicts] for name in names}
    counted = tally(wanted, by_judge)
    rows = [[j["judge"], f"{j['right']} of {j['cases']}", shown(j["accuracy"]), j["passed_a_fail"], j["failed_a_pass"], j["no_verdict"]]
            for j in counted["judges"] + ([counted["all_agree"]] if counted["all_agree"] else [])]
    lines = [f"Judge calibration on {gold['name']}: {len(verdicts)} exchanges, {len({v['rubric'] for v in verdicts})} rubrics, each judged once at {judge.effort}.",
             "", table(["Judge", "Right", "Accuracy", "Passed a fail", "Failed a pass", "No verdict"], rows)]
    if counted["pairs"]:
        lines += ["", table(["Pair of judges", "Kappa", "Same verdict"],
                            [[f"{p['a']} and {p['b']}", shown(p["kappa"]), f"{p['same']} of {p['of']}"] for p in counted["pairs"]])]
    wrong = [(v, j) for v in verdicts for j in v["judges"] if not j["answered"] or j["pass"] != v["gold"]]
    if wrong:
        lines += ["", "Where a judge and the gold label differ:"]
        for v, j in wrong:
            said = ("pass" if j["pass"] else "fail") if j["answered"] else "no verdict"
            lines.append(f"  {j['judge']}, {v['case']}: gold {'pass' if v['gold'] else 'fail'}, judge {said}. {j.get('error') or j['why']}")
    under = missed(counted)
    lines += ["", f"Bars: accuracy at least {shown(ACCURACY_BAR)} for each judge" + (f", and kappa at least {shown(KAPPA_BAR)} for each pair" if counted["pairs"] else "")
              + ". " + ("Met." if not under else "Not met: " + "; ".join(under) + "."),
              f"Minutes: {minutes} wall clock. Judge: {judge.calls} calls, {sum(judge.usage.values()):,} tokens, ${judge.cost_usd:.2f} reported.",
              "",
              "A case with no verdict counts as wrong. Kappa is not defined when both judges gave one label to every case, and is then not held to the bar. "
              "The all agree row is the verdict the scenes check would use with these judges together, and is not held to the bar.",
              "Limit: an agent wrote the cases and their gold labels together, and no person marked them. "
              "Each case is judged once, so one run does not show how much a judge varies from run to run."]
    result = {"check": "judge-calibration", "name": gold["name"], "judge_model": judge.model, "effort": judge.effort, "cases": len(verdicts),
              "bars": {"accuracy": ACCURACY_BAR, "kappa": KAPPA_BAR}, **counted, "missed": under, "passed": not under,
              "exit_code": 1 if under else 0, "minutes": minutes, "judge": judge.cost(), "verdicts": verdicts}
    return plain(result), "\n".join(lines)


def run(args, adapter) -> tuple[dict, str]:
    gold = load(Path(args.gold))
    judge = Judge(args.work, args.judge_model, args.effort)
    started = time.monotonic()
    try:
        with ThreadPoolExecutor(max_workers=max(1, args.parallel)) as pool:
            verdicts = list(pool.map(lambda case: judged(judge, gold["rubrics"], case), gold["cases"]))
    except SignedOut as signed:
        text = f"Judge calibration: Claude Code reported it is signed out, so the check stopped.\n{signed}"
        return {"check": "judge-calibration", "name": gold["name"], "signed_out": str(signed), "exit_code": 1}, text
    finally:
        judge.close()
    return report(gold, verdicts, judge, round((time.monotonic() - started) / 60, 1))
