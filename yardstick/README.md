# The yardstick

It answers two questions, and it keeps them apart.

- **What did this learner really gain?** `score` reads a real course and says how much of a paper like the real ones the learner could do cold and alone, on questions the tutor did not choose. It answers with a range, and says "no verdict" until there is enough evidence for one.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

It never scores a lesson, a plan or a schedule by how it looks, and it never checks that an instruction was obeyed.

## How `score` measures

1. **Magnesium draws the question, not the tutor.** On the first message of a study day the engine draws one to three things the learner has already met, by lot (`src/record/lots.rs`), and with each one a real test question from the plan that it must be like. The tutor is told to set each one before anything new, in a case they have not seen, and to teach none of it first. What was drawn from, and with what chance, is written down before anyone answers.
2. **Two models mark the answer blind** (`marker.py`). They see the question, the answer, the pictures, everything said before it that day in any conversation, the whole of the last study day, and the most similar things from earlier days. They do not see the tutor's mark. Credit is the lower of their two marks. An answer earns nothing toward the low end when the step had been given that day, when the question was easier than the test, or when it was one they had met.
3. **Credit goes to what the question stands for, not to what the plan calls it** (`score.py`, `panel.py`). Every part of every past paper has a fixed worth. For each real question noted on the plan, a model that is not told how the learner did says which past-paper parts turn on the same step. A right answer earns those parts and no others. Three broad plan entries with one easy question each once beat good teaching here. Now they earn what those three questions stand for.
4. **What nothing stands for counts as nothing.** If no question on the plan turns on the same step as a paper's part, that part is zero at the low end. So is everything never met and everything cut.
5. **Most of a new paper is new.** Comparing past papers with each other shows how much of one was of a kind an earlier one had asked. On the real papers tried here it was about four marks in ten. Only that part can raise the low end.
6. **The rest is the arithmetic of a lottery** (`estimate.py`). A drawn question that was skipped, helped, or taught first counts as nothing for the low end, and so does a study day on which nothing was drawn. For the high end they count as everything.
7. **A score covers four weeks, counted back from the test.** Nobody picks the days, so nobody can pick the good ones or stop while ahead.

`score` prints an "at least" and an "at most", first for the kinds of question past papers have asked and then for a whole new paper. Each is wrong at most one time in twenty, however the tutor behaves and however often you read it, because the only chance in it is the engine's own draw. Three points come off for the markers' own mistakes, and more when the markers had to throw many questions out.

It also prints where the truth most likely lies. That is a judgement. With good teaching its middle runs low, by about 10 points after two weeks and 20 after three months, because it trusts only half of what nobody could check. It is wide when the plan notes few real questions or when there are few past papers.

The range speaks about the days it covers. It is **not a forecast of the exam**: things fade after the last draw, and `score` says how old that draw is.

## How `trial` measures

It teaches three made-up courses (`courses/`) over five days in the real window, with the real tutor, planner and schedule, once for each build. The learner's words come from a model. What the learner knows does not: `pupil.py` holds it, so it knows which answers are wrong, and why.

- The learner starts with planted wrong beliefs and keeps answering by them until a reply sets them right.
- What they remember follows the curves of two published experiments (`arena.py`), and it fades between sessions. What they never met, they cannot do.
- Every pretend mind must agree with ten published comparisons (`published.py`), such as recalling over rereading, gaps over cramming, mixed practice over one kind at a time, and naming a mistake over only explaining. A test fails if one of them stops agreeing.
- If the tutor says something false and two readers confirm it, the learner believes it.
- A second model reads each reply, without being told which build wrote it, and says what it taught, what it asked and whether it gave the step away. Those readers have an exam of their own (`readers.py`).
- Both builds meet the same learners with the same luck.

It compares six things: what the learner could still do on the test day, and a month later; whether wrong answers were recorded as wrong and right ones as right; whether plain requests and the course's own conventions were followed; false statements; and whether drawn questions were set cold.

"No loss found" always says what it covers, how big a loss could have gone unseen, and how many earlier trials found one. A lesson that falls by more than half is taught twice more before anything is said. Every run is written down before it starts, in `.context/yardstick/trials.jsonl` of the main checkout. Once a build has been tried on a seed, that seed cannot clear another. Part of the lessons can show a loss, but it can clear nothing.

## Use it

```
python3 yardstick/run.py score <course folder> --papers <past papers, PDF or JSON>
python3 yardstick/run.py compare <score file> <score file>
python3 yardstick/run.py trial --before <magnesium> --after <magnesium>
python3 yardstick/run.py replay <course folder>... --binary <magnesium>
python3 yardstick/run.py markers
python3 yardstick/run.py arena
```

- **score** reads a course and never writes to it. It copies the store to a scratch folder first. Marking costs two model calls a drawn question, and verdicts are kept, so a second run is free.
- **compare** says better, worse, or can't tell. It says "better" only when the evidence would come up by luck less than one time in twenty, and no bar newly fails. It gives no verdict on two scores of the same course, on scores weighed by different papers, or on scores that cover different weeks of study.
- **trial** takes about an hour. Finished lessons are kept, so it can be stopped and started.
- **replay** works before a build is merged. It opens the real record as it stood each morning with that build, and lays the recall the build claims beside what the learner then did.
- **markers** gives the two markers, the readers of past papers, the trial's readers and the pretend learner their own exams, on cases whose right answers are known. Run it after any change to a model or a prompt. If it fails, no score may be read.
- **arena** runs known bad teachers and good ones through the scorer with pretend learners, for two weeks, six weeks and three months. It tests this scorer. It says nothing about Magnesium.

`play.py` is a separate tool: it drives a real lesson in the real window on any date. It scores nothing.

### Which one to trust for what

| You changed | Before merging | After |
|---|---|---|
| The tutor's instructions, or the planner's | `trial` | `score` on real study |
| The schedule | `trial`, and `replay` on real records | `score`, and its claims line |
| A marker, a prompt or a model in this folder | `markers`, `arena` | |

## Bars

A bar is something no good course of study fails. Passing them all proves nothing, so they are never added up. One fault is shown but fails nothing, and "never practised" is not judged until two days before the test.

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

- **It cannot tell you a change is good before anyone studies with it.** No pretend learner can. The one here agrees with published experiments because it was built to, and the sizes of most of its effects are assumed. It hears an explanation or it doesn't: it cannot tell a clear one from a dull one, get bored, or give up.
- **`compare` can rarely name a winner.** It needs two learners on the same course and the same papers. The better one can only prove what past papers let anyone check, so when four marks in ten are of a kind asked before, a learner who can do 90% of a paper beats one who can do 20% after about 50 study days, and never provably beats one who can do 30%. With one learner it can only say that a bar newly fails.
- **Each idea in a question counts as an equal part of its marks.** On questions that need several ideas at once, knowing half of them earns less in real life than it does here.
- **One learner on one course is not an experiment.** A score that rises between two dates also rises because more was studied. The one experiment that could show a change caused it is to toss a coin for which build teaches each new idea, in real study, and compare what stayed. About 240 drawn questions would show a gap of 15 points seven times in ten. Nothing here does that yet, because it means teaching a real learner with the version you doubt.
- **Most of a new paper is new.** The low end for a whole paper cannot pass the share that past papers let anyone check. More past papers raise that share. More study does not.
- **Help from outside is invisible.** If the learner asks another assistant and types the answer, it counts as theirs.
- **It covers what is on the plan.** A real question on something the plan never had is outside every range here, beyond the share set aside for what no past paper asked. The real mark, once it is in, is printed beside the range, and that is the only true check.
- **Someone with the learner's own computer can still rewrite the files.** Changing or swapping a draw is noticed, because each one must match the seed it came from. A whole record forged with care is not, and neither is help given outside the study window.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it. Nothing in this folder reads it.
