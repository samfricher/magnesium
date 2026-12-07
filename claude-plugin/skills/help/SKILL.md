---
name: help
description: Show help and a next step for this study folder. It does not turn Magnesium on.
disable-model-invocation: true
---

# Magnesium help

Read-only skill: do not turn Magnesium on, call Magnesium tools, or write files. Avoid permission prompts: run `magnesium digest` once as written, use `Glob`/`Grep`/`Read` (with `pages` for PDFs), and never chain shell commands (`find`, `cd`, pipes, `&&`, `;`).

## Routing

| Input after `/magnesium:help` | Action |
|---|---|
| none or "what should I do next" | Run `magnesium digest` once and build the next-steps screen (use `Topic: overview` only if the folder cannot be listed) |
| `papers` / paper / practice / exam / mock | Print `Topic: papers` verbatim (no fence or preface) |
| `privacy` / recording / keep / export / memory / off | Print `Topic: privacy` verbatim |
| `setup` / install / init / upgrade | Print `Topic: setup` verbatim |
| `trouble` / problem / error / broken | Print `Topic: trouble` verbatim |
| `overview` | Print `Topic: overview` verbatim |
| specific question | Answer in 2–5 plain sentences from topics first, then `<base>/user-guide.md` if present; point to `/magnesium:help <topic>` or `/magnesium:learn` |

## Next-steps screen

Run `magnesium digest` once and trust its computed JSON (`today`, `files`, `plans`, `unreadable`, `record.sessions`, `record.reviews`, `upgrade_needed`). If `upgrade_needed` is set, tell the learner to run `magnesium init --upgrade-instructions`. If digest fails, list the nearest folder containing `.magnesium/` two levels deep (skipping hidden files, `AGENTS.md`, `CLAUDE.md`) and read `plan.md`/`gap-log.md` directly.

Inspect only what digest omits:
- Classify folder: **Empty**, **Course** (syllabus/slides/notes/tests), or **Code/other**.
- For courses, inspect syllabus first pages or Grep for upcoming assessment dates after `today`; infer chapter/week names from filenames.
- If `planned_sessions_today` is non-empty on an active/undated plan, put it first under `## In this folder` (e.g., `Your 08:00 session: 2 gaps are ready to redo.` or `Your 08:00 session is today.`). Add `for <title or target>` when multiple plans have sessions today.

Pick 2–4 actions (most urgent first), each ending with an exact command in backticks:
1. Any plan with `unreadable` entries: name first `file`, `line`, short `reason`, count, prefix plan counts with `"at least"`, and offer `/magnesium:papers fix my plan files`.
2. Active/undated plan with `redos_due > 0` (smallest `days_left` first): name `first_due` and `more_due`, offer `/magnesium:papers cold redo`.
3. Saved session in `record.sessions[0]` with `next_action` (not owned by a plan): offer `/magnesium:learn Continue my last lesson`.
4. Ready review in `record.reviews`: name one `ready_purposes` item, offer `/magnesium:learn Review <phrase>`.
5. Active/undated plan next block: offer `/magnesium:papers <next block>` (or `/magnesium:papers`).
6. Dated assessment with no plan: offer `/magnesium:papers I have <assessment> on <date>`.
7. Course files: offer `/magnesium:learn Teach me <chapter/week> from the slides` or quiz command.
8. Empty folder: explain study folders + add `## What Magnesium does` (3 bullets) + offer copying course files or `/magnesium:learn`.
9. Code/other: offer `/magnesium:learn Help me understand <file/folder>`.

### Show the screen

Output nothing before the heading or after `Next:`. Keep sentences ≤ 15 words (max 20), total ≤ 180 words, straight quotes only, no long dashes, semicolons, markdown links, or `e.g.`/`i.e.`/`etc.`. Copy dates/names verbatim.

```markdown
# Magnesium help

Magnesium turns Claude into a tutor that remembers your work.

## In this folder

- <1 to 3 short facts you saw>

## What you can do now

1. **<Short verb phrase>.** <One short sentence, if needed.> Type `<command and its words>`.
2. <2 to 4 actions in all>

## More help

- `/magnesium:help papers` shows how practice papers work.
- `/magnesium:help privacy` shows what Magnesium keeps and how to talk off the record.
- `/magnesium:help setup` shows how to install Magnesium.
- `/magnesium:help trouble` shows fixes for common problems.

Next: <action 1, with its command>.
```

### Examples

#### Example: empty folder

```markdown
## In this folder

- This is a study folder for your course files and learning history.
- It has no course files yet.

## What Magnesium does

- **Teaches** you from the files in this folder.
- **Remembers** your answers, strengths and weak points between lessons.
- **Builds practice papers** for a test and marks your answers.

## What you can do now

1. **Add your course files.** Copy slides, notes, a syllabus and old tests here. Then type `/magnesium:help` again.
2. **Start without files.** Type `/magnesium:learn` and what you want to learn.

Next: copy your course files here, then type `/magnesium:help`.
```

#### Example: plan in progress

```markdown
## In this folder

- Your 08:00 session: 3 gaps are ready to redo.
- Your Midterm 1 plan is in `Study/midterm-1/`. The test is on 2026-10-23, in <N> days.
- Diagnostic scored 18/30 on 2026-10-15. 3 gaps remain open.

## What you can do now

1. **Redo Diagnostic Q4 cold.** 2 more gaps are ready to redo. Type `/magnesium:papers cold redo`.
2. **Sit Paper1-Easy next.** Time yourself, then type `/magnesium:papers mark my Paper1-Easy` with photos of your work.
3. **Fit today to your time.** Type `/magnesium:papers re-time today` with your free hours.

Next: redo Diagnostic Q4 cold. Type `/magnesium:papers cold redo`.
```

## Topic: overview

````markdown
# About Magnesium

Magnesium turns Claude into a tutor that remembers your work.
Each study folder keeps its own learning history.

## What Magnesium does

- **Teaches** you from your notes and course files.
- **Remembers** your answers, strengths and weak points across lessons.
- **Builds practice papers** for tests and marks your answers.

## How to start

Magnesium starts off in each new Claude Code session.
Type `/magnesium:learn` and what you want to study:

- `/magnesium:learn Teach me confidence intervals from my notes.`
- `/magnesium:learn Quiz me on chapter 3.`
- `/magnesium:learn Review what we did last time.`

The study window turns Magnesium on automatically.

## Practice papers

Type `/magnesium:papers I have a midterm Monday` to build a plan.

## Help topics

- `/magnesium:help papers`
- `/magnesium:help privacy`
- `/magnesium:help setup`
- `/magnesium:help trouble`

Next: type `/magnesium:help papers`.
````

## Topic: papers

````markdown
# Practice papers

Work through your course sections, then sit timed papers.
The tutor marks them and repairs each gap with you.

## Steps

1. Type `/magnesium:papers` and your test, like `/magnesium:papers I have a midterm Monday`.
2. Magnesium plans from your files and asks before cutting anything.
3. Work problems alone. Write `?` instead of looking answers up.
4. Send photos or a PDF and say "mark my PAPER".
5. Repair each gap, then pass cold redos on three different days to close it.

## Commands

| Say this | What happens |
|---|---|
| "mark my PAPER" | Marks that paper. |
| "teach me SECTION" | Teaches that section. |
| "repair ITEM" | Repairs that item. |
| "cold redo" | Tests due gaps cold. |
| "new mock" | Builds a test-level mock. |
| "re-time today" | Fits today to your hours. |
| "fix my plan files" | Repairs unreadable plan lines. |
| "rebuild" | Rebuilds the plan from scratch. |

Keep `KEY` files closed until after you send your answers.
Your plan lives in `Study/<target>/plan.md` and `map.md`.

Next: type `/magnesium:papers` and your test.
````

## Topic: privacy

````markdown
# What Magnesium keeps

## When Magnesium is on

Magnesium is off in each new Claude Code session.
Type `/magnesium:learn`, `/magnesium:papers` or `/magnesium:checks` to turn it on.
The study window turns it on automatically.
`/magnesium:help` never turns it on.

## Local history

Everything you type in an active session stays in `.magnesium/` on your computer.
Magnesium records your answers, strong points, weak points, tutor help and checkpoints.

## Off the record

Start a new Claude Code session and type no Magnesium command.
Magnesium keeps nothing there. Claude Code keeps its own chat log either way.

## Hide files and export

- List files or folders to skip in `.magnesium/magnesiumignore`.
- Run `magnesium export ../study-export` (add `--format zip` for a zip).

Magnesium uses your existing Claude connection and billing.

Next: type `/magnesium:help papers`.
````

## Topic: setup

````markdown
# Set up Magnesium

## Install

Point your coding agent at the Magnesium repo and ask it to follow docs/install.md.
Keep `magnesium` on your PATH.

## Initialize a study folder

1. Open a terminal in your study folder.
2. Run `magnesium init`.
3. Start a new Claude Code session there.
4. Type `/magnesium:learn` to begin.

Your files stay untouched. Subfolders share the same learning history.

## After upgrading Magnesium

1. Run `magnesium init --upgrade-instructions` in each study folder.
2. Start a new Claude Code session.

Your learning history is preserved.

## LaTeX papers

The tutor uses tectonic for PDF math papers and asks before installing it.
Without tectonic, it writes Markdown or HTML papers.

Next: type `/magnesium:help`.
````

## Topic: trouble

````markdown
# Fix a problem

## Repeated permission prompts or unavailable instructions

1. Run `magnesium init --upgrade-instructions` in this study folder.
2. Start a new Claude Code session.

## Magnesium does nothing

1. Type `/magnesium:learn`. New sessions start with Magnesium off.
2. If it still fails, run `magnesium init --upgrade-instructions` and start a new session.

## Cannot find `magnesium`

Put `magnesium` on your PATH (see Step 4 of docs/install.md).

## Stopped working after `/clear`

Start a new Claude Code session instead of using `/clear`, then type `/magnesium:learn`.

## Missing tectonic

Ask the tutor to install tectonic, or ask for Markdown or HTML papers.

## Wrong learner memory

Tell the tutor what actually happened and ask it to correct the memory.
It checks your original work and updates the record while keeping history.

Next: type `/magnesium:help`.
````
