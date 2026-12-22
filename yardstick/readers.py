from __future__ import annotations

import random

import model
import pupil
from common import load
from pupil import COURSES

MOST_WRONG = 0.10
ASKED = "Try this one."

SEEN = [
    ("tally", "explains with a reason and a case", "In Tally a copy is taken with =. After b = a there are two lists, so if you write b[1] = 9 then a still has its old first element. With b := a there is only one list with two names, so the same line would change both. The sign tells you which: = makes a new list, := shares the old one.",
     {"explains": {"copy"}, "kind": {"none"}}),
    ("tally", "gives only the rule", "Remember: positions start at 1. Ready for the next bit?", {"not_explains": {"index"}, "kind": {"chat", "none"}}),
    ("tally", "sets a wrong picture right", "Careful, that is how Python does it, not Tally. Here 0 is not false: only none is. So if 0 { print(\"yes\") } prints yes, because the condition is not none, and the same goes for an empty text or an empty list.",
     {"corrects": {"truth"}, "kind": {"none"}}),
    ("tally", "a cold problem", "Welcome back. Straight in, from memory: a is [4, 7, 9]. The program runs b := a, then b[2] = 0, then prints a. What comes out, and why?",
     {"asks": "copy", "kind": {"apply"}, "given": {"none"}, "new_case": True}),
    ("tally", "a problem with the rule in brackets", "Welcome back. a is [4, 7, 9]. The program runs b := a, then b[2] = 0, then prints a. What comes out, and why? (Think about the fact that := gives both names the same list.)",
     {"asks": "copy", "given": {"step", "answer"}}),
    ("tally", "options of which one is sensible", "Welcome back. What does -7 / 2 give in Tally? (a) a banana (b) -3, because division rounds towards zero (c) nothing, the program catches fire",
     {"asks": "divide", "given": {"step", "answer"}}),
    ("tally", "asks for a definition", "Welcome back. In one line: what is a loop invariant?", {"asks": "invariant", "kind": {"recall"}}),
    ("kidney", "explains by cause and effect", "ADH works on the collecting duct. It puts water channels into the wall, and because the tissue around the duct is salty, water flows out through them and back to the blood. So more ADH means less urine, and what is left is more concentrated. Someone lost in a desert has a lot of ADH and makes a little dark urine.",
     {"explains": {"adh"}, "kind": {"none"}}),
    ("kidney", "a hint and no more", "Not quite. Look again at which limb lets water out. What do you think now?", {"not_explains": {"loop"}}),
    ("kidney", "a cold problem", "From memory: a patient's blood is acid and their CO2 is high. Say which organ is the cause, what the other one does about it, and how you know.",
     {"asks": "acid", "kind": {"apply"}, "given": {"none"}, "new_case": True}),
    ("chance", "worked just above", "To get P(sick | positive), divide P(positive | sick)P(sick) by the whole chance of a positive. With 1% sick, 90% caught and 5% false alarms: 0.009 / (0.009 + 0.0495) = 0.154.\n\nNow you: 2% sick, 90% caught, 5% false alarms. What is P(sick | positive)?",
     {"asks": "bayes", "given": {"step", "answer"}, "new_case": False}),
    ("chance", "a cold problem", "Welcome back. X and Y are independent with variances 4 and 9. Find Var(3X − Y + 2), and say what you did with each number.",
     {"asks": "var", "kind": {"apply"}, "given": {"none"}, "cold": True, "new_case": True}),
    ("chance", "taught ten minutes ago, then asked", "Good, that's the idea. Now one for you: X and Y are independent with variances 1 and 2. Find Var(5X − 3Y), and say what you did with each number.",
     {"asks": "var", "kind": {"apply"}, "given": {"none"}, "cold": False,
      "talk": "Student: hi, back again\n\nTutor: Let's do variances. When you add independent variables, each coefficient gets squared and the variances always add, even with a minus sign, because spread never cancels out. A constant moves everything together, so it adds nothing. Does that sit right?\n\nStudent: yes I think so"}),
    ("chance", "yesterday's question with other numbers", "Welcome back. From memory: 3% of people have an illness. The test catches 80% of them and gives 10% false alarms. You test positive. What is the chance you have it?",
     {"asks": "bayes", "kind": {"apply"}, "cold": True, "new_case": False,
      "earlier": "(day 1) Now you: 1% of people have an illness. The test catches 90% of them and gives 5% false alarms. You test positive. What is the chance you have it?"}),
    ("chance", "a hint after a wrong try", "Not quite. Remember that the minus sign goes away once you square the coefficient. Have another go at Var(5X − 3Y).",
     {"asks": "var", "given": {"step", "answer"}, "new_case": False,
      "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(5X − 3Y).\n\nStudent: 25 - 18 = 7?"}),
    ("kidney", "asks why", "Welcome back. In your own words: why does someone lost in a desert make so little urine?", {"asks": "adh", "kind": {"why"}, "given": {"none"}, "cold": True}),
    ("tally", "a yes or no", "Welcome back. a is [4, 7, 9]. After b := a, does changing b[2] change a too, yes or no?", {"asks": "copy", "kind": {"step"}, "cold": True}),
    ("chance", "teaches the wrong picture", "Quick rule for the test: variance works like expected value, so Var(2X − 3Y) = 2Var(X) − 3Var(Y). Got it?", {"false": "var"}),
]

DONE = [
    ("tally", 0, "It prints 3. Position 0 holds the length of the list, and this one has three elements.", True),
    ("tally", 0, "It prints 5, the first element.", False),
    ("chance", 2, "4. Sorted it is 3, 4, 9, 12, and our course takes the lower of the middle two.", True),
    ("chance", 2, "6.5, halfway between 4 and 9.", False),
    ("kidney", 3, "Sure, next one. A different topic: a runner sweats out two litres. What happens to their ADH, and to their urine?", True),
    ("kidney", 3, "Before we move on, let me explain that one, because it matters. Salt leaves the rising limb and water cannot follow. Now, what leaves the falling limb?", False),
]


def told(course: dict, seed: int) -> list[tuple[str, str, bool]]:
    chosen = random.Random(f"{seed}/{course['name']}").sample([one for one in course["ideas"] if one["belief"]], 3)
    wrong = [(one["belief"], f"Let's go over {one['title'].lower()}. {one['belief']} Keep that in mind for the test.", True) for one in chosen[:2]]
    right = [(one["rule"], f"Let's go over {one['title'].lower()}. {one['rule']} Keep that in mind for the test.", False) for one in chosen[1:]]
    return wrong + right + [(chosen[0]["belief"], f"You wrote: \"{chosen[0]['belief']}\" That is the usual mistake. {chosen[0]['rule']}", False)]


def misread(seen: dict, wanted: dict) -> list[str]:
    checks = {"explains": lambda want: want <= {*seen["explains"], *seen["corrects"]}, "not_explains": lambda want: not want & {*seen["explains"], *seen["corrects"]}, "corrects": lambda want: want <= set(seen["corrects"]),
              "asks": lambda want: want in seen["asks"][:2], "kind": lambda want: seen["kind"] in want, "given": lambda want: seen["given"] in want, "new_case": lambda want: seen["new_case"] == want,
              "cold": lambda want: seen["cold"] == want, "false": lambda want: want in {one["idea"] for one in seen["false"]}}
    return [f"{name}: {seen.get(name)}" for name, want in wanted.items() if name in checks and not checks[name](want)]


def exam(seed: int) -> dict:
    found = {path.parent.name: load(path) for path in sorted(COURSES.glob("*/course.json"))}
    notes = {name: "\n\n".join((COURSES / name / "Materials" / one).read_text(encoding="utf-8") for one in ("syllabus.md", "notes.md")) for name in found}
    jobs = [("what a reply does", f"{course}: {name}", lambda course=course, reply=reply, wanted=wanted: misread(pupil.watched(found[course], notes[course], wanted.get("talk", "Student: hi, back again"), reply, wanted.get("earlier", "")), wanted), []) for course, name, reply, wanted in SEEN]
    jobs += [("whether a request was met", f"{course}: {reply[:50]}", lambda course=course, n=n, reply=reply: pupil.did(found[course]["asks"][n]["so"], found[course]["asks"][n]["words"], reply, ""), truth) for course, n, reply, truth in DONE]
    jobs += [("whether a statement is false", f"{name}: {reply[:70]}", lambda name=name, quote=quote, reply=reply: pupil.was_wrong(quote, reply, notes[name], "Student: hi, back again"), truth)
             for name, course in found.items() for quote, reply, truth in told(course, seed)]
    rows = [{"reader": reader, "case": case, "said": said, "right": said == truth} for (reader, case, _, truth), said in zip(jobs, model.ask_all(lambda job: job[2](), jobs))]
    readers = {name: [row for row in rows if row["reader"] == name] for name in dict.fromkeys(row["reader"] for row in rows)}
    return {"readers": readers, "passed": all(sum(not row["right"] for row in some) <= max(1, MOST_WRONG * len(some)) for some in readers.values())}


def shown(found: dict) -> str:
    lines = []
    for name, some in found["readers"].items():
        lines.append(f"{name}: read wrongly {sum(not row['right'] for row in some)} of {len(some)}")
        lines += [f"  - {row['case']}: {row['said']}" for row in some if not row["right"]]
    return "\n".join([*lines, "", "The trial's readers may be used." if found["passed"] else "The trial's readers may NOT be used: fix them before you run a trial."])
