# The yardstick

It answers one question about a real course: **if the learner sat the real test cold, what share of its marks would they get?** It answers with a range, and it says "no verdict" until there is enough evidence for one.

It never scores a lesson, a plan or a schedule by how it looks. A tutor can only do better here by leaving the learner able to do more, later, alone.

## How it measures

1. **Magnesium draws the question, not the tutor.** On the first message of a study day the engine draws one to three things the learner has already met, by lot (`src/record/lots.rs`). The tutor is told to set each one before anything new, in a case they have not seen, and to teach none of it first. What was drawn from, with what chance, is written down before anyone answers.
2. **Two models mark the answer blind** (`marker.py`). They see the question, the answer, everything said that day, and the real test questions on that topic. They do not see the tutor's mark. Credit is the lower of their two marks. An answer earns nothing toward the floor when the step had been given that day, when the question was easier than the test, or when it was one they had met.
3. **Real past papers set the weights** (`panel.py`). A model that is not told how the learner did links each paper question to the plan. Marks on something the plan does not have are lost.
4. **The range is the arithmetic of a lottery** (`lots.py`, `estimate.py`). Everything never met, and everything cut, counts as nothing. A drawn question that was skipped, helped, or taught first counts as nothing for the low end and as everything for the high end.

The low end is a claim that should be wrong at most one time in twenty. It holds however the tutor behaves, because the only chance in it is the engine's own draw.

## Use it

```
python3 yardstick/run.py score <course folder> --papers <past papers, PDF or JSON>
python3 yardstick/run.py compare <score file> <score file>
python3 yardstick/run.py replay <course folder>... --binary <magnesium>
python3 yardstick/run.py markers
python3 yardstick/run.py arena
```

- **score** reads a course and never writes to it. It copies the store to a scratch folder first. Marking costs two model calls a drawn question, and verdicts are kept, so a second run is free.
- **compare** says better, worse, or can't tell. It says "better" only when the two ranges do not touch and no bar newly fails.
- **replay** works before a build is merged. It opens the real record as it stood each morning with that build, and lays the recall the build claims beside what the learner then did.
- **markers** gives the two markers and the paper linker their own exam, on cases whose right marks are known. Run it after any change to a model or a prompt. If it fails, no score may be read.
- **arena** runs known bad teachers and good ones through the scorer with pretend learners. It tests this scorer. It says nothing about Magnesium.

`play.py` is a separate tool: it drives a real lesson in the real window on any date. It scores nothing.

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

- **It cannot tell you a change is good before anyone studies with it.** No simulated learner can. The arena's pretend learner matches two published memory experiments, and everything else about it is assumed.
- **It needs many days.** With 40 drawn questions the range is wide. Showing a ten-point difference takes hundreds on each side.
- **One learner on one course is not an experiment.** A score that rises between two dates also rises because more was studied. Only a comparison where the build is assigned by lot could show that a build caused it.
- **Help from outside is invisible.** If the learner asks another assistant and types the answer, it counts as theirs.
- **It covers what past papers cover.** A new kind of question on the real test is outside every range here. The real mark, once it is in, is printed beside the range, and that is the only true check.
- **Someone with the learner's own computer can still rewrite the files.** Changing, dropping or swapping a draw is noticed, because each one must match the seed it came from. A whole record forged with care is not.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it. Nothing in this folder reads it.
