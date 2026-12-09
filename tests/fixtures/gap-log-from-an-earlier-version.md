# Gap log: <target>

One row per lost-mark part under its first-error course-map item. Magnesium owns the `Gaps` table and computes passes, status (`open`, `1 of 3`, `2 of 3`, `closed`), and `Next redo` dates (3 cold passes on 3 different days: ≥ 1, 3, 7 days apart, compressed before test date; fails reset).

- **Type:** `K` unknown, `S` slow, `N` notation/missing step, `A` arithmetic, `R` misread.
- **Conf:** `S` sure, `U` unsure, `G` guess (blank if omitted); tracked in Scores Notes per part (excluding stretch), never counts as evidence.

## Items

`Tag` is the first-error course-map item ID (`map.md`); `drills.md` holds authored tasks.

## Gaps

Magnesium writes this table—do not edit by hand.

| # | Date | Paper | Q | Tag | What went wrong | Type | Conf | Repair done | Passes | Next redo | Status |
|---|---|---|---|---|---|---|---|---|---|---|---|

## Scores

| Paper | Date | Score | Time used | Notes |
|---|---|---|---|---|
| <PAPER> | <YYYY-MM-DD> | <score>/<marks> | <used>/<min> min | <per-Q marks; Conf right counts; strengths; open items> |

## Stretch items

| # | Date | Paper | Q | What happened | Status |
|---|---|---|---|---|---|
| 1 | <YYYY-MM-DD> | <PAPER> | <Q> | <summary> | open |
