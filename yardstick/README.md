# Yardstick

The yardstick measures Magnesium with six checks, and counts from real use. It runs on the code as it is today, so every later change can be judged by the same numbers.

It reaches Magnesium only the way a learner's tools do: the `magnesium` command line, the hooks and tools Claude Code calls, and Claude Code itself with the plugin. All of that sits in one file, `adapter.py`. A later version of Magnesium that records a lesson turn in one call can get a second adapter there, and the checks stay the same.

## Run it

```bash
python3 yardstick/run.py <check> --fixture <fixture folder> --binary <path to magnesium> [--plugin <plugin folder>] [--out <results folder>]
```

Each check prints a short table and writes a JSON file to `--out`. Scratch study folders go in a `runs` folder beside it, or in `--work`. Nothing runs in the fixture folder itself: every check works on a copy.

| Check | What it asks | Needs a model |
|---|---|---|
| `coverage` | For each thing the test asked: is it in the materials, did the plan list it, was it taught, and did Magnesium say it was never taught? | no |
| `evidence` | Before the test, what does the record say about each thing the test asked? | no |
| `turn-cost` | How many tool calls per learner message, and how much text comes back per call? | no |
| `scenes` | Seven short lessons from real sessions, three runs each. Does the tutor do the right thing? | yes |
| `plan-build` | Count what a study plan holds against the course's own lists, or have Magnesium build one and count that. | for judged counts and the live build |
| `history` | Questions about the learner's own history, each answered four ways: from the written memories, from the verbatim log, from the per-item facts, and from the log and facts together. | yes |
| `use` | Counts from real use, read from a copy of a record: the share of marks corrected, what happened to items after they passed, minutes per task by kind, and the days with a sitting. | no |
| `earlier` | In a copy of a folder studied before the record: how many earlier answers a planning run placed on the course map, whether the plan checks each item worked on earlier before it teaches it, and a sheet of placements to check by hand. | no |

Examples, from the repository root:

```bash
python3 yardstick/run.py coverage --fixture yardstick/dummy/course --binary target/release/magnesium
python3 yardstick/run.py turn-cost --transcript ~/.claude/projects/<folder>/<lesson>.jsonl --binary target/release/magnesium
python3 yardstick/run.py turn-cost --host window --fixture <fixture> --binary target/release/magnesium
python3 yardstick/run.py turn-cost --mode scripted --fixture yardstick/dummy/course --binary target/release/magnesium
python3 yardstick/run.py scenes --fixture yardstick/dummy/course --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py plan-build --fixture yardstick/dummy/course --binary target/release/magnesium --judge
python3 yardstick/run.py plan-build --mode live --fixture yardstick/dummy/goal --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py history --fixture yardstick/dummy/history --binary target/release/magnesium --model claude-sonnet-5-5,claude-opus-5-5
python3 yardstick/run.py use --folder <a copy of a study folder> --binary target/release/magnesium
python3 yardstick/run.py evidence --adapter turn --fixture <fixture> --earlier-store <fixture>/store --map-from <a map.sqlite a planning run built for it> --binary target/release/magnesium
python3 yardstick/run.py plan-build --mode live --planning own-run --adapter turn --fixture <fixture> --earlier-store <fixture>/store --binary target/release/magnesium --plugin claude-plugin
python3 yardstick/run.py earlier --folder <the folder that build worked in> --binary target/release/magnesium
```

## What each check prints

**Coverage.** One row per item the test asked. "Taught before" is written by hand in the fixture, with its evidence. The other columns are worked out. Today Magnesium has no course map, so it flags nothing, and the check says so. It prints "Links: none" where a later version will report how items use one another.

**Evidence.** One row per item: how many answers were marked before the test, how many were right with no help and cold (today's nearest thing to answering from a blank page), how many had help, the last date, and Magnesium's own words for the item from `magnesium progress --json`. The check says which answer fields it read.

With `--adapter turn` the same question is put to the record. It needs `--map-from`: a `map.sqlite` (or a folder holding one) that a planning run built for this fixture, such as the one `plan-build --mode live --earlier-store` leaves behind, because the record counts by item of the course map. `--earlier-store` puts the fixture's older answers in the copy. For each thing the test asked it takes the answers before the test whose label is one of the fixture's `record_tags`, the same answers the older count uses, and follows each to the item it sits on. A row gives how many were marked, how many were right with no help and cold, how many are passes from a blank page on the record, how many map items they are spread over, how many of the leaves around those items (same parent, or same file) have any answer, and the record's own words for the item with the most answers. Under the table it lists what was marked twice or more with no pass from a blank page, what among those was never once right with no help and cold, what was asked on one leaf of several, and what has no answer under its tags. An answer from before the record is never a pass, so on a folder studied only before the record the pass column is all zero, and the check says how many answers are on the record itself.

**Turn cost.** From a lesson transcript, one row per day: learner messages, Magnesium tool calls, record calls (`learning_step`) per message, and the characters that came back per call. It gives the characters as the tutor received them and also pretty-printed, because the earlier count of 7,000 to 9,000 was made on pretty-printed text. In `--mode scripted` it drives an invented ten-message lesson through the real binary, as the tutor's instructions say a lesson should go, and prints the same numbers.

**Scenes.** Each scene starts a fresh copy of the dummy course, sets up what came before through Magnesium's own tools, then plays the learner's messages to Claude Code with the plugin, started the way the study window starts it. A scene passes when every rule for it passes. A rule is mechanical when a fact settles it, such as the open task that `magnesium lesson --json` reports. Otherwise a second call to the same model judges it with a fixed rubric, and the table says "judged". The check also counts, roughly, requests for an explanation, stalls and detours per section, and replies that set no task, for comparison with real lessons later. `--rejudge <result file>` applies the current rules to saved runs without new lessons, for when a rubric changes.

**Plan build.** The scorer reads a plan folder, and the course map saved beside it, against the fixture's lists. It scores three things:

- **Every idea has an outcome.** Each idea on the fixture's list is asked, carried or cut by name. An idea is asked or carried when an item on the course map whose title names it, or whose pages hold it, is asked by a task or carried by one, or when a task the plan wrote names it. It is cut when a cut names it. The same is counted for the ideas no listed exercise asks. An idea the map holds only as an exercise or a worked example that no task sets is in reserve: the row prints how many, and they are not counted.
- **The minutes fit the hours.** The planned minutes of the blocks not yet done, against the learner's hours, or the default when they gave none.
- **Each block opens from the top.** Its first task uses at least as many items in scope as any other task in the block. A block that opens with a paper is left out.

It also counts the sections in lecture order in the schedule. With no course map, ideas are matched against the plan's own practice rows, carrying lines and cut lines, and the other two rows say they need the map. The match is by words and page numbers, so it is generous: a broad term matches any item that names it.

The scorer does not count how many listed exercises a plan sets. A listed exercise is a source of tasks, not a thing that must itself be done. That number is printed under the table as information, with the number of tasks set. With a course map it is read from the map and from the tasks the plan wrote, not from the plan page, because a block's title can name its spares. When `fixture.json` gives `used_plan_tasks`, the number of problems the plan that was really used set, the tasks are held to half again as many.

With `--judge` it also marks the plan's schedule block by block, by the codebook in `plan-blocks.md`: for each block, whether it was already done, which sections it works, what kind of work it opens with (a paper the tutor wrote, the instructor's own paper, teaching first, a test first, marking, work picked by lost marks, redos), and whether it holds a problem the learner has not seen. Which listed exercises a block sets or carries is counted, not judged: from the block's own words ("Exercise 4.21", "it carries 4.23"), and, with the course map, from a task of kind exercise or question in a map block and from a carried row whose carrying task a block sets. The marking runs three times and the majority is kept. The shape is added up from those marks: sections worked, sections in lecture order, sections that open with a test, sections with an unseen problem, whether a paper the tutor wrote comes before any section, whether the instructor's own paper is sat, and how many blocks are picked by lost marks. The table shows where the three runs differed. When the fixture names a `plan_key` folder, a hand-marked key for a plan is shown beside the judged shape, with the agreement field by field and every block where they differ. One more judged call says whether ideas with no question of their own name the problem that carries them, and whether every cut is named by its content.

`--mode live` starts Magnesium on a copy of the fixture's folder, without the fixture's own plan, asks for a plan as a learner would, records minutes, tokens and the first searches, and scores the result, always with the judge. `--builds N` runs N separate builds, `--parallel` at a time, and adds a table of their shapes side by side. `--settle-index` lets Magnesium's source index finish before Claude Code starts, so a build can be judged apart from how fast the folder is read. `--planning own-run` is the later design, where planning runs outside the lesson. It is not built yet, and the check says so.

With `--earlier-store <folder>` a live build starts with an older store in the copy: the answers an earlier version recorded, before the record and the course map. The planning run is expected to place them on the map, and the build's result then says how many it placed and how many items worked on earlier the plan teaches before it checks them.

**Earlier.** Reads a copy of a folder a planning run has worked in. It prints how many answers from before the record there are, how many are placed on an item of the course map and by what (a model that read the question, or a skill name equal to an item's title), and how many are unsorted. For each item worked on earlier (an earlier answer on it was right, with no help and cold, and it has not been asked on the record) it gives the first block not yet done that works it and whether that block opens with a test or a paper: that is what "checked before taught" means here. It also writes `earlier-<name>-hand-check.md` to `--out`: `--sample` placements made by a model, picked with `--seed`, each with the answer's question and the item it was put on, and an empty column to mark right or wrong by hand. That sheet holds the learner's real questions, so keep `--out` outside the repository when the folder is a real one.

**History.** Each question in the fixture's `history.json` is answered by a fresh Claude Code run that has only one arm's access, the question, and the date as of the question:

- `memories`: Magnesium's `memory` tool (search, browse, read), served by the measured binary on a copy of the record, with every other Magnesium tool and every built-in tool turned off.
- `log`: three read-only tools over the verbatim turns, served by `history_record.py` from a database built from the record's `learning_events` with no memory tables in it: `search_record` (full-text search, every word first, then any word), `read_turns` (a run of turns as written) and `query_record` (one SQL SELECT; writes are refused by an authorizer).
- `facts`: no tools. The prompt holds the per-item facts the runtime keeps: for each label, how often it was asked and how it was marked, help, cold answers, blank-page passes, first and last dates, papers, each answer in turn, and the passes `magnesium progress --json` counts. The tutor's notes about an item are not facts and are left out.
- `log+facts`: the log tools and the facts together.

A second model judges each answer right, partly or wrong against the question's reference and key points, with a one-line reason. The table gives right, partly and wrong per arm and model, a score (right 1, partly a half), mean seconds, mean tool calls, tokens and cost, then the same split by whether the reference says the memories hold the answer, then every verdict per question. `--model` takes several models, comma-separated; `--arms`, `--question` and `--judge-model` narrow a run; `--rejudge <result file>` judges saved answers again. A question needs `id`, `question`, `reference`, `key_points`, `evidence` and `sources`, which says for memories, log and facts whether each holds the answer (yes, partly or no); a question only one of them holds is refused.

**Use.** One row for practice answers and one for real-test marks: how many marks the record holds (a mark is one item of one answer), how many the learner disputed, how many the tutor later corrected, that share, how many were corrected after a dispute, and what the corrections changed (such as "2 wrong to right"). Nobody marks an answer a second time, so this share is the measure of whether a second marking is worth building. `--folder` counts a study folder directly: it is copied first, and only the copy is opened.

Three more counts follow, each worked out by the rules the schedule itself uses.

- **After a pass.** Every answer given on a later day than an item's latest pass day, grouped by how many pass days the item had by then (1, 2, 3 or more): how many held, how many missed and whether the miss was called a slip or a gap, how many had help, and how many items missed at least once. A pass day is a practice answer the record counts as a pass, or a real-test mark of right. A miss that is not a slip clears the item's pass days, as it does on the ask-again list. This is the count that says whether the number of pass days asked for is too few or too many.
- **Minutes per task.** The minutes from the turn that posed a task to its first answer, by how the task was posed (`step_supplied`, `as_source`, `new_setting`) and by whether it was a check of an item answered before or the first task on its items. Tasks answered in under half a minute or after more than ninety are counted and left out of the median, the same limits the schedule's own pace uses. A task with no answer is counted as unanswered.
- **Days with a sitting.** The days on which the learner sent a message, out of the days from the first to the last, the sittings (a new one after three hours without a message, or after a recorded end) and their median length. Turns the tutor reported for an earlier day are not sittings and are counted apart.

A count needs real use to mean anything. Run on an invented or a live-check record it only shows that the count works.

## Live runs

Live checks start Claude Code with an empty environment: a scratch home, the learner's user name, and a path with the measured `magnesium` first. The scratch home links the macOS keychain folder, so Claude Code finds its existing sign-in, and the link is removed when the run ends. If it reports that it is signed out, the check stops and prints what it said. It never signs in. The default model is `claude-sonnet-5-5` at medium effort. A Fable model is refused.

Magnesium has no way to set its clock. A scene that needs "yesterday" sends the earlier answers as messages dated the day before the live chat, which Magnesium labels as reported by the tutor. Magnesium opens a new sitting only three hours after the last learner message it stored, and stores the time it received a message, not the time the message was dated. The two scenes that start a sitting (due checks, and three days to a test) therefore set that stored time, in the scratch copy's `.magnesium/sittings.sqlite`, to their last seeded message. This is the one place the yardstick writes Magnesium's own files, and it lives in the adapter for today's Magnesium. `--settle-index` reads the source index's own tables, without writing, to see when indexing has finished; that is also in the adapter. If Magnesium still states no due checks, the run is shown as not counted. A plan build for a test that is already past states the time to the test in hours instead of a date.

## Fixtures

A fixture is a folder:

```text
fixture.json   name, as_of, test {label, at}, folder, target, attempts, asked, transcripts, used_plan_tasks
asked.json     what the test asked, one item each: material, terms, plan_refs, record_tags, taught_before_test, evidence
attempts.json  the output of `magnesium attempts --json` on a copy of the record
folder/        the study folder as it stood on as_of
plans/         plans to score, one folder each
plans-key/     a hand-marked key for a plan, one <plan>.json each, named by fixture.json's plan_key
lists/         exercises.json, slide-ideas.json, added-items.json, order.json
```

A fixture can also hold `record.json` (a scripted record that `evidence` replays to get Magnesium's labels), `lesson-script.json` (for scripted turn cost), `scenes.json`, and `history.json` with a `store/` folder holding copies of `state.sqlite`, `sittings.sqlite` and `config.toml` (for history).

Three invented fixtures are committed:

- `dummy/course`: a small probability course with slides, a weekly exercise list, one old test, a plan in today's shape, the plan an outside agent would have written, a scripted record and an invented two-day lesson transcript.
- `dummy/goal`: one textbook chapter and a goal, with no course, no instructor, no test and no past paper.
- `dummy/history`: four history questions and an invented learner record (two lessons, attempts, three memories) in `learner-record.json`, which the check turns into a store with `magnesium init`, the rows, and `magnesium memory reindex`.

Fixtures made from a real learner's record stay out of the repository.

## Tests

```bash
python3 ci/check.py python
```

runs the yardstick's own tests, on small invented inputs, with no binary and no model.
