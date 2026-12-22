from __future__ import annotations

import hashlib
import json
from collections import defaultdict
from dataclasses import dataclass, field

import estimate
from common import study_day
from record import Record

WINDOW = 40
FEWEST = 10
MOST_NAMED = 3
CAPS = (1.0, 1.25, 1.5, 2.0, 3.0, 4.0)
EXPECTED = 0.6


def unit(seed: str, target: str, day: str, nth: int, opened_ms: int) -> float:
    digest = hashlib.sha256(f"{seed}\n{target}\n{day}\n{nth}\n{opened_ms}".encode()).digest()
    return (int.from_bytes(digest[:8], "big") >> 11) / (1 << 53)


def draw(leaves: list, taken: list[str], at: float) -> tuple[str, float] | None:
    open_ = [(item, weight) for item, _, weight, state in leaves if state == "met" and item not in taken]
    total = sum(weight for _, weight in open_)
    if not total > 0:
        return None
    left = at * total
    for item, weight in open_:
        left -= weight
        if left < 0:
            break
    return item, weight / total


def tampered(record: Record) -> list[str]:
    seed, faults, taken, seen = record.meta.get("lot_seed", ""), [], defaultdict(list), defaultdict(int)
    for lot in record.lots:
        key = (lot["target"], lot["day"])
        seen[key] += 1
        if lot["nth"] != seen[key]:
            faults.append(f"lot {lot['lot_no']}: the day's draw {seen[key]} is missing")
        found = draw(json.loads(lot["frame"])["leaves"], taken[key], unit(seed, *key, lot["nth"], lot["drawn_ms"]))
        if found is None or found[0] != lot["item"] or abs(found[1] - lot["chance"]) > 1e-6:
            faults.append(f"lot {lot['lot_no']}: the seed draws {found and found[0]}, the record holds {lot['item']}")
        taken[key].append(lot["item"])
    numbers = [lot["lot_no"] for lot in record.lots]
    if numbers and numbers != list(range(1, len(numbers) + 1)):
        faults.append("a lot number is missing")
    return faults


@dataclass
class Drawn:
    lot: dict
    state: str
    task: dict | None = None
    answer: dict | None = None
    low: float = 0.0
    high: float = 1.0
    why: str = ""
    verdicts: list[dict] = field(default_factory=list)


def found(record: Record, lot: dict) -> Drawn:
    item, (begin, end) = record.home(lot["item"]), record.day_of(lot["drawn_ms"])
    task = next((t for t in record.tasks.values() if lot["drawn_ms"] <= t["at_ms"] < end and item in t["items"]), None)
    until = task["at_ms"] if task else end
    if record.worked(item, begin, until):
        return Drawn(lot, "spoiled", task, why="taught or asked that day before it was set")
    if task is None:
        return Drawn(lot, "skipped", why="never set")
    if len(task["items"]) > MOST_NAMED:
        return Drawn(lot, "crowded", task, why=f"set inside a question that names {len(task['items'])} items")
    given = [a for a in record.answers if a["task_no"] == task["task_no"]]
    if not given:
        return Drawn(lot, "skipped", task, why="set and never answered")
    first = [a for a in given if a["turn_no"] == given[0]["turn_no"]]
    answer = next((a for a in first if item in a["marks"]), first[0])
    if answer["help"] != "none":
        return Drawn(lot, "helped", task, answer, why=f"answered with a {answer['help']}")
    if answer["source"] in ("open", "peeked"):
        return Drawn(lot, "open", task, answer, why="answered with the source open")
    return Drawn(lot, "answered", task, answer)


@dataclass
class Score:
    target: str
    drawn: list[Drawn]
    held: float
    lost: float
    guess: float | None
    met: float | None
    never: float | None
    cut: float | None
    unasked: float | None
    papers: float | None

    @property
    def top(self) -> float:
        return max(self.held, 1 - self.lost)

    def says(self) -> str:
        return "no verdict yet" if len(self.drawn) < FEWEST else "shown"


def ratios(frame: dict, panel: dict[str, float] | None, key) -> dict[str, float]:
    if panel is None:
        return {item: 1.0 for item, _, _, _ in frame["leaves"]}
    planned = defaultdict(float)
    for item, _, weight, _ in frame["leaves"]:
        planned[key(item)] += weight
    return {item: panel.get(key(item), 0.0) / planned[key(item)] for item, _, _, _ in frame["leaves"]}


def state_share(frame: dict, state: str) -> float:
    return sum(weight for _, _, weight, now in frame["leaves"] if now == state)


def reachable(frame: dict, lean: dict[str, float], cap: float) -> float:
    return sum(weight * min(lean[item], cap) for item, _, weight, state in frame["leaves"] if state == "met")


def best_cap(days: list[tuple[dict, dict[str, float]]], n: int, sure: float) -> float:
    def hoped(cap: float) -> float:
        reach = sum(reachable(frame, lean, cap) for frame, lean in days) / len(days)
        return cap * estimate.at_least([min(1.0, EXPECTED * reach / cap)] * n, sure)

    return max(CAPS, key=hoped)


def score(target: str, drawn: list[Drawn], panel: dict[str, float] | None = None, key=str, sure: float = estimate.SURE) -> Score:
    drawn = drawn[-WINDOW:]
    if not drawn:
        return Score(target, [], 0.0, 0.0, None, None, None, None, None, panel and sum(panel.values()))
    frames = {one.lot["day"]: json.loads(one.lot["frame"]) for one in drawn}
    leans = {day: ratios(frame, panel, key) for day, frame in frames.items()}
    cap = best_cap([(frames[day], leans[day]) for day in frames], len(drawn), sure)
    held, lost, before = [], [], defaultdict(lambda: [0.0, 0.0])
    for one in drawn:
        day = one.lot["day"]
        item, _, weight, _ = next(leaf for leaf in frames[day]["leaves"] if leaf[0] == one.lot["item"])
        lean, got = min(leans[day][item], cap), before[day]
        held.append((got[0] + weight / one.lot["chance"] * lean * one.low) / cap)
        lost.append((got[1] + weight / one.lot["chance"] * lean * (1 - one.high)) / cap)
        got[0] += weight * lean * one.low
        got[1] += weight * lean * (1 - one.high)
    last = frames[drawn[-1].lot["day"]]
    return Score(
        target, drawn, cap * estimate.at_least([min(1.0, v) for v in held], sure), cap * estimate.at_least([min(1.0, v) for v in lost], sure),
        cap * sum(held) / len(held),
        state_share(last, "met") + state_share(last, "today"), state_share(last, "never"), state_share(last, "cut"), last["bare"],
        panel and sum(panel.values()))
