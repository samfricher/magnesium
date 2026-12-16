---
name: papers
description: Build or continue a study plan for a test from course files, with practice papers and marking, and turn Magnesium on.
disable-model-invocation: true
---

# Magnesium papers

`/magnesium:papers` turned Magnesium on for this session. Any words after it name the test/goal or action.

Call `turn` first with the target slug (`midterm-1`, `final`, `ch6-7`; reuse the sole plan under `Study/` if omitted, ask only if ambiguous) and read its result. The lesson's guidance, in your system prompt or else returned by turn 1, includes planning, paper building, marking, and test debrief rules—read no other instruction file. Never edit `Study/<target>/plan.md` or `map.md` (runtime-generated).

## Loop verbs

Handle any phrasing of: `mark my PAPER`, `teach me SECTION/ITEM`, `repair ITEM`, `cold redo`, `new mock`, `re-time today`, `re-plan`, `fix my plan files`, `rebuild` (only `rebuild` starts over).

## Templates and LaTeX build

Read templates from `<base-dir>/templates/` with `Read` (never shell `ls`/`cat`/`cp`) and write copies via `Write`. Never edit originals.

Lost marks have no file of their own. Send each marked part in `turn`, as its guidance says: the record keeps the mark and works out when the item is asked again, and `turn` returns what is due. If `Study/<target>/` holds a log of lost marks written by an earlier version of Magnesium, leave it as it is and add nothing to it: its answers are on the record as earlier answers, which never count as a pass.

| Template | Destination |
|---|---|
| `drills.md` | `Study/<target>/drills.md` |
| `past-papers-README.md` | `Study/<target>/past-papers/README.md` |
| `paper.md` | `Study/<target>/papers/<Name>.md` (key: `<Name>-KEY.md`) |
| `preamble.tex`, `build.sh` | `Study/<target>/papers/src/` (`<Name>-body.tex` per paper) |

Run LaTeX builds with `bash Study/<target>/papers/src/build.sh` (copied scripts are mode `0600`). It aborts on `CUT LINE` or `UNCHECKED LINE`: break long math/text (`aligned`/`multline*`, exit math before prose, narrow cells) and rebuild until clean; inspect any `wide line` note. Refresh old `build.sh` copies from the template before building.

## Optional tools

Check `[tools]` at the end of `.magnesium/config.toml` via `Read`. Use LaTeX only if `tectonic` is installed; otherwise write Markdown or HTML. If unset and math needs LaTeX, check `command -v tectonic` once; if missing, ask permission to install it and record `tectonic = "installed"` or `"declined"` under trailing `[tools]` via `Edit` (never re-ask once declined). If `heic = "declined"` and HEIC photos arrive, request PDF or JPEG.
