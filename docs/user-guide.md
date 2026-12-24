# Using Magnesium

Magnesium turns Claude Code into a tutor that remembers your work. It teaches from your own course files, marks what you answer, and asks for it again on later days until you can do it alone. This guide covers lessons in Claude Code and in the study window, the Mac app. The teaching is the same in both.

## Setup

The [install guide](install.md) is written for your coding agent: point it at this repository and ask it to follow the guide. Then, for each course:

1. Open a terminal in the course's folder and run `magnesium init`.
2. Start a new Claude Code session in that folder.
3. Type `/magnesium:learn` and what you want to learn.

In the study window, choose Open a folder instead, and press Start. The window calls a study folder a **space**.

Your files stay as they are. Magnesium keeps its record in a `.magnesium` folder beside them, and subfolders share that record unless you run `magnesium init` inside one. The install guide lists everything `magnesium init` writes.

After you install a newer Magnesium, run `magnesium init` once in each study folder and start a new session.

`magnesium init` turns the plugin on for this folder only, in `.claude/settings.local.json`, and allows Magnesium's own tools to run without asking. To be asked first, put `mcp__plugin_magnesium_magnesium__*` under `permissions.ask` in that file, or under `permissions.deny` to block them. To turn Magnesium off in the folder, set `"magnesium@magnesium": false` there. Running `magnesium init` again keeps these choices.

Practice papers with real mathematical notation are built with `tectonic`. The tutor asks before it installs it. Without it, papers are written in Markdown or HTML.

## Start a lesson

Magnesium is off in each new Claude Code session, so other work in the folder never starts a lesson. Type `/magnesium:learn` and then your request:

- `/magnesium:learn Help me understand recursion using this repository.`
- `/magnesium:learn Practise conditional probability with me. One question at a time.`
- `/magnesium:learn Explain the solution directly. No quiz today.`

`/magnesium:learn` alone goes on with your last lesson. Magnesium stays on until the session ends, and you talk to the tutor as usual. In the study window, press Start.

`/magnesium:help` looks at your folder and your record and suggests what to do next.

## How the tutor teaches

**Something new** is taught before it is asked for. The tutor works one small case, says why the method works, and gives you the next step. The steps get bigger until you do a whole problem alone. If you show that you already know it, it goes straight to the problem.

**A reply** carries one idea and ends on one question. Ask for a full explanation or solution and you get all of it, with no question in its place. If you ask for a model answer, the tutor asks you for it from a blank page the next day.

**When you are stuck**, say so. "I don't know" is not a wrong answer. A hint is the smallest help that lets you take the next step. If you are lost, the tutor goes back to the last thing you had right. A skill you got right only with a hint comes back the next day.

**When you are wrong**, the tutor finds the first step that broke, repairs that step, and asks a new question that needs it. It says whether it was a **slip**, the right method with an arithmetic, sign or copying error, or a **gap**, a method or idea that was wrong or missing.

**When a method holds**, the next question changes its structure, never only its numbers. If a wrong idea could have given the same answer, the tutor asks one more question that tells the two apart.

You can always skip, stop the questions, or ask for something else.

## Papers

To prepare for a test, type `/magnesium:papers` and the test, such as `/magnesium:papers I have a midterm Monday`. The tutor asks only for what your message and folder do not show.

1. It reads your course files and lists every idea, exercise and past question in scope. This list is the course map.
2. It lays out a plan that fits your hours, with the instructor's own questions first. It leaves a topic out only by name, for you to agree to.
3. You work through the sections, then sit whole papers. Sit each one alone and timed, and write `?` where you would look something up. Beside each answer, write S if you are sure, U if unsure, G if you guessed.
4. Send photos or a PDF and say "mark my Diagnostic". The tutor marks against the key and repairs each lost mark, starting with the mistakes you were sure of.

`/magnesium:papers` alone goes on with the plan you have. You can also say:

| Say | What happens |
|---|---|
| "teach me SECTION" | Teaches that section |
| "repair ITEM" | Repairs that item |
| "cold redo" | Asks what is due, from a blank page |
| "new mock" | Writes a paper at the level of the test |
| "re-time today" | Fits today to your hours |
| "fix my plan files" | Repairs plan lines that cannot be read |
| "rebuild" | Writes the plan again from the start |

The plan, the map, the drills and the papers are in `Study/<test>/`, such as `Study/midterm-1/`. Keep the `KEY` files closed until you have sent your answers. When a block has taken twice its time, Magnesium writes the plan again by itself, without interrupting the lesson. Work that an old plan still owed moves into the new one, or is listed in `plan.md`.

The tutor also asks when and where you will practise, and writes it into the plan, with a backup for a missed session. You can skip this.

## What is asked again, and when

Every idea you answer stays on a list, and is asked again until you have it for good.

- **A pass** is a right answer that you gave alone and from memory, on a later study day than you last saw or answered the idea, and at least six hours after. Only your first answer on an idea each day can be one. A study day runs from 04:00 to 04:00. To move that hour, set `rollover_hour` in `.magnesium/config.toml` to a number from 0 to 12.
- **An idea is settled** when it has passes on two different days, one of them in a new setting. If you ever missed it or needed help with it, it takes three days since then.
- **A gap, or help before the answer,** starts the passes again. A slip does not, unless you slip twice with no pass between.
- **After each pass** the next check comes after a longer wait. Magnesium estimates when your chance of remembering drops to nine in ten, or to 85 in 100 when no test covers the idea. An answer you were unsure of comes back sooner. An idea last passed long ago is asked once more in the three days before the test.

A right answer counts as a pass only if it came from memory. When nobody has said, it is kept as practice. Say "I did that from memory", or that you looked, and the tutor puts the record right.

**A sitting** is one stretch of study. It begins with your first message after about three hours without one, and opens with the checks that are due: short new problems, set without saying which idea they test. You can decline any check at no cost. It stays due.

**For the checks alone**, type `/magnesium:checks`, or say "just the checks" in a lesson. In the study window, choose Just the quick checks beside Start, or press ⌘⇧N. The tutor asks them one at a time and stops after the last.

**When you stop**, say so in your own words, such as "that's enough for today". The tutor sets no more tasks, and up to two lines from your record show what you earned today and when a skill can count again:

```text
Earned today: a pass on slope and Km and 1 more.
Can count from tomorrow: units of a rate.
```

## When a mark is wrong

Tell the tutor what really happened, such as "that wasn't a gap, I misread the question". It looks at your original work again, and corrects the mark or says why it stands. In the study window, point at the mark and press Disagree. The first mark is kept beside the correction.

If the tutor marked something that was not an answer, choose "Not an answer" beside the mark in the study window. The mark is crossed out and counts for nothing. "Put it back" undoes this.

## The study window

**Home** shows the step to study next, how many checks are due, and your spaces. Each space has a page with its sessions, your work, its papers and its material. Your work is the course map with your answers on it: press an idea to see the days behind it and what broke last time.

**The open task** is a card with its own place to answer. The line under it is for everything else, such as a question in the middle of a task. The tutor reads what you write on the line too, and marks work you hand in there. If you prefer one place for both, choose Settings, Your line, Where you answer, On the one line.

- **Stuck** offers Hint, I'm lost and I don't know. They ask for help and are not answers.
- **Sure, Unsure and Guess** say how sure you are, before the mark. They are optional. Press ⇥ from your answer, then S, U or G.
- **From memory** says you are answering without the material. It starts on for a check and off for other tasks. While it is on, a document beside the lesson is covered and links to it are plain text. If you turn it off or open a document, the answer counts as practice. Past papers are never covered.
- **⌘↑** hides the lesson and leaves only the task. Press it again to bring the lesson back.
- **Copying** from a lesson gives the mathematics as TeX.

**Marks** show under your answer. A mark that earns a pass shows a ring for each day the idea needs, with the earned days filled, and when the next check can count.

**A timed paper** shows the time left in words, with a disc that empties as the time goes.

**To add material**, drop files on a space or a lesson, use the paperclip, or paste text. The window copies them into `Study/materials/`, and says what search cannot read. Search reads PDFs and every kind of text file, code included. It does not read pictures, slide decks, Word files, spreadsheets, or a scan with no text in it, so save slides and documents as PDFs.

**A citation**, such as "Week 4 slides, p. 12", opens that page beside the lesson. The window never opens an answer key.

**A picture you can move** appears when an idea is easier to see than to read, or when you ask for one. It first asks for your guess, which is never marked. The tutor is told your guess and where you left the picture. The picture runs in a sealed frame that cannot reach your files or the internet.

**The model** a lesson runs on is behind the + before your line, or ⌘⇧J. The list and the effort levels come from Claude Code. You can change them during a lesson, and the change holds from the next reply and for new sessions.

## Long lessons and `/clear`

When Claude Code shortens a long conversation, Magnesium gives the tutor its instructions, the open task and what is due again. In the study window, a session you come back to after more than an hour goes on in a clean conversation, and the page stays as it was.

In Claude Code, start a new session instead of using `/clear` during a lesson. After `/clear`, Magnesium records nothing until you start a new session and type `/magnesium:learn`.

## Look at your record in a terminal

Run these in the study folder. None of them changes your record. Each has `--help`, and most print data with `--json`.

| Command | Shows |
|---|---|
| `magnesium attempts` | Every answer the tutor marked, with its question, date, help and what it counted as |
| `magnesium schedule` | What is due, and each idea's passes and last result |
| `magnesium map` | The course map. `--as-of` shows a test's date, hours and cuts as they stood on an earlier day |
| `magnesium lesson` | The lesson you were last in, and the open task |
| `magnesium closing` | The lines the end of a sitting would show now |
| `magnesium searchable FILE` | Whether search reads a file, and why not |
| `magnesium digest` | The facts `/magnesium:help` uses, as data |
| `magnesium info` | Whether the folder is healthy, and the last error |

## Privacy

- **When it is off**, Magnesium keeps nothing and reads nothing. Each new Claude Code session starts off. Only `/magnesium:learn`, `/magnesium:papers` and `/magnesium:checks` turn it on, and Claude cannot do it by itself. The study window starts its sessions on.
- **When it is on**, everything you type, the replies, your answers and their marks are kept in `.magnesium/` in the study folder, on your computer, until the session ends. When something fails, the tutor may note it in one line in `.magnesium/problems.jsonl`.
- **To talk off the record**, start a new Claude Code session and type no Magnesium command. Claude Code keeps its own chat history either way.
- **What leaves your computer** is what Claude Code sends to its model: your messages, and the parts of your record and files that the tutor looks up. Magnesium has no server and no account of its own.
- **To hide files from search**, write one file or folder name per line in `.magnesium/magnesiumignore`. Search leaves out files whose text holds a password or key. It also leaves out notes, code and settings files named like one, such as `tokens.md`. It never leaves out a PDF because of its name.
- **To keep a copy** of your record, copy the `.magnesium` folder.

## Trouble

| Problem | Fix |
|---|---|
| Magnesium does nothing | Type `/magnesium:learn`. New sessions start with it off. If that does not help, run `magnesium init` in the study folder and start a new session |
| Claude Code keeps asking for permission, or the tutor says its instructions are unavailable | Run `magnesium init` in the study folder and start a new session |
| `magnesium` is not found | Put it on your `PATH`, as step 3 of the [install guide](install.md) says |
| It stopped after `/clear` | Start a new session and type `/magnesium:learn` |
| `tectonic` is missing | Ask the tutor to install it, or ask for papers in Markdown or HTML |
| The tutor cannot check a figure it drew | Install Chrome, Chromium or Edge, or `rsvg-convert`. Until then it uses text and simple diagrams |
| A mark is wrong | Tell the tutor what happened. See [When a mark is wrong](#when-a-mark-is-wrong) |
| Anything else | Run `magnesium info` in the study folder and read the last error |
