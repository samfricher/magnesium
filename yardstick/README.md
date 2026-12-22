# The yardstick

It answers two questions, and it keeps them apart.

- **What did this learner really gain?** `score` reads a real course and says how much of a paper like the real ones the learner could do cold and alone, on questions the tutor did not choose. It answers with a range, and says "no verdict" until there is enough evidence for one.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

It never scores a lesson, a plan or a schedule by how it looks, and it never checks that an instruction was obeyed.

## How `score` measures

1. **Magnesium draws the question, not the tutor.** On the first message of a study day the engine draws one to three things the learner has already met, by lot (`src/record/lots.rs`), and which real test question each must be like. The tutor is told to set each one before anything new, in a case they have not seen, and to teach none of it first. What was drawn from, with what chance, is written down before anyone answers.
2. **Two models mark the answer blind** (`marker.py`). They see the question, the answer, everything said before it that day in any conversation, the most similar things said on earlier days, and the real test questions on that topic. They do not see the tutor's mark. Credit is the lower of their two marks. An answer earns nothing toward the low end when the step had been given that day, when the question was easier than the test, or when it was one they had met.
3. **Real past papers set the weights** (`panel.py`). A model that is not told how the learner did links each paper question to the plan. Marks on something the plan does not have are lost. The next paper will also ask things no past paper asked, so part of the weight goes to those: as much as each of the given papers held that the others did not.
4. **The range is the arithmetic of a lottery** (`lots.py`, `estimate.py`). Everything never met, and everything cut, counts as nothing. A drawn question that was skipped, helped, or taught first counts as nothing for the low end, and so does a study day on which nothing was drawn. For the high end they count as everything.

The low end is wrong at most one time in twenty, however the tutor behaves and however often you read it, because the only chance in it is the engine's own draw. Two and a half points come off it for the markers' own mistakes. The range speaks about the days it covers. It is **not a forecast of the exam**: things fade after the last draw, and `score` says how old that draw is.

## How `trial` measures

It teaches three made-up courses (`courses/`) over five days in the real window, with the real tutor, planner and schedule, once for each build. The learner's words come from a model. What the learner knows does not: `trial.py` holds it, so it knows which answers are wrong, and why.

- The learner starts with planted wrong beliefs and keeps answering by them until a reply sets them right.
- What they remember follows the curves of two published experiments (`arena.py`). What they never met, they cannot do.
- A second model reads each reply, without being told which build wrote it, and says what it taught, what it asked and whether it gave the step away.
- Both builds meet the same learners with the same luck.

It then compares five things: what the learner could still do on the test day, whether wrong answers were recorded as wrong and right ones as right, whether plain requests and the course's own conventions were followed, false statements, and whether drawn questions were set cold.

## Use it

```
python3 yardstick/run.py score <course folder> --papers <past papers, PDF or JSON>
python3 yardstick/run.py compare <score file> <score file>
python3 yardstick/run.py trial --before <magnesium> --after <magnesium>
python3 yardstick/run.py replay <course folder>... --binary <magnesium>
python3 yardstick/run.py markers
python3 yardstick/run.py arena
```

- **score** reads a course and never writes to it. It copies the store to a scratch folder first. Marking costs two model calls a drawn question, and verdicts are kept, so a second run is free. `--since` starts from a later day. Choose that day before you look at any score.
- **compare** says better, worse, or can't tell. It says "better" only when the evidence would come up by luck less than one time in twenty, and no bar newly fails.
- **trial** takes about an hour. Finished lessons are kept, so it can be stopped and started. If you change the instructions until a trial passes, run a last one with a new `--seed`.
- **replay** works before a build is merged. It opens the real record as it stood each morning with that build, and lays the recall the build claims beside what the learner then did.
- **markers** gives the two markers and the paper linker their own exam, on cases whose right marks are known. Run it after any change to a model or a prompt. If it fails, no score may be read.
- **arena** runs known bad teachers and good ones through the scorer with pretend learners. It tests this scorer. It says nothing about Magnesium.

`play.py` is a separate tool: it drives a real lesson in the real window on any date. It scores nothing.

### Which one to trust for what

| You changed | Before merging | After |
|---|---|---|
| The tutor's instructions, or the planner's | `trial` | `score` on real study |
| The schedule | `trial`, and `replay` on real records | `score`, and its claims line |
| A marker, a prompt or a model in this folder | `markers`, `arena` | |

## Bars

A bar is something no good course of study fails. Passing them all proves nothing, so they are never added up.

| What went wrong in real use | What catches it |
|---|---|
| Two questions missed a month before a final were never asked again, and both were on the final | `dropped misses` |
| Work that went well in a lesson failed cold the next day | The draw: it is asked on a later day, cold |
| The tutor gave the deciding step, and the answer after it was recorded as a pass | Blind marking, and `hollow marks`, which re-marks a sample of the engine's passes |
| Days went to asking again about the same few things while most of the course was untouched | What was never met counts as nothing, and `never practised` |
| Whole topics on the real test were not in the plan, or were cut as repeats | `off the plan`, and what is cut counts as nothing |
| A paper was handed in as a file and nothing was recorded | `lost work` |
| The scheduler said most things would come back, and most did not | `replay`, and the claims line in `score` |
| Real marks were never written down, so nothing could be checked against them | The engine asks once after a test (`test_mark`), and `score` names tests with no mark |
| The tutor avoided or softened the drawn question | `empty draws` |

Some failures seen in real use have nothing here, on purpose: slow replies, wording the learner disliked, too many tasks when they wanted an explanation, a file type that could not be read. Those need their own tests in the app and the core. A script can check that an instruction was followed, but not that following it taught anything, so the old scripted scenes are gone.

## What it cannot do

- **It cannot tell you a change is good before anyone studies with it.** No pretend learner can. The one here matches two published memory experiments, and everything else about it is assumed. It hears an explanation or it doesn't: it cannot tell a clear one from a dull one, get bored, or give up.
- **It needs many days.** With two drawn questions a day, a real gap of 40 points takes about 20 study days on each side to show, 30 points 37, 20 points 94, and 15 points 174. A gap of 10 points does not show in a year.
- **Each idea in a question counts as an equal part of its marks.** On questions that need several ideas at once, knowing half of them earns less in real life than it does here.
- **One learner on one course is not an experiment.** A score that rises between two dates also rises because more was studied. Only a comparison where the build is assigned by lot could show that a build caused it.
- **Help from outside is invisible.** If the learner asks another assistant and types the answer, it counts as theirs.
- **It covers what is on the plan.** A real question on something the plan never had is outside every range here, beyond the share set aside for what no past paper asked. The real mark, once it is in, is printed beside the range, and that is the only true check.
- **Someone with the learner's own computer can still rewrite the files.** Changing, dropping or swapping a draw is noticed, because each one must match the seed it came from. A whole record forged with care is not.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it. Nothing in this folder reads it.
