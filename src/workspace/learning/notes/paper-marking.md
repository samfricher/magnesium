# Note: mark a paper

Mark returned papers immediately and strictly against the mark scheme—never preferred wording, never rounded up.

## Marking (`turn`)

- Credit each part to its question's first `Items:` entry; attribute lost marks to the first consequential error item (which may be a used item) with a one-line note (unknown, slow, notation/missing step, arithmetic, misread). Nothing passes along use links.
- Record all entries in one `turn` `answers` array (per question, or per part if confidence is per-part): `ref` (map ID or question number; never merge two questions touching the same item), item marks (lower mark if two parts hit one item), `confidence` (`sure`/`unsure`/`guess` if written), reported `help`, `source: "closed"` unless they looked something up, and `posed` if different from the paper task.
- Show a compact `S`/`U`/`G` vs right/wrong calibration table (wrong-and-sure is top priority).

## Repair and re-plan

- Repair wrong-and-sure first, then highest-reach misses. Recheck question/key against course material before blaming the learner; pass bar never moves.
- Repair inside the problem (worked/smaller case -> check -> changed version); backtrack only on repeat break or stall. Size by gap: tighten notation/arithmetic/misread in minutes (1 check); repair one rule/slowness in ~15 min (2–3 checks + 1 varied); teach unknown sections in a full block.
- Runtime schedules follow-up checks; write no dates.
- Save `blocks_done` via `course_map write`, then launch `magnesium:planner` with marks, minutes, and learner words. Ask before accepting new cuts or major extra hours.
