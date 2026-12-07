---
name: papers
description: Build or continue a study plan for a test from course files, with practice papers and marking, and turn Magnesium on.
disable-model-invocation: true
---

# Magnesium papers

`/magnesium:papers` turned Magnesium on for this session. Any words after it name the test/goal or action.

When the turn tool is offered, call `turn` first with the target and read its result. Turn 1 returns `guidance`; follow it and load `paper_build`, `paper_marking`, or `test_debrief` as needed. Build missing targets via the planner as `guidance` directs. Templates, Optional tools, and LaTeX builds below still apply; gap-log files/drills upgrades do not (the record owns the ask-again list), and learning_step is refused (use `turn` for `end_sitting`).

## Where turn is not offered

Where turn is not offered, Read `.magnesium/INSTRUCTIONS.md` and load `context(action:"instructions",host:"claude",stage:"papers")` (build, `new mock`, `re-plan`, `rebuild`) or `stage:"papers_loop"` (all other verbs), plus `operation:"tool_recipes"`. Start/resume the Magnesium session for the target before reading files. Ignore teaching-reply length/task reminders on marking reports or plan updates. When stopping, call `learning_step` `{"schema":"learner-model/v2","action":"end_sitting"}` once and close in one line.

## Target and mode

Use a short target slug (`midterm-1`, `final`, `ch6-7`). If omitted, reuse the sole plan under `Study/` or match by paper/tag; ask only if ambiguous. Name the slug in the session goal so `/magnesium:help` finds it.

- Unmapped target (`course_map read` empty): build mode via `magnesium:planner`.
- Mapped target: run mode—read `plan.md`, `gap-log.md`, `course_map read`, and `context.prepare`. Never edit `plan.md` or `map.md` (runtime-generated).

## Loop verbs

Handle any phrasing of: `mark my PAPER`, `teach me SECTION/ITEM`, `repair ITEM`, `cold redo`, `new mock`, `re-time today`, `re-plan`, `fix my plan files`, `rebuild` (only `rebuild` starts over).

## Templates and LaTeX build

Read templates from `<base-dir>/templates/` with `Read` (never shell `ls`/`cat`/`cp`—that triggers prompts) and write copies via `Write`. Never edit originals.

| Template | Destination |
|---|---|
| `gap-log.md` | `Study/<target>/gap-log.md` |
| `drills.md` | `Study/<target>/drills.md` |
| `past-papers-README.md` | `Study/<target>/past-papers/README.md` |
| `paper.md` | `Study/<target>/papers/<Name>.md` (key: `<Name>-KEY.md`) |
| `preamble.tex`, `build.sh` | `Study/<target>/papers/src/` (`<Name>-body.tex` per paper) |

Run LaTeX builds with `bash Study/<target>/papers/src/build.sh` (copied scripts are mode `0600`). The script checks for right-edge clipping and aborts on `CUT LINE` or `UNCHECKED LINE`: break long math/text (`aligned`/`multline*`, exit math before prose, narrow table cells) and rebuild until clean; inspect any `wide line` note. Refresh old `build.sh` copies from the template before building.

## Upgrade an old gap log

Magnesium imports legacy gap logs on `papers_loop` load and owns `## Gaps` afterward. Sync the header text above `## Gaps` from the `gap-log.md` template if it differs. Legacy hand-written plans with `graph.yaml` get rebuilt by the planner while old files stay untouched.

## Optional tools

Check `[tools]` at the end of `.magnesium/config.toml` via `Read`. Use LaTeX only if `tectonic` is installed; otherwise use Markdown or HTML. If unset and math needs LaTeX, check `command -v tectonic` once; if missing, ask permission to install it and record `tectonic = "installed"` or `"declined"` under a trailing `[tools]` table via `Edit` (never ask again once declined). If `heic = "declined"` and the learner sends HEIC photos, request PDF or JPEG.
