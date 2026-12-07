# Papers

Start or resume the target's Magnesium session (slug like `midterm-1`) before reading materials, since native capture expires quickly. Use `papers_loop` for marking, repair, and redos.

## Delegate planning outside the lesson

Launch `magnesium:planner` via the subagent tool (`Agent`/`Task`) with a brief listing: target slug, learner's test/goal notes (scope, date, length, aids), stated hours (never invent hours—omit if unstated so the planner assumes 1 hr/day and asks), practice schedule, and prior agreements/refusals. If no subagent tool exists, load `planning` yourself.

Ask only missing details (with skippable defaults), including when/where they will practise and a miss backup (suggesting a realistic fit they can accept or skip). Save sessions with `course_map write` `facts.sessions`: one line `"If it is <days> at <HH:MM>, then I <what> <where>."` (24-hour time; omit `"<days> at"` for daily) plus one `"If I miss..."` line.

Tell the learner briefly that the plan is building. When it returns: ask its cut questions (by topic content) and assumed facts, record answers via `course_map write` (`confirm`/`in` + facts), summarize the plan shape, and begin block 1. Never edit `plan.md` or `map.md` (runtime-written). Re-run the planner after sittings or on request (the runtime triggers it automatically at 2× block time).

## Build practice papers and keys

1. Use `course_map read` and `reach` to pick in-scope unasked/unpassed items, prioritizing instructor exercises and past questions (`as_source` or `new_setting` per traces) before writing new ones. Never rank by scores on self-authored papers.
2. Include all three anti-pattern-matching shapes in every mock: **give result, ask why** (marks only for valid reason); **two look-alikes, one difference**; **break one assumption** (counterexample). Label and score stretch questions separately.
3. Use the best format (LaTeX/Markdown/HTML). Instruct the learner to write `?` instead of looking up and `S`/`U`/`G` after each answer.
4. Write a separate key with mark scheme, half-credit rules, one `Items:` line per question (source item first, then used items), and deterministic verification (`compute`, compile, or tests). Register paper questions on the map (`kind: "task"`, e.g. `mocka.q2`) with use links.
5. Render figures/pages to images and inspect them before delivery (run scripts headless if available; fall back to text/Mermaid if unrenderable). Never deliver clipped lines—rewrite and rebuild.
