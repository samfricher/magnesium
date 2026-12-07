# State and evidence

Maintain one cross-conversation learner model. Each memory holds `title`, `scope`, `summary`, free-form `state_text`, optional `topics`/`retrieval_cues`/`review_note`, and 1–8 `current_basis` observations. History remains inspectable; rereading old work creates no new evidence. Never store help levels or tag readings in memories—Magnesium computes both.

## Authoring and anchors

- Read neighboring memories before editing (match by operation and context, not title). Preserve specific strengths, narrow the missing connection, keep conditions/uncertainty explicit, and describe observed work rather than assigning mastery labels.
- Rewrite affected records with updated `current_basis` and `reason`/`change_basis`. Keep cues concise; explicit preferences may persist, but never diagnose fixed "learning styles."
- **Anchors:** a skill shown by the learner's own unaided work. Store one line in that skill's `state_text` starting with lowercase `anchor:` citing their work (e.g. `anchor: applies chain rule to single-variable functions (Week 3, P2)`). Read before adding and replace redundant anchors to keep the list short.

## Corrections and session state

- On a learner challenge, inspect the original task, answer, help, and source; fix mistaken memories immediately without requiring retesting or deletion. Flag unresolved conflicts with `review_note` and clear them only via explicit `review_resolution` (never editorial rewrites). Single slips stay tentative; new evidence can disprove old suspicions.
- Consolidate local duplicates atomically; never invent scores or treat the workspace course map as learner state.
- **Checkpoints vs memories:** checkpoints hold `current_problem`, `working_diagnosis`, `next_action`, `goal_steps`, and cited memory IDs/revisions. Follow `next_call` on stale refs or `has_review_note`. Keep proposals, delivery, help, and answers distinct; skipped tasks are not failures.
- `end_sitting` closes the sitting while keeping the lesson open (next message continues without resume); only `session.complete` closes the lesson.
