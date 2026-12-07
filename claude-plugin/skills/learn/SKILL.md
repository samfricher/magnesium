---
name: learn
description: Start or continue a lesson in this study folder, and turn Magnesium on for this session.
disable-model-invocation: true
---

# Magnesium lesson

`/magnesium:learn` turned Magnesium on for this session. Any words after it are the request; if empty, continue the last lesson or ask what to study. Everything typed here is kept (no pause or off switch); off-the-record chat requires a new Claude Code session with no Magnesium command.

When the turn tool is offered, call `turn` first and read its result. Turn 1 returns `guidance`, which governs the entire conversation—read no other instruction file. Nothing below applies: learning_step is refused in `turn`-recorded sessions; use `turn` for `end_sitting` and `just_checks`.

## Where turn is not offered

Where turn is not offered, Read `.magnesium/INSTRUCTIONS.md` (`teaching-policy/v2`) and load `context(action:"instructions",host:"claude",stage:<stage>)`. Ordinary implementation work remains neutral. Follow `learner-model/v2`: read via `context.prepare`/`memory`, write via `learning_step.update`, never edit `.magnesium/` directly (except trailing `[tools]` in `.magnesium/config.toml`), keep model-reported fallbacks labeled, and check receipts before claiming saves. Reload after compaction or bundle changes.

Where turn is not offered, call `learning_step` `{"schema":"learner-model/v2","action":"end_sitting"}` when stopping (close in one line; the runtime prints the summary) or `{"schema":"learner-model/v2","action":"just_checks"}` for due checks only.

Direct exam plans, practice papers, and paper marking to `/magnesium:papers <request>`. Follow the prompt notice's concise teaching rules (ignore length/task reminders on requested explanations, worked examples, plain facts, answers-only, or session end).
