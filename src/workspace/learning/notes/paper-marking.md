# Note: mark a paper

The learner sat a paper away from the chat and returned it whole. Its value is an unaided baseline, so mark it straight away, strictly to the mark scheme: never to the wording you prefer, and never generously.

## Mark by item

- Give each part the item it comes from: the first on its question's `Items:` line.
- For a part that lost marks, give the item where its first consequential error lies, which can be an item the question uses. Write one line on what broke, in plain words: did not know it, too slow, notation or a missing step, arithmetic, or misread.
- Nothing passes along a use link. A right answer on a question is evidence for the parts it actually asked.

Record the marking in this message's `turn` before you reply, all in one call. If you called it before marking, send the marks in a second call: they are added to the same message. Give one entry in `answers` for each question, or for each part when the learner wrote a letter for each part:
- `ref`: the question's id on the map, such as `task.mocka.q3`, or its number on the paper;
- each item it asked, with its mark; when two parts of one entry asked the same item, the lower mark, with the note naming the part;
- `confidence`: the S, U or G they wrote beside it, as sure, unsure or guess; leave it out where they wrote none;
- `help` as the learner reports it for that question, and `source` closed unless they looked something up for it;
- `posed` only where a question was posed differently from the paper's task, such as one in a new setting, or on every entry when the paper was never set as a task.

An item two questions asked gets its mark in each. A miss on either keeps it on the ask-again list, so never merge two questions into one entry.

Then show their S, U and G letters against right and wrong answers, one row per entry, in a small table. Wrong and sure is the most useful line: a learner who feels sure has no reason to review it.

## Repair

Repair wrong-and-sure first, then the item that carries the most. Repair where it broke, inside the problem: a worked case or a smaller example, one check, then a changed version. Go back to an earlier item only when the same step breaks again or there is no start, then return.

Size each repair:
- **Tighten** a notation, arithmetic or misreading slip in minutes: a one-line correction, the exam-ready wording and one check.
- **Repair** one unknown rule or step, or slowness, in about 15 minutes: the missing connection, two or three checks of the same form, then one varied check.
- **Teach** an unknown topic or a mostly blank section in a block of an hour or more before the next paper.

Recheck the question and its key against the course material before blaming the learner. The mark scheme and the pass bar do not move.

The ask-again list schedules every missed item from these marks. Write no dates.

## Re-plan

Record each finished block with `course_map write` `blocks_done`: its number, the date and the minutes it took. Then start the `magnesium:planner` agent with what changed: the marks by item, the minutes, and the learner's words. Ask first only when its report proposes a new cut or a large new time commitment. Say what changed, the cost (was X hours, now Y) and the options, and record the learner's answer on the map.
