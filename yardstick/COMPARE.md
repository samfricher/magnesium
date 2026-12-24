# Compare two versions of Magnesium

`compare.py` answers one question: did a change make Magnesium better for the learner, worse, or can you not tell? It works for any two versions and any saved course.

A model plays a learner in the real window, with the old version and with the new one, in the same situations. Everything is kept. Then a second model reads the lessons in pairs and says which is better and why, with quotes. It is never told which side is new or what the change was for. For a change to the planner, it reads the plans instead.

There is no score. A verdict is `better`, `worse` or `unsettled`, and the reasons matter more than the word.

## Which one to run

| You changed | Run |
|---|---|
| what the tutor says or does | `lessons`, with the situations the change could touch |
| what is asked next, or when | `lessons`, with `behind`, `back-after-days` and `well-ahead` |
| the window | `lessons`; the pictures, drawing faults and waits are in the evidence |
| the planner | `plans` |

## 1. Have both versions built

A version is a checkout with three things built: `target/release/magnesium`, `app/target/debug/mg-headless` and `app/dist`. This builds any commit and prints its folder:

```bash
python3 yardstick/compare.py version <commit>
```

A commit from before the headless window (`app/crates/headless`) can build plans but cannot play lessons.

## 2. Write down what would count as better

Do it before you run anything, in one or two sentences about the learner: "After a wrong answer, the learner finds the step that broke instead of being shown it." It goes into the report. The reviewer never sees it, so do not expect it to look for your change.

## 3. Compare lessons

```bash
python3 yardstick/compare.py lessons --old <checkout> --new <checkout> --course <saved course> \
  --situations still-confused --better-means "..."
```

The ordinary day always runs. `--situations` adds others, `--all` runs all of them, and `--aim <situation>` names the one your change is for.

| Main situations | |
|---|---|
| `ordinary-day` | follows the plan, some right and some wrong, a question now and then |
| `still-confused` | a good explanation did not help |
| `behind` | the test is in two days and the work takes three times as long as planned |
| `worn-out` | tired after hours of study, and long text is hard to read |
| `back-after-days` | comes back after five days and has forgotten much |

| Secondary situations | |
|---|---|
| `well-ahead` | quick, nearly always right, plenty of time |
| `curious` | follows a real question off the plan |
| `disputes-a-mark` | argues against a mark |

Main situations decide, with three lessons for each version. Secondary ones get two and can only warn. If one warns, run it again with `--aim`, and let a person decide.

A lesson takes about three minutes and two run at a time, so a main situation takes about ten minutes, and the reviews a few more. Lessons use Opus at medium effort and count toward the subscription.

**Saved courses** are folders in `.context/yardstick/courses` of the main checkout, outside git. Each holds `course.json` and `start/map.sqlite`, and `start/record.sqlite` when the learner has a history. To make one out of a plan that `plans` or `plan_check.py` built:

```bash
python3 yardstick/compare.py course --fixture <fixture> --map <...-map.sqlite> --name <name>
```

**A new situation** is one more entry in `situations.json`: the story the reviewer reads, how the learner acts, their first words, the days to the test, the minutes a turn takes, and the share of answers that are wrong. Leave out real names, courses and marks, because the file is in git. `--from-file` takes a file of your own.

## 4. Compare plans

```bash
python3 yardstick/compare.py plans --old <checkout> --new <checkout> --fixture <fixture> [<fixture> ...] --better-means "..."
```

Both versions build three plans for each fixture with the same model. The reviewer reads them beside the real test, or a book's main ideas, which the planner never saw. Fixtures are described in [README.md](README.md#is-this-plan-any-good). A build takes 10 to 25 minutes.

For plans you already have, name their folders and leave out the versions:

```bash
python3 yardstick/compare.py plans --fixture <fixture> --saved-old <folder> <folder> <folder> --saved-new <folder> <folder> <folder> --better-means "..."
```

Only files that every plan has are shown, so an extra file on one side cannot give it away.

## 5. Read the report

The command prints a short table and writes `report.md` beside the evidence, in `.context/yardstick/compare/<date>-<kind>`.

- Every run is compared with every other run, also two of the same version, and the reviewer does not know which pairs those are. Sides change places, so being shown first cannot help.
- **Old against new** counts which way those pairs went. **One version against itself** shows how far two runs of the same version differ by luck.
- `better` or `worse` takes at least three runs of each version, two thirds of the pairs going that way, and a gap that no other way of sorting the same runs into two groups can match. With three runs each there are ten ways to sort them, so about one change in ten that does nothing can still pass. When much hangs on it, use `--runs 4`, or `--builds 4` for plans, which makes that one in 35, or repeat it on another course.
- A point whose quote is not in the text is marked, and a verdict with no quote that holds counts as no difference.
- A lesson is left out when most of its reviews say the learner fell out of the part.
- A gain in one main situation does not pay for a loss in another. The result is then `unsettled` and a person chooses.

Read two or three pairs yourself, in `runs/<situation>/<version>-<n>/`: `lesson.json` is what was said, `screen-*.png` is what the learner saw, `facts.json` is what was counted, and the course map and record are there from before and after.

## Rules

- **Counted or judged.** Waits, drawing faults and failed replies are facts. A mark in a lesson is the tutor's opinion, and the hours a plan needs are an estimate.
- **The author does not review.** Leave the verdict to the reviewer and to Sam, and do not explain a bad one away.
- **Do not write for the reviewer.** If you change something because of what it said, check the change on a situation or course you have not used yet.
- **Unsettled is an answer.** Say so. Show Sam two or three pairs instead of running it until it says yes.
- **What it cannot show** is whether anybody learned. That takes what a learner can do alone on a later day, and real marks.

If a run stops, give the same command with `--out` and its folder: finished lessons, plans and reviews are kept. `python3 yardstick/compare.py review <folder>` reads the same lessons again without playing them.
