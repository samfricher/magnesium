# Yardstick

Tools for finding out whether Magnesium helps a learner, and whether a change made it better. Each has `--help`, and says what it needs.

| You want to know | Use |
|---|---|
| Did this change make Magnesium better or worse, and why? | `compare.py`, see [COMPARE.md](COMPARE.md) |
| What is it like to study with it? | `play.py`: study a course yourself in the real window, on any day |
| How much of a real test does a plan prepare? | `plan_check.py` |
| Can the planner be improved over many tries, unattended? | `plan_climb.py` |
| Does the tutor say false things, mark wrongly or give answers away? | `lesson_check.py` |
| Were the passes on the record earned? | `mark_check.py` |
| What does the scheduler ask over weeks, for many kinds of learner? | `study.py`, with no model and in minutes |
| Does the scheduler predict what is remembered? | `forecast_check.py` |
| Does one behaviour hold, what does the record or a plan contain, what does a turn cost? | `run.py <check>` |

Pick what answers your question, and read what the learner would have seen before you believe a number. No number here is learning: that takes what somebody can do alone on a later day, and real marks.

## What the numbers do not say

- **Runs differ.** Two plans by one planner can be several points apart, and one lesson proves nothing. "Not settled" means that luck could explain it.
- **`plan_check.py`** scores against one real test, which is one draw. Give a fixture several papers when you have them. A surprising score is as often a fault in reading the plan as in the plan, so open a question that earned nothing before you blame the planner.
- **`plan_climb.py`** makes the practice subjects look better than they are. Only `confirm`, on the hidden subjects, can tell, and each use wears it out. Raising a score by changing the scoring is not an improvement.
- **`study.py`** counts what was asked and when. Its learner is too simple to show how much was learned. Do not compare results from before and after `fit_learner.py` ran.
- **`mark_check.py`** says "taught just before" for a right answer that shows a method can be followed the same day. It is not a wrong mark.
- **A judge is a model.** `plan_check.py prove`, `lesson_check.py --prove`, `mark_check.py --prove` and `run.py judge-calibration` test the judges on cases with a known answer. Run the one that fits after you change how something is judged.

## Data

Real courses, records, papers and results stay out of git, in `.context/yardstick` in the main checkout. `plan_check.py fetch` puts public courses and books there. `dummy/` holds invented fixtures, and is the example to copy for the shape of a new one. Take a real test out of the folder the planner can see, and check the parts `plan_check.py paper` reads against the paper, because a wrong part spoils every score after it.

**Never tune on hidden material:** fixtures marked `hidden`, tests marked `holdout`, and `heldout/`. They are the only way to tell whether a gain holds on a course nobody worked on, and reading them uses that up. `heldout/` is locked by hash. After a change to it made on purpose, run `python3 yardstick/lock.py`.

## Live runs

They use the Claude Code sign-in through a scratch home, and count toward the subscription. Play folders must be outside any folder with agent instructions, or the tutor reads those too. A judge can be `openai:<model>` or `gemini:<model>`, which sends it the material, so ask the maintainer before you use one on a real course.

`python3 ci/check.py python` tests the tools themselves, with no model and no binary.
