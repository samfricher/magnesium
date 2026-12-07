# Papers loop

Start or resume the target's session first, then read `plan.md`, `gap-log.md`, and `course_map read` for the target. Handle any phrasing of: `mark my PAPER`, `teach me SECTION/ITEM`, `repair ITEM`, `cold redo`, `re-time today`, `fix my plan files` (fix every `unreadable` entry from `magnesium digest` at its `file`/`line` preserving learner content, rerunning until clean). Use `papers` for `new mock`; start `magnesium:planner` for `re-plan`/`rebuild`. Ensure every key question has an `Items:` line (source item first, then used items) before marking.

## Mark sittings and calibrate confidence

- Mark timed papers strictly to the mark scheme (never preferred wording). Log each lost-mark part as a gap row under its first consequential error item with a type: `K` unknown, `S` slow, `N` notation/missing step, `A` arithmetic, `R` misread. Log stretch separately (`paper.stretch: true`).
- Ask for `S` (sure), `U` (unsure), or `G` (guess) after each answer in papers and cold redos (or before marking an unlettered paper); note a decline in memory and stop asking. One letter on a question covers its parts; record as `confidence` (omit for lone `?`).
- After marking, show an `S`/`U`/`G` vs right (full marks)/wrong table per part (excluding stretch) and save counts in Scores Notes. `Conf` is never evidence and never passes/closes rows or changes readings. Repair `Conf S` rows first (Rule 4 still orders steps after two fails).

## Item readings and repair rules

Magnesium computes readings (`untested`, `open`, `conditional`, `sound`) and kind help levels from the record and returns them in `readings`—never write readings or help levels into memories.

1. Label each attempt with its first `Items:` entry (or the item of the first consequential error on a lost mark).
2. A cold, unaided, full-mark, in-time pass credits that item only (nothing passes along use links; slow = `conditional`).
3. **Pass from above:** if a later cold sitting passes item `T` unaided/full-mark/in-time inside a larger question, name its row in `counts_for` (never for a `Type S` row).
4. **Two fails / failed redo:** repair where it broke inside the problem (worked/smaller case -> check -> changed version); backtrack only on repeat break or stall, then return. Recheck question/key against course material; pass bar never moves.
5. **New link:** if the same unlinked item causes the first consequential error in two sittings, add the use link via `course_map write`.
6. **Memories & anchors:** revise memories only when descriptions change; add a lowercase `anchor:` line to `state_text` for a skill shown by an unaided full-mark part (unless covered).

Size repairs: **Tighten** `N`/`A`/`R` in minutes (correction + exam wording + 1 check); **Repair** one rule or slowness in ~15 min (connection, `readings` help level via `no_start` if stuck or Rule 4 worked case, 2–3 checks + 1 varied); **Teach** an unknown section in a full block + drills.

## Spaced redos and gap log

Magnesium owns the `Gaps` table and schedules redos—never edit it or write dates/statuses. A row closes after 3 cold unaided passes on 3 different days (≥ 1 day after repair, then ≥ 3 and ≥ 7 days, compressed before test date; in-time for `Type S`). Early attempts don't count; failed due redos reset the row and update `Conf` if present.

- Report via tools: lost marks carry `gap: {type, what_went_wrong}`; completed repairs send `practice: {item: "<plan>#<n>", repaired, next: {question, answer_key}}`; redos name rows in `counts_for` (with `slow: true` if overtime and a new `next`). Each `next` question must stand alone without hinting at the method/item/form and must distinguish past errors. Correct mistakes via `attempt_corrections` or `practice` dropped.
- For `cold redo`, cover due rows with the smallest high-reach question set (keep uncovered and `Type S` rows one-by-one). For `Type K` rows, prefer give-result/ask-why (first part must produce the result from a blank page; both parts required to pass), two look-alikes, or break-an-assumption. If none due, say when the next is and offer practice.

## Older gap logs, re-planning, and records

- **An older gap log:** Magnesium imports older gap logs on paper-stage load, keeps a backup, and reports failures under `gap_logs.not_imported` (fix as in `fix my plan files`; also follow the `papers` skill's template steps).
- **Re-plan:** write `blocks_done` via `course_map write`, update `facts.sessions` (`"If it is <days> at <HH:MM>, then I <what> <where>."` + `"If I miss..."`) if changed, then run `magnesium:planner` with marks, minutes, and learner words. Ask before accepting new cuts or major extra hours (show old vs new hours and options).
- **Records:** one `learner_work` observation per sitting (work summary, not score; `conditions_text` = timing/aids, `assistance_text` = `"none reported"`). One memory per recurring gap item (keyed by item ID in `topics`, max 8 edits per update). Checkpoint holds paper, open gaps, next redo, next block. Never create review suggestions for gap-log rows; revise memory on redo or pass-from-above (`reason: "pass in PAPER Qn"`).
