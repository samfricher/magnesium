# Magnesium

A learning engine for studying with ChatGPT or Claude.

In the brain, a single magnesium ion (Mg²⁺) sits in the channel of a synapse's NMDA receptor and blocks it. Weak or one-sided signals leave it in place. It moves aside only when both neurons fire together, and that lets the connection strengthen. Magnesium brings the same rule to your learning. It finds the missing piece in your mental model through Socratic questions, diagrams when they help, and active recall. Then it remembers what you know across every session in your study folder.

## Philosophy of the system

Reading feels productive. You finish a chapter of a textbook, or the documentation for a new framework, and every step makes sense while you read. A week later you need to use what you read. You open an empty file to set up the framework, and you cannot remember the steps. The steps made sense a week ago. Now only the memory of understanding is left.

The feeling of understanding measures how smoothly the text went in. Getting the content back out is a different ability, and the feeling does not measure that ability. Only the second ability matters, for one reason: understanding that you cannot reproduce cannot be applied to anything. It cannot set up the framework. It cannot carry the meeting where you explain the paper. An exam is only the case where someone measures this gap.

Roediger and Karpicke measured the gap in 2006. One group of students read a passage twice. A second group read the passage once and then wrote down what they remembered. The group that read twice felt more confident. A week later, the group that had written from memory remembered more.

Magnesium therefore asks you to reproduce what you read. The first question comes soon after you read, and later questions come after a gap. The material can be a lecture, a framework, a paper or a book. The loop is the same.

Reproducing from memory is the step that strengthens the memory. Psychologists call this effect the testing effect. The testing effect is one of the better-replicated findings in learning research, and it does not depend on exam material; studies have shown it with word lists and with medical procedures. Dunlosky and colleagues reviewed ten study techniques in 2013. They rated practice testing high utility, and they rated re-reading and highlighting low. A failed attempt to reproduce has a second use: the attempt shows where your understanding stops. When you cannot finish a derivation, the step you stopped at is the step you do not know. The tutor therefore explains in short pieces and asks for the next step as soon as you could take that step yourself.

When you get a step wrong, the tutor finds the first step that broke and explains that step only. Then the tutor asks a new question that depends on the repaired step. The question is new rather than repeated for one reason: a repeated question lets you recognise the answer you were just shown, and recognition is weaker than recall. Research on feedback supports this shape. Feedback helps most when it names the specific error and is followed by another attempt (Shute, 2008).

Everything you learn starts to fade as soon as you learn it. Reproducing the material again after a gap slows the fading, and the slowing is greater when the gap has made the material harder to reach. Cepeda and colleagues pooled over three hundred experiments on spacing in 2006 and found this pattern throughout. The tutor therefore records what you answered and when, and asks again before the material fades. The later questions mix topics, so that you also practise choosing which method applies. Choosing the method is a separate skill from carrying the method out, and real work requires both skills.

Magnesium started with exams, because exams are where the gap between feeling ready and being ready gets measured. In the courses Magnesium was built for, the hours that raised the grade were the hours spent sitting a practice paper cold, marking the paper, and fixing what the marking exposed. The hours spent re-reading slides were pleasant and changed almost nothing. The same loop fits a framework you are learning for work or a book you want to keep. Read a piece, close the source, reproduce the piece, find the step that broke, repair that step, and return to the piece later.

Every answer you give goes into a learner record in your study folder, and the record persists across conversations. After a few weeks the record shows which skills keep failing for you, and which prerequisite keeps appearing under those failures. Practice then goes to those skills and prerequisites. The record is yours. You can read it, and if it is wrong you can show the tutor your original work and have it corrected.

The magnesium ion in the receptor moves aside only when both sides of the synapse fire together. A question you answer, followed by feedback on the step you missed, is the closest a tutor can come to firing both sides together.

## What it does

Magnesium works in a study folder: any course or project folder where you ran `magnesium init`.

- **Practise for a test.** The tutor writes a study plan and timed practice papers from your own course files, marks your answers and helps you fix each mistake.
- **Continue where you left off.** The tutor goes on with an open problem, and asks again for what you are about to forget.
- **Learn from your materials.** The tutor searches your notes, PDFs and source code during a lesson, and links the page it used.
- **Correct a wrong mark.** Tell the tutor what really happened. It checks your original work again and corrects the record.
- **Keep your record in your folder.** What you type in a lesson, your answers and their marks stay in `.magnesium/` in the study folder, on your computer. The [user guide](docs/user-guide.md#privacy) says what is kept and what the model is sent.

The study window uses the models, limits and billing of the account you choose. It needs no API key, embedding model or database server of its own.

## Get started

**With a coding agent:** hand it this repository and ask it to install Magnesium by following [docs/install.md](docs/install.md). It asks before it installs anything beyond the build. Then open Claude Code in your study folder and say what you want to study:

```text
Teach me how confidence intervals work using the notes in this folder.
I have a midterm Monday. Plan it with me and write practice papers.
```

There is no command to learn: Magnesium is on in every study folder. The [user guide](docs/user-guide.md) covers the rest.

The **study window** on Apple Silicon Macs lets you connect ChatGPT, Claude or both.

### Download

For ChatGPT, install a recent [Codex CLI](https://developers.openai.com/codex/cli/) with ChatGPT sign-in and isolated tools. For Claude, install [Claude Code](https://code.claude.com/docs/en/setup) and use a paid Claude plan or an Anthropic Console account.

1. From the [releases page](https://github.com/samfricher/magnesium/releases), download the newest `Magnesium-<version>-arm64.dmg` and open it.
2. Drag Magnesium to Applications, then open it from Applications.
3. macOS says it could not check the app for malware. Choose **Done**.
4. Open **System Settings → Privacy & Security**. Under Security, choose **Open Anyway** next to Magnesium, and confirm.

Each new version needs step 4 once, because the app is signed ad hoc and not by Apple. If macOS says the app is damaged, the copy did not come from the release page: download it again.

### Accounts and models

1. Open Magnesium. Choose **Connect** beside each subscription you want to use. If you’re signed out, choose **Sign in** and finish in your browser. Each provider’s own app handles login.
2. Open a folder of study materials and start a session. Click the model name under the message box. Search by model or provider and choose an effort level.
3. During a lesson, use **+ → Model** or **⌘⇧J** to change models. Your choice applies from the next reply and becomes the starting model for new sessions. Other lessons keep their own model. Changing providers shares lesson context and requested materials with the new provider.
4. In **Settings → Subscriptions**, **Remove** stops that tutor and removes its models from Magnesium. It leaves saved lessons and the provider’s own sign-in intact. To continue an affected lesson, choose a different model or reconnect.

The window installs its copy of `magnesium` in `~/.local/bin`, replacing any existing copy there. ChatGPT sessions require subscription sign-in through Codex. They reopen with the saved lesson context. Codex can search indexed material, record marks and update plans. It cannot inspect photos, browse the web or write drill files here.

Claude billing and tool permissions are in Settings. When you choose a Claude plan, Magnesium removes `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN` from the Claude Code process. Claude Code can still use credentials from its settings. The window warns you if billing differs.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to build, check and release.

## License

Magnesium is licensed under either of the [MIT license](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option. Unless you say otherwise, any contribution you submit for inclusion is dual-licensed the same way, without extra terms.
