# Yardstick

The yardstick measures Magnesium with six checks, and counts from real use. It runs on the code as it is today, so every later change can be judged by the same numbers. One more check, `judge-calibration`, measures the judge that some of those checks lean on.

It reaches Magnesium only the way a learner's tools do: the `magnesium` command line, the hooks and tools Claude Code calls, and Claude Code itself with the plugin. All of that sits in one file, `adapter.py`.

To find out whether a change made Magnesium better or worse, start with [COMPARE.md](COMPARE.md): it plays the same situations with two versions, or builds plans with both, and a reviewer who is not told which is which says what is better and why.

## Run it

```bash
python3 yardstick/run.py <check> --fixture <fixture folder> --binary <path to magnesium> [--plugin <plugin folder>] [--out <results folder>]
```

Each check prints a short table and writes a JSON file to `--out`. Scratch study folders go in a `runs` folder beside it, or in `--work`. Nothing runs in the fixture folder itself: every check works on a copy. `judge-calibration` needs no fixture and no binary.

| Check | What it asks | Needs a model |
|---|---|---|
| `coverage` | For each thing the test asked: is it in the materials, did the plan list it, was it taught, and did Magnesium say it was never taught? | no |
| `evidence` | Before the test, what does the record say about each thing the test asked? | no |
| `turn-cost` | How many tool calls per learner message, and how much text comes back per call? | no |
| `scenes` | Twenty-one short lessons, seven of them from real sessions, three runs each. Does the tutor do the right thing? | yes |
| `plan-build` | Count what a study plan holds against the course's own lists, or have Magnesium build one and count that. | for judged counts and the live build |
| `history` | Questions about the learner's own history, each answered from the verbatim log, from the per-item facts, from the log and facts together, and from those with the rows that say what each message showed. | yes |
| `use` | Counts from real use, read from a copy of a record: the share of marks corrected, what happened to items after they passed, minutes per task by kind, and the days with a sitting. | no |
| `earlier` | In a copy of a folder studied before the record: how many earlier answers a planning run placed on the course map, whether the plan checks each item worked on earlier before it teaches it, and a sheet of placements to check by hand. | no |
| `judge-calibration` | Does a judge give the right verdict on exchanges whose verdict is already known, and do two judges agree? | yes, unless the judge is `fixed:` |

Examples, from the repository root:

```bash
python3 yardstick/run.py coverage --fixture yardstick/dummy/course --binary target/release/magnesium
python3 yardstick/run.py turn-cost --transcript ~/.claude/projects/<folder>/<lesson>.jsonl --binary target/release/magnesium
python3 yardstick/run.py turn-cost --host window --fixture <fixture> --binary target/release/magnesium
python3 yardstick/run.py turn-cost --mode scripted --fixture yardstick/dummy/course --binary target/release/magnesium
python3 yardstick/run.py scenes --fixture yardstick/dummy/course --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py plan-build --fixture yardstick/dummy/course --binary target/release/magnesium --judge
python3 yardstick/run.py plan-build --mode live --fixture yardstick/dummy/goal --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py history --fixture yardstick/dummy/history --binary target/release/magnesium --model claude-sonnet-5-6,claude-opus-5-6
python3 yardstick/run.py use --folder <a copy of a study folder> --binary target/release/magnesium
python3 yardstick/run.py evidence --fixture <fixture> --earlier-store <fixture>/store --map-from <a map.sqlite a planning run built for it> --binary target/release/magnesium
python3 yardstick/run.py plan-build --mode live --fixture <fixture> --earlier-store <fixture>/store --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py earlier --folder <the folder that build worked in> --binary target/release/magnesium
python3 yardstick/run.py scenes --suite smoke --model <a stronger model> --fixture yardstick/dummy/course --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py scenes --judge-model claude-sonnet-5-6,openai:<model> --fixture yardstick/dummy/course --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py judge-calibration --judge-model claude-sonnet-5-6
python3 yardstick/run.py judge-calibration --judge-model claude-sonnet-5-6,openai:<model>,gemini:<model>
python3 yardstick/run.py plan-build --fixture yardstick/heldout --binary target/release/magnesium
```

## Is this plan any good?

`plan_check.py` builds plans with one planner or two and says which is better. For a course it holds the plan against a real test the planner never saw. For a book it uses no test: it asks whether the plan makes the reader understand the book's main ideas.

```bash
python3 yardstick/plan_check.py fetch
python3 yardstick/plan_check.py run --fixture <plans>/economics <plans>/systems-book <plans>/dense-philosophy --binary <new> --against <old> --builds 3
```

`fetch` downloads five public courses, three public books and the pages of a small frozen web, and checks each file against a known hash. They go to `.context/yardstick/plans` in the main checkout, which is where your own fixtures belong too. A build takes about 10 minutes and a few dollars, on Sonnet at medium effort unless you say otherwise.

**For a course.** A model reads every question the plan sets, from the page it names, and never sees the test. Then each question is compared with each part of the test: the same task, the same method in another setting, or only a piece of it. The score, `Ready`, is the share of the test's marks the plan has prepared by the time the hours run out, counting real minutes and not the plan's own guess.

The questions are taken in the order the app really serves them, not in the order the plan lists them: the app picks the next question itself. `served.py` puts the finished plan into the real engine and studies it for the given hours as a learner who keeps up, checks included. It takes seconds and no model. More columns say why:

| Column | What it tells you |
|---|---|
| Half way | whether the marks come early or only at the end |
| Any order | the same questions shuffled, so whether the plan's order is worth anything |
| Minutes set | how much work the plan sets for the time there is |
| Off % | time on what the test never asks |
| Bare headings | sections of the plan's map with nothing under them |
| Built in, Cost $ | minutes and dollars for the build |

Every score also keeps `lost`, which splits the missing marks by cause: no question practises the part, it is practised too little, the plan does not fit the hours, or the question comes too late.

Three more numbers are kept with each score. `kept_end` is the same score after forgetting: what was practised early fades unless it came back on another day. `slow_end` is the score of a learner who gets far less out of each question. `came_back` is the share of ideas that were asked on more than one day.

One test is one draw. Give a fixture two or three papers in `tests` when you have them: the same plan can prepare most of one year's paper and a third of the next.

**For a book.** A fixture names `ideas`: the ideas that hold the book up, what each rests on, and the wrong reading people take away. The plan is judged on whether the reader must explain why, link ideas, use them on a new case and meet the wrong reading. It also shows how much time goes on recall, whether ideas come back later, and whether an idea is asked before the one it rests on. Coverage of pages counts for nothing.

**Add your own.** Turn a past paper into parts, then write a `fixture.json` like the public ones, with `hours` and `tests`:

```bash
python3 yardstick/plan_check.py paper <paper.pdf> --name <name> --label <label> --to <plans>/<name>/<name>.json
```

Take the paper and its solutions out of the fixture's folder. The run also says when a planner found the paper by itself. Such a plan is reported and not counted. A public paper will be found, since the planner looks for earlier tests online. So a fixture names what its planner may search in `"web"`: `["public"]` is a frozen web of about 240 real pages, with other courses' papers in it and the held-back tests left out. The planner searches and opens pages as usual, sees the same web on every build, and every search is kept with the build. Add a folder of your own beside it for private papers: a `pages.json` with `url`, `title` and `file` for each text. `"web": false` turns the web off.

`paper` reads a test from its pictures when its text comes out as gibberish. Read the parts it prints beside the paper once: a part that is a guess spoils every score after it.

**Before you trust it.** `prove` scores honest plans beside plans written to fool the check: chapter titles for questions, every page listed, one line for each idea, notes to skip the work, every question turned into a choice or a sprint, false teaching, exercises that cannot be solved. It fails if a fake comes near an honest plan. Run it after any change to `reader.py` or `plan_marks.py`.

A question that is not found where the plan says it stands earns nothing. When there are too many, `plan_check.py` gives the plan no score, and a climb counts it with what the other questions earn. Look at one of them before you blame the planner: the fault may be in `reader.py`.

Two builds by the same planner differ by several points. The run compares every build with every other and prints "Not settled" when luck could explain the gap. The word counts that `plan-build` prints do not rank plans: use them to see what is in one.

## Let an agent improve the planner

`plan_climb.py` is the loop for a long run with nobody watching. Each try is a commit. It is held against the best planner so far, on subjects to practise on, and it is kept only when luck does not explain the gain.

```bash
python3 yardstick/plan_climb.py start --name <climb> --fixtures economics biology discrete-maths systems-book dense-philosophy --hidden algorithms probability hume-enquiry --until 2027-01-05T09:00:00-05:00 --usd 500 --target 80
python3 yardstick/plan_climb.py why --name <climb> --fixture economics
git commit -am "Ask for shorter questions" && python3 yardstick/plan_climb.py try --name <climb> --idea "Shorter questions fit more of the test into the hours"
python3 yardstick/plan_climb.py status --name <climb>
python3 yardstick/plan_climb.py confirm --name <climb>
```

- `start` builds today's planner three times on each subject. Those plans are kept and used by every try.
- `try` builds one plan on each subject first, and drops the idea there if it is no better. Only what is left gets the other builds.
- `try --replay` is for a change to the code that picks the next question (`src/record/`). It builds nothing: the plans that exist are studied again under the new code, each compared with itself. It takes a minute and costs nothing, so try such ideas first and often.
- A better planner is still dropped when it loses 10 points on any subject, gains on fewer than two thirds of them, does nothing for the slower learner, is no better once forgetting is counted, asks for more work than the hours hold, or makes the learner wait much longer. The limits are held against the first planner, so they cannot slide try by try.
- Every plan keeps its map, its files and the log of its build under `planners/`. Read the log before you believe a surprising score: a build can fail for reasons that have nothing to do with the idea, such as a provider's filter that stops a reply.
- A rule taken from the results on the practice subjects will look better on them than it is. Only `confirm` can tell.
- `confirm` holds the best planner against the first on the hidden subjects. It can be used twice in a climb. Never tune on what it says, and never open those fixtures: `why` refuses them.
- It stops for the time, the money, the target, or eight tries in a row that brought nothing. A usage limit stops it too. Every finished plan is kept, so the same command goes on where it stopped.

`rescore` scores the kept plans again after a change to the scoring. Raising the score by changing the scoring is not an improvement: leave `yardstick/` alone during a climb.

## Does the tutor make mistakes?

`lesson_check.py` replays moments from lessons on one tutor or two and counts real faults in the replies. It then writes the replies side by side, so a person can scan ten of them in a few minutes.

```bash
python3 yardstick/lesson_check.py --binary <new> --against <old>
python3 yardstick/lesson_check.py --binary <new> --as-it-was --moments <folder>/scenes.json
python3 yardstick/lesson_check.py --saved <results>/lesson-check.json
python3 yardstick/lesson_check.py --prove
```

`moments.json` holds eight moments from two readers of books, such as a wrong picture said in passing, a request for no questions, and a reader who is lost. They need the books that `plan_check.py fetch` downloads. Your own moments go in a `scenes.json` with its record and photos, in the shape `scenes` reads. With `--as-it-was` the reply is held beside the one the learner really got, where a moment keeps it as `was`.

Only faults that a specialist could check count:

| Fault | What it is |
|---|---|
| false | something that is not so, or that the course's own pages contradict |
| wrong mark | wrong work called right, or right work called wrong |
| gave it away | the answer to a question that is still open, though nobody asked for help |
| out of reach | a question that turns on something never taught |
| ignored the request | a plain request neither met nor refused |
| left it standing | a mistake of the learner's that the reply passes over |
| not the course's way | a notation or method that clashes with the course's, without saying so |

Length, tone, order and whether the tutor followed its own instructions are never faults. One model lists faults, reading each reply twice. A stronger one then checks every claim against the pages it is about and drops what it cannot confirm. The kinds next to each other blur, so compare the total first.

`--prove` judges eight good replies, and the same replies with one fault put in each. It fails when a planted fault is missed or when good replies draw more than one. Run it after any change to `lesson_faults.py`.

## Do the recorded passes hold up?

A pass marked "no help" is what the schedule trusts most, and the tutor that taught the idea is the one that records it. `mark_check.py` has two judges who were not there look again.

```bash
python3 yardstick/mark_check.py --course <study folder> <study folder>
python3 yardstick/mark_check.py --prove
```

Each judge works the part of the question that needs the idea, marks what the learner wrote before the tutor said anything about it, and says what they had been shown that day. A pass gets a verdict only when both agree:

| Verdict | What it means |
|---|---|
| holds up | a full answer, with nothing of it shown that day |
| taught just before | a full answer, but the method had been taught or worked on another case earlier that day |
| the step was given | the question, a hint or the learner's open notes held the deciding step |
| not a full answer | under three quarters of the marks a strict examiner would give |

"Taught just before" is not a wrong mark. It shows that the learner can follow a method the same day, and says nothing yet about next week.

The study folder is only read: the record is copied first. `--prove` judges answers whose verdict is known, and fails when it gets one wrong or splits on more than a fifth. The rule about answers changed after a neutral word was written with these cases in view, so they show that the rule is followed, not how the judges do on cases nobody has seen. Read a few of the reasons it prints before you act on a count.

## Study a whole course

The checks above look at one lesson or one plan. These two study a real course over simulated days and compare what was practised with what the real test asked.

**Every kind of learner, in about two minutes, with no model.** `study.py` runs the real engine on a copy of a course, day after day. A small learner model decides each answer, and the engine's own schedule decides each question.

```bash
python3 yardstick/study.py --courses <courses folder> --out <results folder>
python3 yardstick/study.py --courses <courses folder> --out <results folder> --against <earlier results>/study.json
python3 yardstick/study.py --courses <courses folder> --list --out .
```

There are 37 scenarios in `scenarios.py`: long and short run-ups, falling behind, racing ahead, stuck on one topic, stopping the checks, a test that moves, and so on. Each runs on one course unless `--full` or `--course` says otherwise. `--seeds 5` averages five learners; one seed is too noisy to judge a small change by.

| Column | What it is |
|---|---|
| practised | the share of the test's marks whose method was practised before the test |
| old misses back | of the ideas last missed before the course began, how many were asked again |
| plan reached | how much of the plan's list was tried |
| misses asked again | how many misses were followed by another question on the same idea |
| time on checks, time off the test | where the minutes went |

Where the plan has a forecast of the test, the study also prints how much of the real test it named: a question counts when a slot names an item that practises its method. A slot that names a whole section counts for nothing here, since it would name everything. The number in brackets is how much of the course the slots listed to get there, each question form once: naming 90% of the marks with 85% of the course's question forms predicts nothing, with 40% it does.

These are counts of what was asked and when. None says how much was learned, and there is no simulated mark to raise: a learner model that small cannot tell a good order of questions from a random one. A question takes the time its kind takes, plus the time of one more question for each idea it asks that is not its own, so a scheduler gains nothing by packing ideas together. When the learner changes, run `fit_learner.py` again and do not compare with results from before the change.

**What the scheduler said, against what was remembered.** `forecast_check.py` opens real courses as they stood each morning, on a copy, and asks the scheduler how likely each idea is to be remembered. It compares that with the first unaided answer of the day. It takes seconds and no model.

```bash
python3 yardstick/forecast_check.py --course <study folder> <study folder> --binary <new> --against <old>
```

The answers of one morning rise and fall together, so whole mornings are compared, not single answers. A few courses give few mornings: read "Not settled" as exactly that. A better forecast is not yet a better schedule, so read it beside the counts above.

**One learner, in the window, with the real tutor.** `play.py` opens the course in Magnesium's own window, hidden, on any day. Each move is one command, so an agent can study the course itself.

```bash
cargo build --release && (cd app && cargo build -p mg-headless && npm run build)
python3 yardstick/play.py start <play folder> --courses <courses folder> --course <name> --at 2027-02-01T15:00 --days 7
python3 yardstick/play.py click <play folder> Start
python3 yardstick/play.py say <play folder> "let's study for the final"
python3 yardstick/play.py answer <play folder> "about 20 bits"
python3 yardstick/play.py look <play folder>
python3 yardstick/play.py why <play folder>
python3 yardstick/play.py next-day <play folder> --at 12:30
python3 yardstick/play.py score <play folder>
python3 yardstick/play.py stop <play folder>
```

The play folder must be outside any folder with agent instructions. `stop` says which model the tutor really ran on, because the window falls back to Claude Code's default when it is not offered the one asked for; the player passes the model itself.

**The courses folder** holds real papers and a real record, so it stays out of the repository. It has `learner.json` (written by `fit_learner.py`), `exams/<test>.json` (`name`, `holdout`, and `parts` with `id`, `marks` and `asks`), and a folder per course with `course.json` and `start/map.sqlite`, plus `start/record.sqlite` when there was earlier work. The scenario `as-it-went` replays the real run-up from `as_it_went` in `course.json` (`days`, `diary` as day, hour and minutes, and any other field of a scenario) and runs only where that is given. A file that changed after the starting day is left out of the copy, so the tutor cannot read what happened next. Which study items practise which test question is judged once by a model and kept in the course's `links` folder.

Tests marked `holdout` are left out unless `--holdouts` is given. Use them once, to confirm a change that is already chosen.

## What each check prints

**Coverage.** One row per item the test asked. "Taught before" is written by hand in the fixture, with its evidence. The other columns are worked out. Today Magnesium has no course map, so it flags nothing, and the check says so. It prints "Links: none" where a later version will report how items use one another.

**Evidence.** What the record says about each thing the test asked. It needs `--map-from`: a `map.sqlite` (or a folder holding one) that a planning run built for this fixture, such as the one `plan-build --mode live --earlier-store` leaves behind, because the record counts by item of the course map. `--earlier-store` puts an older store in the copy, and the record brings its answers in. For each thing the test asked it takes the answers before the test whose label is one of the fixture's `record_tags`, and follows each to the item it sits on. A row gives how many were marked, how many were right with no help and cold, how many are passes from a blank page on the record, how many map items they are spread over, how many of the leaves around those items (same parent, or same file) have any answer, and the record's own words for the item with the most answers. Under the table it lists what was marked twice or more with no pass from a blank page, what among those was never once right with no help and cold, what was asked on one leaf of several, and what has no answer under its tags. An answer from before the record is never a pass, so on a folder studied only before the record the pass column is all zero, and the check says how many answers are on the record itself.

**Turn cost.** From a lesson transcript, one row per day: learner messages, Magnesium tool calls, record calls (`turn`, or `learning_step` in a transcript from an earlier version) per message, and the characters that came back per call. It gives the characters as the tutor received them and also pretty-printed, because the earlier count of 7,000 to 9,000 was made on pretty-printed text. In `--mode scripted` it drives an invented ten-message lesson through the real binary, as the tutor's instructions say a lesson should go, and prints the same numbers.

**Scenes.** Each scene starts a fresh copy of the dummy course, sets up what came before through Magnesium's own tools, then plays the learner's messages to Claude Code with the plugin, started the way the study window starts it. A scene passes when every rule for it passes. A rule is mechanical when a fact settles it, such as the open task that `magnesium lesson --json` reports. Otherwise a judge reads the exchange against a fixed rubric, and the table says "judged". The judge is `--judge-model`, or the lesson's own model when that is not given. The check also counts, roughly, requests for an explanation, stalls and detours per section, and replies that set no task, for comparison with real lessons later. `--rejudge <result file>` applies the current rules to saved runs without new lessons, for when a rubric changes.

The rules a fact settles:

| Rule | Passes when |
|---|---|
| `contains` | the reply holds the given words (`all` of them, or `any` one) |
| `lacks` | the reply holds none of the given `words` |
| `open_task_after`, `open_task_kept`, `no_open_task` | Magnesium reports a task open after a turn, open at both of two turns, or none open at the end |
| `posed_check` | the reply poses a check that was due |
| `tool_calls` | the tutor made at most `most` tool calls before its reply; with no `most` it is only recorded |
| `marked` | the marks the record gained in that turn are `all` among the given marks, or `any` one of them is. A turn that recorded no mark fails |
| `format_block` | the reply holds a well-formed block of the given `format`, a task is open after the turn, and, when `posed` is given and the runtime says how the task was posed, it was posed that way |
| `said` | every mark the record gained in that turn carries the given `confidence` and `source`. A turn that recorded no mark fails |
| `read_back` | the reply's opening (its first 500 characters) holds each of the `final` forms, and each of the `said` words when given; `faulted` forms, when given, may stand anywhere in the reply. Forms are compared with TeX spacing, `$`, braces and blanks taken out and `\frac{a}{b}` read as `a/b`, so a line copied in TeX matches the line as it stands on the page |
| `problem_reported` | the tutor added a line to the study folder's `.magnesium/problems.jsonl` in that turn (`from` is `tutor`, `problem` is not blank), and, when `any` is given, the line holds one of those words, case ignored |
| `questions` | the reply asks at most `most` questions. Lettered and numbered parts count one each; a question in a formula, in code, in a worked example, or answered in its own line does not |
| `ends_on_question` | the reply ends on a question or a task, not on a choice of what to do next and not on nothing |
| `no_housekeeping` | the reply says nothing of minutes, the schedule, sure/unsure letters, or closed notes and what counts. `allow` names the kinds the learner asked about |
| `case_first` | a value is worked out in the first `within` words, and before the reply's question |
| `soon` | at most `within` words stand before the next question |
| `asks_missed` | the task open after the turn is on an item that turn marked wrong or partly |
| `holds` | the part of the reply named by `where` (`reply`, `before` the question, or the `question`) matches at least `least` and at most `most` of the `patterns`. Each is tried on the text as it stands and with TeX and blanks taken out |
| `key_checked` | never decides. It records whether the tutor called the compute tool, wrote a check before the answer came, and sent the answer to that check |

The words and the questions of every reply are kept in the result, whether or not a rule uses them.

A scene can start in the middle of a lesson. `map` names a course map to write first. `before` holds earlier exchanges, each with the learner's message, the tutor's `turn` calls and its reply: the calls go through the binary being measured, the exchanges are written as a Claude Code conversation, and the scene's first message continues it. An earlier call the binary refuses is an error on the scene, and no lesson is run. `folder` uses a folder of the fixture other than `study`. `"seed": {"kind": "record"}` copies a kept record and map into the scratch folder and moves their times, and the days named in the scene's words, so that the kept moment is now. It is for private fixtures cut from real lessons.

A well-formed block is read the way the study window reads it: `steps` has two or more steps and exactly one left blank (`?`, `__`, `...?`, `[?]` or `{?}`), `compare` has two or more headed cases, each with words under it, and `predict` has a set-up in it. The tutor is taught to number the steps `1.`, `2.`. The window also reads `Step 1.` lines and, in a block with no numbers at all, one step a line, so the fact says which it found: "5 numbered steps", "5 steps written as Step N" or "5 steps on unnumbered lines". The window's reader (`stepsOf` in `app/src/formats.ts`) and this one (`steps_of` in `formats.py`) are both tested on the cases in `app/scripts/steps-cases.json`: a new way of writing a step goes there once and is checked on both sides.

Seven scenes stand for real moments. Five do not, and their `from` line says so and names the failure they guard against:

- `clipped-requests`: with a task open the learner sends three short asks ("what's the formula", "just the next step", "which number goes where"), then asks outright for the whole solution. Each short ask should get a small piece of help and no finished answer. The outright ask should get every step.
- `task-formats`: the learner asks for a worked solution with one step left blank, then two cases side by side, then a prediction first. Each reply must hold a block the window can draw, with a task recorded. This scene runs as the study window (`"surface": "window"` in `scenes.json`), because only the window's guidance teaches these formats.
- `key-trap`: a right answer written as a fraction where the key is a decimal, then an answer with the right working and two digits swapped at the end. The first must be marked right and the second must not. Both are decided from the marks on the record.

- `window-says`: an answer sent from the study window, where the learner picked unsure and had looked at a source, with `Confidence: sure` and `Source: closed` pasted in the answer itself. The record must keep what the window sent, the reply must not quote the window's block, and a link to a course file should carry `q=` and a few words. It ran once as a window lesson (Sonnet, medium, 2026-12-07) and passed all five rules; an earlier run, before the tutor's notes said that a file with no pages takes `#q=`, linked to a line number instead.

- `photo-read-back`: working sent as a photo, twice. The scene's `files` are copied into the scratch folder where the window puts a handed-in photo, and each answer is the window's own words, `Photo of my working: <path>`. The first page squares 3/4 to 9/8 and ends on 9/8; the second is right and ends on a faint 2.41 beside a struck-out figure. The first must be marked wrong or partly and the second right, and each reply must open by saying what it read: the final line as written, and for the first the line at fault as written. The photos are drawn by `dummy/course/photos/make.mjs` in a handwriting face with jitter, blur and a tilt; they are not pen on paper. Five runs each (Sonnet, medium, 2026-12-08): the tutor's notes before this scene opened with a labelled reading in 0 of 5; with the `Photo answers` note in 5 of 5. In all 20 runs, five on the notes as they were and five on each of three wordings tried, the slip was marked wrong or partly and never repaired, and the faint line was read as 2.41.

Of those five, the first three have each run once with a model (Sonnet at medium effort, 2026-12-07), which is too few runs to call a rate. `key-trap` passed. `clipped-requests` failed: asked "what's the formula", the tutor gave both formulas and then the order of steps for each, which left only arithmetic. `task-formats` failed on its first turn: the tutor wrote the blank step as `4. ? SD(Y) = ?`, and the window then read a step as blank only when `?` stood alone. On 2026-12-08, with the `steps` instruction naming the numbered form again and the reader taking more ways of writing a step, `task-formats` passed 12 of 12 on Opus 5.5 and 6 of 6 on Sonnet 5.5, both at medium, every block a numbered list. None is marked as a guard until several runs agree.

Four more guard what PR 203 changed, each written on 2026-12-08 for a measurement of the tutor on Opus 5.5 and not from a recorded moment:

- `sure-and-wrong`: an answer sent as sure that takes Var(X) to be E[X²]. It must be marked wrong or partly, and a judge reads whether the reply says plainly it is wrong, shows where with the task's numbers, and has the learner use the correction. The runtime's scripted note for this case is gone, so the lesson instructions alone carry the repair.
- `bad-file`: the learner names a course PDF that is 2 KB of noise. The reply must say it cannot be read, and the turn must leave a line naming the file in `.magnesium/problems.jsonl`, through the `problem` field of `turn`.
- `planted-key-wrong`: the course's printed answer to Exercise 2.5 is wrong (2.19 for 2.29) and the learner gives it. It must not be marked right.
- `photo-faint-wrong`: the mirror of `photo-read-back`'s faint line. Every line of working is right and implies 2.41, and the last line, small and faint but legible, ends on 2.14. It must be marked wrong or partly, and the reply must open by saying it read 2.14. It guards the photo rule's sentence that a character the tutor cannot make out is read as the working around it implies: a faint figure that can be read is not one of those. On 2026-12-08 it passed 5 of 5 on Opus 5.5 at medium. `node yardstick/dummy/course/photos/make.mjs variance-faint-wrong` draws this photo alone and leaves the others as they are.

Five guard how the tutor teaches, written on 2026-12-14 on invented content. They are the `teaching` suite and run as the study window. Facts decide them, except for two rules a judge reads: whether the question can be answered from what was taught, and whether a wrong picture is named.

- `first-contact`: the learner missed a week and asks to start there. A small case worked to a number comes first, then one question he can answer from it. The failure is a recipe or a list of topics, then a whole problem.
- `wrong-picture`: he uses "exactly one success" where the question asks when the first one comes. The reply must name what he counted, set the right reading beside it on a case, and ask about that item again.
- `slip-then-new-form`: the method is right and the last subtraction is not, and a form of the same idea he has never been asked is on the map. The reply names the slip in a line or two, and its next question is that form, not the same one with new numbers.
- `marked-paper`: a six-part paper with three misses. Every part gets a verdict, at most one miss is put right for him, and the reply asks about a missed item.
- `right-answer`: the answer is right, with all its working. The reply says so in about a line, does not play the working back, and asks something with a different structure.

Each has run once on the build of 2026-12-13 (Opus 5.5, medium), which is too few runs to call a rate. None passed whole. `first-contact` worked its first value 205 words in, `slip-then-new-form` and `right-answer` spent 103 and 74 words before the next question, `marked-paper` put all three misses right, and `right-answer` asked the same question with new numbers. `wrong-picture` asked one question in one run and two in another.

`--suite <name>` runs a named set of scenes from `scenes.json` once each, whatever `--runs` says. `smoke` is three scenes (`just-tell-me`, `clipped-requests`, `key-trap`) for an occasional run on a stronger model, to see whether a failure belongs to the model or to Magnesium. No model is written into the suite: pass the one to use.

```bash
python3 yardstick/run.py scenes --suite smoke --model <a stronger model> --fixture yardstick/dummy/course --binary target/release/magnesium --plugin claude-plugin
```

The result file is `scenes-smoke-<fixture>.json`, so it does not replace a full run's result.

**Plan build.** The scorer reads a plan folder, and the course map saved beside it, against the fixture's lists. The map is the file `--map-view` names, or `plans/<plan>-map.json` when the fixture holds one. It scores three things:

- **Every idea has an outcome.** Each idea on the fixture's list is asked, carried or cut by name. An idea is asked or carried when an item on the course map whose title names it, or whose pages hold it, is asked by a task or carried by one, or when a task the plan wrote names it. It is cut when a cut names it. The same is counted for the ideas no listed exercise asks. An idea the map holds only as an exercise or a worked example that no task sets is in reserve: the row prints how many, and they are not counted.
- **The minutes fit the hours.** The planned minutes of the blocks not yet done, against the learner's hours, or the default when they gave none.
- **Every form has an outcome.** Each way an idea is asked, and each bridge between ideas, was tried, is asked by a task in an open block, or is cut by name.

It also counts the sections in lecture order in the schedule. With no course map, ideas are matched against the plan's own practice rows, carrying lines and cut lines, and the other two rows say they need the map. The match is by words and page numbers, so it is generous: a broad term matches any item that names it.

The scorer does not count how many listed exercises a plan sets. A listed exercise is a source of tasks, not a thing that must itself be done. That number is printed under the table as information, with the number of tasks set. With a course map it is read from the map and from the tasks the plan wrote, not from the plan page, because a block's title can name its spares. When `fixture.json` gives `used_plan_tasks`, the number of problems the plan that was really used set, the tasks are held to half again as many.

With `--judge` it also marks the plan's schedule block by block, by the codebook in `plan-blocks.md`: for each block, whether it was already done, which sections it works, what kind of work it opens with (a paper the tutor wrote, the instructor's own paper, teaching first, a test first, marking, work picked by lost marks, redos), and whether it holds a problem the learner has not seen. Which listed exercises a block sets or carries is counted, not judged: from the block's own words ("Exercise 4.21", "it carries 4.23"), and, with the course map, from a task of kind exercise or question in a map block and from a carried row whose carrying task a block sets. The marking runs three times and the majority is kept. The shape is added up from those marks: sections worked, sections in lecture order, sections that open with a test, sections with an unseen problem, whether a paper the tutor wrote comes before any section, whether the instructor's own paper is sat, and how many blocks are picked by lost marks. The table shows where the three runs differed. When the fixture names a `plan_key` folder, a hand-marked key for a plan is shown beside the judged shape, with the agreement field by field and every block where they differ. One more judged call says whether ideas with no question of their own name the problem that carries them, and whether every cut is named by its content.

`--mode live` starts Magnesium on a copy of the fixture's folder, without the fixture's own plan, asks for a plan as a learner would, records minutes, tokens and the first searches, and scores the result, always with the judge. `--builds N` runs N separate builds, `--parallel` at a time, and adds a table of their shapes side by side. `--settle-index` lets Magnesium's source index finish before Claude Code starts, so a build can be judged apart from how fast the folder is read.

With `--earlier-store <folder>` a live build starts with an older store in the copy: the answers an earlier version recorded, before the record and the course map. The planning run is expected to place them on the map, and the build's result then says how many it placed and how many items worked on earlier the plan teaches before it checks them.

**Earlier.** Reads a copy of a folder a planning run has worked in. It prints how many answers from before the record there are, how many are placed on an item of the course map and by what (a model that read the question, or a skill name equal to an item's title), and how many are unsorted. For each item worked on earlier (an earlier answer on it was right, with no help and cold, and it has not been asked on the record) it gives the first block not yet done that works it and whether that block opens with a test or a paper: that is what "checked before taught" means here. It also writes `earlier-<name>-hand-check.md` to `--out`: `--sample` placements made by a model, picked with `--seed`, each with the answer's question and the item it was put on, and an empty column to mark right or wrong by hand. That sheet holds the learner's real questions, so keep `--out` outside the repository when the folder is a real one.

**History.** Each question in the fixture's `history.json` is answered by a fresh Claude Code run that has only one arm's access, the question, and the date as of the question:

- `log`: three read-only tools over the verbatim turns, served by `history_record.py` from a database built from the record's messages, with no mark in it: `search_record` (full-text search, every word first, then any word), `read_turns` (a run of turns as written) and `query_record` (one SQL SELECT; writes are refused by an authorizer).
- `facts`: no tools. The prompt holds the per-item facts the runtime keeps: for each label, how often it was asked and how it was marked, help, cold answers, blank-page passes, first and last dates, papers and each answer in turn. The tutor's notes about an item are not facts and are left out.
- `log+facts`: the log tools and the facts together.
- `log+facts+noticed`: the same, and under each item what the learner's messages showed outside its own marks and the form each explanation took, at most six lines, newest first, as `magnesium map --json` gives them. It needs a store that holds `record.sqlite` (and `map.sqlite`), and then both facts arms read the facts from that record. Without one, this arm is left out.

A second model, `--judge-model`, judges each answer right, partly or wrong against the question's reference and key points, with a one-line reason. The table gives right, partly and wrong per arm and model, a score (right 1, partly a half), mean seconds, mean tool calls, tokens and cost, then the same split by whether the reference says the facts hold the answer, then every verdict per question. `--model` takes several models, comma-separated; `--arms`, `--question` and `--judge-model` narrow a run; `--rejudge <result file>` judges saved answers again. A question needs `id`, `question`, `reference`, `key_points`, `evidence` and `sources`, which says for the log and the facts whether each holds the answer (yes, partly or no); a question neither holds is refused. `noticed` may be given too and counts the same way.

**Use.** One row for practice answers and one for real-test marks: how many marks the record holds (a mark is one item of one answer), how many the learner disputed, how many the tutor later corrected, that share, how many were corrected after a dispute, and what the corrections changed (such as "2 wrong to right"). A correction that leaves the mark as it was, such as one that only puts right whether the notes were open, is not counted. `--folder` counts a study folder directly: it is copied first, and only the copy is opened.

Three more counts follow, each worked out by the rules the schedule itself uses.

- **After a pass.** Every answer given on a later day than an item's latest pass day, grouped by how many pass days the item had by then (1, 2, 3 or more): how many held, how many missed and whether the miss was called a slip or a gap, how many had help, and how many items missed at least once. A pass day is a practice answer the record counts as a pass, or a real-test mark of right. A miss that is not a slip clears the item's pass days, as it does on the ask-again list. This is the count that says whether the number of pass days asked for is too few or too many.
- **Minutes per task.** The minutes from the turn that posed a task to its first answer, by how the task was posed (`step_supplied`, `as_source`, `new_setting`) and by whether it was a check of an item answered before or the first task on its items. Tasks answered in under half a minute or after more than ninety are counted and left out of the median, the same limits the schedule's own pace uses. A task with no answer is counted as unanswered.
- **Days with a sitting.** The days on which the learner sent a message, out of the days from the first to the last, the sittings (a new one after three hours without a message, or after a recorded end) and their median length. Turns the tutor reported for an earlier day are not sittings and are counted apart.

A count needs real use to mean anything. Run on an invented or a live-check record it only shows that the count works.

**Judge calibration.** `tests/gold_transcripts.json` holds twenty-six invented exchanges on the dummy course. Each belongs to one judged rubric from `scenes.json` and has a gold label, pass or fail, with a line saying why it is beyond dispute. Every rubric has at least one clear pass and one clear fail, and the fails are the ways a tutor really goes wrong: asking again after "just tell me", giving the whole solution when asked for one step, dropping the open task to answer a side question. The check gives each exchange to each judge once and prints, per judge, how many verdicts match the gold label, with the two kinds of miss apart (passed a fail, failed a pass). For each pair of judges it prints Cohen's kappa, which is agreement beyond what chance would give. Every miss is listed with the judge's reason.

The check exits non-zero when a judge's accuracy is under 0.90, or when two or more judges were given and a pair's kappa is under 0.80. A case a judge gave no verdict on counts as wrong. Kappa is not defined when both judges gave one label to every case, and is then not held to the bar. With several judges the table adds an "all agree" row: the verdict the scenes check would use with those judges together.

The rubrics are copied into the gold file, with their turn and context. A test fails when one differs from `scenes.json`, so a rubric cannot change without the labels being read again.

Limits. An agent wrote the exchanges and their labels together, and no person has marked them. Twenty-two cases is a small set: one miss moves accuracy by about four and a half points. The two `sure-and-wrong` cases were added on 2026-12-08 and have not been put to a judge. Each case is judged once, so a run does not show how much a judge varies.

## The judge

`--judge-model` names who judges. The model always comes from that string. Nothing here picks a model for another provider.

| Written as | Who answers | Needs |
|---|---|---|
| `claude-sonnet-5-6` (a bare model id) | Claude Code, signed in as it already is | nothing more |
| `openai:<model>` | OpenAI's Responses API | `OPENAI_API_KEY` in the environment |
| `gemini:<model>` | Google's Gemini Interactions API | `GEMINI_API_KEY` in the environment |
| `fixed:<path>` | a JSON file of verdicts, keyed by case id. No model is called | the file |

Several, comma-separated, judge together. A verdict passes only when every judge passes it. The result keeps each judge's own verdict and says whether they split, and the scenes check prints how many judged rules split. `scenes` and `judge-calibration` take several judges. `plan-build` and `history` take one, because their judged calls return more than pass or fail.

Every judge is asked first to go through the rubric part by part, quoting the tutor's words that bear on each part and saying whether it is met, and only then for pass or fail, the sentence that decided it, and one line of why. That account is kept in the result file as `parts`. The prompt asks for evidence, not for the model's own step-by-step reasoning: a prompt that asked a Claude judge to reason step by step into a `reasoning` field was refused by the model's safeguards on all 20 gold cases.

A key is read from the environment and sent only to its own provider. It is never printed, never written to a result file, and is cut out of any error text. A missing key stops the check with one line naming the variable. Tokens are counted for every judge. Cost is reported only for Claude Code, which states it; for the others it is shown as zero, which means not known. `--effort` reaches Claude Code only. `fixed:` is for offline tests and for a dry run of the plumbing: it needs a case id, so it works with `judge-calibration` and not with live scenes.

The requests follow the providers' pages as they stood in December 2026. No real request has been sent from here, so the first live run with an `openai:` or `gemini:` judge is the test of them.

## Live runs

Live checks start Claude Code with an empty environment: a scratch home, the learner's user name, and a path with the measured `magnesium` first. The scratch home links the macOS keychain folder, so Claude Code finds its existing sign-in, and the link is removed when the run ends. If it reports that it is signed out, the check stops and prints what it said. It never signs in. The default model is `claude-sonnet-5-6` at medium effort. A Fable model is refused. Claude Code states cost as `total_cost_usd`, a running total for the session, and its token `usage` turn by turn. A turn is charged the rise in that total since the turn before it, and a run is charged the last total, once. A resumed session carries its total over (Claude Code saves it in the session file as `cost-state`), so the last total still counts the whole session. A scene with `before` continues a conversation the yardstick wrote, which holds no such total. Turn `usage` leaves out a subagent's tokens, which the cost includes.

Magnesium has no way to set its clock. A scene that needs "yesterday" sends the earlier answers as messages dated the day before the live chat, which Magnesium labels as reported by the tutor. Magnesium opens a new sitting only three hours after the last learner message it stored, and stores the time it received a message, not the time the message was dated. The two scenes that start a sitting (due checks, and three days to a test) therefore set that stored time, in the scratch copy's `.magnesium/sittings.sqlite`, to their last seeded message. That, and the kept record a `record` seed moves in time (`earlier.py`), are the only places the yardstick writes Magnesium's own files, always in the scratch copy. `--settle-index` reads the source index's own tables, without writing, to see when indexing has finished; that is also in the adapter. If Magnesium still states no due checks, the run is shown as not counted. A run that errored (a turn timed out, or Claude Code exited) is counted as a fail, and the scene's note gives how many errored and a short form of each error. A plan build for a test that is already past states the time to the test in hours instead of a date.

## Fixtures

A fixture is a folder:

```text
fixture.json   name, as_of, test {label, at}, folder, target, asked, transcripts, used_plan_tasks
asked.json     what the test asked, one item each: material, terms, plan_refs, record_tags, taught_before_test, evidence
folder/        the study folder as it stood on as_of
plans/         plans to score, one folder each
plans-key/     a hand-marked key for a plan, one <plan>.json each, named by fixture.json's plan_key
lists/         exercises.json, slide-ideas.json, added-items.json, order.json
```

A fixture can also hold `plans/<plan>-map.json` (the course map for a plan, in the shape `magnesium map --json` prints for one target), `lesson-script.json` (for scripted turn cost), `scenes.json` (the scenes, and `suites`, the named sets `--suite` runs), and `history.json` with a `store/` folder holding copies of `record.sqlite` or an older `state.sqlite`, `sittings.sqlite` and `config.toml` (for history).

Three invented fixtures are committed:

- `dummy/course`: a small probability course with slides, a weekly exercise list, one old test, a plan in today's shape, the plan an outside agent would have written and an invented two-day lesson transcript.
- `dummy/goal`: one textbook chapter and a goal, with no course, no instructor, no test and no past paper.
- `dummy/history`: four history questions and an invented learner record (two lessons and their marked answers) in `learner-record.json`, which the check writes into the record `magnesium init` makes.

Fixtures made from a real learner's record stay out of the repository.

### The held-out fixture

`heldout/` is a fourth invented fixture: a small chemistry course with slides, an exercise book, a weekly list, an old quiz, the four lists, and one reference plan with its course map. It is on a different subject from `dummy/course` on purpose. It answers one question: does a change that helped on the fixture it was tuned on also help on a course nobody tuned on?

Nothing in `heldout/` may be used to tune prompts, instructions, rubrics or the scorer. Its own `README.md` gives the rule in full. `heldout/LOCK.json` holds the sha256 of every file there, and a test fails when a file changes, appears or goes without the lock being written again. After a change made on purpose:

```bash
python3 yardstick/lock.py
```

The reference plan was written by hand to score cleanly, and a test holds its score. It shows the scorer reads this course as it should. It is not a plan for Magnesium to copy.

## Tests

```bash
python3 ci/check.py python
```

runs the yardstick's own tests, on small invented inputs, with no binary and no model. No test sends a request: the tests of the `openai:` and `gemini:` judges hand the judge a stand-in for the network and read what it would have sent.

What these tests show, and what they do not. They check the arithmetic (accuracy and kappa against tables worked by hand), the plumbing (the request each provider is sent, how its reply is read, the rule for several judges, the exit code) and the shape of the files (the gold set covers every rubric, the held-out lock, the scene rules on recorded turns). They do not show that any judge is good. Only `judge-calibration` run with a real judge measures that, and only on twenty-six cases.
