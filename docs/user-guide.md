# Using Magnesium

Magnesium helps your usual assistant teach understanding you can use independently. It draws on your materials, current work, and prior learning to choose what to explain, practise, and revisit. Workspace-local memory preserves descriptions of your understanding and difficulties, backed by your original attempts, so the tutor can build on them across conversations.

## Set up a study folder

[The install guide](install.md) tells your coding agent how to build Magnesium and set up a study folder. To set up another, run `magnesium init /path/to/your/course`, or run `magnesium init` from that folder. Initialization creates private `.magnesium` state and installs the packaged teaching instructions; in an existing Git repository, it adds `.magnesium` to local exclusions. Your study materials stay in place. Subfolders share its memory unless you initialize a separate workspace inside one. Incompatible learner data is preserved and rejected without migration.

The study window calls a study folder a **space**. Home lists your spaces, and each space has its own page with its sessions, your work, its papers and its material.

Magnesium is built and tested for Claude Code. Its learner record, files and tools are open to any agent, but the lesson hooks, the skills and the plan templates work only in Claude Code. An adapter for another agent is separate work.

- **Claude Code:** initialization sets up Magnesium's Claude plugin for this folder only. The CLI and the desktop app read the same files.
  - It copies the plugin to Magnesium's per-user data directory.
  - It declares that copy as the `magnesium` plugin source in your Claude user settings (`~/.claude/settings.json`, or `$CLAUDE_CONFIG_DIR`). That declaration turns Magnesium on nowhere.
  - It turns the plugin on only in this folder's `.claude/settings.local.json`.
  - In that file, it also adds Magnesium's permission rules to `permissions.allow`. Magnesium then runs in this folder without permission prompts.
  - `mcp__plugin_magnesium_magnesium__*` allows Magnesium's tools. A `Read` rule allows reads of the copied plugin, where the skills keep their templates. `Skill(magnesium:...)` rules let Magnesium's skills start without a prompt.
  - `Bash(magnesium digest)` allows the read-only command that `/magnesium:help` runs.
  - Claude Code applies `ask` and `deny` rules before `allow` rules. Initialization does not change those two lists.
  - To be asked before Magnesium's tools run, put `mcp__plugin_magnesium_magnesium__*` under `permissions.ask`. To block them, put it under `permissions.deny`.
  - To turn Magnesium off in one folder, set `"magnesium@magnesium": false` in that file. Initialization keeps that choice.
  - Start a new Claude Code session in the folder afterwards, and type `/magnesium:learn` there to turn Magnesium on. Keep `magnesium` on `PATH`.
- **After upgrading Magnesium:** run `magnesium init --upgrade-instructions` once in each study folder, then start a new session. It does everything `magnesium init` does, including the plugin refresh and permission rules above. It also switches the folder to the new teaching instructions. Until you switch it, a folder keeps the instructions it was set up with, and a newer `magnesium` serves only its own. So the tutor reports Magnesium's instructions as unavailable, and plain `magnesium init` stops with an error there. The switch happens only if the old instructions were not edited. It keeps the old files and leaves learner history untouched.
- **What the tutor is told during a lesson:** in Claude Code in a terminal, the tutor gets Magnesium's teaching guidance once, with its first record of the conversation, and loads it again after Claude Code compacts the conversation. Each of your messages then reaches it with facts only: the task open now, answers only when you asked for it, the quick checks due, and the ideas you were sure of, got wrong and have not passed since. It is given no running clock. Nothing caps a reply's length: an explanation you asked for is given whole. The study window works the same way with either engine: Claude Code gets the guidance with its first record, and Magnesium's own engine gets it when the lesson starts; each message then brings the same facts. In each, the tutor skips the task when you ask for answers only or no quizzes, or say you are done for now.
- **Claude Code `/clear`:** `/clear` starts Magnesium off again, as a new session does. Magnesium's tool connection also keeps the conversation it started with, so after `/clear` Magnesium refuses to read or record learner state until you start a new Claude Code session and type `/magnesium:learn`. Start a new session instead of using `/clear` during a lesson.
- **Claude desktop pastes:** the desktop app sends pasted text between hidden `<pasted_content id="…">` and `</pasted_content id="…">` lines. Magnesium records a Claude message without those tag lines, blank lines before your first line, or whitespace after your last, so a pasted message keeps your exact words, including indentation, whether the hook records it or the tutor echoes it to start or resume a lesson. A message that reaches Magnesium without Claude Code's hooks is recorded exactly as sent.

## Start with a request

In Claude Code, `/magnesium:help` looks at the folder and your learner record and suggests what to do next, and `/magnesium:help papers` shows how practice papers work. It reads both through `magnesium digest`, which prints the facts it uses as JSON and changes nothing; you can run it yourself in the study folder.

Each Claude Code session starts with Magnesium off, so ordinary project work in the folder never starts a lesson. To start one, type `/magnesium:learn` and then your request:

- `/magnesium:learn Help me understand recursion using this repository.`
- `/magnesium:learn Practise conditional probability with me. One question at a time.`
- `/magnesium:learn Review what we covered last time, then pick up where we stopped.`
- `/magnesium:learn Explain the solution directly. No quiz today.`

`/magnesium:learn` alone goes on with your last lesson. After that, talk to the tutor as usual: Magnesium stays on until the session ends. [What Magnesium keeps](#what-magnesium-keeps) says what that means for your record.

Give the tutor your attempts, questions and constraints. It can use authorized local files and preserve a checkpoint. You don't need to maintain memories yourself.

When you start something you have not answered anything on before, the tutor teaches it before it asks for it, whatever your course has covered. It opens with one small worked case, fits the definition to that case in your course's notation, says why the method works, and gives you the next step. You then take bigger steps until you do a whole problem alone. If the steps come easily it makes them bigger, and if you show you already know it, it goes straight to the problem. Every answer you give to a question the tutor set is marked, including "I don't know". Each task says again every number, name and condition you need to answer it.

A reply carries one idea and ends on one question, usually in 100 to 200 words. Ask for an explanation or a full solution and you get all of it, with no question in its place. If you say you are lost, the tutor goes back to the last thing you had right and takes a smaller step from there on a concrete case. If an explanation did not land, it changes the example or draws it another way instead of saying it again.

If you ask for a hint, the tutor gives the smallest help that lets you take the next step: a question or a pointer, not the step itself. A skill you get right only with a hint comes back the next day as a quick check, to answer alone, and keeps the passes it already has. So does a question you answer "I don't know". Declining a quick check that is due costs nothing.

When a mistake comes from a wrong picture of what a thing is, the tutor says what you seem to picture, sets the right picture against it on a small case, and asks one fresh case that only the right picture gets right. When the method was right and the arithmetic slipped, it says so in a line and moves on to another kind of question that needs the same step. For an idea about why something happens, it may ask for your guess before it explains; a wrong guess is never recorded against you.

Once a method holds, the next question changes its structure: another quantity is unknown, there are two samples instead of one, or it joins another idea. The tutor never repeats a method you have with new numbers, and it sets the harder question instead of offering it. You can always skip. After a marked paper it says where each mistake happened without giving its answer, then repairs them one at a time, the one worth most first. A small slip you fix yourself from the steps before it. If the idea itself was missing, the tutor teaches it on a small similar case, then you try your own question again. Ask for the full answers and you get them.

When the tutor draws a figure or a page as a file, it renders it to an image and looks at it before you see it. It fixes overlapping or cut-off parts, unreadable labels, decoration with no label, and anything the picture gets wrong, then looks again. This needs a browser that can run headless, such as Chrome, Chromium or Edge, or an SVG-to-PNG converter such as `rsvg-convert`. Without either, the tutor says it cannot check the figure and uses text or a Mermaid diagram instead.

An answer counts only when it rules out the likely mistake. If a wrong idea could have given the same answer, the tutor asks one more question that tells the two apart. A step in your plan counts as done only after you answer it on your own on a later day. If you ask for a model answer, you get it, and the tutor asks you for it cold the next day. When you ask for a study plan, the reply ends with one task you can answer in the chat in about two minutes, not a request to go and read the plan.

If a memory is wrong, say so: “That wasn't a conceptual gap; I misread the question. Please correct the memory.” The tutor can inspect your original work and revise its interpretation while keeping the history.

## Practise with timed papers

In Claude Code, type `/magnesium:papers` and then what you are studying for: `/magnesium:papers I have a midterm Monday` or `/magnesium:papers Build me practice papers for chapters 6 and 7`. `/magnesium:papers` alone continues the plan you have. The tutor asks only for what your message and folder do not show. A planning run of its own then reads your course files and builds the course map: every slide idea, listed exercise and past-test question in scope, and which ideas each problem uses. Under each idea it lists every form the idea is asked in, such as the plain case, the case run backwards, a graph or code in place of a formula, and the case where an assumption breaks, and it lists the bridges, where one problem joins two ideas. Headings such as "Outline" stay on the map as places in a file and are in no count. It marks each idea as a fact to recall, a skill to use or an explanation of how something works, because each is practised and proved differently. From it, it lays out the plan, in the order that lets later ideas rest on earlier ones. You try every form once before you repeat any; when time is short you repeat less, and a topic is cut only by name, with its reason, for you to agree to. Content you have never answered opens with guided steps, and content you have answered before opens with a problem. The instructor's own exercises come first, and whole papers come once you have met their methods. A block you close with a task still unanswered hands that task to the next block, and `plan.md` says where it came from. When the plan is written again, whatever the old one still owed and the new one leaves out is listed in `plan.md` until it is placed or cut. Magnesium writes the plan again by itself when a block has taken twice its minutes. In the study window it does this in the background once no task is open, or when the sitting ends; in a terminal, only when the sitting ends. Nothing interrupts your lesson for it: the tutor gets the new order with your next message and follows it from the next task. A topic the new plan leaves out is named to you for a yes or no, again at the start of each sitting until you answer. If you ask for a plan while one is being written this way, yours takes its place. Magnesium writes the plan and the map to `Study/<target>/plan.md` and `map.md`, for example `Study/midterm-1/`; drills, papers with separate keys and a gap log go beside them. `magnesium map --target <target>` prints the map's coverage. The map keeps every value a test's date, your hours, its length, its aids and each cut has had, with the day it changed, so a date you gave last week is never mistaken for today's: `magnesium map --as-of 2026-11-21T14:00:00-05:00` prints those facts as they stood at that time. A map made before this starts keeping them at its next change. It asks when and where you will practise, suggests a time, and lets you skip the question. It writes your answer in the plan as if-then lines, with one backup for a missed session, for example “If it is Monday to Friday at 08:00, then I do the due cold redos at my desk before class.” On a day with a planned session, `/magnesium:help` names the session and how many redos are due. LaTeX papers build with `tectonic`. The build stops at a line that would run off the page, and the tutor rewrites that line before you get the paper. The tutor asks before it installs tectonic; without it, the tutor writes the papers in Markdown or HTML. A lesson on Magnesium's own engine in the study window has no shell, so it writes its papers in Markdown, which the window shows as they will look.

Sit each paper on your own, timed, and write `?` where you would look something up. After each answer, write how sure you are: S if you are sure, U if you are unsure or G if you guessed. Send photos or a PDF of your answers and say “mark my Diagnostic”. The tutor marks against the key and repairs each lost mark. Magnesium writes each part that lost marks as one row of the gap log and dates its cold redos, so a redo date is never missing or mistyped. The marking shows how many answers you got right and wrong for each letter. The tutor repairs the mistakes you were sure of first, because you would not think to review them. Your letters never count as a pass. Only your marked answers do. A gap counts as fixed only after you pass it cold on three different days, at least 1, 3 and 7 days apart, or closer together when the assessment is sooner. Every mock has at least one question of each of three shapes that recognising the problem type cannot pass: say why a given result holds, tell two look-alike problems apart, and say what breaks when one assumption is dropped. A question that gives you the result earns full marks only for a correct reason. Cold redos use these shapes for a gap in understanding. In a cold redo, a reason question always comes second: you first produce the result from a blank page, and the redo passes only if both parts are right. The tutor keeps the plan file current and asks before it adds a lot of time. A later session continues from the plan when you type `/magnesium:papers`. Say “rebuild” to start over.

In the study window, a paper sat from the space's page shows its time left in words, such as "53 minutes left", and beside them a disc whose shaded part is the share of the paper's time still left, like a Time Timer. Both change once a minute. Past the end the disc is empty and the words say "Time is up".

## Start each sitting with what you got wrong

A sitting is one stretch of study. It begins with your first message after about three hours without one. A compaction does not begin one.

When you get a task wrong on your first try, the tutor gives the mistake a short label, such as "sign of b in the quadratic formula". Magnesium then schedules a quick check on that label for the next day. The next sitting opens with what is due:

- **Quick checks:** up to three, about a minute each. Each sets a new problem to answer in a line or two, without saying which step it checks, so you have to use the step on your own. Then it shows lettered options, and the wrong ones are the mistakes you made before. A right answer with no help moves the check on to 3 days later, then 7 days later, and after three passes on three different days it is done. A wrong answer is repaired, and the check comes back the next day. So does an answer you reached only after the tutor showed you the full solution, or a full solution you asked for before trying.
- **Paper redos:** the tutor says how many gap-log redos are due and which comes first. They run as the first block of your paper session.

When the tutor stores the next question for a check or a redo, the sitting starts with that question, and the tutor keeps its answer back until you have replied.

You can decline any of it. A decline costs nothing: it is recorded as your choice, and the check stays due for the next sitting. "Skip", "no quiz" and "I'm done for now" still win. Each sitting adds one line to `.magnesium/sittings.log`: what was due, what was posed, answered or declined, what passed or failed, and how many more checks were due than the sitting had room for.

**Just the checks.** To take only the quick checks that are due, with nothing new after them, type `/magnesium:checks` in Claude Code, or say "just the checks" in a session where Magnesium is already on. In the study window, choose Just the quick checks beside Start, under the step to study on Home or on the space's page, or File > Just the Quick Checks (⌘⇧N). It is there only while a check is due, and not while a timed paper runs. The sitting poses up to three, one at a time, with no paper redo, no new material and no other task. After each answer the tutor shows the options and says which is right and why; a check you got wrong comes back on its next day. When the last one is answered or declined, Magnesium ends the sitting itself, and its closing lines show under that reply, as in [End a sitting](#end-a-sitting), or nothing when no answer was marked. No task follows. If you ask for something else part-way, a lesson, a change to the plan or a paper, you get it: the sitting becomes an ordinary one, and the checks not yet answered stay due. For a plan or a paper, the tutor asks you to type `/magnesium:papers` first. If you ask for more afterwards, the lesson goes on as usual. A lesson in another tab of the same folder is not affected.

**What Home says is due.** The study window's Home starts with Today and the date. Under Today is the step to study next, in the space you studied last: the plan's next item, with a line under it. When your next message there begins a sitting, the line says what the sitting starts with ("Starts with 2 quick checks, about 11 minutes."); while a sitting is under way it says what is due ("2 quick checks due, about 11 minutes."). Both counts come from the record's own list of items to ask again: the first is the part of it a sitting has room for, the second is all of it that is due today. The minutes are the count times what a check has taken you so far (the median of your timed checks); until three have been timed, the line gives the count alone. A line under it names the item you answered last ("Last time: Standard error of a mean."). The page for a new session names the first check and the day you last answered it ("First: The central limit theorem, from Thu 3 Dec."). All of it is read from the record of your answers, the same one the tutor is given, so Home and the tutor count the same checks. Each space under Spaces ends with one thing about its day: the quick checks due there (left out for the space of the step above, whose line already says them), else its exam when it is two weeks off or less ("Midterm 2 in 10 days"), else how many of its items can count today, else the day you last studied it.

To turn this off for a study folder, run `magnesium opener off` there. Checks are still scheduled, but sittings no longer open with them. `magnesium opener on` turns it back on. `magnesium opener block` also makes the tutor wait to teach new material until each quick check has been asked or declined.

## End a sitting

When you are stopping, say so in your own words: "that's enough for today", "I have to go". The tutor tells Magnesium, closes in a line and sets no task. Under its reply you then see at most two lines, worked out from your learning history and never from the tutor's words: the passes you earned today, and the first day a skill you answered today can count again. For example:

```text
Earned today: a pass on slope and Km and 1 more.
Can count from tomorrow: units of a rate.
```

Each line is kept short enough to fit on one line: when there are more skills than fit, the rest are counted ("and 2 more"), and a name too long for the line is cut at a word and ends in "…". An idea settled today leads the first line ("Settled today: rate equation."). A wrong or partly right answer earns no pass, so it is never named as earned, but its idea can be named in the second line. If no answer was marked today, nothing is shown: a declined question is your choice, not an answer. Both lines are read from the record, `.magnesium/record.sqlite`. A lesson that keeps its answers the older way, without `turn`, puts none there, so its sitting ends with no lines. In Claude Code in a terminal the lines come from Claude Code itself, after the reply. In the study window they sit under the reply, and stay there when you open the lesson again. Closing the window or the terminal without saying so shows nothing. If you write again after stopping, the sitting carries on with the same lesson, and stopping again shows the lines again. Asking the tutor to stop quizzing you, or to just tell you the answer, is not the same: the tutor does as you ask, and the lesson goes on. After `/clear` in Claude Code nothing is shown until you start a new session, as Magnesium records nothing there. The space's page shows when each of your skills can count again.

On the space's page, Your work lists the skills you have answered on by the day each can next count: Today, then To repair for a lost mark on a paper that Magnesium says waits for its repair (it can count again once a lesson repairs it, on a later day), then Tomorrow and each later day ("Fri 20 Nov"), then No day yet for a skill with no date for another reason, then Proven. Each day is named once, in the margin beside its first skill, and each skill has its three rings. The skills to repair are one list of names, without rings: past about three lines it ends "and 9 more", which shows the rest. The plan's exam, while it is ahead, has a row of its own on its date. When the exam is today or tomorrow, To repair comes after it, since a skill repaired now cannot count again before then. The newest mark on each skill is not repeated there: it stays in the lesson and in `magnesium attempts`. The closing lines show what you earned and what can count next.

From the study folder, `magnesium closing` prints the lines for today as they would show if the sitting ended now, and `--json` the same as data with when the current sitting ended. The command changes nothing in the folder.

## Your gap log

A lesson that records each message with `turn` keeps no gap log. Each marked part of a paper is an answer on the record, and the record works out when its idea is asked again, as [See every answer you gave](#see-every-answer-you-gave) says. The rest of this section is about a `gap-log.md` kept by a lesson that records the older way, or by an earlier version of Magnesium. `magnesium digest` and the study window read one thing from such a file, the score of each paper in its Scores table. They count none of the rows in its Gaps table, `magnesium progress` reads nothing from the file, and nothing is due because of a row. The answers behind those rows are on the record as earlier answers, which never count as a pass.

Where it still keeps one, Magnesium keeps every gap-log row in your learning history and writes the Gaps table of `gap-log.md` from it after each change. It works out each row's passes, status and next redo date itself, with the rule above, and makes the gaps shorter to fit before the date in your plan's When row. If a row is wrong, tell the tutor: it corrects the mark or the row, and the table is written again. If you edit the table by hand, nothing about what is due changes; the next time Magnesium writes the table, it saves your edited file in `.magnesium/backups/gap-logs/` and the tutor asks what you meant.

The first time the tutor loads a paper stage for a plan, Magnesium brings in that plan's gap log with its rows, passes and dates, from any earlier template, and keeps the original in `.magnesium/backups/gap-logs/`. A row it cannot read stops that: the tutor is told which row, and typing `/magnesium:papers fix my plan files` has the tutor correct it.

Magnesium also works out where you stand on each item you have answered, from the gap log and your marked answers:

- **untested:** no answer from a blank page yet;
- **open:** a gap-log row on it that has not passed a redo since its repair;
- **conditional:** a row part way through its three redos, or passed only slowly, partly, with help or on the day it was taught;
- **sound:** answered right from a blank page, on your own and in time.

Nothing passes from one item to another: an answer counts for the items it actually asked. They change as soon as a row changes, for example from open to conditional when you pass the first redo. What you have never been asked is on the course map, `map.md`.

## See every answer you gave

Each answer the tutor marks, in chat or on a paper, is kept as its own row: the question, the mark, when, the help you had before answering, how sure you said you were, the skill it tests and whether it was cold, meaning unaided, from a blank page, on a later day than the teaching. An answer you were helped with stays marked as helped, and only your first answer on a skill each day can count as cold. From the study folder, `magnesium attempts` lists them, for example:

```text
2026-11-10 09:15  MockA Q2a: Find E(X) for the table
    partly 1.5/3, help none, confidence unsure, cold, kind discrete expected value. Tests: expected value
```

Add `--json` for the rows as data. They are also in an export.

A lesson that records each message with `turn` keeps its answers in the record, `.magnesium/record.sqlite`, and `magnesium attempts` lists them with the rest, one row for each idea an answer was marked on. Such a row also says what the record decided (a pass, practice, helped or missed), for a pass which pass day it was and when the next check can count, and for a miss whether the tutor marked it a slip or a gap. Answers from before the record, kept by earlier versions in `.magnesium/state.sqlite`, are listed too, marked as earlier. The first time `magnesium attempts`, `magnesium progress`, `magnesium map`, `magnesium export` or the study window reads them, Magnesium copies each one into the record, once, under the same id. That file stays as it was: nothing in it is changed or removed. A copy is never changed either. If the mark of an earlier answer is corrected later, the correction is kept beside the copy, and the answer is listed with the corrected mark. When a plan is built, the planning run reads each earlier answer's question and places it on the item of the course map it tested; the map keeps each placement, marked as made by a model, and never changes one. An earlier answer whose skill has the same name as an item is placed on that item without a model. An item's page shows its earlier answers under "Before this record". An item with an earlier answer that was right, with no help and cold, shows as "worked on earlier": the plan checks it once before teaching it again. The answers no item fits are listed on the space's page, under Earlier answers, as not sorted onto the map. Earlier answers count toward no pass.

**When an idea is asked again.** Every idea you have answered stays on the ask-again list. A pass is an answer you got right alone, from a blank page, after a night away from the idea. It must come on a later study day than you were last shown or asked the idea, and at least six hours after. A study day runs from 04:00 to 04:00, so an answer after midnight belongs to the evening before it. To move that hour, set `rollover_hour` in the study folder's `.magnesium/config.toml` to a whole number from 0 to 12. An idea is settled for a test once it has passes on two different days, one of them in a new setting, if you never missed it or needed help with it. Once you have, it takes passes on three different days since then, one in a new setting. Settled is not gone: after each pass the next check falls due after a longer gap. Magnesium sets the gap with the FSRS-6 memory model: the check falls due when it estimates that your chance of recalling the idea has dropped to nine in ten, or to 85 in 100 when no test covers the idea. An answer you were unsure of brings the next check sooner than one you were sure of. The model starts from standard weights. Once your record holds 500 checks, Magnesium fits the weights to your own answers and keeps them only if they predict your latest checks better; `magnesium schedule --fit` does this on request. An idea last passed long before a test comes due once in the three days before it, whatever the estimate says. When the tutor marks a miss, it says whether it was a slip (the right method, with an arithmetic, sign or copying error) or a gap (the method or idea was wrong or missing). A slip clears no pass and earns none. A second slip on the same idea, with no pass in between, is recorded as a gap. A gap, or an answer you needed help with, starts the passes again. The space's page counts your slips apart from your gaps, because a slip is fixed by a habit of checking, not by learning the idea again.

A right answer can only be a pass if it came from memory, and the record does not guess. When nobody has said, the answer is kept as practice, and the tutor tells you it counts as a pass if you did it from memory. Say "I did that from memory", and the tutor puts it right: the answer becomes a pass for the day you gave it, if you had not been shown or asked the idea that day. Saying that you looked works the same way. What you say replaces what was recorded, and the first record stays beside it.

**How a sitting begins.** A sitting's first message gives the tutor the checks that are due that day, in order. Before it asks the first one, the tutor writes each check's question and its answer key into the record. The key is there before you answer, so a mark is made against it and not fitted to what you wrote. You do not have to say you are stopping for this to happen: the checks are worked out when you come back, from the record as it stands that day.

Your tutor's mark decides at once whether an answer is a pass; nothing marks it a second time. If you think a mark is wrong, say so. In the study window, point at the mark and press Disagree: the window sends "I think this mark is wrong" for that mark, and the newest marks show Disagree without pointing. The tutor looks again at what you sent and either corrects the mark or says why it stands. Your disagreement and every correction are kept beside the first mark, and a corrected mark says "Corrected."

In the study window, you write everything on one line, and the tutor reads what you wrote and decides what it is: an answer, a question, a change to the plan, something off the plan. A message that quotes a passage of the lesson is read the same way, so an answer may quote one. To send words you do not want marked, press ⌥↩, or choose Send without a mark under More: the window then tells the tutor that the message is not an answer, and it is never counted, whichever engine runs the lesson.

In the study window, a lesson's steps are set into it where each began. When a reply moves the lesson on to the next step of its route, the step's name sits just above that reply, in italic, with its number in the margin, so a long lesson reads like a chapter with numbered heads. The window learns of the new step only once the reply has ended, so the head never pushes the reply you are reading: it appears when you send your next message or hide the lesson, or at once if you have already scrolled past the start of that reply. Once you scroll past the lesson's heading, the top of the window says where you are, such as "2 of 3 A 95% interval". The heads stay where they were when you open the session again. A step is numbered by the route as it was when the step began; if the tutor changes the route later, earlier heads keep their numbers. Going back to an earlier step sets its head in again where you went back. A session from before this feature has no heads.

Writing an answer never moves or hides the lesson: the page stays where you are, and when the open question is out of view, a copy of it sits above your line. When you want only the task in front of you, press ⌘↑, or choose Session > Hide the Lesson. A quiet line at the head of the lesson, "⌘↑ Hide the lesson", does the same; it shows when you point at it. The page then holds the task's own words and your line under them, with "⌘↑ Show the lesson" always in view above. To have the whole lesson back, press ⌘↑ again, click that line, or choose Session > Show the Lesson. This works for every task, checks included. The lesson comes back by itself when you send a message. A session you open again opens on its lesson, where you left it. The line still takes anything while the task is alone: an answer, Stuck's choices, a question, or words sent without a mark (⌥↩). A document open beside the lesson stays where it is. If a document fills the window, ⌘↑ brings the task to the front, and the document waits behind it. You can give ⌘↑ another key in Settings, under Keys.

When the open task is a check (posed whole, with at least one idea in it not explained, hinted, shown or asked earlier today), the line asks "How sure?" as soon as you write or attach a photo of your working, with Sure, Unsure and Guess (or ⌥1 to ⌥3). The tap is optional, and it goes with your answer, before the mark. With any other task the line does not ask, but ⌥1 to ⌥3 still say it, and the word you chose shows on the line. A document beside the lesson stays covered while such a check is open, also after you close the window and open it again. The commands that fill the window with the document, share it or zoom it wait until then. Peek uncovers it, and your answer then says so: the record keeps that answer as practice, not as a pass. A task that carries an idea due for a check inside a larger problem is a check too, and only that idea can earn the pass. An answer to a check tells the tutor whether the document was covered or you peeked. With any other task the window says nothing about the material, because it cannot see what you had open. A past paper is never covered. The tutor can also set three kinds of task the window draws as their own shapes: a worked solution with one step left for you to write, two cases side by side to tell apart, and a set-up to predict before you see what happens. Your answer goes in your own words, with nothing added to them. The space's page shows, under How sure you were, how often each of Sure, Unsure and Guess was right at the time, and how often the same idea held when it was asked again on a later day with no help.

In Settings, under Your line, you choose how the line you write on is drawn. Bare line hangs an ink "›" in the margin before your words and nothing else. Ruled line is the bare line on one thin rule, from the "›" to the end of the column, with Stuck and More sitting on it. Soft field draws the line as a shaded row. A new window starts on the soft field. The choice changes only how the line looks: what you write is sent and recorded the same way.

## See the lesson you are in

From the study folder, `magnesium lesson` prints the lesson you were last in: its goal, its steps, whether learning is on, and the task open now, in the tutor's words, for example:

```text
Factorising quadratics
    active, learning on. Last changed 2026-11-15 16:40.
  [x] Find two numbers that multiply to c
  [>] Write the factors
Open task, posed 2026-11-15 16:40:
Factorise x² + 7x + 12.
```

A task is open from the reply that set it until an answer to it is marked. A quick check counts as open once a reply poses it. Add `--json` for the same as data, and `--conversation <id>` for the lesson of one Claude Code conversation. The study window reads it there after each turn. The command changes nothing in the folder.

## See how far each idea is settled

`magnesium progress` adds up the answers on the record, `.magnesium/record.sqlite`, against the course map. For each test or goal on the map it says how many of its ideas are settled, how many are on the way and how many you have not answered yet, and lists each idea you have answered with the days it has a pass on. A pass, and what settles an idea, are as [See every answer you gave](#see-every-answer-you-gave) says: an idea never missed or helped needs passes on two different days, and one that was needs three since then, so an idea has two or three dots. Beside each idea it says how many of those days it has, whether the next pass must be in a new setting, and when its next check can count: "due now", or the day. An idea you have answered that is in no plan's scope is listed under "In no plan". Then come the checks due now with the name of the first, and the days on which an answer of yours was marked. For example:

```text
Midterm 1, test day 2026-12-21: 1 of 4 settled, 2 on the way, 1 not answered yet
  ●○  slope and Km · passes on 1 of 2 days, next one in a new setting, due now
  ●●  rate equation · settled, passes on 2 days
  ○○○  Hill coefficient · passes on 0 of 3 days, next check tomorrow
In no plan: 0 settled, 1 on the way
  ●○  units of a rate · passes on 1 of 2 days, next one in a new setting, next check tomorrow
Checks due now: 1. The first: slope and Km
Days with a marked answer: 2 in all. The latest: 2026-12-06, 2026-12-07
Answers kept from before this record: 12. `magnesium attempts` lists them; none of them counts as a pass.
```

Add `--json` for the same facts as data: each test with its counts, its ideas and the items never answered, the checks due, the first check by name, the days, and what you did today (the answers you gave, the ideas you answered for the first time, the passes you earned and the checks due tomorrow). The command changes no answer and no mark. The first time it runs in a folder with earlier answers it copies them into the record, as `magnesium attempts` does.

It no longer prints a level from 1 to 10, and it no longer counts a gap log's rows or the skills an earlier version kept in `.magnesium/state.sqlite`. Those counted passes by a rule the record does not use, so the two could disagree about the same skill. The answers behind them are listed by `magnesium attempts` as earlier answers.

When an answer earns a pass, Magnesium shows one more line from the record: the last time you got that skill wrong, with its day and label, and how many days the answer came after your last answer on the skill. The study window shows it under the mark. Claude Code in a terminal shows it once the tutor has recorded the answer. For example:

```text
Not right on Fri 13 Nov: sign of b. It held through the 3 days since you last answered it.
```

A skill you never got wrong gets only the days, and your first answer on a skill gets no line. A lost mark on a paper says the paper: "Lost marks on Midterm 2023, Mon 2 Nov: slope and Km." The `--json` data has these lines under `pass_receipts`.

In the study window, a mark that earns a pass also shows the days its idea needs in the margin to the left of the mark, or at the start of the mark's line when the margin has no room for them (a narrow window, a large text size, the plan open beside the lesson): two rings for an idea never missed or helped, three since a miss or help, the days earned filled. Under the mark a line says when the next check can count ("The next check can count from tomorrow."), with "in a new setting" when the pass that settles the idea must be on a problem you have not seen, and "Settled." once it is. The day just earned fills as the mark arrives, unless the Mac is set to reduce motion. A wrong, partly right, helped or declined answer shows its words alone, except a slip with no help, which adds "A slip, not a gap: it clears no days." A space's Your work page counts slips apart from gaps under Slips and gaps, with the latest slips and what each was. A screen reader reads each mark once, as it arrives.

The first time this version opens a study folder from an earlier version, it upgrades the learning history once. It first copies it to `.magnesium/backups/`. Quick checks kept in `.magnesium/sittings.sqlite` by an earlier version move into the learning history then too. So do the help steps and readings the tutor wrote into your learner record, such as "example step (discrete expected value): partly worked" or "sound from MockA Q3". To go back to the earlier version, put that copy in place of `.magnesium/state.sqlite`.

## Check the measurements behind the lesson

```bash
magnesium metrics
```

This prints what the record can count about how the lesson is going. Nothing in it is shown in the study window, and running it changes nothing.

- **Sureness against marks.** For answers you gave with no help and no source open, after saying how sure you were: how many were right at each level. From those it works out three scores, counting sure as 0.83, unsure as 0.50 and guess as 0.17. Brier is the mean squared distance between what you said and what happened (0 is perfect, 0.25 is what saying "unsure" every time earns). ECE is the average gap between a level's number and the share right at that level. Overconfidence is the same gap with its sign kept: above zero, you were more sure than right. With a course map, the same is given for facts, skills and causal models apart. It also says, for each level, how the idea went when it was asked again on a later day.
- **Forecast of recall.** Once the record holds 30 checks, how well the memory model predicted them (log loss, lower is better), beside what a constant guess would have scored.
- **The tutor.** How often it worked a task in full before you had tried it without your asking, how often something it called a slip was recorded as a gap, and how often a symbolic check disagreed with its first mark.
- **Coming back.** The days you studied and the gaps between them.

Add `--json` for every count and score as data.

## Add material, and read a source beside the lesson

In the study window, drop files on a space or a lesson, or choose them with the paperclip or the button on the space's page. You can also paste text. The window copies each file into `Study/materials/` in the study folder, under its own name. Pasted text is saved there as a `.txt` file. The tutor's source search reads that folder like any other. Once a plan is built, a search also looks through the course map, so an idea is found by the plan's plain one-line summary of it when the file itself uses other words. A folder you make in the window offers this as its first step.

After it adds, the window says in a few plain lines what it added and what search cannot read. Search reads PDFs and every kind of text file, whatever its ending: notes, LaTeX, web pages, notebooks, data and source code. You can search for a name from your code, such as a function, and the file that defines it comes first. Files a program leaves behind, such as `.DS_Store` and `Cargo.lock`, are skipped and not listed. Search does not read pictures, slide decks, Word files or spreadsheets, so save one as a PDF to have it searched. A PDF with no text, such as a scan, is listed as one whose text cannot be searched.

A few files are left out because they may hold a password or a key, and the window says which word in the name was the reason:

- **PDFs** are never left out because of their name, so "Midterm answer key.pdf" and "Token economies.pdf" are searched.
- **Notes**, such as Markdown, LaTeX, plain text and web pages, are left out when the name has the word secret, token or credential, or its plural. A note with the word key or keys in its name is searched, unless one of its lines is a single unbroken run of 24 or more letters and digits, or a signed web token, as a real key is.
- **Code, data and settings files** are left out when the name has any of those words, key and keys included.

Search also checks the text of every file for passwords and keys, and leaves out a file that holds one. A file that looks like an answer key is added, and the window never names it or opens it.

From a terminal, `magnesium searchable PATH...` says the same for the files you name, and `--json` prints it as data. It changes nothing, and it works in a folder that is not set up yet.

When the tutor cites a passage, the reply shows a link such as "Week 4 slides, p. 12". It opens that page in a panel beside the lesson, also while the reply's task is open. Only beside a check does the link read as plain text, until you answer the check or Peek; a past paper opens at any time. Nothing leaves your Mac. The panel stays until you close it, and a check covers the document in it. The window opens PDFs, notes, code, web pages and images from the study folder; a web page is shown as the text it is written in, so nothing in it runs or loads. It never opens an answer key: a file with a word such as key, solutions, answers, rubric or mark scheme in its name, or one in a folder called keys, solutions or answers. A name such as "key concepts" or "public-key cryptography" is not taken for one. When a citation names a file that is not there, the window says so and opens no other file of the same name.

## Move a picture in a lesson

In the study window, the tutor can put a picture in its reply that you change yourself: a curve with a slider, a construction or a program you step through. Ask for one ("show me that as a picture I can move"), or the tutor uses one when an idea is easier to see moving than to read.

It asks a question first, about what moving it will show. Type your guess and choose Now try it, or Skip. The sliders and steps open after that. Your guess is never marked. With your next message the tutor is told what you guessed and where you left the picture, so "why does it flatten here?" makes sense to it.

Reset puts the picture back to the start. Open beside shows the same picture in the panel next to the lesson, so it stays in view while you answer; moving one moves the other.

The tutor writes a picture as a short script. The script runs on its own in a sealed frame: it cannot reach the internet, your files, your record or the rest of the window. It only says what to draw, and the window draws it. If a script fails or runs too long, the picture says so and the lesson goes on.

## Choose the model a lesson runs on

In the study window, a session's line is the same before a lesson and in it. It ends in two words, Stuck and More. Stuck offers Hint, Help me and I don't know, once the lesson has begun. More offers Attach a photo or PDF, Symbols and Model, and, once you have written or attached an answer, Send without a mark (⌥↩). The Model row names the model the session runs on, or starts on. Press More and then Model, or choose Model and Effort… in the Session menu (⌘⇧J), to see the models Claude Code offers on your account, each with Claude Code's own line about it. Current models come first; older ones are behind "Older models". Under the chosen model you can set its effort: Usual leaves it to Claude Code, and the other levels are the ones that model reports.

You can change the model or the effort in the middle of a lesson. The change goes to Claude Code at once and holds from the tutor's next reply, in the same conversation. The line then names what Claude Code reports the session runs on; if Claude Code turns a change down, the list says why and the session stays as it was. A change also becomes your pick for new sessions. A session you carry on later keeps the model and effort it last ran on.

The window asks Claude Code for the list each time it opens, without starting a lesson and without sending a message, so the list is there before your first lesson and a new model appears the next time you open the window. If the list did not come, opening it asks again. Return never waits for it. Nothing changes the model by itself: your pick stays when Claude Code's default changes, and if the list no longer offers it, More's Model row says so before you start. If a new lesson never opens your record in its first reply, the lesson says so and offers to start again. When you picked an effort, it names the effort and starts again at Usual. Otherwise it names the model, and starts again on the same one.

## Long lessons

A long conversation can get compacted: Claude Code replaces its older part with a summary. The tutor's detailed instructions are lost with it. During a lesson, Magnesium then puts a short set of core teaching rules in front of the tutor itself: teach what is new before testing it, one idea and one question per reply, repair the wrong picture, move on to a different kind of question once a method holds, and check on a later day. Claude Code gets them before the next reply.

To turn this off for a study folder, run `magnesium core-rules off` there. The tutor is then asked to reload its instructions after a compaction instead, as before. `magnesium core-rules on` turns it back on.

## What Magnesium keeps

Each Claude Code session in a study folder starts with Magnesium off. In a session that is off, Magnesium does nothing: it keeps nothing, it does not index your files, and its tools only answer that it is off. Claude cannot turn it on by itself. You turn it on by typing `/magnesium:learn`, `/magnesium:papers` or `/magnesium:checks`, alone or followed by your request, such as `/magnesium:learn teach me week 3`. `/magnesium:help` only reads, and does not turn it on. Once on, a session stays on until it ends, through a resume or a compaction. `/clear` or a new session starts off again. The study window starts each of its sessions on, so there is nothing to type there.

In a session that is on, everything you type in a lesson is kept in `.magnesium/` in the study folder, on your computer, from the message that turned it on until the session ends. There is no pause and no switch to stop the record. To talk to Claude off the record, start a new session and do not type a Magnesium command in it. So Magnesium can sit in a folder you also use for other work, and leave those sessions alone. Claude Code keeps its own chat history either way.

Magnesium stores learner data locally, but your assistant's model receives selected memories and source excerpts. To leave files out of Magnesium's file search, write one file or folder name per line in `.magnesium/magnesiumignore`. Files that look like they hold passwords or keys are left out of the search index too.

From the study folder, run `magnesium export ../study-export` for a readable copy, or add `--format zip` for an archive. The copy holds the record, `.magnesium/record.sqlite`, with every turn, task, answer and mark and the earlier answers copied into it; the course map; and every message and reply kept word for word. Its `README.md` counts what is there and says what is not: the notes about you, the review list, the practice items and the lesson checkpoints an earlier version kept in `.magnesium/state.sqlite` are not in the export. That file stays in the study folder, unchanged; copy it yourself to keep them. The course files named on the map are references by default; `--include-source-copies` adds verified in-scope files. Add `--overwrite` to replace an export that already exists at that path. Keep exports private.

To see Magnesium's status for a study folder, run `magnesium info` there. It prints the workspace, the instructions it serves, how many memories and unprocessed events there are, and the last hook error, if any. It records nothing. Add `--json` for one line of JSON.
