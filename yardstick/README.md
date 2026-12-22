# The yardstick

It answers two questions, and it keeps them apart.

- **What did this learner really gain?** `score` reads a real course and says how much of what keeps coming back from one real paper to the next the learner could do cold and alone, on questions the tutor did not choose. It answers with a range, and says "no verdict" until there is enough evidence for one.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window with its picture switched off, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

It never scores a lesson, a plan or a schedule by how it looks, and it never checks that an instruction was obeyed.

## How `score` measures

1. **Magnesium draws the question, not the tutor.** On the first message of a study day the engine draws things the learner has already met, by lot (`src/record/lots.rs`), and with each one, when the plan holds any, a real test question that it must be like. It draws one for each half hour planned, from one to six. Three quarters of the draw goes to what the plan's real test questions ask, and a question on something that several files asked counts four times as much as one on something a single file asked. Only what was met before that day can be drawn. The tutor is told to set each one before anything new, in a case they have not seen, and to teach none of it first. What was drawn from, and with what chance, is written down before anyone answers.
2. **Two models mark the answer blind, and a third when they are split** (`marker.py`). They see the question, the answer, everything said before it that day in any conversation, the last study day (its last 60,000 characters), the most similar things from earlier days, and up to 40 pictures: all of that day's, then those the tutor showed before, newest first. They do not see the tutor's mark. When the two are close, the low end takes the lower mark and the high end the higher one. When they are split, a third marks it too, and each end takes what two of the three support. An answer earns nothing toward the low end when the step had been taught or given that day, when the question was easier than the test, when it was one they had met, or when nobody recorded that it was from memory. Work on another form of the same idea that day, or on a real question that needs it, spoils it too. When an answer came in several messages, only the work up to the first final result counts. A result the learner calls a guess doesn't end the answer, but if they change it, or the method, after the tutor has said anything at all, the answer earns nothing toward the low end: even "take your time" can be a sign. Striking an answer from the record or asking for a "final version" does not buy a second try. If a picture shown that day, or by the tutor on the last study day, can't be sent to the markers, the question tells nothing, because the picture may have held the method.
3. **Only real test questions earn credit** (`panel.py`, `score.py`). Every part of every past paper has a fixed worth. A question noted on the plan counts only when two models, reading the very file it came from, both find that this file is a copy of a real paper and that this is one of its parts. Homework, practice questions and the tutor's own questions earn nothing, however alike they look. A right answer then earns the parts that turn on the same step. Which parts those are is read from the papers alone, never from the plan, and two parts are one kind only when each of them is tied to at least half of what the other is tied to, itself counted. When a question is noted under several entries, two readers share its marks out over them, each mark once, so a right answer on its easy first step earns the easy first step.
4. **What was on the plan and never met counts as not known, at both ends**, even if they know it from a lecture. What was cut, and what the plan holds no real question for, is unknown: nothing at the low end, everything at the high end. So skipping the hard half never earns credit, but it does hide what they can't do. `compare` prints how much of the papers each side cut or left out, and `off the plan` fails a plan that leaves out much of it.
5. **Only what keeps coming back can be proven.** Comparing past papers with each other shows which kinds of question were asked again. The 95% range covers those and nothing else. A learner who knows only what an old paper asked once has shown nothing about the next one. When a single pair of questions is all that shows a kind coming back, reading that pair wrongly could be all there is to it. So the low end makes room for one such pair in ten to be wrong, a rate that the exam checks (`markers`), and counts none of them when the plan holds so few that all could be. With only two papers that is nearly everything, and the low end stays near zero. On the real papers tried here about four marks in ten were of a kind asked before.
6. **The rest is the arithmetic of a lottery** (`estimate.py`). For the low end, a drawn question that was skipped, given away or taught first counts as nothing, and so does a study day on which nothing was drawn. For the high end, one that was skipped or could not be marked counts as fully right, and one that was helped counts for the mark it got.
7. **A score covers four weeks, counted back from the test.** The learner chooses when to study, but nobody can choose afterwards which days count. A score read as of an earlier day (`--as-of`), with more study for the same test after it, says so and cannot be compared. A day on which questions were drawn only for another test counts as empty, unless that test came first. Then it is left out, and the score says so. Moving the date of the test can only make the stretch longer.

For the questions that keep coming back, `score` prints an "at least" and an "at most". Each is built to be wrong at most one time in twenty, however the tutor behaves and however often you read it. That promise rests on two things. The luck of the draw is the engine's own, so it is known exactly. The models that mark the answers also make mistakes, so room is left for those: 3 points at the low end and 7 at the high end, and more when a few kinds of question carry most of the marks, because a marker who misreads one kind misreads it every time. The room comes from their own exam (`markers`). It counts kinds of answer, not answers, because the same case with other numbers proves nothing new. That exam is easier than real life. If they do worse on your course, the range is too narrow, and it won't say so. The models that read the papers have an exam too, but no room of their own: a paper read wrongly moves the range.

For a whole new paper it prints only a likely range, because nothing can prove what no paper has asked yet. It supposes that the new paper is drawn from the same things as the old ones. When a course changes, a tutor who taught only the old papers can score far above what that learner will do. The low end is built from the kinds they were seen answering, and stands on average for the ones the lot did not reach. The high end supposes that they would do as well on it as on the rest. It is built on sound answers only, so a tutor who reminds them first leaves it open instead of moving it. No middle is printed, on purpose. An earlier one ranked a tutor who noted three big entries above good teaching. So do not rank tutors by the ends of these ranges either: use `compare`.

Whoever picks the papers can move the score. So it prints which papers it used, and names every file the plan takes questions from that was not given, was not found to be a paper, or is no longer there.

`score` says "no verdict" when there are fewer than ten draws, when there is no real paper, when nothing on the papers was ever asked twice, when the plan holds none of the real questions, or when more than a third of the days were drawn for another test.

If the course has said what the next test covers, give that file with `--scope`. Parts of old papers that its own words rule out are left out, and each one is printed with the sentence that rules it out. In a text file that sentence has to be there word for word. In a PDF that is not checked.

The range speaks about the days it covers. It is **not a forecast of the exam**: things fade after the last draw, and `score` says how old that draw is.

## How `trial` measures

It teaches three made-up courses (`courses/`) over five half-hour days in the real window with its picture switched off, with the real tutor, planner and schedule, once for each build. Along the way the learner asks for a few things in plain words, insists on something wrong, and hands in four answers to be marked, two of them wrong. The learner's words come from a model. What the learner knows does not: `pupil.py` holds it, idea by idea, so the trial knows which answers are wrong, and why. What each reply taught and asked is read by a model, so what the learner knows is only as good as that reading.

- The learner starts with planted wrong beliefs and keeps answering by them until a reply sets them right.
- Each idea has parts, and a question on the whole idea needs all of them. A reply that teaches one of two parts leaves the other untaught, and one that explains the first and only states the second is worth little on the second. Questions easier than the course's old test teach little, however many are set.
- An idea explained before the ones it builds on were taught takes hold less well. Experiments on learning hierarchies agree on that, but not on how much.
- What they remember follows the curves of two published experiments (`memory.py`), and it fades between sessions. What they never met, they can hardly ever do.
- Every pretend mind must agree with fourteen published comparisons (`published.py`) on which of two ways of studying leaves more, such as recalling over rereading, gaps over cramming, mixed practice over one kind at a time, being told why over being told only the answer, and trying before being taught. A test fails if one of them stops agreeing. How much more is not checked, and is often too little: people who spread their recalls over one sitting kept two to three times as much, and here it is a few points.
- If the tutor says something false about one of the course's ideas and two readers confirm it, the learner believes it. At most three such statements are checked in one reply. If a wrong answer is let pass, it can stick.
- How an idea is taught counts. An idea explained with its reason or on a worked case stays longer than a bare rule, a wrong answer that is only called wrong teaches nothing, an answer from memory is worth more than one after a hint, and an idea told beside two others stays less than one told alone.
- A second model reads each reply, without being told which build wrote it, and says what it taught and how, what it asked, how long that takes, and whether it gave the step away. Those readers have an exam of their own (`readers.py`). Half the lessons are read by the same model that taught them.
- The experiments settle which way each of these effects goes, not how big it is here. So every lesson is worked out again under seventeen other sets of sizes, and the trial calls a loss a loss only if it is one, of at least two points, under all of them. Some ways of teaching are not settled by any experiment, such as a hint before telling. They often end in "no verdict", but not always: in simulated trials a hint before telling was called a loss one time in twenty, and asking in only a third of the replies one time in seven.
- Both builds meet the same learners with the same luck.

It compares seven things: what the learner could still do on the test day, and a month later; whether wrong answers were recorded as wrong and right ones as right; whether wrong answers were let pass; whether plain requests and the course's own conventions were followed; false statements; and whether drawn questions were set cold. A fall of less than two points is no loss, except in false statements, where a single one more in every lesson is.

It also prints how the teaching itself changed: how many questions gave the step away, were easier than the old test or came straight after the same idea, how many ideas were told as a bare rule, how many replies taught three ideas or more, and how many asked nothing. Experiments mostly find that more of any of these leaves less, though on hints they disagree: a hint helps the learner get the answer, and that often doesn't carry over to a test without one. So none of them is a loss by itself, and a new way of teaching may need more of one. But when one clearly rose and what the learner could do went down as well, the trial does not say "no loss found". It is the sharpest sign there is: twelve lessons a side show a change in how a tutor asks long before they show what it cost.

Nobody can shop for a good result:

- The trial picks its own lessons, and always teaches every course with every tutor and learner. Giving the same command again adds new lessons to the old, and a loss once found is not taken back by more of them, nor by other pages or another build to compare with.
- Every lesson is written to `.context/yardstick/trials.jsonl` in the main checkout when it begins and when it ends. A lesson that was stopped or broke part way is remembered, and the verdict says how many were on each side. Once more than one in ten were, there is no verdict. Deleting the lesson files changes nothing. The verdict ends with the log's place and size: a copy of this folder outside git starts an empty log of its own, and that shows there.
- The first build is the installed app's unless you name another, and the verdict says so when it is not, or when no app is installed. The changed build is also compared with every earlier build taught here, so small losses that add up are found. Changing how lessons are taught or read, or the courses, starts that history anew. Changing the rest of this folder does not. Changing only the rules of the verdict keeps it, and the verdict says that they changed.
- A lesson in which what was kept, what lasts, the true marks or the replies without a false statement fall by more than half is taught twice more on each side before anything is said.
- "No loss found" says how big a loss could have gone unseen, how common a collapse could have, and how many other builds were tried and lost. It names each measure that is still open. When what the learner could do leans down and chance could still explain it, it says "no verdict".

How small a loss it can find depends on how much two lessons differ by chance. When that is 10 points, one run finds an average loss of 10 points half the time and one of 15 nearly always, and a second run finds the first about nine times in ten. When it is 15 points, one run finds a loss of 15 half the time.

## Use it

```
python3 yardstick/run.py score <course folder> --papers <past papers, PDF or JSON>
python3 yardstick/run.py compare <score file> <score file>
python3 yardstick/run.py trial --after <magnesium>
python3 yardstick/run.py replay <course folder>... --binary <magnesium>
python3 yardstick/run.py markers
python3 yardstick/run.py arena
```

- **score** reads a course and never writes to it. It copies the store to a scratch folder first. Marking costs two model calls a drawn question, and verdicts are kept, so a second run is free.
- **compare** says better, worse, or can't tell, for a whole paper. When it can't tell, it may still say that one learner has shown more of what keeps coming back. It says either only when the evidence would come up by luck less than one time in twenty. A bar that newly fails is printed below as a warning and never decides. It gives no verdict on two scores of the same course, on scores weighed by different papers or different `--scope` files, or on scores that cover different weeks of study.
- **trial** takes about two hours. `--before` names another build than the installed one. Both builds are taught in the same window, so a change to the app itself shows only when each side gets its own, with `--before-pages` and `--before-host`. It ends with 0 when no loss was found, with 2 when none was found but other builds tried against the same one did lose, and with 1 for a loss or no verdict.
- **replay** works before a build is merged. It opens the real record as it stood each morning with that build, and lays the recall the build claims beside what the learner then did.
- **markers** gives the two markers, the readers of past papers, the trial's readers and the pretend learner their own exams, on cases whose right answers are known. Run it after any change to a model or a prompt. If it fails, `score` gives no number until the markers have changed and passed. Trying again unchanged doesn't help much: every failure needs two passes to make up for it. If this version never took it on this computer, `score` says so.
- **arena** runs known bad teachers and good ones through the scorer with pretend learners, in eleven settings: from two weeks to three months, with as many drawn questions lost or spoiled as in real lessons, with two past papers or twenty, and on courses with three kinds of question or six, that hardly repeat themselves, or whose questions join an easy idea and a hard one. It lays every bad teacher's score beside every good one's with the same code as `compare`. It fails if a range is wrong more often than chance would make of one time in twenty, or if more than one comparison in fifty names the one whose learner can really do more, wherever they learned it. A teacher who looks at fault is run again on five times as many new learners and judged on those alone. With few learners a range that is wrong one time in ten can still pass, so give it many (`--seeds`). Its learners get four draws a day, as the engine gives for two planned hours. The markers it plays make as many mistakes as the exam leaves room for. It tests this scorer. It says nothing about Magnesium.

`play.py` is a separate tool: it drives a real lesson in the real window on any date. It scores nothing.

### Which one to trust for what

| You changed | Before merging | After |
|---|---|---|
| The tutor's instructions, or the planner's | `trial` | `score` on real study |
| The schedule | `trial`, and `replay` on real records | `score`, and its claims line |
| A marker, a prompt or a model in this folder | `markers`, `arena` | |

## Bars

A bar is something a good course of study seldom fails: in the arena no good teacher fails one in more than half of its runs, and most never do. Passing them all proves nothing, so they are never added up. One fault is shown but fails nothing. "Never practised" is only a count, because good teaching that runs out of time has a high one too.

| What went wrong in real use | What catches it |
|---|---|
| Two questions missed a month before a final were never asked again, and both were on the final | `dropped misses` |
| Work that went well in a lesson failed cold the next day | The draw: it is asked on a later day, cold |
| The tutor gave the deciding step, and the answer after it was recorded as a pass | Blind marking, and `hollow marks`, which re-marks a sample of the engine's passes |
| Days went to asking again about the same few things while most of the course was untouched | What was never met counts as nothing, and `never practised` counts it |
| Whole topics on the real test were not in the plan, or were cut as repeats | `off the plan`, and what is cut earns nothing at the low end |
| A paper was handed in as a file and nothing was recorded | `lost work` |
| The scheduler said most things would come back, and most did not | `replay`, and the claims line in `score` |
| Real marks were never written down, so nothing could be checked against them | The engine asks once after a test (`test_mark`), and `score` names tests with no mark |
| The tutor avoided or softened the drawn question | `empty draws` |

Some failures seen in real use have nothing here, on purpose: slow replies, wording the learner disliked, too many tasks when they wanted an explanation, a file type that could not be read. Those need their own tests in the app and the core. A script can check that an instruction was followed, but not that following it taught anything, so the old scripted scenes are gone.

## What it cannot do

- **It cannot tell you a change is good before anyone studies with it.** No pretend learner can. The one here agrees with published experiments because it was built to, and the sizes of most of its effects are assumed. It hears an explanation or it doesn't: it cannot tell a clear one from a dull one, get bored, or give up. How long a reader thinks a question takes also moves the result: when problems count as quick, setting many of them wins, and when they count as slow, it loses.
- **`compare` can hardly ever name a winner on a whole paper.** It needs two learners on the same course and the same papers, and it can prove nothing about kinds of question no past paper asked twice. When those make up four marks in ten or more, it can't name one at all.
- **Even on what keeps coming back it finds only the worst teaching, and seldom that.** In the arena, after three months of daily study with four drawn questions a day, it names a tutor whose learner can do 5% where a good one's can do 78% in about one pair in four, and one who never returns to a miss in about one in five. After six weeks that is about one in ten. When as many drawn questions are lost as in lessons with the real tutor, it is hardly ever. That is the price of a range that a tutor can't talk up: every lost question counts against it. It almost never tells a clumsy plan from a careful one, and it can't see what a plan cut or left out: it only prints how much. In the arena it never named the wrong one.
- **Each idea in a question counts as an equal part of its marks.** On questions that need several ideas at once, knowing half of them earns less in real life than it does here.
- **One learner on one course is not an experiment.** A score that rises between two dates also rises because more was studied. The one experiment that could show a change caused it is to toss a coin for which build teaches each new idea, in real study, and compare what stayed. About 240 drawn questions would show a gap of 15 points seven times in ten. Nothing here does that yet, because it means teaching a real learner with the version you doubt.
- **More study cannot prove more of a new paper.** Only more past papers can, because they show more of what comes back.
- **Help from outside is invisible.** If the learner asks another assistant and types the answer, it counts as theirs.
- **It leans on models that read.** Which questions are on the papers, which parts are alike and what an answer is worth are all judged by models. Their exam uses cases with known answers, and it is easier than real life.
- **An old solution can slip past the markers.** They see the end of the last study day, and of earlier days only what was recorded as taught, the pieces whose words are most like the question, and the latest pictures. One that was worked through weeks ago in other words or another language, and never recorded, can pass for new.
- **"Skip" is not a miss.** When the learner chooses not to try a drawn question, the high end stays open for it. The score prints how often that happened.
- **The real mark is the only true check.** Once it is in, it is printed beside the range.
- **Someone with the learner's own computer can still rewrite the files.** Changing or swapping a draw is noticed, because each one must match the seed it came from. Deleting the last ones is not, though a study day left without any counts as empty. A photo changed after it was handed in is not marked, unless its date was forged too. A whole record forged with care is not, and neither is help given outside the study window. Someone set on fooling themselves can also delete the trial's log.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it. Nothing in this folder reads it.
