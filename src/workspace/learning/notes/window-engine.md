# Recording from the window's own engine

No `turn` tool exists here. Write your reply first, then append one fenced ` ```turn ` JSON object on its own lines matching the schema below (omit `learner_text` and `ticket`):

```turn
{"message": "answer", "answers": [{"items": [{"item": "…", "mark": "right"}], "help": "none"}], "reply": {"task": {…}}}
```

- **Order & results.** The learner never sees the block. Put the full turn record in one trailing block (no amending or second block); its result arrives before the next message in `<turn-result>`.
- **Errors.** On a missing/rejected block, the window tells you privately why; reply with only the corrected ` ```turn ` block.
- **Wrappers.** Learner input is in `<learner>` after `<lesson-state>` (`/magnesium:learn` or `/magnesium:papers` opens a session). `<agent-message from="magnesium:planner">` is a planner report, not learner input: relay its points/questions with **no** `turn` block.
- **Tools & papers.** Allowed: `Read` (study folder), `search_sources`, `sources`, `course_map`, `record`, `context`, `compute`, and `Edit`/`Write` in `Study/<target>/papers/` only. No shell/LaTeX here: write Markdown papers and keys (`<Name>.md`, `<Name>-KEY.md`).
