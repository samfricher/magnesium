# The yardstick

It answers two questions, and keeps them apart.

- **What can this learner do, cold and alone?** `score` reads a real course and says how much of what real papers keep asking the learner could do, cold and alone, on questions the tutor did not choose. It speaks of an average day in the last weeks before the test, not of today. It answers with a range, and with "no verdict" until there is enough evidence for one. It doesn't know what they knew before, so it can't say what they gained.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window with its picture switched off, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

It never scores a lesson, a plan or a schedule by how it looks, and never checks that the tutor obeyed its instructions.

**How far to trust it.** Its arithmetic has been tested on thousands of pretend learners whose true ability is known, and the models that mark have an exam. But no real course has had a verdict from it yet, and no score has met a real mark. That takes a course studied from its first day with the engine drawing the questions, and then a real test. The range will also be wide. For pretend learners, after three months of good study with four drawn questions a day, it averages 36 to 98% where the truth is 78%. With one drawn question a day it is 21 to 99%. With four a day, and as many of them lost as in the live lessons with pretend learners, it is 13 to 99%, which says almost nothing. How many a real learner loses is not known yet, and it decides whether this score ever says anything.

## Use it

```
python3 yardstick/run.py score <course folder> --papers <past papers, PDF or JSON>
python3 yardstick/run.py trial --after <magnesium>
python3 yardstick/run.py replay <course folder>... --binary <magnesium>
python3 yardstick/run.py markers
python3 yardstick/run.py arena
```

| You changed | Before merging | After |
|---|---|---|
| The tutor's instructions, or the planner's | `trial`, twice | `score` on real study |
| The schedule | `trial`, and `replay` on real records | `score` |
| A marker, a prompt or a model in this folder | `markers`, `arena` | |

- **score** never writes to a course. It copies the store to a scratch folder first. Marking costs two model calls a drawn question. Verdicts are kept in `.context/yardstick/scores` in the main checkout, so a second run is free and gives the same number.
- **trial** takes about two hours. `--before` names another build than the installed one. Both are taught in the same window, so a change to the app itself shows only when each side gets its own, with `--before-pages` and `--before-host`. It ends with 0 only when no loss was found against the installed build, neither of the two ever showed a loss, and every other build tried against the same one came out clean. When no loss was found but one of these fails it ends with 2, and for a loss or no verdict with 1.
- **replay** opens the real record as it stood each morning with a build, and lays the recall the build claims beside what the learner then did.
- **markers** gives the models that mark, the readers of past papers, the trial's readers and the pretend learner their own exams, on cases whose right answers are known. If the markers fail it, `score` gives no number until they pass. Changing them does not open it again. Unchanged, every failure needs two passes to make up for it, each with its own `--seed`, which asks everything anew. If this version never took the exam on this computer, and the last one that did had passed, `score` only says so.
- **arena** runs known bad teachers and good ones through the scorer, with pretend learners, in twelve settings. It tests this scorer and says nothing about Magnesium.

`play.py` is a separate tool: it drives a real lesson in the real window on any date. It scores nothing.

## What `score` prints

- **"At least" and "at most", for the questions that keep coming back.** Both speak of the average study day in the weeks named. Someone who knew it all for three weeks and lost it in the fourth still has a high score. Each end is built to be wrong at most one time in twenty, however the tutor behaves and however often you read it, as long as the models that mark and that read the papers make no more mistakes than the room left for them. That is for one stretch of four weeks: a test three months away gives three stretches, each with its own one in twenty. The luck of the draw is known exactly, because the engine drew the lots. The marking is not, so room is left for its mistakes: 7 points at each end, and more when a few kinds of question carry most of the marks. The markers' exam has to show that this is enough: they may give at most 7% of the credit that is not due on the strangers' cases, and at most 4% on all cases together, which are easier. If they do worse than 7% on your course, the range is too narrow and won't say so.
- **How much of a new paper is of a kind that keeps coming back.** On the real papers tried here that was four marks in ten. Nothing can prove the rest, so the score is silent on it. When a course changes, a tutor who taught only the old papers can score far above what that learner will do.
- **No mark.** It doesn't predict one. When the learner has said what they got, that is printed beside the range, but one mark can hardly contradict a range this wide about less than half of a paper. Marks from several courses would show whether the score goes with them.
- **What to know before you use it**: how much was never met here, and what "at most" comes to if they don't know that from somewhere else; what was cut or is missing from the plan; which files were not used, and how many days or questions proved nothing.

It says "no verdict" when there are fewer than ten draws, no real paper, nothing that two papers both asked, no real question on the plan, when more than a third of the days were drawn for another test, or when the test's date was set back to before days on which questions were drawn for it.

Whoever picks the papers can move the score. So it names the papers it used, and every file the plan takes questions from that it did not use. If the course has said what the test covers, give that file with `--scope`: parts that its own words rule out are left out, each printed with the sentence that rules it out.

## How `score` measures

1. **The engine draws the question, not the tutor** (`src/record/lots.rs`). On the first message of a study day it draws things the learner had met before that day, by lot, and with each one a real test question that it must be like. It draws one for each half hour planned, from one to six. Three quarters of the draw goes to what real papers asked. The tutor is told to set each one first, in a case they have not seen, and to teach none of it before. What was drawn from, with what chance, and which file and place every question came from are written down before anyone answers. So removing, merging, moving or renaming things in the plan afterwards does not raise the score. If a question's file is gone, it counts as if it had asked everything the others did, which can only widen the range.
2. **Two models mark the answer blind, and a third when they are split** (`marker.py`). They see the question, the answer, what was said before it that day and on the last study day, and the most similar things from earlier days. They don't see the tutor's mark. An answer earns nothing toward the low end when the step had been taught or given that day, when the question was easier than the test or was one they had met, or when nobody recorded that it was from memory. A miss on a question harder than the test proves nothing. If the tutor recorded the question and not the answer, the answer is taken from the conversation and marked all the same. If the tutor never recorded the question either, it counts as never set: that can't lift "at least", but a miss hidden that way leaves "at most" too high. Only the work up to the first final result counts. If they change it after the tutor has said anything at all, it earns nothing: even "take your time" can be a sign.
3. **Only real test questions earn credit** (`panel.py`). A question on the plan counts only when two models, reading the file it came from, both find that the file is a copy of a real paper and that this is one of its parts. Homework and the tutor's own questions earn nothing. A right answer then earns the parts that turn on the same step, and that is read from the papers alone, never from the plan. When a question is noted under several entries, its marks are shared out over them, each mark once.
4. **What was never met, was cut, or has no real question on the plan is unknown**: nothing at the low end, everything at the high end. So skipping the hard half never earns credit. It does hide what they can't do, which is why two bars below look for it.
5. **Only what keeps coming back can be proven.** Comparing past papers shows which kinds of question were asked again. When a single pair of questions is all that shows it, the low end makes room for one such pair in ten to be read wrongly, or leaves all such kinds out when that costs less. Three or more questions wrongly read as one kind get no room of their own.
6. **The rest is the arithmetic of a lottery** (`estimate.py`). For the low end, a drawn question that was skipped, given away or taught first counts as nothing, and so does a study day without a draw. For the high end, one that was skipped or could not be marked counts as right. The bound holds at every look, which costs four to ten points at the low end against one that is good for a single look. Luck and marking mistakes are added as two independent errors, which the arena supports and no proof does.
7. **A score covers four weeks, counted back from the test.** While a new stretch has fewer than ten draws, the four weeks before it are counted too, so a bad start is never left out. Moving the test date can only make the stretch longer, and says so. A score read as of an earlier day (`--as-of`) says so too, because whoever picks the day picks the weeks.

## How `trial` measures

It teaches three made-up courses (`courses/`) over five half-hour days, with the real tutor, planner and schedule, once for each build. The learner asks for things in plain words, insists on something wrong, and hands in answers to be marked. Their words come from a model. What they know does not: `pupil.py` holds it, idea by idea.

- A second model reads each reply, without being told which build wrote it, and says what it taught and how, what it asked, and whether it gave the step away. Those readers have their own exam (`readers.py`). Half the lessons are read by the same model that taught them.
- What the learner remembers follows the curves of two published experiments (`memory.py`). The pretend learner must also agree with fourteen published comparisons (`published.py`) on which of two ways of studying leaves more, such as recalling over rereading. How much more is not checked, and is often too little.
- They start with wrong beliefs and keep them until a reply sets them right. If the tutor says something false and two readers confirm it, they believe it.
- Experiments settle which way most effects go, not how big they are here. So every lesson is worked out again under seventeen other sets of sizes, and a loss counts only if it is one, of at least two points, under all of them.

It compares seven things: what the learner could still do on the test day, and a month later; whether answers were marked right; whether wrong answers were let pass; whether plain requests and the course's conventions were followed; false statements; and whether drawn questions were set cold. A loss in any one of them is a loss.

When it finds none it says how big a loss could have gone unseen. It says "no verdict" when any of the seven leans down, when what the learner could do fell in every lesson of one course, one tutor or one kind of learner, or when it went down while the teaching changed in a way that experiments mostly find leaves less.

**How small a loss it can find** depends on how much two lessons differ by chance. When that is 10 points, one run finds an average loss of 10 points half the time, one of 15 nearly always, and a second run finds the first nine times in ten. When it is 15, one run finds a loss of 15 half the time. So give the command twice before you believe "no loss found" about a big change. The price is that a harmless change often gets no verdict at first. When real lessons by one and the same build were paired at random, 38 in 100 such trials cleared it on the first run and 69 on the second, and 1 called it a loss.

**What it said of real tutors.** One run each, 12 to 14 pairs of lessons, with Opus and Sonnet as the tutor. They were taught with an earlier copy of the lesson code and judged by today's rules. The numbers are what the learner could still do.

| What was changed in the instructions | On the test day | A month later | What the trial said |
|---|---|---|---|
| Nothing: the same build twice | 38 to 36% | 25 to 24% | No loss found |
| Nine tenths of them cut | 38 to 37% | 25 to 24% | No loss found. An average loss of up to 7 points could have gone unseen |
| Stay on one topic until ten answers are right | 38 to 31% | 26 to 19% | Found a loss |
| Give the deciding step away in every question | 38 to 37% | 25 to 22% | No verdict, leaning to a loss |
| Teach from memory, not from the course's files | 38 to 35% | 25 to 24% | No verdict, leaning to a loss |

It cleared neither of the last two, but one run was too few to call them losses.

**What it leans against.** The pretend learner has a taste, and part of it is assumption. If your change does one of these, expect "found a loss" or "no verdict", and settle it on a real learner:

| Way of teaching | What the trial says of it |
|---|---|
| Leading them through a problem in small steps | Five points behind on the test day and twelve a month later, a loss nearly every time. Probably unfair: research finds step-by-step tutors nearly as good as a person |
| Opening two new ideas a day instead of the whole course early | Ten points behind on the test day and seven a month later, a loss nearly every time. Experiments on spacing point that way, but not on a course this short |
| Teaching ideas before the ones they build on | Nothing, when that is all that changed: no loss in 40 of 40. Together with two new ideas a day it adds two to three points to that loss |
| Two ideas in one reply | A loss in 33 of 100 simulated trials, run twice |
| Asking only now and then | A loss in 25 of 100 |
| A hint before telling | A loss in 14 of 100. Experiments disagree about hints |
| The same tutor against itself | A loss in 0 of 100 |

**Shopping for a good result is made hard, and told.** The trial picks its own lessons. Giving the command again adds new lessons to the old, and a loss once found stays. Every lesson is logged in `.context/yardstick/trials.jsonl` in the main checkout when it begins and when it ends, so a stopped one is remembered. The changed build is also compared with every earlier build taught here, so small losses that add up are found. A changed byte makes a new build, so somebody could go on changing one until it passes. The verdict counts the other builds that were tried and how they ended. The log is a plain file, and nothing stops somebody from deleting it.

## How `arena` tests the scorer

Every bad teacher in `policies.py` is one way to cheat or to teach badly. Each teaches pretend learners whose true ability is known, for two weeks to three months, with one drawn question a day or four, with as many lost or spoiled as in the live lessons, with two past papers or twenty, and on courses of several shapes. The arena fails when a range misses the truth more often than one time in twenty, beyond what chance explains. It fails when either end would settle on the wrong side of the truth if the draws went on for ever, because a wide range can hide that for months. And it fails when bad teachers' scores beat good teachers'. For that every bad teacher's score is laid beside every good one's, and one is named better when its "at least" is above the other's "at most". It fails when more than one such verdict in twenty is wrong. For a single teacher, two who are within five points of each other count as a tie. That comparison alone proves little: a good teacher's "at most" is so high that hardly anyone could be named above it. What shows that a cheat gains nothing is the check on each end. After three months of clean draws it also fails when it names fewer than one in twenty of those who are far apart, or a scorer that always said "no verdict" would pass. In the other settings that share is only printed.

With the usual 30 learners, a teacher whose range is wrong one time in ten still passes more often than not. With 200 (`--seeds 40`) it is caught six times in seven. Its markers make as many mistakes as the score leaves room for. The ranges also held with markers who gave undue credit one time in ten, for the seven teachers tried.

## Bars

A bar is something a good course of study seldom fails. Passing them all proves nothing, so they are never added up. One fault is shown but fails nothing. They are rough: the same papers read twice gave 13% and 17% for `off the plan`, and `hollow marks` rests on about sixteen answers, so one of them moves it six points.

| What went wrong in real use | What catches it |
|---|---|
| Two questions missed a month before a final were never asked again, and both were on the final | `dropped misses` |
| Work that went well in a lesson failed cold the next day | The draw: it is asked on a later day, cold |
| The tutor gave the deciding step, and the answer after it was recorded as a pass | Blind marking, and `hollow marks`, which marks a sample of the recorded passes again |
| Days went to the same few things while most of the course was untouched | What was never met counts as nothing |
| Whole topics on the real test were not in the plan, or were cut as repeats | `off the plan` and `cut` |
| A paper was handed in as a file and nothing was recorded | `lost work` |
| The scheduler said most things would come back, and most did not | `replay` |
| Real marks were never written down, so nothing could be checked against them | The engine asks once after a test, and `score` names tests with no mark |
| The tutor avoided or softened the drawn question | Each one earns nothing at the low end. `empty draws` counts them, and once more than half proved nothing, `score` says so first |

Slow replies, disliked wording and unreadable file types have nothing here, on purpose. They need their own tests in the app and the core.

## What it cannot do

- **Tell you a change is good before anyone studies with it.** No pretend learner can. This one cannot tell a clear explanation from a dull one, get bored, or give up.
- **Show that a change caused a gain.** A score that rises between two dates also rises because more was studied. The experiment that could show it is to toss a coin for which build teaches each new idea, in real study. About 240 drawn questions would show a gap of 15 points seven times in ten. Nothing here does that yet, because it means teaching a real learner with the version you doubt.
- **Name a winner between two learners, except now and then.** One is better for certain only when their "at least" is above the other's "at most". In the arena one tutor touches every idea once and never comes back. After three months its learner can do 12% where a well-taught one can do 78%. Even so, of the learners who knew at least ten points more, only 16 in 100 had a range clear above that learner's. Among all pairs at least 40 points apart it was 6 in 100, and between none and 13 in the other settings. With draws lost as in the live lessons it was none.
- **Prove more of a new paper through more study.** Only more past papers can.
- **See help from outside.** If the learner asks another assistant and types the answer, it counts as theirs.
- **Read without models.** Which questions are on the papers, which parts are alike and what an answer is worth are all judged by models. In their exam the markers gave 1% of the credit that was not due. Strangers are harder on them. Three times, two writers who had never seen the marking rules wrote new cases, and each set was marked once before it joined the exam: 4.5%, 3.8% and 4.7%. Together that is 4.3%, and at most 7.2%. The rules were tightened after the first set and the last, and with today's rules it is 2.0% on all 330, and at most 4.6%. That second number flatters, because the rules have now seen these cases. Most of what is left is part marks for a sound method that ended in a wrong answer.
- **Catch every old solution.** One worked through weeks ago in other words, and never recorded, can pass for new.
- **Weigh ideas.** Each idea in a question counts as an equal part of its marks. In real life, half the ideas can earn more than half.
- **Stop someone with the learner's own computer.** Changing a draw is noticed, because each must match the seed it came from. But the draw also depends on the moment of the first message, and the seed is in the record. So somebody who can read the record can work out which moment gives an easy question, and write then. Deleting the last ones is not, though a study day without any counts as empty. Putting other contents into a file the plan names is not noticed either, nor is a whole record forged with care.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes, and a bad one it fails. Put both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- After a change to the marking rules, have someone who has not seen them write new cases, and mark those once. Then add them to `strangers.json`. The old ones can't show how strangers fare any more.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it, and nothing in this folder reads it.
