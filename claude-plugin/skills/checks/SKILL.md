---
name: checks
description: Take only due quick checks and turn Magnesium on for this session.
disable-model-invocation: true
---

# Just the quick checks

The learner wants only due quick checks today.

When the turn tool is offered, send `just_checks: true` on `turn` and follow `checks` (turn 1 also returns `guidance`—follow it, read no instruction files). Pose checks one by one, recording each with `turn`, teaching nothing new. After the last check is answered or declined, send `end_sitting: true` and close in one line (runtime shows today's summary). If none are due, state when the next is due in one line and set no task.

Where turn is not offered, Read `.magnesium/INSTRUCTIONS.md`, load `context(action:"instructions",host:"claude",stage:"review_and_transfer")`, and call `learning_step` `{"schema":"learner-model/v2","action":"just_checks"}` before replying. Pose `sitting_opener`'s checks one by one (teaching nothing else; runtime ends the sitting after the last and prints today's summary), or state in one line when the next is due if none await.

If they then ask for more, teach normally; direct papers/plans/marking to `/magnesium:papers`.
