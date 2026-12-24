# Compare two versions of Magnesium

Find out whether a change made Magnesium better or worse for the learner, and why. Use it for anything that changes how Magnesium teaches, schedules, plans or looks.

`compare.py` puts both versions through the same situations in the real window, with a model playing the learner, or has both write study plans. A reviewer that is not told which side is new says which is better and backs each reason with a quote. All the evidence is kept.

```bash
python3 yardstick/compare.py lessons --old <checkout> --new <checkout> --course <name> --situations behind --better-means "..."
python3 yardstick/compare.py plans --old <checkout> --new <checkout> --fixture <fixture> --better-means "..."
```

Each command has its own `--help`. Choose the situations and courses your change could help or hurt. If none fits, add one to `situations.json`. It writes `report.md`, the short story for the maintainer; `report.html`, the same with the lessons or plans to read; and `details.md`, every comparison. Hand over the first two as they are. The verdict is only a summary, so read some of the lessons or plans and form your own view. `review <folder>` writes all three again from what was kept.

What you could not guess:

- A version is a built checkout. `compare.py version <commit>` builds one. A commit from before `app/crates/headless` can only be compared on plans.
- `--better-means` is what you hope the learner gains, written before you see a result so that it cannot move afterwards. The report shows it. The reviewer never sees it.
- The ordinary day always runs. Main situations decide. Secondary ones can only warn, and a gain in one situation never pays for a loss in another.
- Two runs of one version often differ as much as two versions do, so "too close to call" is a common and honest result. About one change in ten that does nothing still gets a verdict, however many runs or situations there are. More runs find smaller differences.
- Waits and drawing faults are counted. A mark in a lesson is the tutor's opinion, and the hours a plan needs are a guess. Nothing here shows that anybody learned.
- If you change something because of what the reviewer said, confirm it on a situation or course you have not used, or you are only learning to please the reviewer.
- When it stays too close to call, or main situations disagree, the maintainer decides. Say what you think.
- The report calls the two versions "current" and "changed". `--names` gives them other words when those would mislead.
- Courses and results are private and live in `.context/yardstick` in the main checkout. `situations.json` is in git, so keep real people and courses out of it.
- A run that stopped goes on when you give the same command with its folder as `--out`.
