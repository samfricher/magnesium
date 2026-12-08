# Held-out fixture

A small made-up chemistry course, kept apart from the fixtures used while tuning. It answers one question: does a change that helped on `dummy/course` also help on a course nobody tuned on?

## The rule

Nothing in this folder may be used to tune prompts, tutor instructions, planner instructions, rubrics or the scorer.

- Do not read it to decide how to word an instruction.
- Do not paste any of it into a prompt or an example.
- Do not change the scorer to make a plan here score better.
- Run it to measure, after the tuning is done. Report the numbers as they come out.

If its numbers are used to pick between two versions more than a few times, it has become a tuning fixture. Say so, and write a new held-out one.

## What is here

```text
fixture.json                 the name, the date, Quiz 2 and the target
folder/Materials/            the syllabus, ten slides, the exercise book, the weekly list, an old quiz
lists/                       exercises.json, slide-ideas.json, added-items.json, order.json
plans/reference/             one plan, with its drill
plans/reference-map.json     the course map for that plan, with only the fields the scorer reads
LOCK.json                    the sha256 of every file above and of this page
```

The reference plan was written by hand to score cleanly. It shows the scorer reads this course as it should. It is not a target for Magnesium to copy.

## Run it

From the repository root:

```bash
python3 yardstick/run.py plan-build --fixture yardstick/heldout --binary target/release/magnesium
python3 yardstick/run.py plan-build --mode live --fixture yardstick/heldout --binary target/release/magnesium --plugin claude-plugin
```

The first line scores the reference plan with its map. The second has Magnesium build a plan from the materials and scores that.

## The lock

A test fails when any file here differs from `LOCK.json`, or a file is added or removed. That is the point: a change here should be noticed and meant. After a change made on purpose, write the lock again and say why in the pull request:

```bash
python3 yardstick/lock.py
```
