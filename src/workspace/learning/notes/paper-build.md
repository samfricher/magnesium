# Note: build a paper

Build a practice paper or mock when the plan calls for it or the learner asks.

## Questions

1. Call `course_map read` on the target for unasked/unpassed items and candidate reach.
2. Prefer instructor exercises and past questions first (posed whole, `as_source` or `new_setting` matching traces); write new questions only for uncovered items.
3. Give small lecture-order sets before full mocks. Label and score beyond-scope stretch questions separately.
4. Include every anti-pattern-matching shape in each mock: **give result, ask why** (marks only for valid reason); **two look-alikes, one difference** (method + deciding feature); **break one assumption** (failing step + counterexample).

## Format, key, and map

- Use the best format (LaTeX when available, Markdown + runnable keys for code, or HTML).
- Instruct the learner: timed, no aids, write `?` instead of looking up, and `S`/`U`/`G` after each answer.
- Write a separate key with mark scheme, half-credit rules, one `Items:` line per question (source item first, then used items), and verification via `compute` or runnable tests.
- Register questions on the map (`kind: "task"`, e.g. `mocka.q2`) with use links, and name the paper in its block.
- Inspect rendered pages so no line clips; when delivering, set the paper as the reply's `task` in `turn` with all its items.
