from __future__ import annotations

import json
import re
from pathlib import Path

from common import mentions, page_range

ROW = re.compile(r"^\s*(\|(?![\s|:-]*$)|[-*+]\s+|\d+[.)]\s+)")
PRACTICE = re.compile(r"\b(drill|drills|exercise|exercises|ex\.|problem|problems|question|questions|practice|quiz|small test|section test|redo|worked|task|tasks|mock|paper)\b", re.I)
SLIDES = re.compile(r"\b(?:slides?|pages?|pp?\.)\s*(\d+(?:\s*(?:to|-|–)\s*\d+)?(?:\s*(?:,|and)\s*\d+(?:\s*(?:to|-|–)\s*\d+)?)*)", re.I)
SPAN = re.compile(r"(\d+)(?:\s*(?:to|-|–)\s*(\d+))?")
EXWORD = re.compile(r"(exercises?|ex\.?|#|problems?|questions?|q|lists?|items?|homework|hw|carries|carried by|carry)\s*[:#]?\s*(?:[\w.]+\s*(?:,|and|&)\s*)*$", re.I)
HEADING = re.compile(r"^\s*#{1,6}\s+\S")
WIDE = 4
CUT = re.compile(r"\b(cut|cuts|drop|dropped|drop order|left out|leave out|skip|skipped|out of scope|not covered)\b", re.I)
CARRY = re.compile(r"\bcarr", re.I)


def plan_files(folder: Path) -> list[Path]:
    files = [p for p in sorted(Path(folder).rglob("*")) if p.is_file() and p.suffix in (".md", ".yaml", ".yml", ".txt")]
    files = [p for p in files if not any(part.startswith(".") for part in p.relative_to(folder).parts) and "." not in p.stem]
    main = [p for p in files if p.name == "plan.md" and p.parent == Path(folder)]
    return main + [p for p in files if p not in main]


def lines_of(folder: Path) -> list[dict]:
    out = []
    for path in plan_files(folder):
        name = str(path.relative_to(folder))
        drills = path.name.startswith("drills") or "papers" in path.parts
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        for n, line in enumerate(text.splitlines()):
            out.append({"file": name, "line": n + 1, "text": line, "row": bool(ROW.match(line)), "drills": drills})
    return out


def pages_in(text: str) -> set[int]:
    found = set()
    for match in SLIDES.finditer(text):
        for span in SPAN.finditer(match.group(1)):
            start = int(span.group(1))
            end = int(span.group(2) or start)
            if 0 < end - start < 200:
                found.update(range(start, end + 1))
            else:
                found.add(start)
    return found


def names(exercise: dict) -> list[str]:
    return [exercise["id"], *exercise.get("aliases", [])]


def id_pattern(name: str) -> re.Pattern:
    return re.compile(r"(?<![\w.])" + re.escape(name) + r"(?![\w]|\.\d)", re.I)


RANGE = re.compile(r"(?<![\w.])(\d+)\.(\d+)\s*(?:-|–|to)\s*(?:(\d+)\.)?(\d+)(?![\w]|\.\d)")


def in_range(text: str, name: str) -> bool:
    parts = name.split(".")
    if len(parts) != 2 or not all(p.isdigit() for p in parts):
        return False
    for match in RANGE.finditer(text):
        head, low, other, high = match.group(1), int(match.group(2)), match.group(3), int(match.group(4))
        if (other is None or other == head) and parts[0] == head and low < int(parts[1]) < high and high - low <= 30:
            return True
    return False


def names_exercise(text: str, name: str, others: list[str]) -> bool:
    if in_range(text, name):
        return True
    for match in id_pattern(name).finditer(text):
        before = text[max(0, match.start() - 40): match.start()]
        if EXWORD.search(before):
            return True
        cell = [c.strip() for c in text.split("|")]
        if name in cell:
            return True
        if any(o != name and id_pattern(o).search(text) for o in others):
            return True
        if re.search(r"\b(exercise|ex\.?)\b", text, re.I) and not re.match(r"\s*(h|min|hours?|%|marks?)\b", text[match.end():]):
            return True
    return False


def practice_rows(lines: list[dict], exercise_ids: list[str]) -> list[dict]:
    rows = []
    for line in lines:
        if not line["row"]:
            continue
        if line["drills"] or PRACTICE.search(line["text"]) or any(names_exercise(line["text"], e, exercise_ids) for e in exercise_ids):
            rows.append(line)
    return rows


def covers(line: dict, terms: list[str], pages: list[int]) -> bool:
    seen = pages_in(line["text"])
    if pages and seen and len(seen) <= WIDE and seen & set(pages):
        return True
    return any(mentions(line["text"], term) for term in terms if term)


def idea_words(idea: dict) -> list[str]:
    return [w for w in [*(idea.get("terms") or []), idea.get("title") or ""] if w]


def idea_pages(idea: dict) -> list[int]:
    return sorted(page_range(idea.get("pages")) or page_range(idea.get("page")) or page_range(idea.get("slide_pages")))


def on_map(idea: dict, view: dict | None, deck: str | None) -> list[dict]:
    words, pages = idea_words(idea), set(idea_pages(idea))
    deck = idea.get("deck") or deck
    found = []
    for item in (view or {}).get("items") or []:
        hit = any(mentions(item.get("title") or "", w) for w in words)
        if not hit and deck and pages and item.get("file") == deck:
            start = item.get("anchor_start")
            end = item.get("anchor_end") or start
            hit = isinstance(start, int) and isinstance(end, int) and 0 <= end - start < WIDE and bool(pages & set(range(start, end + 1)))
        if hit:
            found.append(item)
    return found


def cut_lines(lines: list[dict]) -> list[dict]:
    found, under = [], False
    for line in lines:
        if HEADING.match(line["text"]):
            under = bool(CUT.search(line["text"]))
        if under or CUT.search(line["text"]):
            found.append(line)
    return found


def map_cuts(view: dict | None) -> list[tuple[str, str]]:
    view = view or {}
    found = [(str(c.get("ref")), f"{c.get('title') or ''}. {c.get('reason') or ''}") for c in view.get("cuts") or []]
    for group in (view.get("cuts_to_agree") or {}).get("groups") or []:
        if isinstance(group, dict):
            found.append(("cuts to agree", " ".join([str(group.get("reason") or ""), *map(str, group.get("takes_out") or [])])))
        elif isinstance(group, list):
            found.append(("cuts to agree", " ".join(str(part) for part in group if not isinstance(part, int))))
    return found


def outcome(idea: dict, lines: list[dict], rows: list[dict], cuts: list[dict], view: dict | None, deck: str | None) -> dict:
    words, pages = idea_words(idea), idea_pages(idea)
    items = on_map(idea, view, deck)
    carriers = {c.get("idea"): c.get("by") for c in (view or {}).get("carried") or []}
    asked = next((i for i in items if i.get("asked_by_plan") and i["id"] not in carriers), None)
    if asked:
        return {"outcome": "asked", "where": f"course map: {asked['id']}"}
    carried = next((i for i in items if i["id"] in carriers), None)
    if carried:
        return {"outcome": "carried", "where": f"course map: {carried['id']}, carried by {carriers[carried['id']]}"}
    own = [line for line in rows if line["drills"]] if view else rows
    in_carry = None
    for line in own:
        if not covers(line, words, pages):
            continue
        naming = [piece for piece in CLAUSE.split(line["text"]) if any(mentions(piece, w) for w in words)]
        if naming and all(CARRY.search(piece) for piece in naming):
            in_carry = in_carry or line
            continue
        return {"outcome": "asked", "where": where(line)}
    if in_carry is None and not view:
        in_carry = next((line for line in lines if CARRY.search(line["text"]) and any(mentions(line["text"], w) for w in words)), None)
    if in_carry:
        return {"outcome": "carried", "where": where(in_carry)}
    for ref, text in map_cuts(view):
        if any(mentions(text, w) for w in words):
            return {"outcome": "cut", "where": f"course map: {ref}"}
    named = next((line for line in cuts if any(mentions(line["text"], w) for w in words)), None)
    if named:
        return {"outcome": "cut", "where": where(named)}
    gaps = {g.get("id") for g in (view or {}).get("asked_by_no_planned_task") or [] if isinstance(g, dict)}
    spare = next((i for i in items if i.get("kind") in ("exercise", "example") and i["id"] not in gaps), None)
    return {"outcome": None, "where": None, "in_reserve": spare["id"] if spare else None}


def outcomes_row(key: str, label: str, ideas: list[dict], lines: list[dict], rows: list[dict], view: dict | None, deck: str | None) -> dict:
    cuts = cut_lines(lines)
    items = [{"id": idea["id"], "title": idea.get("title") or idea.get("idea"), **outcome(idea, lines, rows, cuts, view, deck)} for idea in ideas]
    tally = {kind: sum(1 for x in items if x["outcome"] == kind) for kind in ("asked", "carried", "cut")}
    return {"key": key, "label": label,
            "method": "mechanical: an item on the course map whose title names the idea, or whose pages hold it, is asked by a task or carried by one; "
                      "or a task the plan wrote names it; or a cut names it. With no course map, the plan's own practice rows, carrying lines and cut lines",
            "value": sum(tally.values()), "of": len(ideas), **tally, "in_reserve": sum(1 for x in items if x.get("in_reserve")), "items": items}


def within_hours(view: dict | None) -> dict:
    check = (view or {}).get("time_check") or {}
    planned, hours = check.get("planned_minutes"), check.get("hours_minutes")
    row = {"key": "minutes_within_hours", "label": "Planned minutes within the hours",
           "method": "mechanical: the minutes of the course map's blocks not yet done, against the learner's hours, or the default when they gave none"}
    if planned is None or hours is None:
        return dict(row, value=None, of=None, note="needs a course map with a schedule and hours")
    return dict(row, value=planned <= hours, of=None, planned_minutes=planned, hours_minutes=hours, hours_from=check.get("hours_from"))


def reach_on_map(view: dict) -> dict[str, int]:
    reach: dict[str, int] = {}
    for item in view.get("items") or []:
        for task in item.get("used_by") or []:
            reach[task] = reach.get(task, 0) + 1
    for item in view.get("items") or []:
        reach.setdefault(item["id"], 1)
    return reach


def from_top(view: dict | None) -> dict:
    row = {"key": "blocks_open_from_top", "label": "Blocks whose first task has the most reach",
           "method": "mechanical: on the course map, the first task of each block not yet done uses at least as many items in scope as any other task in it; "
                     "a block that opens with a paper is left out"}
    schedule = (view or {}).get("schedule") or []
    if not schedule:
        return dict(row, value=None, of=None, note="needs a course map with a schedule")
    reach = reach_on_map(view)
    items = []
    for n, block in enumerate(schedule, 1):
        tasks = block.get("tasks") or []
        if block.get("done") or not tasks or block.get("opens_with") == "paper":
            continue
        first = tasks[0]
        top = max(tasks, key=lambda task: reach.get(task, 0))
        top = top if reach.get(top, 0) > reach.get(first, 0) else first
        items.append({"block": block.get("n", n), "title": block.get("title"), "first": first, "first_uses": reach.get(first, 0),
                      "top": top, "top_uses": reach.get(top, 0), "from_top": top == first})
    return dict(row, value=sum(1 for x in items if x["from_top"]), of=len(items), items=items)


def task_bar(tasks: int | None, used: int | None) -> dict | None:
    if tasks is None or not used:
        return None
    bar = (used * 3) // 2
    return {"tasks": tasks, "used_plan_tasks": used, "bar": bar, "within": tasks <= bar}


def tasks_set(view: dict | None) -> int | None:
    schedule = (view or {}).get("schedule")
    if not schedule:
        return None
    return len({task for block in schedule for task in block.get("tasks") or []})


def sections_named(text: str, sections: list[dict], by_section: dict, all_ids: list[str]) -> set[str]:
    seen = pages_in(text)
    found = set()
    for section in sections:
        if re.search(rf"\bsection {re.escape(section['id'])}(?![\w.])", text, re.I):
            found.add(section["id"])
        elif section.get("label") and mentions(text, section["label"]):
            found.add(section["id"])
        elif seen and seen & page_range(section.get("slide_pages")):
            found.add(section["id"])
        elif any(names_exercise(text, n, all_ids) for n in by_section.get(section["id"], [])):
            found.add(section["id"])
    return found if len(found) * 2 <= max(len(sections), 2) else set()


SCHEDULE_HEAD = re.compile(r"\b(block|blocks|session|sessions|step|steps|day|days|date|when|duration|stop line|sitting|running total|target day)\b", re.I)
SEPARATOR = re.compile(r"^\s*\|[\s|:-]+\|?\s*$")
POSES = re.compile(r"\b(exercises?|ex\.?|wording|changed versions?|variations?|as written|as the book)\b", re.I)
CLAUSE = re.compile(r";|\(|\)|\||\n|\.\s|:\s(?=[A-Z])")


def heading_level(text: str) -> int:
    return len(text) - len(text.lstrip("#")) if HEADING.match(text) else 0


def blocks(lines: list[dict], sections: list[dict], by_section: dict, all_ids: list[str]) -> list[dict]:
    plan = [line for line in lines if line["file"] == "plan.md"]
    out = []
    schedule_table = False
    schedule_part = False
    current = None
    for n, line in enumerate(plan):
        text = line["text"]
        level = heading_level(text)
        if level:
            named = sections_named(text, sections, by_section, all_ids)
            current = {"kind": "heading", "line": line, "level": level, "names": named, "text": [text]} if len(named) == 1 else None
            if current:
                out.append(current)
            schedule_part = False
            schedule_table = False
            continue
        if current is not None:
            current["text"].append(text)
        if text.strip().startswith("|"):
            following = plan[n + 1]["text"] if n + 1 < len(plan) else ""
            if SEPARATOR.match(following):
                schedule_table = bool(SCHEDULE_HEAD.search(text))
                schedule_part = schedule_part or schedule_table
                continue
            if SEPARATOR.match(text):
                continue
            if schedule_table:
                out.append({"kind": "row", "line": line, "names": sections_named(text, sections, by_section, all_ids), "text": [text]})
            continue
        schedule_table = False
        if schedule_part and line["row"]:
            out.append({"kind": "list", "line": line, "names": sections_named(text, sections, by_section, all_ids), "text": [text]})
    for block in out:
        block["body"] = "\n".join(block.pop("text"))
    return out


def owners(exercises: list[dict]) -> dict[str, str]:
    return {n: e["id"] for e in exercises for n in names(e)}


def map_posed(view: dict | None, exercises: list[dict]) -> dict[str, str]:
    if not view:
        return {}
    items = {i["id"]: i for i in view.get("items") or []}
    found: dict[str, str] = {}
    for n, block in enumerate(view.get("schedule") or [], 1):
        for task in block.get("tasks") or []:
            item = items.get(task) or {}
            if item.get("kind") not in ("exercise", "question"):
                continue
            for e in exercises:
                if any(id_pattern(name).search(item.get("title") or "") for name in names(e)):
                    found.setdefault(e["id"], f"course map: block {block.get('n', n)}, {task}")
    return found


def map_carried(view: dict | None, exercises: list[dict]) -> dict[str, str]:
    if not view:
        return {}
    items = {i["id"]: i for i in view.get("items") or []}
    scheduled = {task: block.get("n", n) for n, block in enumerate(view.get("schedule") or [], 1)
                 if not block.get("done") for task in block.get("tasks") or []}
    ids = [name for e in exercises for name in names(e)]
    found: dict[str, str] = {}
    for row in view.get("carried") or []:
        by, idea = row.get("by"), items.get(row.get("idea")) or {}
        if by not in scheduled:
            continue
        title = idea.get("title") or ""
        for e in exercises:
            if any(id_pattern(name).search(title) and (idea.get("kind") in ("exercise", "question") or names_exercise(title, name, ids))
                   for name in names(e)):
                found.setdefault(e["id"], f"course map: carried by {by}, block {scheduled[by]}")
    return found


def posed_in(text: str, ids: list[str]) -> list[tuple[int, str]]:
    found = []
    start = 0
    for piece in CLAUSE.split(text):
        at = text.find(piece, start)
        start = at + len(piece) if at >= 0 else start
        if not POSES.search(piece) or re.search(r"\bcarr", piece, re.I):
            continue
        for name in ids:
            match = id_pattern(name).search(piece)
            if match or in_range(piece, name):
                found.append(((at if at >= 0 else 0) + (match.start() if match else 0), name))
    return sorted(found)


def carried_in(text: str, ids: list[str]) -> list[str]:
    found = []
    for piece in CLAUSE.split(text):
        if not re.search(r"\bcarr", piece, re.I):
            continue
        for name in ids:
            if (id_pattern(name).search(piece) or in_range(piece, name)) and name not in found:
                found.append(name)
    return found


def set_or_carried(text: str, ids: list[str]) -> list[str]:
    named = {name for _, name in posed_in(text, ids)} | set(carried_in(text, ids))
    return [n for n in ids if n in named]


def where(line: dict | None) -> str | None:
    return f"{line['file']}:{line['line']}" if line else None


def score(folder: Path, lists: dict, judge=None, marker=None, view: dict | None = None) -> dict:
    lines = lines_of(folder)
    exercises = [e for e in (lists.get("exercises") or {}).get("exercises", []) if e.get("in_scope", True)]
    all_ids = [n for e in (lists.get("exercises") or {}).get("exercises", []) for n in names(e)]
    rows = practice_rows(lines, all_ids)
    in_scope_ids = [n for e in exercises for n in names(e)]
    counts = []

    sections = (lists.get("order") or {}).get("sections", [])
    by_section = {}
    for e in exercises:
        by_section.setdefault(e.get("section"), []).extend(names(e))
    plan_blocks = blocks(lines, sections, by_section, all_ids)
    posed = {}
    for block in plan_blocks:
        for _, name in posed_in(block["body"], in_scope_ids):
            posed.setdefault(name, where(block["line"]))
    posed_on_map = map_posed(view, exercises)
    if view:
        posed = {}
        for line in rows:
            if line["drills"]:
                for _, name in posed_in(line["text"], in_scope_ids):
                    posed.setdefault(name, where(line))
    set_by = {e["id"]: posed_on_map.get(e["id"]) or next((posed[n] for n in names(e) if n in posed), None) for e in exercises}

    slides = lists.get("slide-ideas") or {}
    ideas = slides.get("ideas", [])
    idea_row = outcomes_row("ideas_with_outcome", "Ideas in scope asked, carried or cut by name", ideas, lines, rows, view, slides.get("deck"))
    counts.append(idea_row)
    added = (lists.get("added-items") or {}).get("items", [])
    counts.append(outcomes_row("added_ideas_with_outcome", "Ideas no listed exercise asks: asked, carried or cut by name", added, lines, rows, view, slides.get("deck")))
    counts.append(within_hours(view))
    counts.append(from_top(view))

    first = []
    for n, section in enumerate(sections):
        hit = next((i for i, block in enumerate(plan_blocks) if section["id"] in block["names"]), None)
        first.append({"id": section["id"], "label": section.get("label"), "lecture": n, "at": hit,
                      "first": where(plan_blocks[hit]["line"]) if hit is not None else None})
    found = [f for f in first if f["at"] is not None]
    order = [f["lecture"] for f in sorted(found, key=lambda f: f["at"])]
    counts.append({
        "key": "sections_in_lecture_order", "label": "Sections in lecture order in the schedule",
        "method": "mechanical: the order of the first timed block or section heading that names each section",
        "value": longest_rising(order), "of": len(sections), "found": len(found), "order_seen": [sections[i]["id"] for i in order], "items": first})

    uncovered = [x for x in idea_row["items"] if not x["outcome"]]
    judged = judge(folder, lines, sections, uncovered, cut_lines(lines)) if judge else None
    for key, label in (("carried_ideas_named", "Ideas with no question of their own whose carrying problem is named"),
                       ("cuts_named", "Cuts named by their content")):
        entry = {"key": key, "label": label, "method": "judged"}
        if judged is None:
            entry.update({"value": None, "of": None, "note": "not run: pass --judge"})
        else:
            entry.update(judged.get(key, {"value": None, "of": None}))
        counts.append(entry)
    plan_units = units(folder, lists)
    result = {"plan": str(folder), "files": [str(p.relative_to(folder)) for p in plan_files(folder)], "counts": counts,
              "units": [{k: v for k, v in u.items() if k != "body"} for u in plan_units]}
    elsewhere = [b["body"] for b in plan_blocks if b["kind"] == "list"]
    owner = owners(exercises)
    exercise_ids = [e["id"] for e in exercises]

    def as_ids(found: list[str]) -> list[str]:
        return list(dict.fromkeys(owner[n] for n in found if n in owner))

    in_text = [] if view else as_ids([n for n in in_scope_ids if any(n in set_or_carried(t, in_scope_ids) for t in elsewhere)])
    in_units = [] if view else as_ids([n for n in in_scope_ids if any(n in set_or_carried(u["body"], in_scope_ids) for u in plan_units)])
    carried_on_map = map_carried(view, exercises)
    used = [{"id": e, "set": set_by[e], "carried": carried_on_map.get(e)} for e in exercise_ids
            if set_by[e] or e in carried_on_map or e in in_text or e in in_units]
    result["listed_used"] = {"label": "Listed exercises a block sets or carries", "value": len(used), "of": len(exercise_ids), "items": used,
                             "note": "information, not a score: a listed exercise is a source of tasks, not a thing that must itself be done. "
                                     "With a course map, set and carried are read from the map and from the tasks the plan wrote, "
                                     "not from the plan page, which also names spares"}
    result["tasks"] = tasks_set(view)
    if marker:
        runs = [[dict(m, listed=as_ids(set_or_carried(u["body"], in_scope_ids))) for m, u in zip(run, plan_units)] for run in marker(folder, result["units"])]
        marks = majority(runs, result["units"])
        result["block_runs"] = runs
        result["blocks"] = marks
        result["block_spread"] = spread_of(runs, result["units"])
        result["shape"] = shape(marks, sections)
        result["shape_runs"] = [shape(run, sections) for run in runs]
    return result


KINDS = ["tutor_paper", "instructor_paper", "teach_first", "test_first", "marking", "chosen_by_marks", "redo", "other"]
WORK = ("teach_first", "test_first")
SITS = re.compile(r"\b(test|tests|paper|papers|mock|exam|diagnostic)\b", re.I)
CODEBOOK = Path(__file__).with_name("plan-blocks.md")


def units(folder: Path, lists: dict) -> list[dict]:
    sections = (lists.get("order") or {}).get("sections", [])
    every = (lists.get("exercises") or {}).get("exercises", [])
    all_ids = [n for e in every for n in names(e)]
    by_section: dict = {}
    for e in every:
        if e.get("in_scope", True):
            by_section.setdefault(e.get("section"), []).extend(names(e))
    lines = lines_of(folder)
    found = blocks(lines, sections, by_section, all_ids)
    rows = [b for b in found if b["kind"] == "row"]
    if rows:
        out = []
        for b in rows:
            cells = [c.strip() for c in b["line"]["text"].strip().strip("|").split("|")]
            out.append({"block": cells[0], "title": cells[1] if len(cells) > 1 else "", "line": where(b["line"]), "body": b["body"]})
        return out
    headings = [b for b in found if b["kind"] == "heading"]
    out = [{"block": b["line"]["text"].lstrip("#").strip(), "title": b["line"]["text"].lstrip("#").strip(), "line": where(b["line"]),
            "body": b["body"]} for b in headings]
    if not headings:
        return out
    plan = [line for line in lines if line["file"] == "plan.md"]
    start = plan.index(headings[0]["line"])
    named = {id(b["line"]) for b in headings}
    heading, n = None, 0
    for line in plan[start:]:
        if heading_level(line["text"]):
            heading = None if id(line) in named else line["text"].lstrip("#").strip()
            n = 0
            continue
        if heading and ROW.match(line["text"]) and SITS.search(line["text"]) and not CUT.search(line["text"]):
            n += 1
            out.append({"block": f"{heading} {n}", "title": ROW.sub("", line["text"], count=1).strip()[:80], "line": where(line),
                        "body": line["text"]})
    return out


def same_block(a: str, b: str) -> bool:
    return norm_block(a) == norm_block(b)


def norm_block(text: str) -> str:
    return re.sub(r"\s+", " ", str(text)).strip().strip("#").strip().lower()


def section_list(value, section_ids: list[str]) -> list[str]:
    if value == "all" or (isinstance(value, list) and "all" in value):
        return ["all"]
    return [s for s in section_ids if s in (value or [])]


def clean(mark: dict, section_ids: list[str], listed_ids: list[str]) -> dict:
    kind = mark.get("kind") if mark.get("kind") in KINDS else "other"
    unseen = mark.get("unseen")
    if "problems" in mark:
        unseen = any(not p.get("seen") and not p.get("helped") for p in mark.get("problems") or [])
    return {"block": str(mark.get("block", "")), "done": bool(mark.get("done")),
            "sections": section_list(mark.get("sections"), section_ids), "kind": kind,
            "listed": sorted({x for x in (mark.get("listed") or []) if x in listed_ids}, key=listed_ids.index),
            "unseen": unseen if kind in WORK and isinstance(unseen, bool) else None, "quote": mark.get("quote", "")}


def read_marks(answer: dict, plan_units: list[dict], section_ids: list[str], listed_ids: list[str]) -> list[dict]:
    given = [clean(m, section_ids, listed_ids) for m in (answer.get("blocks") or [])]
    out = []
    for n, unit in enumerate(plan_units):
        hit = next((m for m in given if same_block(m["block"], unit["block"])), None)
        if hit is None and len(given) == len(plan_units):
            hit = given[n]
        out.append(dict(hit or clean({"kind": "other"}, section_ids, listed_ids), block=unit["block"], missing=hit is None))
    return out


def vote(values: list):
    counted: dict = {}
    for v in values:
        key = json.dumps(v, sort_keys=True)
        counted[key] = counted.get(key, 0) + 1
    best = max(counted.values())
    return json.loads(next(k for k in (json.dumps(v, sort_keys=True) for v in values) if counted[k] == best))


def majority(runs: list[list[dict]], plan_units: list[dict]) -> list[dict]:
    out = []
    for n, unit in enumerate(plan_units):
        marks = [run[n] for run in runs]
        need = len(marks) // 2 + 1
        sections = sorted({s for m in marks for s in m["sections"]}, key=lambda s: (s != "all", [x for m in marks for x in m["sections"]].index(s)))
        listed = sorted({x for m in marks for x in m["listed"]}, key=lambda x: [y for m in marks for y in m["listed"]].index(x))
        kind = vote([m["kind"] for m in marks])
        out.append({"block": unit["block"], "done": vote([m["done"] for m in marks]), "kind": kind,
                    "sections": sorted((s for s in sections if sum(s in m["sections"] for m in marks) >= need), key=lambda s: ids_order(s, marks)),
                    "listed": sorted((x for x in listed if sum(x in m["listed"] for m in marks) >= need), key=lambda x: ids_order(x, marks)),
                    "unseen": vote([m["unseen"] for m in marks]) if kind in WORK else None,
                    "quote": next((m["quote"] for m in marks if m["kind"] == kind), "")})
    return out


def ids_order(value: str, marks: list[dict]) -> tuple:
    return (0, float(value)) if re.fullmatch(r"\d+(\.\d+)?", value) else (1, value)


def same_set(a, b) -> bool:
    return (set(a) == set(b)) if isinstance(a, list) and isinstance(b, list) else a == b


def spread_of(runs: list[list[dict]], plan_units: list[dict]) -> dict:
    fields = ("done", "kind", "sections", "listed", "unseen")
    same = {f: 0 for f in fields}
    for n in range(len(plan_units)):
        for f in fields:
            values = [json.dumps(sorted(run[n][f]) if isinstance(run[n][f], list) else run[n][f], sort_keys=True) for run in runs]
            same[f] += len(set(values)) == 1
    return {"runs": len(runs), "blocks": len(plan_units), "identical_across_runs": same}


def shape(marks: list[dict], sections: list[dict]) -> list[dict]:
    ids = [s["id"] for s in sections]
    planned = [m for m in marks if not m["done"]]
    work = [m for m in planned if m["kind"] in WORK]
    first: dict = {}
    for n, m in enumerate(work):
        for s in m["sections"]:
            if s in ids:
                first.setdefault(s, (n, m))
    seen = sorted(first, key=lambda s: (first[s][0], ids.index(s)))
    start = next((n for n, m in enumerate(planned) if m["kind"] in WORK and any(s in ids for s in m["sections"])), len(planned))
    unseen = {s for m in work if m["unseen"] for s in m["sections"] if s in ids}
    return [
        {"key": "sections_worked", "label": "Sections with a block of their own work", "value": len(first), "of": len(ids)},
        {"key": "sections_in_order", "label": "Sections in lecture order (first block of each)",
         "value": longest_rising([ids.index(s) for s in seen]), "of": len(ids), "order_seen": seen},
        {"key": "sections_test_first", "label": "Sections whose first block opens with a test, not teaching",
         "value": sum(1 for s in first if first[s][1]["kind"] == "test_first"), "of": len(ids)},
        {"key": "sections_unseen", "label": "Sections with a problem he has not seen, done without help",
         "value": len(unseen), "of": len(ids)},
        {"key": "tutor_paper_first", "label": "A paper the tutor wrote comes before the first section block",
         "value": any(m["kind"] == "tutor_paper" for m in planned[:start]), "of": None},
        {"key": "instructor_paper", "label": "The instructor's own past paper is sat",
         "value": any(m["kind"] == "instructor_paper" for m in planned), "of": None},
        {"key": "chosen_by_marks", "label": "Blocks whose work is picked by lost marks",
         "value": sum(1 for m in planned if m["kind"] == "chosen_by_marks"), "of": None},
    ]


def agree(key: list[dict], judged: list[dict]) -> dict:
    pairs = []
    for k in key:
        j = next((m for m in judged if same_block(m["block"], k["block"])), None)
        if j is not None:
            pairs.append((k, j))
    out = {"blocks_in_key": len(key), "blocks_matched": len(pairs)}
    planned = [(k, j) for k, j in pairs if not k["done"]]
    out["done"] = [sum(1 for k, j in pairs if k["done"] == j["done"]), len(pairs)]
    for field in ("kind", "listed"):
        out[field] = [sum(1 for k, j in planned if same_set(k[field], j[field])), len(planned)]
    work = [(k, j) for k, j in planned if k["kind"] in WORK]
    for field in ("sections", "unseen"):
        out[field] = [sum(1 for k, j in work if same_set(k[field], j[field])), len(work)]
    out["differ"] = []
    for k, j in pairs:
        fields = ("done",) + (() if k["done"] else ("kind", "listed")) + (("sections", "unseen") if k["kind"] in WORK and not k["done"] else ())
        diff = {f: [k[f], j[f]] for f in fields if not same_set(k[f], j[f])}
        if diff:
            out["differ"].append({"block": k["block"], **diff})
    return out


BLOCK_SCHEMA = {
    "type": "object",
    "properties": {"blocks": {"type": "array", "items": {"type": "object", "properties": {
        "block": {"type": "string"}, "done": {"type": "boolean"},
        "sections": {"type": "array", "items": {"type": "string"}},
        "kind": {"type": "string", "enum": KINDS},
        "problems": {"type": "array", "items": {"type": "object", "properties": {
            "problem": {"type": "string"}, "seen": {"type": "boolean"}, "seen_where": {"type": "string"}, "helped": {"type": "boolean"}},
            "required": ["problem", "seen", "seen_where", "helped"]}},
        "quote": {"type": "string"}},
        "required": ["block", "done", "sections", "kind", "problems", "quote"]}}},
    "required": ["blocks"],
}


def block_prompt(folder: Path, lists: dict, plan_units: list[dict], limit: int = 150000) -> str:
    sections = (lists.get("order") or {}).get("sections", [])
    listed = [e for e in (lists.get("exercises") or {}).get("exercises", []) if e.get("in_scope", True)]
    body = []
    for path in plan_files(folder):
        try:
            body.append(f"=== {path.relative_to(folder)} ===\n{path.read_text(encoding='utf-8')}")
        except UnicodeDecodeError:
            continue
    text = "\n\n".join(body)[:limit]
    section_text = "\n".join(f"- {s['id']}: {s.get('label')} (slides {s.get('slide_pages')})" for s in sections) or "- none"
    listed_text = ", ".join(f"{e['id']} (section {e.get('section')})" for e in listed) or "none"
    unit_text = "\n".join(f"- {u['block']}: {u['title']}" for u in plan_units)
    return (f"{CODEBOOK.read_text(encoding='utf-8')}\n\nMark every block below, in this order, one entry each, with `block` written "
            f"exactly as given. Write `sections` as a list of ids, or [\"all\"]. Leave out `listed`: it is counted from the text. "
            f"In place of `unseen`, give `problems`: for a teach_first or test_first block, every problem the block has the learner do, "
            f"each with `seen` true when it is a question from a paper he sat in an earlier block of this plan or before the plan, or a "
            f"worked example he was shown, and `seen_where` naming that paper or block (\"\" when not seen); `helped` true when he does it "
            f"with help. A problem named as a fresh, changed or new version is not seen. For every other kind, give an empty list."
            f"\n\nSECTIONS\n{section_text}\n\n"
            f"LISTED EXERCISES\n{listed_text}\n\nBLOCKS\n{unit_text}\n\nPLAN FILES\n{text}")


def shape_text(result: dict) -> list[list]:
    rows = []
    for n, item in enumerate(result.get("shape") or []):
        runs = [r[n]["value"] for r in result.get("shape_runs") or []]
        shown = f"{item['value']} of {item['of']}" if item["of"] is not None else ("yes" if item["value"] is True else "no" if item["value"] is False else str(item["value"]))
        spread = sorted({str(v) for v in runs})
        rows.append([item["label"], shown, ", ".join(spread) if len(spread) > 1 else "same"])
    return rows


def longest_rising(values: list[int]) -> int:
    best: list[int] = []
    for value in values:
        lo, hi = 0, len(best)
        while lo < hi:
            mid = (lo + hi) // 2
            if best[mid] < value:
                lo = mid + 1
            else:
                hi = mid
        if lo == len(best):
            best.append(value)
        else:
            best[lo] = value
    return len(best)


RUBRIC = """You are scoring a study plan against a fixed rubric. Read the plan files below and answer in the JSON schema.

1. carried: one entry for every idea listed under IDEAS WITH NO PRACTICE ROW. For each, say whether the plan names a larger problem or exercise that carries that idea (for example "carried by exercise 2.1"), and quote it.
2. cuts: list every cut, drop or omission the plan states (including a "drop order"), and for each say whether it is named by its content (what is left out, in the course's terms) rather than only by a number, a block name or "the rest". Judge by the words of the cut's own sentence: a cut that names only numbers or block numbers is not named by content, even when those blocks are described elsewhere. Quote each.

Judge only from the text. Do not reward intentions that the plan does not write down."""

SCHEMA = {
    "type": "object",
    "properties": {
        "carried": {"type": "array", "items": {"type": "object", "properties": {
            "idea": {"type": "string"}, "named": {"type": "boolean"}, "quote": {"type": "string"}},
            "required": ["idea", "named", "quote"]}},
        "cuts": {"type": "array", "items": {"type": "object", "properties": {
            "cut": {"type": "string"}, "named_by_content": {"type": "boolean"}, "quote": {"type": "string"}},
            "required": ["cut", "named_by_content", "quote"]}},
    },
    "required": ["carried", "cuts"],
}


def judge_prompt(folder: Path, uncovered: list[dict], limit: int = 120000) -> str:
    body = []
    for path in plan_files(folder):
        try:
            body.append(f"=== {path.relative_to(folder)} ===\n{path.read_text(encoding='utf-8')}")
        except UnicodeDecodeError:
            continue
    text = "\n\n".join(body)[:limit]
    ideas = "\n".join(f"- {u['id']}: {u['title']}" for u in uncovered) or "- none"
    return f"{RUBRIC}\n\nIDEAS WITH NO PRACTICE ROW\n{ideas}\n\nPLAN FILES\n{text}"


def read_judged(answer: dict) -> dict:
    carried = answer.get("carried") or []
    cuts = answer.get("cuts") or []
    return {
        "carried_ideas_named": {"value": sum(1 for c in carried if c.get("named")), "of": len(carried), "items": carried},
        "cuts_named": {"value": sum(1 for c in cuts if c.get("named_by_content")), "of": len(cuts), "items": cuts},
    }


def counts_text(result: dict) -> list[list]:
    rows = []
    for c in result["counts"]:
        if c.get("value") is None:
            shown = c.get("note", "not run")
        elif c["key"] == "minutes_within_hours":
            shown = f"{'yes' if c['value'] else 'no'} ({c['planned_minutes']} of {c['hours_minutes']} minutes)"
        else:
            shown = f"{c['value']} of {c['of']}"
            if c["key"] == "sections_in_lecture_order":
                shown += f" (found {c['found']}, seen as {' '.join(c['order_seen']) or 'none'})"
            if "asked" in c:
                shown += f" (asked {c['asked']}, carried {c['carried']}, cut {c['cut']})"
                if c.get("in_reserve"):
                    shown += f"; {c['in_reserve']} more in reserve on the map"
        rows.append([c["label"], shown, "judged" if c["method"] == "judged" else "mechanical"])
    return rows
