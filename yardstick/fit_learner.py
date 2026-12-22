from __future__ import annotations

import argparse
import json
import math
import sqlite3
from collections import defaultdict
from contextlib import closing
from pathlib import Path

import learner
from common import save

TAUGHT = {"explained": "taught", "worked": "shown", "read": "shown", "hinted": "shown"}


def opened(path: Path):
    return closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True))


def sequences(course: Path) -> list[list[dict]]:
    return [sequence for _, sequence in followed(course).values() if sequence]


def practised(course: Path) -> dict[str, list[tuple[str, int]]]:
    return {item: events for item, (events, _) in followed(course).items() if events}


def followed(course: Path) -> dict[str, tuple[list[tuple[str, int]], list[dict]]]:
    steps = defaultdict(list)
    with opened(course / ".magnesium/record.sqlite") as record, opened(course / ".magnesium/map.sqlite") as plan:
        for item, how, at in record.execute("SELECT x.item, x.how, t.at_ms FROM touches x JOIN turns t USING(turn_no)"):
            if how in TAUGHT:
                steps[item].append((at, 1, TAUGHT[how], None))
        for item, mark, helped, posed, at in record.execute(
                "SELECT i.item, i.mark, a.help, a.posed, a.at_ms FROM answers a JOIN answer_items i USING(answer_no) WHERE a.kind = 'practice'"):
            steps[item].append((at, 0, None, (mark, helped, posed == "new_setting")))
        placed = defaultdict(list)
        for answer, item in plan.execute("SELECT DISTINCT answer, item FROM earlier_placements WHERE item IS NOT NULL"):
            placed[answer].append(item)
        for answer, mark, helped, at in record.execute("SELECT answer, mark, help, answered_ms FROM earlier_answers"):
            for item in placed.get(answer, []):
                steps[item].append((at, 0, None, (mark, helped, False)))
    out = {}
    for item, found in steps.items():
        events, sequence = [], []
        for at, _, kind, answered in sorted(found, key=lambda s: (s[0], s[1])):
            if kind:
                events.append((kind, at))
                continue
            mark, helped, turned = answered
            if mark not in learner.MARKS:
                continue
            if helped in (None, "none"):
                sequence.append({"item": item, "at": at, "mark": mark, "turned": turned, "before": list(events)})
            events.append((learner.after(mark, helped not in (None, "none")), at))
        out[item] = (events, sequence)
    return out


def eased(params: dict, step: dict) -> float:
    return learner.trace(params, step["before"], step["at"]) - (params["turned"] if step["turned"] else 0)


def share(params: dict, found: list[list[dict]]) -> dict:
    rows = []
    for sequence in found:
        for n, step in enumerate(sequence):
            weights = []
            for node, weight in learner.NODES:
                p = weight
                for past in sequence[:n]:
                    p *= learner.chances(params, eased(params, past) - node * params["spread"])[learner.MARKS.index(past["mark"])]
                weights.append(p)
            total = sum(weights) or 1
            right = sum(w / total * learner.chances(params, eased(params, step) - node * params["spread"])[0]
                        for w, (node, _) in zip(weights, learner.NODES))
            rows.append((right, step["mark"] == "right", n))
    base = sum(r for _, r, _ in rows) / len(rows)
    rows.sort()
    fifth = max(1, len(rows) // 4)
    return {"answers": len(rows), "said_right": round(sum(p for p, _, _ in rows) / len(rows), 3), "was_right": round(base, 3),
            "log_loss": round(-sum(math.log(max(1e-6, p if r else 1 - p)) for p, r, _ in rows) / len(rows), 3),
            "log_loss_if_always_the_average": round(-(base * math.log(base) + (1 - base) * math.log(1 - base)), 3) if 0 < base < 1 else None,
            "by_quarter": [[round(sum(p for p, _, _ in rows[i:i + fifth]) / len(rows[i:i + fifth]), 2), round(sum(r for _, r, _ in rows[i:i + fifth]) / len(rows[i:i + fifth]), 2)]
                           for i in range(0, fifth * 4, fifth)]}


def main():
    p = argparse.ArgumentParser(description="Fit the simulated learner to real study records, read only")
    p.add_argument("courses", nargs="+", type=Path, help="study folders with .magnesium/record.sqlite and map.sqlite")
    p.add_argument("--trust", type=float, default=0.02, help="how strongly the gains from practice stay near their published sizes")
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    found = {c.name: sequences(c) for c in args.courses}
    held = {}
    for name, own in found.items():
        others = [s for other, seqs in found.items() if other != name for s in seqs]
        if others:
            held[name] = share(learner.fit(others, trust=args.trust), own)
            print("fit on the others, tried on", name, json.dumps(held[name]), flush=True)
    everything = [s for seqs in found.values() for s in seqs]
    params = learner.fit(everything, trust=args.trust)
    print("all", json.dumps({k: round(params[k], 2) for k in learner.NAMES}), json.dumps(share(params, everything)))
    save(args.out, {"params": params, "tried_on_a_course_it_never_saw": held, "answers": {k: sum(map(len, v)) for k, v in found.items()}})


if __name__ == "__main__":
    main()
