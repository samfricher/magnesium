---
name: help
description: Show help and a next step for this study folder. It does not turn Magnesium on.
disable-model-invocation: true
---

# Magnesium help

Read-only skill: do not turn Magnesium on, call Magnesium tools, or write files. Run `magnesium digest` once as written, use `Glob`/`Grep`/`Read` (`pages` for PDFs), and never chain shell commands.

## Routing

- Empty / "what should I do next": run `magnesium digest` once and build the next-steps screen (fallback `Topic: overview` if unreadable).
- `papers` / `privacy` / `setup` / `trouble` / `overview` (or obvious synonyms): print the matching `Topic:` block verbatim (no fence or preface).
- Specific question: answer in 2–5 plain sentences from the topics first, then `<base>/user-guide.md` if present; point to `/magnesium:help <topic>` or `/magnesium:learn`.

## Next-steps screen

Trust `magnesium digest` JSON (`today`, `files`, `plans`, `unreadable`, `record.sessions`, `record.checks`, `upgrade_needed`). If `upgrade_needed` is set, tell the learner to run `magnesium init --upgrade-instructions`. If digest fails, list the study folder two levels deep and read `plan.md`.

Inspect only what digest omits: classify folder (Empty / Course / Code); check syllabus dates after `today`; put non-empty `planned_sessions_today` first under `## In this folder`.

Pick 2–4 actions (most urgent first), each ending with an exact command in backticks:
1. Plan `unreadable` entries: name first `file`, `line`, `reason`, count, prefix plan counts `"at least"`, offer `/magnesium:papers fix my plan files`.
2. Active/undated plan with `checks_due > 0` (smallest `days_left` first): name `first_check.title` and `first_check.more_due`, offer `/magnesium:checks`.
3. Saved non-plan session in `record.sessions[0]`: offer `/magnesium:learn Continue my last lesson`.
4. `record.checks.due > 0` and no plan has a check due: name `record.checks.first.title`, offer `/magnesium:checks`.
5. Plan next block: offer `/magnesium:papers <next block>`.
6. Dated assessment without plan: offer `/magnesium:papers I have <assessment> on <date>`.
7. Course files: offer `/magnesium:learn Teach me <topic> from the slides`.
8. Empty folder: explain study folders, add `## What Magnesium does` (3 bullets), offer copying files or `/magnesium:learn`.
9. Code/other: offer `/magnesium:learn Help me understand <file/folder>`.

### Show the screen

Output only the screen (≤ 180 words, sentences ≤ 15 words, straight quotes, no long dashes, semicolons, markdown links, or `e.g.`/`i.e.`/`etc.`).

```markdown
# Magnesium help

Magnesium turns Claude into a tutor that remembers your work.

## In this folder

- <1 to 3 short facts>

## What you can do now

1. **<Short verb phrase>.** <One short sentence, if needed.> Type `<command>`.
2. <2 to 4 actions total>

## More help

- `/magnesium:help papers` shows how practice papers work.
- `/magnesium:help privacy` shows what Magnesium keeps and how to talk off the record.
- `/magnesium:help setup` shows how to install Magnesium.
- `/magnesium:help trouble` shows fixes for common problems.

Next: <action 1 with its command>.
```

#### Example: plan in progress

```markdown
## In this folder

- Your 08:00 session: 3 checks are due.
- Your Midterm 1 plan is in `Study/midterm-1/`. The test is on 2026-10-23, in <N> days.
- Diagnostic scored 18/30 on 2026-10-15.

## What you can do now

1. **Answer the check on reading Vmax.** 2 more checks are due. Type `/magnesium:checks`.
2. **Sit Paper1-Easy next.** Time yourself, then type `/magnesium:papers mark my Paper1-Easy` with photos of your work.
3. **Fit today to your time.** Type `/magnesium:papers re-time today` with your free hours.

Next: answer the check on reading Vmax. Type `/magnesium:checks`.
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
5. Repair each gap. Magnesium asks it again from a blank page on later days.

## Commands

| Say this | What happens |
|---|---|
| "mark my PAPER" | Marks that paper. |
| "teach me SECTION" | Teaches that section. |
| "repair ITEM" | Repairs that item. |
| "cold redo" | Asks what is due, from a blank page. |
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
Magnesium records your messages, the replies, your answers and their marks.
When Magnesium or a file fails, the tutor may note it in one line in `.magnesium/problems.jsonl`.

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

## A wrong mark

Tell the tutor what actually happened.
It checks your original work again and corrects the record. The first mark stays beside the correction.

Next: type `/magnesium:help`.
````
