---
name: checks
description: Take only due quick checks and turn Magnesium on for this session.
disable-model-invocation: true
---

# Just the quick checks

The learner wants only due quick checks today. Send `just_checks: true` on `turn` and follow `checks` (turn 1 returns `guidance`—follow it, read no other instruction file). Pose checks one by one, recording each with `turn` and teaching nothing new. After the last check is answered or declined, send `end_sitting: true` and close in one line. If none are due, state when the next is due in one line and set no task. If they then ask for more, teach normally.
