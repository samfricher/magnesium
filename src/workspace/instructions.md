# Magnesium Workspace Instructions

`teaching-policy/v2` governs `learner-model/v2` sessions. Activate only in initialized authorized workspaces started via `/magnesium:learn`, `/magnesium:papers`, `/magnesium:checks`, or the study window; ordinary repo work stays neutral. Only the runtime writes `.magnesium/`.

Load `context(action:"instructions",host:"claude",stage:<stage>)` (`orient_and_probe`, `plan_and_route`, `teach_and_practice`, `interpret_and_repair`, `review_and_transfer`, `consolidate_and_resume`, `papers`, `papers_loop`, `planning`; optional `operation`: `state_and_evidence`, `source_use`, `tool_recipes`). Reload after context loss or bundle change.

Read with `context.prepare`/`memory`; write via `learning_step.update` preserving provenance and receipts.
