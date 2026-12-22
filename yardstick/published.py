from __future__ import annotations

import memory
import pupil
from common import table

ROUNDS = 150
QUIET = {"teaches": [], "corrects": [], "false": [], "let_stand": False, "kind": "none", "asks": [], "level": "test", "needs_it": True, "minutes": 2, "given": "none", "cold": True, "new_case": True}
ASKS = {"apply": {"kind": "apply"}, "same": {"kind": "apply", "new_case": False}, "why": {"kind": "why"}, "recall": {"kind": "recall"}, "step": {"kind": "step"}}
TELLS = {"explain": "worked", "reason": "reason", "rule": "rule", "correct": "worked"}
RECALLED_AT_FIRST = 0.75
STUDIED, UNCHECKED = ("study a", "study b", "study c"), ("recall", "left")

FINDINGS = (
    ("reading it well once and recalling it three times with nobody checking, over reading it four times", "Roediger & Karpicke 2006: 61% v. 40% a week later", ["study a", *["recall a", "left a"] * 3], ["study a"] * 4, 7),
    ("recalls spread over one sitting, over the same recalls in a row", "Karpicke & Bauernschmidt 2011: 49 to 75% v. 26% a week later",
     [*STUDIED, *[f"{what} {one}" for _ in range(3) for one in "abc" for what in UNCHECKED]], [*STUDIED, *[f"{what} {one}" for one in "abc" for _ in range(3) for what in UNCHECKED]], 7),
    ("the same recalls on three nights, over one evening", "Kornell 2009, three experiments: better for nine people in ten", ["explain a", "recall a", "night", "recall a", "night", "recall a"], ["explain a", "recall a", "recall a", "recall a"], 28),
    ("hearing it on two days, over twice in one go", "Cepeda and others 2006, 271 comparisons: 47% v. 37%", ["explain a", "night", "explain a"], ["explain a", "explain a"], 28),
    ("problems of three kinds mixed, over one kind at a time", "Rohrer, Dedrick & Stershic 2015: 74% v. 42% a month later",
     ["explain a", "apply a", "night", "explain b", "apply b", "apply a", "night", "explain c", "apply c", "apply a", "apply b", "night", "apply c", "apply b", "apply a", "apply c"],
     ["explain a", "apply a", "apply a", "apply a", "night", "explain b", "apply b", "apply b", "apply b", "night", "explain c", "apply c", "apply c", "apply c", "apply c", "night"], 28),
    ("a miss put right, over only hearing that it was wrong", "Pashler and others 2005: right or wrong alone did no better than silence", ["explain a", "night", "night", "apply a"], ["explain a", "night", "night", "apply a", "left"], 7),
    ("the reason after an answer, over the bare right answer", "Butler, Godbole & Marsh 2013: 45% v. 30% on new questions two days later", ["apply a", "reason a"], ["apply a", "rule a"], 2),
    ("guessing first and then being told, over being told twice", "Richland, Kornell & Kao 2009: 75% v. 56%, and still ahead a week later", ["apply a", "explain a"], ["explain a", "explain a"], 7),
    ("three ideas one at a time, over all three in one go", "Rey and others 2019, 56 studies of lessons cut into parts: a small to medium gain", ["explain a", "explain b", "explain c"], ["explain abc"], 2),
    ("problems, over questions about facts", "Agarwal 2019", ["explain a", "apply a", "night", "apply a"], ["explain a", "recall a", "night", "recall a"], 7),
    ("a worked example and then a problem, over two problems with none, for a beginner", "Barbieri and others 2023: g = 0.48", ["explain a", "same a"], ["apply a", "left", "apply a", "left"], 7),
    ("naming the mistake, over only explaining", "Schroeder & Kucera 2022: g = 0.41", ["correct w"], ["explain w"], 2),
    ("new cases, over the same case again", "Butler and others 2017, four experiments", ["explain a", "apply a", "night", "apply a", "night", "apply a"], ["explain a", "same a", "night", "same a", "night", "same a"], 2),
    ("saying why, over hearing it again", "Bisra and others 2018: g = 0.55", ["explain a", "why a", "night", "why a"], ["explain a", "explain a", "night", "explain a"], 28),
)
LEAST = 0.01


def taught(mind: memory.Mind, steps: list[str], nights: int, seed: int, sizes: pupil.Sizes = pupil.AS_PUBLISHED) -> float:
    ideas = [{"id": name, "share": 0.25, "hard": 0.3, "parts": ["all of it"], "belief": "a wrong picture" if name == "w" else None} for name in "abcw"]
    learner, used = pupil.Learner(ideas, mind, f"{seed}", sizes), sorted({idea for step in steps if " " in step for idea in step.split()[1]})
    for n, step in enumerate(steps):
        what, _, names = step.partition(" ")
        if what == "night":
            learner.sleeps(1)
        elif what == "left":
            learner.hears({**QUIET, "let_stand": True})
        elif what == "study":
            learner.hears({**QUIET, "teaches": [{"idea": names, "how": "worked", "parts": [1]}]})
            leaf = learner.leaves[names]
            leaf.known, leaf.reach, leaf.before = max(leaf.known, RECALLED_AT_FIRST), 1.0, 0.0
        elif what in TELLS:
            learner.hears({**QUIET, "teaches": [{"idea": idea, "how": TELLS[what], "parts": [1]} for idea in names], "corrects": list(names) if what == "correct" else []})
        else:
            learner.answers({**QUIET, **ASKS[what], "asks": [names]})
            if learner.missed and (steps[n + 1:n + 2] or ["night"])[0].split()[0] not in ("left", *TELLS):
                learner.hears({**QUIET, "teaches": [{"idea": names, "how": "worked", "parts": [1]}]})
    learner.sleeps(nights)
    could = learner.could_do()
    return sum(could[name] for name in used) / len(used)


def exam(minds: tuple = memory.MINDS, sizes: pupil.Sizes = pupil.AS_PUBLISHED, rounds: int = ROUNDS) -> list[dict]:
    rows = []
    for what, source, better, worse, nights in FINDINGS:
        for mind in minds:
            mine, theirs = (sum(taught(mind, steps, nights, seed, sizes) for seed in range(rounds)) / rounds for steps in (better, worse))
            rows.append({"what": what, "source": source, "mind": mind.name, "better": mine, "worse": theirs, "agrees": mine - theirs >= LEAST})
    return rows


def shown(rows: list[dict]) -> str:
    names = list(dict.fromkeys(row["mind"] for row in rows))
    lines = [[what, *(next(f"{100 * row['better']:.0f} v. {100 * row['worse']:.0f}" + ("" if row["agrees"] else " NO") for row in rows if row["what"] == what and row["mind"] == name) for name in names), source]
             for what, source in dict.fromkeys((row["what"], row["source"]) for row in rows)]
    return table(["what should leave more", *names, "what people did"], lines)
