import json
from datetime import date, timedelta

import lots
from common import day_begins
from record import Record

FIRST = date(2026, 3, 2)
HOUR = 3_600_000


def at(day: int, hour: float = 6) -> int:
    return day_begins(FIRST + timedelta(days=day)) + int(hour * HOUR)


class Made(Record):
    def __init__(self, items=("a", "b", "c", "d"), test_on: int | None = None):
        self.name, self.folder = "made", None
        self.items = {name: {"kind": "idea", "title": f"The idea {name}", "parent": None, "added_ms": 0} for name in items}
        self.targets = {"m": {"slug": "m", "label": "Midterm", "at": (FIRST + timedelta(days=test_on)).isoformat() if test_on is not None else None}}
        self.meta, self.moves, self.moved, self.placed, self.uses, self.files = {"lot_seed": "seed", "lots_from": at(0)}, {}, [], {}, {}, {}
        self.lots, self.touches, self.answers, self.struck, self.earlier, self.test_marks, self.choices, self.amended, self.sittings = [], [], [], [], [], [], [], [], []
        self.tasks, self.turns, self.messages = {}, {}, {}

    def move(self, item: str, to: str, when: int):
        self.moves[item] = to
        self.moved.append((when, item, to))

    def word(self, who: str, text: str, when: int) -> str:
        key = f"e{len(self.messages) + 1}"
        self.messages[key] = {"event_id": key, "thread": "t", "speaker": who, "kind": "message", "text": text, "at_ms": when}
        return key

    def turn(self, when: int, learner: str = "", tutor: str = "") -> int:
        number = len(self.turns) + 1
        self.turns[number] = {"turn_no": number, "thread": "t", "target": "m", "learner_reported": 0, "at_ms": when, "message": "talk",
                              "learner_event": self.word("learner", learner, when) if learner else None, "reply_event": self.word("tutor", tutor, when) if tutor else None}
        return number

    def teach(self, item: str, when: int, tutor: str = "Here is how it goes."):
        self.touches.append({"turn_no": self.turn(when, tutor=tutor), "item": item, "how": "explained", "at_ms": when})

    def set(self, item: str, when: int, question: str = "Work it out.", also=()) -> int:
        number = len(self.tasks) + 1
        self.tasks[number] = {"task_no": number, "turn_no": self.turn(when, tutor=question), "thread": "t", "ref": None, "posed": "new_setting", "closed_turn": None,
                              "at_ms": when, "items": [item, *also], "words": question}
        return number

    def answer(self, item: str, when: int, mark: str = "right", help: str = "none", source: str = "closed", words: str = "My answer.", task: int | None = None, outcome: str | None = None):
        task = task or self.set(item, when - 60_000)
        self.answers.append({"answer_no": len(self.answers) + 1, "turn_no": self.turn(when, learner=words), "task_no": task, "kind": "practice", "test": None, "posed": "new_setting",
                             "help": help, "source": source, "guess": 0, "reported": False, "at_ms": when, "ref": None, "marks": {item: mark}, "outcomes": {item: outcome or ("pass" if mark == "right" else "missed")}})

    def draw(self, when: int, leaves: list, nth: int = 1, target: str = "m") -> dict:
        of = lambda question: self.items.get(question) or {}
        noted = {question: {"title": question, "file": (self.files.get(of(question).get("file")) or (None,))[0], "sha": of(question).get("sha"), "ref": of(question).get("ref"), "at": of(question).get("anchor_start")} for leaf in leaves for question in leaf["questions"]}
        day, frame = lots.study_day(when).isoformat(), json.dumps({**({"test_at": test} if (test := (self.targets.get(target) or {}).get("at")) else {}), "leaves": leaves, "noted": noted, "names": {leaf.get("under") or leaf["item"]: self.named(leaf.get("under") or leaf["item"]) for leaf in leaves}})
        if nth == 1:
            self.word("learner", "I'm back", when)
        taken = [lot["item"] for lot in self.lots if (lot["target"], lot["day"]) == (target, day)]
        item, question, chance = lots.of_day(leaves, taken, ("seed", target, day, when), nth, frame)
        self.lots.append({"lot_no": len(self.lots) + 1, "target": target, "day": day, "nth": nth, "item": item, "question": question, "chance": chance, "claimed": 0.8, "build": "0", "title": f"The idea {item}", "question_title": question and f"{question} asks about {item}",
                          "frame": frame, "drawn_ms": when})
        return self.lots[-1]


def leaf(item: str, weight: float, state: str = "met", idea: str | None = None, topic: str = "x", questions=(), under: str | None = None) -> dict:
    return {"item": item, "idea": idea, "under": under, "topic": topic, "weight": weight, "state": state, "questions": list(questions)}
