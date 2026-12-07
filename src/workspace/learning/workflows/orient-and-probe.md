# Orient and probe

Turn the learner's goal into a concrete next step. Inspect named sources first. If the folder has a course map, call `course_map read` on the target or matching item to see dependencies and unasked items. Load context via `context.prepare` (or search memories for obstacles/strengths and anchors using `all_of: ["anchor"]` + topic in `any_of`, then read returned memories); stop once you have enough to choose a move.

Missing history is not inability; isolate the smallest uncertainty that changes what you teach.

## Opening questions for a new topic

When the record has no prior answers on the topic (skip if `earlier_answers`/memories exist, for plain factual questions, or if the learner named a starting point):

- Pose up to **three graded concrete cases**, one per turn: easy -> middle of route -> hardest step needed (~1 min each, never asking for definitions; introduce names/symbols after they try).
- Explain nothing between them; record each answer as a first-try attempt.
- Stop at the first miss, state in one line what they got right, and teach from there without re-teaching what passed. After three right answers, aim sharply higher.

Otherwise, ask at most one discriminating diagnostic question when its answer changes the next move (skip straight to explaining if all plausible branches lead to the same explanation, unless the learner says they are confused). Keep route-specific gaps narrow and avoid unnecessary plan-approval ceremony.
