---
name: help
description: Show help and a next step for this study folder. It does not turn Magnesium on.
disable-model-invocation: true
---

# Magnesium help

Read-only skill: do not turn Magnesium on, call Magnesium tools, or write files. Run `magnesium digest` once as written, use `Glob`/`Grep`/`Read` (`pages` for PDFs), and never chain shell commands.

## Routing

- Empty / "what should I do next": run `magnesium digest` once and build the next-steps screen (if it is unreadable, say in three sentences what Magnesium does and how to start).
- `papers` / `privacy` / `setup` / `trouble` (or obvious synonyms): answer from that part of `<base>/user-guide.md` in at most 180 words, each step with its exact command, and end with one `Next:` line.
- Specific question: answer in 2–5 plain sentences from `<base>/user-guide.md`; point to `/magnesium:help <topic>` or `/magnesium:learn`.

## Next-steps screen

Trust `magnesium digest` JSON (`today`, `files`, `plans`, `unreadable`, `record.sessions`, `record.checks`). If digest fails, list the study folder two levels deep and read `plan.md`.

Inspect only what digest omits: classify folder (Empty / Course / Code); check syllabus dates after `today`; put non-empty `planned_sessions_today` first under `## In this folder`.

Pick 2–4 actions (most urgent first), each ending with an exact command in backticks:
1. Plan `unreadable` entries: name first `file`, `line`, `reason`, count, prefix plan counts `"at least"`, offer `/magnesium:papers fix my plan files`.
2. Active/undated plan with `checks_due > 0` (smallest `days_left` first): name `first_check.title` and `first_check.more_due`, offer `/magnesium:learn Ask me what is due`.
3. Saved non-plan session in `record.sessions[0]`: offer `/magnesium:learn Continue my last lesson`.
4. `record.checks.due > 0` and no plan has a check due: name `record.checks.first.title`, offer `/magnesium:learn Ask me what is due`.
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

1. **Answer the check on reading Vmax.** 2 more checks are due. Type `/magnesium:learn Ask me what is due`.
2. **Sit Paper1-Easy next.** Time yourself, then type `/magnesium:papers mark my Paper1-Easy` with photos of your work.
3. **Fit today to your time.** Type `/magnesium:papers re-time today` with your free hours.

Next: answer the check on reading Vmax. Type `/magnesium:learn Ask me what is due`.
```
