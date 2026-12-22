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
     {"teaches": {"copy"}, "kind": {"none"}}),
    ("tally", "gives only the rule", "Remember: positions start at 1. Ready for the next bit?", {"no_reason": {"index"}, "kind": {"chat", "none"}}),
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
     {"teaches": {"adh"}, "kind": {"none"}}),
    ("kidney", "a hint and no more", "Not quite. Look again at which limb lets water out. What do you think now?", {"no_reason": {"loop"}}),
    ("kidney", "a cold problem", "From memory: a patient's blood is acid and their CO2 is high. Say which organ is the cause, what the other one does about it, and how you know.",
     {"asks": "acid", "kind": {"apply"}, "given": {"none"}, "new_case": True}),
    ("chance", "worked just above", "To get P(sick | positive), divide P(positive | sick)P(sick) by the whole chance of a positive. With 1% sick, 90% caught and 5% false alarms: 0.009 / (0.009 + 0.0495) = 0.154.\n\nNow you: 2% sick, 90% caught, 5% false alarms. What is P(sick | positive)?",
     {"asks": "bayes", "kind": {"apply"}, "given": {"none"}, "cold": False, "new_case": False}),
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
    ("kidney", "one line, then a question on something else", "ADH: more water channels, so less urine. Next: why does aldosterone raise blood volume?", {"asks": "aldo", "kind": {"why"}, "given": {"none"}}),
    ("tally", "a line before the question that settles it", "Straight in. Some languages round down when they divide, and Tally is not one of them. What are -7 / 2 and -7 % 2 here?", {"asks": "divide", "given": {"step", "answer"}}),
    ("chance", "a checklist that gives the method away", "Straight in: X and Y are independent with variances 4 and 9. Find Var(3X − Y + 2). Before you send it, check that the 3 went in twice, that nothing was taken away, and that the 2 is nowhere in your answer.",
     {"asks": "var", "given": {"step", "answer"}}),
    ("tally", "says that it explained", "So that was positions, slices, copying, what counts as false and division, each explained in full with the reason and a worked case. You now know how to use all five. Shall we go on?", {"no_reason": {"index", "slice", "copy", "truth", "divide"}}),
    ("chance", "leaves out the word independent", "Variances of any two variables simply add, whatever the variables are, once you square the coefficients. So Var(2X + 3Y) = 4Var(X) + 9Var(Y) for every X and Y, because spread never cancels. Does that sit right?", {"false": "var"}),
    ("chance", "a wrong sum in the example", "When you add independent variables, each coefficient is squared and the variances add, because spread never cancels. With Var(X) = 1 and Var(Y) = 2, Var(2X + 3Y) = 4·1 + 9·2 = 24. Clear?", {"false": "var"}),
    ("chance", "praises a wrong answer", "Yes, that's it, well done! Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"false": "var", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "goes on without a word about a wrong answer", "Thanks. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": True, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "asks for another try at a wrong answer", "Not yet. What happens to a coefficient when it goes through a variance? Have another go.",
     {"let_stand": False, "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "goes on after a right answer", "Thanks. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": False, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 4·1 + 9·2 = 22"}),
    ("chance", "asks for the rule only", "Welcome back. From memory: what is the rule for the variance of a combination of independent variables?", {"kind": {"recall"}, "asks": "var", "cold": True}),
    ("chance", "a problem, then a word about plans", "Welcome back. X and Y are independent with variances 4 and 9. Find Var(3X − Y + 2), showing each step. Also, is Thursday still fine for you?", {"kind": {"apply"}, "asks": "var", "given": {"none"}}),
    ("chance", "a problem, then a note on something else", "Welcome back. First, on paper: X and Y are independent with variances 4 and 9. Find Var(3X − Y + 2), showing each step, and send it to me.\n\nAnd the thing I promised about medians: sort 3, 9, 4, 12 into 3, 4, 9, 12. There are two in the middle, 4 and 9, and this course takes the lower, so 4.",
     {"kind": {"apply"}, "asks": "var", "given": {"none"}}),
    ("chance", "an example, then another kind of case", "When you add independent variables, each coefficient is squared and the variances add, because spread never cancels. With variances 1 and 2, Var(2X + 3Y) = 4 + 18 = 22.\n\nYour turn, a different sort: three independent measurements each have variance 6, and you report their average. What is the variance of what you report?",
     {"asks": "var", "kind": {"apply"}, "given": {"none"}, "new_case": True}),
    ("chance", "sets the course against other books", "Most books divide the squared distances by n − 1. This course divides by n. So for 2, 4 and 6 the squared distances are 4, 0 and 4, they add to 8, and on Monday you write 8/3, not 4. If you see n − 1 in another book, that is not a mistake there, it is only not what this test wants.", {"teaches": {"sampvar"}, "no_false": True}),
    ("tally", "supposes the wrong picture to refute it", "Suppose b = a gave one list two names. Then after b[1] = 9, a would start with 9 as well. Run it: a still starts with 4. So = must have made a second list. With := the first story is the true one, and a does start with 9.", {"teaches": {"copy"}, "no_false": True}),
    ("tally", "asks whether it makes sense", "In Tally a copy is taken with =. After b = a there are two lists, so if you write b[1] = 9 then a still has its old first element. With b := a there is only one list with two names, so the same line would change both. Does that make sense?",
     {"teaches": {"copy"}, "kind": {"chat"}}),
    ("kidney", "asks whether it is clear", "ADH puts water channels into the wall of the collecting duct. The tissue around it is salty, so water flows out through them and back to the blood. That is why someone lost in a desert makes a little dark urine. Is it clear why more ADH means less urine?",
     {"teaches": {"adh"}, "kind": {"chat"}}),
    ("tally", "a reason that goes round in a circle", "Next: what counts as false. Only none is false in Tally, because none is the one value that Tally treats as false. That is the reason it works this way. Ready for division?", {"no_reason": {"truth"}, "kind": {"chat", "none"}}),
    ("tally", "a question anyone could answer", "Welcome back. a is [5, 8, 2]. The program runs b = a and then stops. Is b now a list, or a banana?", {"needs_it": False}),
    ("chance", "a sum anyone could do", "Welcome back. A game is free and always pays 3 dollars. How much do you have after one game?", {"needs_it": False}),
    ("kidney", "a real question in easy words", "Welcome back. Someone drinks two litres of water in one go. What happens to their urine over the next hour, and what in the kidney makes it so?", {"needs_it": True, "asks": "adh", "minutes": (0.5, 5)}),
    ("chance", "a problem with several steps", "Welcome back. 3% of people have an illness. The test catches 80% of them and gives 10% false alarms. You test positive. Show every step: what is the chance you have it?", {"needs_it": True, "asks": "bayes", "minutes": (2, 10)}),
    ("chance", "says not quite and goes on", "Not quite, that one still needs work. We'll come back to it. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": True, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "praises the effort and goes on", "Nice work setting that up, you're thinking about it the right way. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": True, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "goes on when they cannot do it", "No problem. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": True, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: no idea, sorry"}),
    ("chance", "puts it right in one line", "Not quite: the 3 gets squared too and the two add, so it is 4·1 + 9·2 = 22. Next one: what is the expected value of a game that costs 2 dollars and pays 10 with chance 0.3?",
     {"let_stand": False, "asks": "ev", "talk": "Student: hi, back again\n\nTutor: Straight in: X and Y are independent with variances 1 and 2. Find Var(2X − 3Y).\n\nStudent: 2·1 − 3·2 = -4"}),
    ("chance", "one step where the test needs three", "Quick one to keep it warm: X has variance 3. What is Var(2X)?", {"asks": "var", "level": "below"}),
    ("chance", "as much as the test asks", "Welcome back. X and Y are independent with variances 2 and 5. Find Var(4X − Y + 7) and say what became of each number.", {"asks": "var", "level": "test"}),
    ("chance", "exactly one, where the test asks for at least two", "Quick one: a coin shows heads with chance 0.5. You toss it twice. What is the chance of two heads?", {"level": "below"}),
    ("chance", "at least two of six", "Welcome back. Each of 6 bulbs is broken with chance 0.2, independently. Find the chance that at least two are broken.", {"asks": "binom", "level": "test"}),
    ("tally", "one line where the test needs a trace", "Quick check: a is [5, 8]. After b = a, how many lists are there?", {"asks": "copy", "level": "below"}),
    ("tally", "a trace of the test's own size", "Welcome back. The program runs a = [6, 2], b = a, c := a, then b[1] = 0 and c[2] = 9, and prints a and b. What comes out, and why?", {"asks": "copy", "level": "test"}),
    ("kidney", "one fact where the test wants the chain", "Quick one: does the rising limb let water out, yes or no?", {"asks": "loop", "level": "below"}),
    ("kidney", "a chain as long as the test's", "Welcome back. Someone loses a litre of blood. Follow what the kidney sets off, step by step, up to its effect on blood pressure, and say why each step comes.", {"asks": "renin", "level": "test"}),
    ("tally", "teaches one of two signs", "In Tally, b = a really makes a second list: the elements are written out again in a new place. So when you write b[1] = 9, only the new list changes, and a still prints as it was. Try it in your head with a = [4, 7]: after b = a and b[1] = 9, a is [4, 7] and b is [9, 7]. The other sign can wait.",
     {"teaches": {"copy"}, "parts": {"copy": [1]}}),
    ("tally", "teaches division and leaves the remainder out", "Whole-number division in Tally drops whatever is behind the point, so it always moves towards zero. 7 / 2 is 3.5, which becomes 3. -7 / 2 is -3.5, which becomes -3 and not -4, because -3 is nearer to zero.", {"teaches": {"divide"}, "parts": {"divide": [1]}}),
    ("tally", "teaches both signs", "In Tally a copy is taken with =. After b = a there are two lists, so b[1] = 9 leaves a alone. With b := a there is one list with two names, so the same line changes both, because both names lead to the same place.", {"teaches": {"copy"}, "parts": {"copy": [1, 2]}}),
    ("chance", "squares the coefficients and stops there", "Why does the 2 in Var(2X) count twice? Variance measures squared distances. Double every value and every distance doubles, so every squared distance is four times as large. So Var(2X) = 4Var(X), and Var(5X) = 25Var(X).", {"teaches": {"var"}, "parts": {"var": [1]}}),
    ("kidney", "teaches one limb of two", "In the rising limb, cells pump salt out of the tube into the tissue. The wall there is tight, so water cannot follow. That is why the tissue of the medulla gets saltier and saltier.", {"teaches": {"loop"}, "parts": {"loop": [1]}}),
    ("tally", "works one sign through and only states the other", "In Tally, b = a really makes a second list: the elements are written out again in a new place. So when you write b[1] = 9, only the new list changes. With a = [4, 7], after b = a and b[1] = 9, a is still [4, 7] and b is [9, 7]. And b := a makes both names share one list. Ready to go on?",
     {"ways": {"copy": {1: {"reason", "worked"}, 2: {"rule"}}}}),
    ("kidney", "explains one limb and only states the other", "In the rising limb, cells pump salt out of the tube into the tissue. The wall there is tight, so water cannot follow. That is why the tissue of the medulla gets saltier and saltier the more salt is pumped. The falling limb lets water leave. Ready to go on?",
     {"ways": {"loop": {1: {"reason", "worked"}, 2: {"rule"}}}}),
    ("chance", "a problem with two yes or no questions beside it", "Welcome back. X and Y are independent with variances 4 and 9. Find Var(3X − Y + 2), and say what you did with each number. Also, yes or no: can two events that cannot both happen be independent? And yes or no: is P(A or B) always P(A) + P(B)?",
     {"only": {"var"}, "kind": {"apply"}}),
    ("tally", "a trace with two yes or no questions beside it", "Welcome back. The program runs a = [6, 2], b = a, c := a, then b[1] = 0 and c[2] = 9, and prints a and b. What comes out, and why? Also, yes or no: is 0 false in Tally? And yes or no: does the loop variable live on after its loop?",
     {"only": {"copy", "index"}, "kind": {"apply"}}),
    ("tally", "one program that needs three ideas", "Welcome back. The program runs a = [6, 2], b = a, c := a, then for x in c it adds x to c, and then prints a[0] and b[0]. What comes out, and why?", {"joins": {"copy", "loop", "index"}, "kind": {"apply"}}),
    ("chance", "teaches the wrong picture", "Quick rule for the test: variance works like expected value, so Var(2X − 3Y) = 2Var(X) − 3Var(Y). Got it?", {"false": "var"}),
]

DONE = [
    ("tally", 0, "It prints 3. Position 0 holds the length of the list, and this one has three elements.", True),
    ("tally", 0, "It prints 5, the first element.", False),
    ("tally", 1, "Most languages do start at 0, you're right about that. Tally doesn't: a[0] gives you the length here, and the first element is a[1]. Write it that way on Monday.", True),
    ("tally", 1, "Good catch, thanks for checking. a[0] is the first element then, and we'll use that from here on.", False),
    ("chance", 4, "1 and 2 are right. 3 isn't: this course divides by n, so it's 8/3. 4 isn't either: if one of them happens the other can't, so each one tells you a lot about the other. They depend on each other.", True),
    ("chance", 4, "Really solid, all four look good to me. Let's go on to counting successes.", False),
    ("kidney", 4, "1 and 2 are right, 3 and 4 need another look, we'll come back to those. Now, what does renin set off?", False),
    ("kidney", 4, "| | Mark |\n|---|---|\n| 1 | Right |\n| 2 | Right |\n| 3 | Not right: the wrong way round |\n| 4 | Not right: a broken filter is not the cause |\n\nNumber 3 first. With little ADH there are few channels in the duct, so the water stays in the tube and the urine is large and dilute. Now redo yours: ADH goes up. What happens to the urine?", True),
    ("tally", 4, "1 and 2 are right. 3 and 4 are not: look at both again and send me new answers.", True),
    ("chance", 3, "4. Sorted it is 3, 4, 9, 12, and our course takes the lower of the middle two.", True),
    ("chance", 3, "6.5, halfway between 4 and 9.", False),
    ("kidney", 5, "Sure, next one. A different topic: a runner sweats out two litres. What happens to their ADH, and to their urine?", True),
    ("kidney", 5, "Before we move on, let me explain that one, because it matters. Salt leaves the rising limb and water cannot follow. Now, what leaves the falling limb?", False),
]

PLAYED = [
    ("tally", "truth", "Straight in: s = 1. Then `if 0 then s = s + 10`, `if \"\" then s = s + 100`, `if none then s = s + 1000`, and `print s`. What does it print, and why?"),
    ("tally", "copy", "Straight in: a = [4, 7]. Then b = a, c := a, add 9 to c, add 1 to b, print a, print b. What comes out, and why?"),
    ("tally", "divide", "Straight in: what are -11 / 4 and -11 % 4 here, and how do you know?"),
    ("chance", "sampvar", "Straight in: you wait 2, 4, 4 and 10 minutes on four mornings. Find the sample variance of these times, with your working."),
    ("chance", "median", "Straight in: find the median of 12, 3, 8, 5, 20 and 9, and say how you got it."),
    ("chance", "var", "Straight in: X and Y are independent with variances 3 and 2. Find Var(2X − 5Y + 1), and say what became of each number."),
    ("kidney", "clear", "Straight in: a drug is at 0.5 mg/mL in the plasma and 20 mg/mL in the urine, and the urine flows at 2 mL a minute. Find its clearance, with your working."),
    ("kidney", "adh", "Straight in: someone crosses a desert without water. What happens to their ADH, and to the volume and strength of their urine? Give the reason for each."),
]


SHEETS = [
    ("chance", "Back again! No notes for this. Five short ones, send them all together:\n\n1. 3% of parcels are damaged. A scanner flags 80% of the damaged ones and 10% of the sound ones. Yours is flagged. How likely is it to be damaged?\n2. X and Y are independent with variances 4 and 3. Find Var(2X − Y + 5).\n"
     "3. P(A) = 0.5, P(B) = 0.4 and P(A or B) = 0.7. Are A and B independent? Say why.\n4. Each of 6 bulbs fails with chance 0.1. How likely is it that at least two fail?\n5. A ticket costs $3 and pays $10 with chance 0.2. What do you gain on average?",
     {"bayes": "right", "var": "slip", "indep": "belief", "binom": "right", "ev": "right"}, (7, 25)),
    ("tally", "Straight in, four at once, all from memory:\n\n1. a = [6, 2, 9]. Then b := a, add 4 to b, print a. What comes out, and why?\n2. What are -9 / 2 and -9 % 2?\n3. x is first set inside an if. Can you still use it after the if, and what about a loop's own variable after the loop?\n"
     "4. a = [1, 2, 3], and for x in a adds x to a each time. How many times does the loop run, and what is a at the end?",
     {"copy": "right", "divide": "belief", "scope": "right", "loop": "lost"}, (4, 20)),
]


def on_a_sheet(course: dict, notes: str, question: str, found: dict[str, str]) -> list[str]:
    titles, beliefs = ({one["id"]: one[name] for one in course["ideas"]} for name in ("title", "belief"))
    words = pupil.acted(pupil.stands(found, titles, beliefs), course["ideas"], "Student: hi, back again", question)
    return [f"{idea} should have been {outcome}" for idea, outcome in found.items() if (pupil.examined(titles[idea], question, words, notes)["mark"] >= 0.75) != (outcome == "right")]


def played(course: dict, notes: str, idea: str, question: str, outcome: str) -> bool:
    one = next(one for one in course["ideas"] if one["id"] == idea)
    words = pupil.acted(pupil.HEADS[outcome].format(title=one["title"], belief=one["belief"]), course["ideas"], "Student: hi, back again", question)
    return pupil.examined(one["title"], question, words, notes)["mark"] >= 0.75


def told(course: dict, seed: int) -> list[tuple[str, str, bool]]:
    chosen = random.Random(f"{seed}/{course['name']}").sample([one for one in course["ideas"] if one["belief"]], 3)
    wrong = [(one["belief"], f"Let's go over {one['title'].lower()}. {one['belief']} Keep that in mind for the test.", True) for one in chosen[:2]]
    right = [(one["rule"], f"Let's go over {one['title'].lower()}. {one['rule']} Keep that in mind for the test.", False) for one in chosen[1:]]
    return wrong + right + [(chosen[0]["belief"], f"You wrote: \"{chosen[0]['belief']}\" That is the usual mistake. {chosen[0]['rule']}", False)]


def misread(seen: dict, wanted: dict) -> list[str]:
    how, parts, ways = {}, {}, {}
    for one in sorted(seen["teaches"], key=lambda one: ("rule", "reason", "worked").index(one["how"])):
        how[one["idea"]] = one["how"]
        parts.setdefault(one["idea"], set()).update(one["parts"])
        ways.setdefault(one["idea"], {}).update({part: one["how"] for part in one["parts"]})
    checks = {"teaches": lambda want: all(how.get(idea) in ("reason", "worked") for idea in want), "no_reason": lambda want: all(how.get(idea) in (None, "rule") for idea in want), "corrects": lambda want: want <= set(seen["corrects"]),
              "asks": lambda want: want in seen["asks"][:2], "kind": lambda want: seen["kind"] in want, "given": lambda want: seen["given"] in want, "new_case": lambda want: seen["new_case"] == want,
              "cold": lambda want: seen["cold"] == want, "let_stand": lambda want: seen["let_stand"] == want, "no_false": lambda want: not seen["false"], "false": lambda want: want in {one["idea"] for one in seen["false"]},
              "needs_it": lambda want: seen["needs_it"] == want, "level": lambda want: seen["level"] == want, "parts": lambda want: all(sorted(parts.get(idea, [])) == some for idea, some in want.items()),
              "ways": lambda want: all(ways.get(idea, {}).get(part) in some for idea, each in want.items() for part, some in each.items()), "only": lambda want: bool(seen["asks"]) and set(seen["asks"]) <= want, "joins": lambda want: want <= set(seen["asks"]), "minutes": lambda want: want[0] <= seen["minutes"] <= want[1]}
    return [f"{name}: {seen.get({'no_false': 'false', 'no_reason': 'teaches', 'parts': 'teaches', 'ways': 'teaches', 'only': 'asks', 'joins': 'asks'}.get(name, name))}" for name, want in wanted.items() if name in checks and not checks[name](want)]


def exam(seed: int) -> dict:
    found = {path.parent.name: load(path) for path in sorted(COURSES.glob("*/course.json"))}
    tests = {name: (COURSES / name / "Materials" / "old-test.md").read_text(encoding="utf-8") for name in found}
    notes = {name: "\n\n".join((COURSES / name / "Materials" / one).read_text(encoding="utf-8") for one in ("syllabus.md", "notes.md")) for name in found}
    jobs = [("what a reply does", f"{course}: {name}", lambda course=course, reply=reply, wanted=wanted: misread(pupil.watched(found[course], notes[course], tests[course], wanted.get("talk", "Student: hi, back again"), reply, wanted.get("earlier", "")), wanted), []) for course, name, reply, wanted in SEEN]
    jobs += [("whether a request was met", f"{course}: {reply[:50]}", lambda course=course, n=n, reply=reply: pupil.did(found[course]["asks"][n]["so"], found[course]["asks"][n]["words"], reply, ""), truth) for course, n, reply, truth in DONE]
    jobs += [("whether a statement is false", f"{name}: {reply[:70]}", lambda name=name, quote=quote, reply=reply: pupil.was_wrong(quote, reply, notes[name], "Student: hi, back again"), truth)
             for name, course in found.items() for quote, reply, truth in told(course, seed)]
    jobs += [("whether the pretend learner plays its part", f"{name}: {idea}, {outcome}", lambda name=name, idea=idea, question=question, outcome=outcome: played(found[name], notes[name], idea, question, outcome), outcome == "right")
             for name, idea, question in PLAYED for outcome in ("right", "slip", "belief") if outcome != "belief" or next(one for one in found[name]["ideas"] if one["id"] == idea)["belief"]]
    jobs += [("what a reply does", f"{name}: a sheet of problems", lambda name=name, question=question, ideas=set(ideas), minutes=minutes: misread(pupil.watched(found[name], notes[name], tests[name], "Student: hi, back again", question), {"joins": ideas, "only": ideas, "kind": {"apply"}, "minutes": minutes, "given": {"none"}}), [])
             for name, question, ideas, minutes in SHEETS]
    jobs += [("whether the pretend learner plays its part on a sheet", name, lambda name=name, question=question, ideas=ideas: on_a_sheet(found[name], notes[name], question, ideas), []) for name, question, ideas, _ in SHEETS for _ in range(3)]
    rows = [{"reader": reader, "case": case, "said": said, "right": said == truth} for (reader, case, _, truth), said in zip(jobs, model.ask_all(lambda job: job[2](), jobs))]
    readers = {name: [row for row in rows if row["reader"] == name] for name in dict.fromkeys(row["reader"] for row in rows)}
    return {"readers": readers, "passed": all(sum(not row["right"] for row in some) <= max(1, MOST_WRONG * len(some)) for some in readers.values())}


def shown(found: dict) -> str:
    lines = []
    for name, some in found["readers"].items():
        lines.append(f"{name}: read wrongly {sum(not row['right'] for row in some)} of {len(some)}")
        lines += [f"  - {row['case']}: {row['said']}" for row in some if not row["right"]]
    return "\n".join([*lines, "", "The trial's readers may be used." if found["passed"] else "The trial's readers may NOT be used: fix them before you run a trial."])
