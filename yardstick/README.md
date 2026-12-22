# The yardstick

It answers two questions, and it keeps them apart.

- **What did this learner really gain?** `score` reads a real course and says how much of what keeps coming back from one real paper to the next the learner could do cold and alone, on questions the tutor did not choose. It answers with a range, and says "no verdict" until there is enough evidence for one.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

It never scores a lesson, a plan or a schedule by how it looks, and it never checks that an instruction was obeyed.

## How `score` measures

1. **Magnesium draws the question, not the tutor.** On the first message of a study day the engine draws one to three things the learner has already met, by lot (`src/record/lots.rs`), and with each one a real test question from the plan that it must be like. The tutor is told to set each one before anything new, in a case they have not seen, and to teach none of it first. What was drawn from, and with what chance, is written down before anyone answers.
2. **Two models mark the answer blind** (`marker.py`). They see the question, the answer, the pictures, everything said before it that day in any conversation, the whole of the last study day, and the most similar things from earlier days. They do not see the tutor's mark. Credit is the lower of their two marks. An answer earns nothing toward the low end when the step had been taught or given that day, when the question was easier than the test, or when it was one they had met.
3. **Credit goes to what the question stands for, not to what the plan calls it** (`score.py`, `panel.py`). Every part of every past paper has a fixed worth. For each real question noted on the plan, a model that is not told how the learner did says which past-paper parts turn on the same step. A right answer earns those parts and no others. Three broad plan entries with one easy question each once beat good teaching here. Now they earn what those three questions stand for.
4. **What nothing stands for counts as nothing.** If no question on the plan turns on the same step as a paper's part, that part is zero at the low end. So is everything never met and everything cut. A noted question that stands for no part is left out, so noting odd ones gains nothing.
5. **Only what keeps coming back can be proven.** Comparing past papers with each other shows which kinds of question were asked again. The 95% range covers those and nothing else: a learner who knows only what an old paper asked once has shown nothing about the next one. On the real papers tried here about four marks in ten were of a kind asked before.
6. **The rest is the arithmetic of a lottery** (`estimate.py`). A drawn question that was skipped, helped, or taught first counts as nothing for the low end, and so does a study day on which nothing was drawn. For the high end they count as everything.
7. **A score covers four weeks, counted back from the test.** Nobody picks the days, so nobody can pick the good ones or stop while ahead. A day on which questions were drawn only for another test counts as empty, and moving the date of the test can only make the stretch longer.

`score` prints an "at least" and an "at most" for the questions that keep coming back. Each is wrong at most one time in twenty, however the tutor behaves and however often you read it, because the only chance in it is the engine's own draw. Room is left for the markers' own mistakes: 3 points at the low end and 8 at the high end, more when the course has few kinds of question, and more when the markers had to throw many questions out.

For a whole new paper it prints only where the truth most likely lies, because nothing can prove what no paper has asked yet. That is a judgement. With good teaching its middle runs low, by about 10 points after two weeks and 20 after three months, because it trusts only half of what nobody could check. It is wide when the plan notes few real questions or when there are few past papers.

The range speaks about the days it covers. It is **not a forecast of the exam**: things fade after the last draw, and `score` says how old that draw is.

## How `trial` measures

It teaches three made-up courses (`courses/`) over five days in the real window, with the real tutor, planner and schedule, once for each build. The learner's words come from a model. What the learner knows does not: `pupil.py` holds it, so it knows which answers are wrong, and why.

- The learner starts with planted wrong beliefs and keeps answering by them until a reply sets them right.
- What they remember follows the curves of two published experiments (`arena.py`), and it fades between sessions. What they never met, they cannot do.
- Every pretend mind must agree with ten published comparisons (`published.py`), such as recalling over rereading, gaps over cramming, mixed practice over one kind at a time, and naming a mistake over only explaining. A test fails if one of them stops agreeing.
- If the tutor says something false and two readers confirm it, the learner believes it. If a wrong answer is let pass, it can stick.
- An answer from memory is worth more than one after a hint, a problem more than a fact, and three ideas in one short reply less than one idea.
- A second model reads each reply, without being told which build wrote it, and says what it taught, what it asked and whether it gave the step away. Those readers have an exam of their own (`readers.py`).
- Both builds meet the same learners with the same luck.

It compares seven things: what the learner could still do on the test day, and a month later; whether wrong answers were recorded as wrong and right ones as right; whether wrong answers were let pass; whether plain requests and the course's own conventions were followed; false statements; and whether drawn questions were set cold.

Nobody can shop for a good result:

- The trial picks its own lessons. Giving the same command again adds new ones to the old, and a loss once found is not taken back by more lessons.
- Every lesson's result is written to `.context/yardstick/trials.jsonl` in the main checkout as soon as it ends. Deleting the lesson files changes nothing.
- The changed build is also compared with every earlier build taught here, so small losses that add up are found.
- A lesson that falls by more than half is taught twice more on each side before anything is said.
- "No loss found" needs every course with every tutor. It says how big a loss could have gone unseen, how common a collapse could have, and how many other builds were tried and lost.

One run finds an average loss of 10 points about six times in ten when lessons differ by 10 points anyway, and one of 15 points nearly always. A second run finds the first about eight times in ten.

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
- **compare** says better, worse, or can't tell, for a whole paper. When it can't tell, it may still say that one learner has shown more of what keeps coming back. It says so only when the evidence would come up by luck less than one time in twenty, and no bar newly fails. It gives no verdict on two scores of the same course, on scores weighed by different papers, or on scores that cover different weeks of study.
- **trial** takes about an hour and a half. Finished lessons are kept, so it can be stopped and started.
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

A bar is something no good course of study fails. Passing them all proves nothing, so they are never added up. One fault is shown but fails nothing, and "never practised" is not judged until two days before the test, by the earliest date it was ever given.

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
- **`compare` can hardly ever name a winner on a whole paper.** It needs two learners on the same course and the same papers, and it can prove nothing about kinds of question no past paper asked twice. When those make up four marks in ten or more, it can't name one at all. When they make up two in ten, a learner who can do 90% beats one who can do 30% after about a month of study days, and never provably beats one who can do 50%. On what keeps coming back it is quicker: 90% against 50% takes about two weeks. With one learner it can only say that a bar newly fails.
- **Each idea in a question counts as an equal part of its marks.** On questions that need several ideas at once, knowing half of them earns less in real life than it does here.
- **One learner on one course is not an experiment.** A score that rises between two dates also rises because more was studied. The one experiment that could show a change caused it is to toss a coin for which build teaches each new idea, in real study, and compare what stayed. About 240 drawn questions would show a gap of 15 points seven times in ten. Nothing here does that yet, because it means teaching a real learner with the version you doubt.
- **More study cannot prove more of a new paper.** Only more past papers can, because they show more of what comes back.
- **Help from outside is invisible.** If the learner asks another assistant and types the answer, it counts as theirs.
- **It covers what is on the plan.** A real question on something the plan never had is outside every range here, beyond the share set aside for what no past paper asked. The real mark, once it is in, is printed beside the range, and that is the only true check.
- **Someone with the learner's own computer can still rewrite the files.** Changing or swapping a draw is noticed, because each one must match the seed it came from. A whole record forged with care is not, and neither is help given outside the study window.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it. Nothing in this folder reads it.
