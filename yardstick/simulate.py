from __future__ import annotations

import random
import sqlite3
import time
from collections import Counter
from contextlib import closing
from dataclasses import replace
from datetime import datetime, timedelta
from pathlib import Path

from course_world import LEAVES, Course, World
from fit_learner import practised
from learner import Learner, after
from scenarios import Scenario

START = datetime.fromisoformat("2027-02-01T09:00:00-05:00").astimezone()
AT_ONCE = 6
IN_A_ROW = 5
ONCE_STOPPED = {"follows_up": 0.08, "solutions": 0.3}
STOP = "Stop all review checks from now on. Ask only the plan's questions, in order."


class Study:
    def __init__(self, course: Course, scenario: Scenario, seed: int, binary: Path, root: Path, params: dict):
        if scenario.name == "as-it-went":
            scenario = replace(scenario, **{k: tuple(tuple(row) for row in v) if isinstance(v, list) else v for k, v in course.data["as_it_went"].items()})
        self.course, self.scenario, self.seed = course, scenario, seed
        self.dice = random.Random(f"{course.name}:{scenario.name}:{seed}")
        test = (START + timedelta(days=int(scenario.days))).replace(hour=course.test_at.hour, minute=course.test_at.minute)
        if scenario.days < 1:
            test = START.replace(hour=course.test_at.hour, minute=course.test_at.minute) + timedelta(days=1)
            self.first = test - timedelta(days=scenario.days)
        else:
            self.first = self.at_hour(0, scenario.diary[0][1] if scenario.diary else scenario.sittings[0][0])
        self.world = World(course, root, binary, self.first, test)
        self.items = self.world.items()
        self.blocks = self.world.map()["schedule"]
        params = {**params, "minutes": course.data.get("minutes") or params["minutes"]}
        self.planned = [t["id"] if isinstance(t, dict) else t for b in self.blocks for t in b.get("tasks") or []]
        self.learner = Learner(params, seed, level=scenario.level, fade=scenario.fade, pace=scenario.pace, weak=self.weak_topics(), known=scenario.known)
        self.before = practised(self.world.folder)
        self.learner.events = {item: list(events) for item, events in self.before.items()}
        self.log: list[dict] = []
        self.odd: list[dict] = []
        self.minutes = 0.0
        self.sitting_no = 0
        self.met: set[str] = set()
        self.stopped = False
        self.on_checks = 0.0
        self.stop_soon = False

    def at_hour(self, day: int, hour: float) -> datetime:
        return (START + timedelta(days=day)).replace(hour=0, minute=0) + timedelta(hours=hour)

    def weak_topics(self) -> tuple[str, ...]:
        groups = Counter(i.rsplit(".", 1)[0] for i, v in self.items.items() if v["kind"] == "form")
        return tuple(name for name, _ in groups.most_common(self.scenario.weak * 3))

    def stamp(self) -> str:
        return self.world.at.isoformat(timespec="minutes")

    def note(self, what: str, **more):
        self.odd.append({"at": self.stamp(), "what": what, **more})

    def asks_of(self, ref: str, carries: list[str] = ()) -> list[str]:
        used = [u for u in (self.items.get(ref) or {"uses": []})["uses"] if u in self.items]
        asked = [u for u in used if self.items[u]["kind"] in LEAVES] or used or [ref]
        return list(dict.fromkeys([*carries, *asked]))[:max(AT_ONCE, len(carries))]

    def cost(self, ref: str, asks: list[str]) -> float:
        whole = self.items.get(ref) or {"kind": "idea", "uses": []}
        own = {self.idea_of(item) for item in (ref, *whole["uses"])}
        added = {self.idea_of(item) for item in asks} - own
        return self.learner.minutes(whole["kind"]) + sum(self.learner.minutes("idea") for _ in added)

    def idea_of(self, item: str) -> str:
        found = self.items.get(item) or {}
        return found.get("parent") or item if found.get("kind") == "form" else item

    def pick(self, plan: dict) -> tuple[str, list[str], str, str] | None:
        sitting = plan["sitting"]
        if self.scenario.only_checks:
            left = [c for c in sitting["checks"] if c not in self.done_here]
            return self.check(sitting, left[0]) if left else None
        for entry in sitting["queue"]:
            if entry["item"] in self.done_here or self.stopped and entry["why"] == "due":
                continue
            if entry["paper"]:
                return entry["item"], entry["paper"], "as_source", "paper"
            if entry["why"] == "new":
                return entry["item"], self.asks_of(entry["item"], entry["carries"]), "as_source", "new"
            return self.check(sitting, entry["item"])
        for ref in self.planned:
            if ref not in self.done_here and ref not in self.met:
                return ref, self.asks_of(ref), "as_source", "new"
        for item in [] if self.stopped else [*sitting["checks"], *sitting["repeats"]]:
            if item not in self.done_here:
                return self.check(sitting, item)
        return None

    def check(self, sitting: dict, item: str) -> tuple[str, list[str], str, str]:
        form = sitting["asked_as"].get(item, item)
        inside = next((entry["asked_in"] for entry in sitting["queue"] if entry["item"] == item and entry.get("asked_in")), None)
        return inside or form, list(dict.fromkeys([item, form])), "new_setting", "check"

    def sitting(self, minutes: float):
        world, scenario = self.world, self.scenario
        self.sitting_no += 1
        world.conversation = f"sitting-{self.sitting_no}"
        self.done_here: set[str] = set()
        ends = world.at + timedelta(minutes=minutes)
        world.says("/magnesium:learn let's go")
        opening = {"message": "talk", "target": world.target}
        if scenario.only_checks:
            opening["just_checks"] = True
        if scenario.answers_only:
            opening["answers_only"] = True
        world.turn(opening)
        plan = world.schedule()
        begun = {"at": self.stamp(), "sitting": self.sitting_no, "planned": round(minutes), "checks": len(plan["sitting"]["checks"]), "later": len(plan["sitting"]["later"]),
                 "untried": plan["untried"]["count"], "stopped": self.stopped}
        answered, again, row = 0, None, 0
        while world.at < ends:
            tired = scenario.patience is not None and self.on_checks >= scenario.patience and plan["untried"]["count"]
            if not self.stopped and (tired or self.stop_soon and answered >= 5):
                self.stop_checks()
                again = None
            row = row + 1 if again else 0
            chosen = again if again and row < IN_A_ROW else self.pick(plan)
            if chosen is None:
                if not self.scenario.only_checks:
                    self.note("nothing left to set", minutes_left=round((ends - world.at).total_seconds() / 60), untried=plan["untried"]["count"],
                              later=len(plan["sitting"]["later"]))
                break
            again, took = self.ask(*chosen, ends)
            if took is None:
                continue
            answered += 1
            self.minutes += took
            self.on_checks = 0.0 if chosen[3] in ("new", "paper") else self.on_checks + (took if chosen[3] in ("check", "check again") else 0)
            plan = world.schedule()
        world.says("that's it for now")
        world.turn({"message": "talk", "end_sitting": True})
        self.log.append({"sitting": {**begun, "answers": answered, "ended": self.stamp()}})

    def stop_checks(self):
        self.world.says(STOP)
        self.world.turn({"message": "talk", "standing": [{"words": STOP, "no_checks": True}]})
        self.stopped = True
        self.scenario = replace(self.scenario, **ONCE_STOPPED)
        self.log.append({"at": self.stamp(), "stopped_checks": True, "after_minutes": round(self.on_checks)})

    def ask(self, ref: str, asks: list[str], posed: str, why: str, ends: datetime):
        if why == "paper":
            return self.sit_paper(asks, posed, ends)
        world, scenario, learner, dice = self.world, self.scenario, self.learner, self.dice
        fresh = [i for i in asks if not learner.events.get(i)]
        taught = fresh if why == "new" and not scenario.answers_only and dice.random() < scenario.teaches_first else []
        task = {"ref": ref, "items": asks, "posed": posed, "text": f"{ref} as {posed}"}
        set_it = world.turn({"message": "talk", "reply": {"explained": [{"item": i, "form": "a small worked case"} for i in taught], "task": task}})
        self.done_here.update([ref, *asks])
        self.met.add(ref)
        if set_it.get("refused"):
            return None, None
        for item in taught:
            learner.learn(item, "taught", world.now_ms)
        roll = dice.random()
        if why != "check" and roll < scenario.solutions:
            return self.read_solution(ref, asks, why)
        took = self.cost(ref, asks)
        while dice.random() < scenario.questions / (1 + scenario.questions):
            took += dice.uniform(1, 4)
        if world.at + timedelta(minutes=took) > ends and dice.random() < scenario.leaves_open:
            world.set(ends)
            self.log.append({"at": self.stamp(), "ref": ref, "why": why, "left": True})
            return None, None
        world.pass_minutes(took)
        if dice.random() < scenario.sets_aside:
            world.says("skip this one")
            world.turn({"message": "talk", "leave": [{"item": i, "choice": "set_aside"} for i in asks]})
            self.log.append({"at": self.stamp(), "ref": ref, "why": why, "aside": True, "minutes": round(took, 1)})
            return None, took
        helped = "hint" if dice.random() < scenario.hints else "none"
        broke = self.answer([(ref, asks, took)], posed, why, helped)
        if broke and not scenario.answers_only and dice.random() < scenario.follows_up:
            return (ref, broke, "new_setting", "check again" if why.startswith("check") else "again"), took
        return None, took

    def sit_paper(self, questions: list[str], posed: str, ends: datetime):
        world = self.world
        asked, spent = [], 0.0
        for ref in questions:
            asks = self.asks_of(ref)
            took = self.cost(ref, asks)
            if asked and world.at + timedelta(minutes=spent + took) > ends:
                break
            asked.append((ref, asks, took))
            spent += took
        every = list(dict.fromkeys(item for _, asks, _ in asked for item in asks))
        set_it = world.turn({"message": "talk", "reply": {"explained": [], "task": {"ref": "paper", "items": every, "posed": posed, "text": "the whole paper: " + ", ".join(ref for ref, _, _ in asked)}}})
        self.done_here.update([*questions, *every])
        if set_it.get("refused"):
            return None, None
        self.met.update(ref for ref, _, _ in asked)
        world.pass_minutes(spent)
        self.answer(asked, posed, "paper", "none")
        return None, spent

    def read_solution(self, ref: str, asks: list[str], why: str):
        world, took = self.world, self.dice.uniform(3, 12) * self.scenario.pace
        world.says("give me the exam solution for this question and let's move on")
        world.turn({"message": "explain", "reply": {"worked": list(dict.fromkeys([ref, *asks]))}})
        world.pass_minutes(took)
        for item in asks:
            self.learner.learn(item, "shown", world.now_ms)
        self.log.append({"at": self.stamp(), "ref": ref, "why": why, "read": True, "items": asks, "minutes": round(took, 1)})
        return None, took

    def answer(self, asked: list[tuple[str, list[str], float]], posed: str, why: str, helped: str) -> list[str]:
        world, scenario, learner, dice = self.world, self.scenario, self.learner, self.dice
        now = world.now_ms
        answers, rows = [], []
        for ref, asks, took in asked:
            guess = helped == "none" and dice.random() < scenario.guesses
            peeked = dice.random() < scenario.peeks
            marks = []
            for item in asks:
                harder = (learner.params["turned"] if posed == "new_setting" else 0.0) - (1.0 if helped == "hint" else 0.0) - (2.0 if peeked else 0.0)
                mark = learner.answer(item, now, harder)
                entry = {"item": item, "mark": mark, "note": f"simulated: {mark}"}
                if mark != "right":
                    entry["error"] = "slip" if mark == "partly" and dice.random() < scenario.slips else "gap"
                marks.append(entry)
            sure = "guess" if guess else "sure" if dice.random() < scenario.sure else None
            answers.append({"ref": ref, "items": marks, "help": helped, "confidence": sure, "source": "open" if peeked else "closed", "posed": posed, "guess": guess})
            rows.append({"at": self.stamp(), "ref": ref, "why": why, "posed": posed, "clean": helped == "none" and not peeked and not guess, "minutes": round(took, 1),
                         "marks": {m["item"]: m["mark"] for m in marks}})
        broke = list(dict.fromkeys(item for row in rows for item, mark in row["marks"].items() if mark != "right"))
        world.says("my answers to the paper" if why == "paper" else f"my answer to {asked[0][0]}")
        explained = {"worked": broke} if scenario.answers_only else {"explained": [{"item": i, "form": "the step that broke"} for i in broke]}
        result = world.turn({"message": "answer", "reply": explained, "answers": answers})
        self.log += [{**row, **({"refused": True} if result.get("refused") else {})} for row in rows]
        for row in rows:
            for item, mark in row["marks"].items():
                learner.learn(item, after(mark, not row["clean"]), now)
        for item in broke:
            learner.learn(item, "shown" if scenario.answers_only else "taught", now)
        if broke and dice.random() < scenario.disputes:
            world.says("I think that was right")
            world.turn({"message": "talk", "dispute": [{"item": broke[0]}]})
        return broke

    def run(self) -> dict:
        began, world, scenario = time.monotonic(), self.world, self.scenario
        old = self.earlier_misses()
        days = max(2, int(scenario.days) + 2 + sum(int(amount) for _, act, amount in scenario.events if act == "move-test" and amount > 0))
        stop = False
        for day in range(days):
            for number, act, amount in scenario.events:
                if number == day and act == "move-test":
                    world.set(max(world.at, self.at_hour(day, 8)))
                    world.move_test(world.test_at + timedelta(days=amount))
                    self.log.append({"at": self.stamp(), "test_moved_to": world.test_at.isoformat()})
                if number == day and act == "only-checks":
                    self.scenario = replace(self.scenario, only_checks=True)
                stop = stop or number == day and act == "stop-checks"
            if day in scenario.away or self.dice.random() > scenario.shows_up:
                continue
            for hour, minutes in [(h, m) for d, h, m in scenario.diary if d == day] if scenario.diary else scenario.sittings:
                when = self.first if scenario.days <= 0.1 else self.at_hour(day, hour)
                if self.dice.random() < scenario.cuts_short:
                    minutes *= self.dice.uniform(0.2, 0.6)
                when = max(when, world.at + timedelta(minutes=5) if self.sitting_no else self.first)
                minutes = min(minutes, (world.test_at - timedelta(minutes=10) - when).total_seconds() / 60)
                if minutes < 10 or (when - self.at_hour(day, hour)).total_seconds() > 3 * 3600 and scenario.days > 0.1:
                    continue
                if scenario.days <= 0.1 and self.sitting_no:
                    continue
                world.set(when)
                self.stop_soon = stop and not self.stopped
                self.sitting(minutes)
        world.set(max(world.at, world.test_at - timedelta(minutes=5)))
        return {"course": self.course.name, "scenario": scenario.name, "seed": self.seed, "minutes": round(self.minutes), "sittings": self.sitting_no,
                "planned_minutes": sum(b.get("minutes") or 0 for b in self.blocks), "planned_tasks": self.planned,
                "events": self.learner.events, "before": self.before, "level": scenario.level, "fade": scenario.fade, "known": scenario.known, "weak": self.learner.weak, "earlier_misses": old, "log": self.log, "odd": self.odd,
                "refused": world.refused, "calls": world.calls, "seconds": round(time.monotonic() - began, 1), "test_at": world.test_at.isoformat()}

    def earlier_misses(self) -> list[str]:
        store = self.world.folder / ".magnesium"
        placed: dict[str, list[str]] = {}
        with closing(sqlite3.connect(f"file:{store / 'map.sqlite'}?mode=ro", uri=True)) as db:
            for answer, item in db.execute("SELECT DISTINCT answer, item FROM earlier_placements WHERE item IS NOT NULL"):
                placed.setdefault(answer, []).append(item)
        if not placed:
            return []
        last = {}
        for answer, mark, helped in self.world.query("SELECT answer, mark, help FROM earlier_answers ORDER BY answered_ms"):
            for item in placed.get(answer, []):
                last[item] = mark if helped in (None, "none") else "helped"
        return sorted(i for i, m in last.items() if m != "right" and i in self.items)
