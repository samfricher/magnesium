# Compare two versions of Magnesium

Find out whether a change made Magnesium better or worse for the learner, and why. Use it for anything that changes how Magnesium teaches, schedules, plans or looks.

`compare.py` puts both versions through the same situations in the real window, with a model playing the learner, or has both write study plans. A reviewer that is not told which side is new says which is better and backs each reason with a quote. All the evidence is kept.

```bash
python3 yardstick/compare.py lessons --old <checkout> --new <checkout> --course <name> --situations behind --better-means "..."
python3 yardstick/compare.py plans --old <checkout> --new <checkout> --fixture <fixture> --better-means "..."
```

Each command has its own `--help`. Choose the situations and courses your change could help or hurt. If none fits, add one to `situations.json`. The verdict is only a summary: read the report and some of the lessons (`runs/`, each with a `lesson.md` and the screens) or plans (`plans/`), and form your own view.

What you could not guess:

- A version is a built checkout. `compare.py version <commit>` builds one. A commit from before `app/crates/headless` can only be compared on plans.
- `--better-means` is what you hope the learner gains, written before you see a result so that it cannot move afterwards. The report shows it. The reviewer never sees it.
- The ordinary day always runs. Main situations decide. Secondary ones can only warn, and a gain in one situation never pays for a loss in another.
- Two runs of one version often differ as much as two versions do, so `unsettled` is a common and honest result. With three runs a side, about one change in ten that does nothing still gets a verdict. More runs, or another course, make it surer.
- Waits and drawing faults are counted. A mark in a lesson is the tutor's opinion, and the hours a plan needs are a guess. Nothing here shows that anybody learned.
- If you change something because of what the reviewer said, confirm it on a situation or course you have not used, or you are only learning to please the reviewer.
- When it stays unsettled, or main situations disagree, the maintainer decides. Bring the few pairs that show the difference best, and what you think.
- Courses and results are private and live in `.context/yardstick` in the main checkout. `situations.json` is in git, so keep real people and courses out of it.
- A run that stopped goes on when you give the same command with its folder as `--out`.
