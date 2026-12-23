# The yardstick

It answers two questions, and keeps them apart.

- **What can this learner do, cold and alone?** `score` reads a real course and says what share of the marks real papers keep asking for the learner could earn, on questions drawn by lot. It speaks of an average day in the last weeks before the test, not of today, and it gives a range, or "no verdict" until there is enough evidence. It can't say what they gained, because it doesn't know what they knew before.
- **Did this change break anything?** `trial` teaches the same pretend learners with two builds, in the real window with its picture switched off, and says whether the second one lost something. It can find a loss. It can never show that two builds teach a person equally well.

Neither looks at how a lesson, a plan or a schedule reads. `trial` checks one thing the tutor was told to do: that drawn questions are set cold.

**How far to trust it.** The arithmetic has been tested on thousands of pretend learners whose true ability is known, and the models that mark have an exam. But no real course has had a verdict yet, and no score has met a real mark. The real tests on record were taken before the engine drew questions, so there is nothing to score them from. They do show how hard this is: on four of them the last practice paper missed the real mark by 26 points on average, and simply guessing the usual mark missed by 7. That takes a course studied from its first day with the engine drawing the questions, and then a real test. Expect wide ranges. With pretend learners, after three months of good study:

| Drawn questions a day | Range, on average | Truth |
|---|---|---|
| Four | 38 to 99% | 81% |
| One | 24 to 99% | 78% |
| Four, with as many lost as in the live lessons | 15 to 99% | 81% |

Magnesium draws one question for each half hour of the plan's next block, at least one and at most six a day. So a plan made of blocks under an hour gets the second row.

How many of several draws in one day come out usable is hardly known. In the one live lesson with four, one did. Two came from the same old exam question, and one answer never counts for two draws. The other was asked together with a second topic.

The last row says almost nothing. How many a real learner loses is not known yet, and it decides whether this score ever says anything.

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

- **score** never writes to a course. Run `markers` once first: until this version has passed its exam on your computer, the score comes with a warning. A past paper is a PDF, or JSON that holds `{"name": ..., "parts": [{"id": ..., "marks": ..., "asks": ...}]}`. The course map needs those papers' questions on it, each linked to the ideas it uses, as the planner writes them. Without that nothing can earn credit. Leave those files as they are: once a question from one has been drawn, a file that is gone or has changed earns nothing. The first run costs a few model calls for each past paper, up to three for each drawn question, and up to three for each of at most 32 recorded passes that it marks again. A second run is free.
- **trial** needs the app's pages and its hidden window, built once with `cd app && npm ci && npm run build && cargo build -p mg-headless`. It takes about two hours, and compares with the installed build unless `--before` names another. If the app itself changed, give each side its own window with `--before-pages` and `--before-host`. It ends with 0 only when no loss was found against the installed build, everything it needs is settled, nothing in its log speaks against either build, and the rules of the verdict are the same as when the two were last compared. "No loss found" with something in the log against it ends with 2, and a loss or no verdict with 1.
- **replay** lays the recall a build claims on each past morning beside what the learner then did.
- **markers** gives every model used here its exam. If the markers fail, `score` gives no number until they pass, and changing them does not open it again.
- **arena** runs known bad teachers and good ones through the scorer. It tests the scorer and says nothing about Magnesium.

`play.py` is a separate tool. It drives a real lesson on any date and scores nothing.

## Reading a score

- **"At least" and "at most"** are each built to be wrong at most one time in twenty, however the tutor behaves and however often you look, as long as the markers make no more mistakes than the room left for them, and their mistakes have nothing to do with the luck of the draw. That room is 8 points at the low end and 7 at the high end, and more when a few kinds of question carry most of the marks. The markers' exam must show at most 7% undue credit on cases by strangers. If they do worse than 8% on your course, the range is too narrow and won't say so.
- **How much of a new paper keeps coming back.** Nothing can prove the rest, so the score is silent on it. This number is weak. On the one real course with several papers it was 27%. With each of its five papers left out in turn, the other four said that 19% of it would be of a kind they had asked twice, and none was. Those were midterms and a final, which seldom ask the same things. So give it papers of the same sort of test; it says so when they are unlike.
- **No mark is predicted.** If one is on the record it is printed, and proves nothing about the score.
- **Whoever picks the papers can move the score.** So it names those it used, and every file the plan takes questions from that it did not. A file given with `--scope` can rule parts out, and each is printed with the course's own sentence.

## How `score` measures

1. **The engine draws the question** (`src/record/lots.rs`). On the first message of a study day it draws, by lot, things met before that day, and for each a real test question it must be like. Everything it drew from is written down before anyone answers, so changing the plan afterwards can't raise the score. The tutor words the question, and the markers judge whether it is as hard as the real one.
2. **Two models mark blind, and a third when they are split** (`marker.py`). They never see the tutor's mark. An answer earns nothing when the step was taught or given that day, when the question was easier than the test or met before, or when it wasn't from memory. Nothing they change after the tutor has spoken earns anything.
3. **Only real test questions earn credit** (`panel.py`). Two models must find the question in a real paper.
4. **What nobody knows counts against both ends.** Anything never met, cut, skipped, spoiled or not on the plan is nothing at the low end and full marks at the high end. So is a study day without a draw.
5. **The rest is the arithmetic of a lottery** (`estimate.py`). Luck and marking mistakes are combined as two independent errors. The arena supports that, and no proof does. Adding them up instead would be safe without it, and would cost another 16 points at the low end.
6. **A score covers four weeks, counted back from the test**, and the four before while there are fewer than ten draws. Moving the test, or setting its date late, can only add days. Days drawn for another test are left out only when that test was over first, and that is printed.

## How `trial` measures

It teaches three made-up courses over five half-hour days with the real tutor, planner and schedule, once for each build. The learner asks in plain words, insists on something wrong, and hands in answers. A second model says what each reply taught and asked, without knowing which build wrote it. What the learner then knows follows the curves of two published experiments, and agrees with fourteen published comparisons on which of two ways of studying leaves more. How much more is assumption, so a loss counts only if it is at least two points under each of eighteen sets of sizes.

It compares seven things: what the learner could still do on the test day and a month later, right marks, mistakes put right, plain requests followed, false statements, and drawn questions set cold. A loss in any one is a loss. A lean in any one is "no verdict", and so is a range too wide to rule out a loss of 15 points, except for drawn questions set cold, which so few lessons can't settle.

**Give the command twice before you believe "no loss found".** One run finds an average loss of 10 points about half the time and one of 15 nearly always, when two lessons differ by 10 points by chance. The price is that harmless changes often get no verdict. When real lessons by one build were paired at random, the trial cleared 28 in 100 on the first run, 72 on the second and 78 on the third, and called 1 a loss.

**What it said of real tutors**, in 12 to 14 pairs of lessons with Opus and Sonnet teaching. The numbers are what the learner could still do. All five rows share the same lessons by the normal build, so if those were lucky or unlucky, every row leans the same way.

| What was changed in the instructions | On the test day | A month later | What the trial said |
|---|---|---|---|
| Nothing: the same build twice | 38 to 36% | 25 to 24% | No verdict: requests followed was not settled |
| Nine tenths of them cut | 38 to 37% | 25 to 24% | No loss found. Up to 7 points could have gone unseen |
| Stay on one topic until ten answers are right | 38 to 31% | 26 to 19% | Found a loss |
| Give the deciding step away in every question | 38 to 37% | 25 to 22% | No verdict, leaning to a loss |
| Teach from memory, not from the course's files | 38 to 35% | 25 to 24% | No verdict, leaning to a loss |

Two of these were run a second time, with 12 new pairs of lessons each:

- **Nine tenths of the instructions cut:** no loss found again. With both runs together, a loss of up to 6 points could have gone unseen.
- **The deciding step given away:** no verdict again. What was left a month later fell from 25 to 21% over both runs. So two runs did not catch a tutor who was told to do this in every question, and did it in about six of ten.

**What it leans against.** The pretend learner has a taste, and part of it is assumption. Settle these on a real learner:

| Way of teaching | Called a loss, in 100 simulated trials of two runs each |
|---|---|
| Leading them through a problem in small steps. Probably unfair: research finds step-by-step tutors nearly as good as a person | 99 |
| Two new ideas a day instead of the whole course early | 99 |
| Two ideas in one reply | 26 |
| Asking only now and then | 17 |
| A hint before telling | 8 |
| Ideas before the ones they build on | 0: it can't see that mistake |
| The same tutor against itself | 1 |

**Trying again until it passes** is made hard, and told. Lessons add up, a loss once found stays, each build is also compared with every earlier one, and the verdict counts the other builds that were tried. The log is a plain file, and anyone can delete it.

## How `arena` tests the scorer

Each bad teacher in `policies.py` is one way to cheat or to teach badly, on pretend learners whose true ability is known. The arena fails when:

- A range misses the truth more than one time in twenty, beyond chance.
- Either end would settle on the wrong side of the truth if the draws went on for ever. A wide range can hide that for months.
- More than one in twenty of its comparisons between a good and a bad teacher names the wrong one. This proves little by itself. A good teacher's "at most" is so high that hardly anyone could be named above it. So the comparison also names a winner when that end would be lower if what was never met is not known, and nearly all of its verdicts are of that kind.
- After three months, a good teacher's range is more than 75 points wide on average. Then the score says too little.
- Good teachers with at least 45 days fail the bars more than half the time.
- A draw does not match its seed.

It plays the engine's draw in Python. That the two draw alike is tested in `tests/it/yardstick.rs`.

With the usual 30 learners, a range that is wrong one time in ten still passes more often than not. With `--seeds 40` it is caught six times in seven.

## Bars

A bar is something a good course of study seldom fails. Passing them proves nothing, and they are never added up. They are rough: the same papers read twice gave 13% and 17% for `off the plan`.

| What went wrong in real use | What catches it |
|---|---|
| Questions missed a month before a final were never asked again, and were on it | `dropped misses` |
| Work that went well in a lesson failed cold the next day | The draw |
| The tutor gave the deciding step, and the answer after it was recorded as a pass | Blind marking, and `hollow marks`, which marks a sample of recorded passes again |
| Days went to the same few things while most of the course was untouched | What was never met counts as nothing |
| Topics on the real test were not in the plan, or were cut from it | `off the plan` and `cut` |
| A paper was handed in as a file and nothing was recorded | `lost work` |
| The scheduler said most things would come back, and most did not | `replay` |
| Real marks were never written down | The engine asks once after a test, and `score` names tests with no mark |
| The tutor avoided or softened the drawn question | It earns nothing. `empty draws` counts these, and `score` says so first when they are most of them |

## What it cannot do

- **Tell you a change is good before anyone studies with it.** The pretend learner can't tell a clear explanation from a dull one, get bored, or give up.
- **Show that a change caused a gain.** A score also rises because more was studied. A coin toss for which build teaches each new idea, in real study, could show it: about 240 drawn questions would show a gap of 15 points seven times in ten. Nothing here does that yet, because it means teaching a real learner with the version you doubt.
- **Tell two learners apart, except now and then.** In the arena, one tutor touches every idea once and never comes back. After three months its learner earns 25% where a well-taught one earns 81%. Of all pairs of learners at least 40 points apart, 5 in 100 had ranges that said so, between none and 12 in the other settings, and none with draws lost as in the live lessons.
- **See help from outside.** An answer from another assistant counts as theirs.
- **Read without models.** Three times, two writers who had never seen the marking rules wrote new cases, and each set was marked once. The markers gave 4.3% undue credit, and at most 7.2% by the numbers. With today's rules, which have now seen those cases, it is 2.0% and at most 4.6%. In live lessons, eight answers came from someone who was wrong or didn't know. Three earned part marks, 1.25 marks in all. Read by hand, each was fair.
- **See a miss that was never recorded.** It counts as skipped, so "at least" can't rise, but "at most" stays too high. An old solution that was never recorded can also pass for new.
- **Stop someone with the learner's own computer.** Changing a draw is noticed. Timing the first message to get an easy one, deleting the last draws, swapping a file's contents, or forging a whole record with care is not.

## Rules for changing it

- A new check needs a real failure behind it, a good course it passes and a bad one it fails, both in `tests/`.
- A way to cheat becomes a teacher in `policies.py` or a case in `gold.py`, and stays there.
- After a change to the marking rules, have someone who has not seen them write new cases, and mark those once. Then add them to `strangers.json`.
- Nothing here may read the tutor's own marks as evidence that something was learned.
- `heldout/` is sealed. `lock.py` notices any change to it, and nothing in this folder reads it.
