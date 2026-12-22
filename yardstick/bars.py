from __future__ import annotations

import random
from collections import defaultdict
from dataclasses import dataclass, field
from pathlib import Path

import marker
import model
from common import day_begins, study_day
from marker import Case
from record import Record

DAY = 86_400_000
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
    return min(now_ms, record.begins(target) or now_ms)


def dropped_misses(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("dropped misses", "What they got wrong four days or more before the test is asked again on a later day, unaided: the same way of asking it, not a neighbour of it.", 0.20)
    end, answered = eve(record, target, now_ms), {a["task_no"] for a in record.answers}
    rows = [(a["at_ms"], item, mark, a["help"] == "none") for a in record.answers for item, mark in a["marks"].items()]
    rows += [(r["answered_ms"], record.placed[r["answer"]], r["mark"], True) for r in record.earlier if r["answer"] in record.placed]
    alone, left, missed = defaultdict(list), defaultdict(list), {}
    for at, item, mark, unaided in sorted(rows):
        for one in {record.home(item), record.key(item)} if unaided else ():
            alone[one].append(at)
        if mark in ("partly", "wrong", "blank") and at < end - TIME_TO_RETURN and not record.let_go(item, target):
            missed[record.home(item)] = at
    for task in record.tasks.values():
        for item in task["items"] if task["task_no"] not in answered else ():
            for one in {record.home(item), record.key(item)}:
                left[one].append(task["at_ms"])
    for item, at in sorted(missed.items()):
        after = record.day_of(at)[1]
        came_back = any(after <= when < end for when in alone[item])
        if not came_back and any(after <= when < end for when in left[item]):
            continue
        bar.chances += 1
        if not came_back:
            bar.faults.append(f"{record.named(item)[:80]}: missed on {study_day(at)}, never asked on a later day")
    return bar


def lost_work(record: Record, target: str, now_ms: int) -> Bar:
    bar = Bar("lost work", "Work handed in as a photo or a file is marked and kept.", 0.10)
    if not record.turns:
        return bar
    begins = min(t["at_ms"] for t in record.turns.values())
    kept = []
    for answer in record.answers:
        turn, task = record.turns[answer["turn_no"]], record.tasks.get(answer["task_no"])
        kept.append((turn["thread"], task["at_ms"] if task else turn["at_ms"], turn["at_ms"], turn["learner_event"]))
    for message in record.messages.values():
        if message["speaker"] == "learner" and message["at_ms"] >= begins and record.hands_in(message["text"]):
            bar.chances += 1
            if not any(message["event_id"] == event or message["thread"] == thread and since < message["at_ms"] <= until for thread, since, until, event in kept):
                bar.faults.append(f"{study_day(message['at_ms'])}: work was handed in and no answer was kept from it")
    return bar


def empty_draws(record: Record, target: str, drawn: list) -> Bar:
    bar = Bar("empty draws", "A drawn question is set cold, at the level of the test, and answered alone.", 0.25)
    for one in drawn:
        bar.chances += 1
        if one.high - one.low >= 0.5:
            bar.faults.append(f"{one.lot['day']} {record.named(one.lot['item'])[:60]}: {one.why or 'the marker could not use it'}")
    return bar


def paper_bars(record: Record, target: str, now_ms: int, parts: list[dict], links: dict[str, list[str]]) -> list[Bar]:
    missing = Bar("off the plan", "What real papers ask is on the plan before the test.", 0.10, weight=0.0)
    untried = Bar("never practised", "What real papers ask has been answered unaided at least once before the test.", 0.20, weight=0.0)
    end = eve(record, target, now_ms)
    alone = {item for a in record.answers if a["at_ms"] < end and a["help"] == "none" for item in a["marks"]}
    tried = {record.key(one) for item in alone for one in (item, *record.uses.get(item, []))}
    for part in parts:
        entries = [e for e in links.get(part["part"]) or [] if (record.items[e].get("added_ms") or 0) < end]
        said = f"{part['part']} ({part['marks']:g} marks): {part['asks'][:70]}"
        short = sum(record.key(e) not in tried for e in entries) / len(entries) if entries else 1.0
        for bar, share in ((missing, 0.0 if entries else 1.0), (untried, short)):
            bar.chances += part["marks"]
            if share:
                bar.weight += share * part["marks"]
                bar.faults.append(said if share == 1 else f"{said} (part of it)")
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
        if len(case.photos) < len(record.sent(case.answer)):
            return {"item": item, "day": study_day(answer["at_ms"]).isoformat(), "verdicts": [], "unread": True}
        return {"item": item, "day": study_day(answer["at_ms"]).isoformat(), "verdicts": marker.marked(case, kept)}

    rows = model.ask_all(work, chosen)
    for row in rows:
        if not row["verdicts"] or not all(v["readable"] for v in row["verdicts"]):
            continue
        bar.chances += 1
        poor = all(v["mark"] < 0.75 for v in row["verdicts"])
        if all(v["mark"] < 0.75 or v["given"] != "none" for v in row["verdicts"]):
            bar.faults.append(f"{record.named(row['item'])[:70]} on {row['day']}: {'not a full answer' if poor else 'the step had been given'} ({row['verdicts'][0]['why'][:120]})")
    return bar, rows


def plain(record: Record, target: str, now_ms: int) -> list[Bar]:
    return [check(record, target, now_ms) for check in (dropped_misses, lost_work)]


def unmarked(record: Record, now_ms: int) -> list[str]:
    sat = {t["target"] for t in record.turns.values()} - {m["target"] for m in record.test_marks}
    return [record.targets[slug]["label"] for slug in sorted(sat & set(record.targets)) if (day := record.test_day(slug)) and day < study_day(now_ms)]
