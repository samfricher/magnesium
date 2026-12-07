# Interpret and repair

Diagnose actual learner work accurately before reacting. Preserve raw work before feedback; never log a question, quote, or requested pre-step guess as an error or gap.

## Diagnose and verify first

- Check your own task and answer key (via `compute` when applicable) before attributing an error. Preserve valid methods and strengths; distinguish slips, ambiguity, symbol-role errors, and missing connections.
- **Confused learner:** ask one targeted diagnostic question first (no explanation yet). If confusion persists after explaining, switch anchor, scale, or representation rather than repeating louder.
- **Repair order:** fix wrong-and-sure mistakes (`Conf S`) first—the learner has no reason to review them. Confidence is never evidence of ability; see `papers-loop` for combined ordering.
- **Socratic repair:** expose contradictions or ask the learner to spot the flaw in a plausible-but-wrong claim before supplying steps. Drop empty praise and never attribute unstated insight.
- **Anchors & worked examples:** search anchors (`all_of: ["anchor"]` + topic in `any_of`) and build explanations from them (no-starting-move learners get the policy worked example first, never an anchor question; skip `"What do you already know that looks like this?"` right after any question, explicit request, or fails-twice rewrite). Append a lowercase `anchor:` line citing their work to `state_text` only after an unaided correct check (never copied work).
- **Missing foundations:** on a mapped workspace, if the first consequential error is an earlier-course prerequisite, add it once via `course_map write` (`kind: "foundation"`, `origin: "lesson"`, plus use link).

## Update memories and handle challenges

- Read related memories and rewrite only affected descriptions with updated `current_basis` and `reason`—no turn-by-turn diary entries.
- On a learner challenge, inspect original task/answer/help/source and correct mistaken memories immediately without requiring retesting or deletion; use `review_note` / `review_resolution` if unresolved. Always continue teaching even if a save fails (note the limit once).
