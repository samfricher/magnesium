---
name: papers
description: Build or continue a study plan for a test from the course files in this study folder, with practice papers and marking. Use it when the learner wants to plan for a test, or to write, sit or mark a practice paper.
---

# Magnesium papers

Any words after `/magnesium:papers` name the test/goal or action.

Call `turn` first with the target slug (`midterm-1`, `final`, `ch6-7`; reuse the sole plan under `Study/` if omitted, ask only if ambiguous) and read its result. The lesson's guidance, in your system prompt or else returned by turn 1, includes planning, paper building, marking, and test debrief rules—read no other instruction file. Never edit `Study/<target>/plan.md` or `map.md` (runtime-generated).

## Loop verbs

Handle any phrasing of: `mark my PAPER`, `teach me SECTION/ITEM`, `repair ITEM`, `cold redo`, `new mock`, `re-time today`, `re-plan`, `fix my plan files`, `rebuild` (only `rebuild` starts over).

## Templates and LaTeX build

Read templates from `<base-dir>/templates/` with `Read` (never shell `ls`/`cat`/`cp`) and write copies via `Write`. Never edit originals.

Lost marks have no file of their own. Send each marked part in `turn`, as its guidance says: the record keeps the mark and works out when the item is asked again, and `turn` returns what is due. If `Study/<target>/` holds a log of lost marks written by an earlier version of Magnesium, leave it as it is and add nothing to it.

| Template | Destination |
|---|---|
| `past-papers-README.md` | `Study/<target>/past-papers/README.md` |
| `paper.md` | `Study/<target>/papers/<Name>.md` (key: `<Name>-KEY.md`, with the mark scheme and half-credit rules) |
| `preamble.tex`, `build.sh` | `Study/<target>/papers/src/` (one `<Name>-body.tex` gives both `papers/<Name>.pdf` and `papers/<Name>-KEY.pdf`) |

Run LaTeX builds with `bash Study/<target>/papers/src/build.sh [Name]` (every paper when none is named; copied scripts are mode `0600`). It aborts on `CUT LINE` or `UNCHECKED LINE`: break long math/text (`aligned`/`multline*`, exit math before prose, narrow cells) and rebuild until clean; inspect any `wide line` note. Refresh old `build.sh` copies from the template before building.

## Optional tools

Use LaTeX only if `command -v tectonic` finds it; otherwise write Markdown or HTML. `Read` the `[tools]` table at the end of `.magnesium/config.toml`, if there is one, and never edit it. If a paper needs LaTeX and `tectonic` is missing, offer the install at most once in a lesson, and not at all when the table says `tectonic = "declined"`. If `heic = "declined"` and HEIC photos arrive, request PDF or JPEG.
