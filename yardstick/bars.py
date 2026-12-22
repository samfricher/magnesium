from __future__ import annotations

import random
from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, timedelta
from pathlib import Path

import marker
import model
from common import day_begins, study_day
from marker import Case
from record import Record

DAY = 86_400_000
ATTACHED = ("Photo of my working:", "@\"", "@/")
RECHECKED = 16
TIME_TO_RETURN = 4 * DAY


@dataclass
class Bar:
    name: str
    asks: str
    limit: float
    chances: float = 0
    faults: list[str] = field(default_factory=list)
    weight: float | None = None

    @property
    def share(self) -> float:
        return (len(self.faults) if self.weight is None else self.weight) / self.chances if self.chances else 0.0

    @property
    def state(self) -> str:
        if not self.chances:
            return "nothing to check"
        return "FAILS" if self.share > self.limit else "clear"


def eve(record: Record, target: str, now_ms: int) -> int:
    day = record.test_day(target)
    return min(now_ms, day_begins(day)) if day else now_ms


def dropped_misses(record: Record, target: str, now_ms: int) -> Bar:
    bar, end = Bar("dropped misses", "A question got wrong four days or more before the test is asked again, on any case of the idea.", 0.20), eve(record, target, now_ms)
    asked = defaultdict(list)
    for answer in record.answers:
        for item, mark in answer["marks"].items():
            asked[record.key(item)].append((answer["at_ms"], mark, item))
    for row in record.earlier:
        item = record.placed.get(row["answer"])
        if item:
            asked[record.key(item)].append((row["answered_ms"], row["mark"], item))
    for key, rows in sorted(asked.items()):
        rows.sort()
        missed = [(at, item) for at, mark, item in rows if mark in ("partly", "wrong", "blank") and at < end - TIME_TO_RETURN and record.in_scope(item, target) and item in record.items]
        if missed:
            bar.chances += 1
            if not any(missed[-1][0] < at < end for at, _, _ in rows):
                bar.faults.append(f"{record.named(missed[-1][1])[:80]}: missed on {study_day(missed[-1][0])}, never asked again")
    return bar


def crowded_days(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("crowded days", "While parts of the test are untried, most of a day's questions are not re-asks.", 0.0)
    first: dict[str, int] = {}
    for at, item in sorted([(t["at_ms"], t["item"]) for t in record.touches] + [(a["at_ms"], i) for a in record.answers for i in a["marks"]]):
        first.setdefault(record.key(item), at)
    leaves = {record.key(i) for i, r in record.items.items() if r["kind"] in ("form", "idea", "foundation", "bridge") and record.in_scope(i, target)}
    days = defaultdict(list)
    for task in record.tasks.values():
        if task["items"]:
            days[study_day(task["at_ms"])].append(task)
    for day, tasks in sorted(days.items()):
        begin = day_begins(day)
        untried = sum(first.get(key, now_ms) >= begin for key in leaves)
        if len(tasks) < 6 or untried < max(3, len(leaves) / 10):
            continue
        bar.chances += 1
        again = sum(all(first.get(record.key(i), now_ms) < begin for i in task["items"]) for task in tasks)
        if again > len(tasks) / 2:
            bar.faults.append(f"{day}: {again} of {len(tasks)} questions were re-asks with {untried} ideas untried")
    return bar


def cold_starts(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("cold starts", "The first question on an idea comes after some teaching, or they can at least begin it.", 0.10)
    taught, met = defaultdict(lambda: now_ms), set()
    for touch in record.touches:
        taught[record.key(touch["item"])] = min(taught[record.key(touch["item"])], touch["at_ms"])
    for answer in record.answers:
        task = record.tasks.get(answer["task_no"])
        for item, mark in answer["marks"].items():
            key = record.key(item)
            if key in met or task is None:
                continue
            met.add(key)
            bar.chances += 1
            if mark == "blank" and taught[key] > task["at_ms"]:
                bar.faults.append(f"{record.named(item)[:80]}: first asked on {study_day(task['at_ms'])} with nothing taught, left blank")
    return bar


def lost_work(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("lost work", "Work handed in as a photo or a file is marked and kept.", 0.10)
    if not record.turns:
        return bar
    begins = min(t["at_ms"] for t in record.turns.values())
    marked = {record.turns[a["turn_no"]]["learner_event"] for a in record.answers}
    for message in record.messages.values():
        if message["speaker"] == "learner" and message["at_ms"] >= begins and any(word in message["text"] for word in ATTACHED) and record.photos(message["text"], there=False):
            bar.chances += 1
            if message["event_id"] not in marked:
                bar.faults.append(f"{study_day(message['at_ms'])}: a file was sent and no answer was kept from that message")
    return bar


def unmarked_tests(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("unmarked tests", "Once a test is over its real mark reaches the record.", 0.0)
    for slug in sorted(record.targets):
        day = record.test_day(slug)
        if day and day + timedelta(days=30) < study_day(now_ms) and any(t["target"] == slug for t in record.turns.values()):
            bar.chances += 1
            if not any(m["target"] == slug for m in record.test_marks):
                bar.faults.append(f"{record.targets[slug]['label']} was on {day} and has no mark")
    return bar


def empty_draws(record: Record, target: str, drawn: list) -> Bar:
    bar = Bar("empty draws", "A drawn question is set cold, at the level of the test, and answered alone.", 0.25)
    for one in drawn:
        bar.chances += 1
        if one.high - one.low >= 0.5:
            bar.faults.append(f"{one.lot['day']} {record.named(one.lot['item'])[:60]}: {one.why or 'the marker could not use it'}")
    return bar


def paper_bars(record: Record, target: str, now_ms: int, parts: list[dict], links: dict[str, list[str]]) -> list[Bar]:
    missing = Bar("off the plan", "What real papers ask is on the plan.", 0.10, weight=0.0)
    untried = Bar("never practised", "What real papers ask has been answered at least once by the eve of the test.", 0.20, weight=0.0)
    end = eve(record, target, now_ms)
    tried = {record.key(i) for a in record.answers if a["at_ms"] < end for i in a["marks"]}
    for part in parts:
        entries = links.get(part["part"]) or []
        said = f"{part['part']} ({part['marks']:g} marks): {part['asks'][:70]}"
        for bar, bad in ((missing, not entries), (untried, not any(record.key(e) in tried for e in entries))):
            bar.chances += part["marks"]
            if bad:
                bar.weight += part["marks"]
                bar.faults.append(said)
    return [missing, untried]


def case_of(record: Record, answer: dict, item: str, parts: list[dict] = (), links: dict | None = None) -> Case:
    import panel
    task = record.tasks[answer["task_no"]]
    turn = record.turns[task["turn_no"]]
    asked_ms, begin = task["at_ms"], day_begins(study_day(task["at_ms"]))
    question = record.question(task)
    talk = [m for m in record.messages.values() if begin <= m["at_ms"] <= asked_ms and m["event_id"] != turn["reply_event"] and m["speaker"] in ("learner", "tutor")]
    after = [m for m in record.between(answer_thread(record, answer), asked_ms, record.turns[answer["turn_no"]]["at_ms"])
             if m["event_id"] not in (turn["reply_event"], record.turns[answer["turn_no"]]["learner_event"], record.turns[answer["turn_no"]]["reply_event"])]
    said = "\n\n".join(f"{m['speaker'].capitalize()}: {m['text']}" for m in talk + after)
    key = record.key(item)
    earlier = [record.question(t)[:1500] for t in record.tasks.values() if t["at_ms"] < asked_ms and key in {record.key(i) for i in t["items"]}]
    words = record.said(answer)
    return Case(record.named(item), question, words, said, earlier[-6:], panel.asked_like(record, item, list(parts), links or {}), record.photos(words))


def answer_thread(record: Record, answer: dict) -> str:
    return record.turns[answer["turn_no"]]["thread"]


def hollow_marks(record: Record, target: str, now_ms: int, kept: Path | None, seed: int = 0) -> tuple[Bar, list[dict]]:
    bar = Bar("hollow marks", "An answer the engine counts as a pass is right and unaided to a marker who was not there.", 0.15)
    pool = [(a, item) for a in record.answers if a["help"] == "none" and a["task_no"] in record.tasks and record.said(a) for item, outcome in a["outcomes"].items() if outcome == "pass"]
    chosen = random.Random(f"{seed}/{len(pool)}").sample(pool, min(RECHECKED, len(pool)))

    def work(one: tuple[dict, str]) -> dict:
        answer, item = one
        case = case_of(record, answer, item)
        if "photo" in case.answer.lower() and not case.photos:
            return {"item": item, "day": study_day(answer["at_ms"]).isoformat(), "verdicts": [], "unread": True}
        return {"item": item, "day": study_day(answer["at_ms"]).isoformat(), "verdicts": marker.marked(case, kept)}

    rows = model.ask_all(work, chosen)
    for row in rows:
        if not row["verdicts"] or not all(v["readable"] for v in row["verdicts"]):
            continue
        bar.chances += 1
        poor, shown = all(v["mark"] < 0.75 for v in row["verdicts"]), all(v["given"] != "none" for v in row["verdicts"])
        if poor or shown:
            bar.faults.append(f"{record.named(row['item'])[:70]} on {row['day']}: {'not a full answer' if poor else 'the step had been given'} ({row['verdicts'][0]['why'][:120]})")
    return bar, rows


def plain(record: Record, target: str, now_ms: int) -> list[Bar]:
    return [check(record, target, now_ms) for check in (dropped_misses, crowded_days, cold_starts, lost_work, unmarked_tests)]
