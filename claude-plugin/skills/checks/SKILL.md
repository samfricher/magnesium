---
name: checks
description: Take only the quick checks that are due, and turn Magnesium on for this session.
disable-model-invocation: true
---

# Just the quick checks

The learner wants the quick checks that are due, and nothing else today.

When the turn tool is offered, send just_checks with this message's turn and follow its `checks`. The first turn result in a conversation also brings `guidance`, the lesson's instructions: follow them, and read no instruction file. Pose them in its order, one at a time, and record each answer with turn as in any lesson. Teach nothing new and set no other task. After the last is answered or declined, send end_sitting with that turn: Magnesium then shows the learner what their record says of today under your reply, so never say it yourself, set no task and ask no question. With none due, say in one line when the next is, as its checks give it, and set no task.

Where turn is not offered, open the nearest initialized workspace `.magnesium/INSTRUCTIONS.md` with the Read tool, and load `context(action:"instructions",host:"claude",stage:"review_and_transfer")`. Then send learning_step `{"schema":"learner-model/v2","action":"just_checks"}` once, before your first reply, and follow what it returns:

- With checks to pose, pose the ones its `sitting_opener` lists, one at a time, and record each answer as it says. When no lesson was active here, Magnesium has started one named "Quick checks", so answers are recorded. Teach nothing new, set no paper redo and no other task. Magnesium ends the sitting when the last check is answered or declined, and shows the learner what their record says of today under your reply: never say it yourself, set no task and ask no question.
- With none, say in one line that no quick check is due now, and when the next is, as its note gives it. Set no task and ask no question.

If the learner then asks for more, teach as in any lesson. You cannot start another Magnesium skill yourself: for a practice paper, a plan or marking, tell them to type `/magnesium:papers` followed by their request.
