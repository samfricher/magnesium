# Yardstick

Tools for finding out whether Magnesium helps a learner, and whether a change made it better. Each has `--help`, and says what it needs.

| You want to know | Use |
|---|---|
| Did this change make Magnesium better or worse, and why? | `compare.py`, see [COMPARE.md](COMPARE.md) |
| What is it like to study with it? | `play.py`: study a course yourself in the real window, on any day |
| Does the tutor say false things, mark wrongly or give answers away? | `lesson_check.py` |
| Were the passes on the record earned? | `mark_check.py` |
| What does the scheduler ask over weeks, for many kinds of learner? | `study.py`, with no model and in minutes |
| Does the scheduler predict what is remembered? | `forecast_check.py`, on real records and with no model |

There is no overall score, on purpose. An earlier one was climbed for a night while the plans it scored lost the course's own questions. Read what the learner would have seen before you believe a number, and remember that none of them is learning: that takes what somebody can do alone on a later day, and real marks.

- "Not settled" means that luck could explain the difference. One lesson or one plan proves nothing.
- `study.py` counts what was asked and when. Its learner is too simple to show how much was learned.
- `mark_check.py` says "taught just before" for a right answer that shows a method can be followed the same day. It is not a wrong mark.
- A judge is a model. After you change how something is judged, run `lesson_check.py --prove` or `mark_check.py --prove`, which judge cases with a known answer.

## Data

Real courses, records, papers and results stay out of git, in `.context/yardstick` in the main checkout. `planning.py fetch` puts public courses and books there, and `planning.py paper` reads a test paper into the parts a plan is reviewed beside. Check those parts against the paper, and take a real test out of the folder the planner can see.

Never read or tune on hidden material: fixtures marked `hidden`, tests marked `holdout`, and `heldout/`. They are the only way to tell whether a gain holds on a course nobody worked on, and reading them uses that up. `heldout/` is locked by hash. After a change to it made on purpose, run `python3 yardstick/lock.py`.

## Live runs

They use the Claude Code sign-in through a scratch home, and count toward the subscription. Play folders must be outside any folder with agent instructions, or the tutor reads those too.
