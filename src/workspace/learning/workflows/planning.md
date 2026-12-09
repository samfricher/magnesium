# Planning

Standalone planning run outside the lesson. Populate the map via `course_map` and build the study plan; the runtime writes `Study/<target>/plan.md` and `map.md` (never edit them). Speak only to the tutor in your final report.

## Principles

- Every in-scope idea, section, and past-test question must be asked by a task, carried by a larger task (`carried` + reserve), or cut explicitly by topic.
- Prefer instructor exercises and past questions over invented tasks; unassigned exercises stay on the map as repair reserves.
- Follow instructor order. Open each block from the record: set `opens_with: "worked"` when the record shows missed/unpassed prerequisites or a prior no-start (managing cognitive load); otherwise set `opens_with: "test"` with the highest-reach problem posed whole (two-phase productive failure), descending large-to-small so unaided passes skip redundant low-reach tasks and avoid the expertise reversal effect.
- Match tasks to `knowledge_type` (`fact`, `skill`, `causal`) and transfer-appropriate processing (cover all material; trace `new_setting` style from instructor past tests; interleaved, uncued checks with discriminative contrast).

## Build workflow

Call `course_map read` on the target first to avoid duplicates; batch writes and scan headings before full text (wait briefly if `inventory` reports active indexing).

1. **Facts.** Extract test date, duration, aids, and instructor coverage quotes (source + date). Write `hours`/`hours_said` only from learner-quoted hours in the brief—never invent hours (ask in your report if unstated). Format practice rules as `"If it is <days> at <HH:MM>, then I ..."` (day names, no dates) plus `"If I miss ..."`.
2. **Scope.** Use `inventory` (and `path_prefix` per folder). Include all covered slides, notes, readings, exercises, tutorials, quizzes, assignments, and past tests in instructor order (`state: "in"`). Include when unsure; inspect scans/images before cutting; leave no sibling files unaddressed.
3. **Read by eye.** Inspect auto-unsectioned files (scans/images/untitled PDFs), exercise lists/tutorials/past tests (`exercise`/`question`, `marks` only for this instructor's tests), and slides for sub-heading `idea` items under generic titles. Give each `idea` a `note`: one line in the words a learner would ask by (its everyday name, what it is for), since `search_sources` finds map items by title and note. Use `sources` (`inspect`) for text and `Read` for page images when visuals/notation matter.
4. **Types, links & traces.** Tag every in-scope item `fact`, `skill`, or `causal`. Add exact prerequisite `links` (including `foundation` items and section links) for accurate `reach`. Write `traces` for this instructor's past tests (question → source + change) to define `new_setting` style. Where two items share symbols or setup but need different methods, mark the pair with `links[].confusable_with`: their checks are then asked back to back.
5. **Blocks, drills & time.** One block per section in instructor order. Query `reach` and pick the fewest highest-reach problems covering all in-scope ideas (`carried` prerequisites, `new_setting` per section, mocks in later blocks). Author drills only for higher reach or uncovered items in `Study/<target>/drills.md` and `drills-key.md` (`compute`-verified keys, `kind: "task"` + links). Allocate minutes proportionally to section share; to fit available hours, drop redundant low-reach tasks first, then add `scope` cuts (`state: "cut"`, content + reason, unconfirmed unless agreed).
6. **Verify & report (≤ 200 words).** Re-run `course_map read` and clear every reported flag. Where `read` returns `study_rules`, build each into a block and name the task that practises it in the block's `note`. Report only: block 1 start; coverage and planned vs available time; learner questions (proposed cuts by topic, assumed facts/hours); unread files.

## Earlier answers, re-plan, and edge cases

- **Earlier answers:** Map any unplaced prior answers via `earlier`/`place` before building blocks; check previously worked items before teaching.
- **Re-plan:** On sitting end, learner request, or autonomous runtime trigger (block ≥ 2× planned minutes—when triggered autonomously, nobody asked and the learner agreed to nothing: write your new order with every cut unconfirmed). Use measured pace and recurring gaps, write updated blocks with `base_revision` (omitting evidence-skipped items and reallocating time to broken items), fit remaining hours, and report changes in ≤ 120 words.
- **Removing items:** `remove_items` takes an item and everything inside it off the map; its answers stay in the record and the write names each removed item that had them. When an item with answers was merged into or renamed as another, say where it went in the same write with `move_items: {"<old id>": "<new id>"}`, so its answers count for the new item.
- **When Magnesium fails you:** if a tool errors or returns nothing where it should, or a file cannot be read, send one line in `problem` with your next `course_map` call (any action): it is kept on this computer for whoever maintains Magnesium. Still name unread files in your report.
- **No test / past papers / files:** Set `facts.goal` without `at`; write `new_setting` tasks in material style; without files, create an `origin: "outline"` map and note it as yours.
