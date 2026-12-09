from __future__ import annotations

import shutil
from pathlib import Path

from common import Fixture, answered, moment, save, table

FIELDS = ("A 'blank-page pass' here is today's nearest record: mark 'right' (the tutor's first_try), "
          "help 'none' and cold true, from `magnesium attempts --json`. The record does not say whether the task "
          "supplied a step or whether the item was explained earlier in the sitting.")


def matches(attempt: dict, tags: list[str]) -> bool:
    keys = {t.lower() for t in tags}
    return (attempt.get("label") or "").lower() in keys or (attempt.get("kind") or "").lower() in keys


def labels_from(progress: dict, tags: list[str]) -> list[str]:
    keys = {t.lower() for t in tags}
    skills = list((progress.get("other") or {}).get("skills", []))
    for plan in progress.get("plans", []):
        skills += plan.get("skills", []) or []
    out = []
    for skill in skills:
        if (skill.get("skill") or "").lower() not in keys:
            continue
        words = [f"{skill.get('passes', 0)} of 3 passes"]
        if skill.get("reading"):
            words.insert(0, skill["reading"])
        if skill.get("proven"):
            words.append("proven")
        if skill.get("due"):
            words.append("due")
        elif skill.get("next_on"):
            words.append(f"next {skill['next_on']}")
        if skill.get("needs_repair"):
            words.append("needs repair")
        out.append(f"{skill['skill']}: {', '.join(words)}")
    return out


def record_progress(args, adapter, fixture: Fixture) -> tuple[dict | None, str]:
    place = adapter.place_with_record(fixture.folder, f"evidence-{fixture.name}-record")
    if place:
        return adapter.progress(place), "progress --json on a copy of the fixture's own record"
    script = fixture.record_script()
    if script:
        place = adapter.place(fixture.folder, f"evidence-{fixture.name}-replay")
        adapter.seed(place, script["turns"])
        if getattr(args, "refresh_attempts", False):
            save(fixture.path / fixture.data.get("attempts", "attempts.json"), {"attempts": adapter.attempts(place)})
        return adapter.progress(place), "progress --json on a fresh replay of the fixture's scripted record, run today"
    return None, "no record in the fixture (no .magnesium folder and no scripted record), so no runtime label"


ON_RECORD = ("An answer here is one the older store recorded before the test, under a skill name or kind the fixture lists for "
             "the item, as this check counts on the older store. The record adds where it sits: the item of the course map the "
             "planning run, or its name, put it on. A pass from a blank page is the record's own (right, with no help, the source "
             "shut, on a later day than the item was last shown); an answer from before the record is never one, so the older "
             "store's nearest thing (right, no help, cold) is counted beside it. Around them: the leaves of the map under the same "
             "section as the items the answers sit on, and how many of those leaves have any answer before the test.")


def before(attempt: dict, limit) -> bool:
    when = answered(attempt)
    return limit is None or (when is not None and when < limit)


def clean(attempt: dict) -> bool:
    return attempt.get("mark") == "right" and attempt.get("help") == "none" and attempt.get("cold") is True


def around(items: dict[str, dict], item_id: str) -> list[str]:
    item = items.get(item_id)
    if item is None:
        return [item_id]
    parent = item.get("parent")
    same = [i["id"] for i in items.values()
            if i.get("leaf") and i.get("parent") == parent and (parent or i.get("file") == item.get("file"))]
    return same or [item_id]


def words_for(items: dict[str, dict], item_id: str | None) -> str | None:
    if item_id is None:
        return None
    if item_id not in items:
        return f"on {item_id}, which is not in scope for this test"
    return items[item_id].get("record")


def on_record(view: dict, attempts: list[dict], asked: list[dict], limit) -> list[dict]:
    items = {i["id"]: i for i in view.get("items") or []}
    kept = [a for a in attempts if before(a, limit)]
    by_item: dict[str, list[dict]] = {}
    for attempt in kept:
        if attempt.get("item"):
            by_item.setdefault(attempt["item"], []).append(attempt)
    out = []
    for item in asked:
        tags = item.get("record_tags") or []
        tagged = [a for a in kept if tags and matches(a, tags)]
        placed: dict[str, list[dict]] = {}
        for attempt in tagged:
            if attempt.get("item"):
                placed.setdefault(attempt["item"], []).append(attempt)
        near = sorted({leaf for item_id in placed for leaf in around(items, item_id)})
        on_items = [a for item_id in placed for a in by_item.get(item_id, [])]
        most = max(placed, key=lambda item_id: len(placed[item_id]), default=None)
        out.append({
            "id": item["id"], "label": item.get("label"), "record_tags": tags,
            "marked": len(tagged),
            "right_no_help_cold": sum(1 for a in tagged if clean(a)),
            "helped": sum(1 for a in tagged if a.get("help") not in (None, "none")),
            "last": max((a.get("answered_at", "") for a in tagged), default=None),
            "not_placed": sum(1 for a in tagged if not a.get("item")),
            "placed_on": [{"id": item_id, "title": (items.get(item_id) or {}).get("title"), "in_scope": item_id in items,
                           "answers": len(rows), "record": (items.get(item_id) or {}).get("record")}
                          for item_id, rows in sorted(placed.items(), key=lambda pair: -len(pair[1]))],
            "leaves_around": len(near),
            "leaves_around_asked": sum(1 for leaf in near if by_item.get(leaf)),
            "passes": sum(1 for a in on_items if a.get("from") == "record" and a.get("pass")),
            "the_records_words": words_for(items, most),
        })
    return out


def named(ids: list[str]) -> str:
    return ", ".join(ids) if ids else "none"


def map_into(place, source: str) -> str:
    given = Path(source).resolve()
    store = given if given.is_file() else given / ".magnesium" / "map.sqlite"
    if not store.is_file():
        raise SystemExit(f"No course map at {store}")
    shutil.copy2(store, place.folder / ".magnesium" / "map.sqlite")
    return str(store)


def run_on_record(args, adapter) -> tuple[dict, str]:
    from check_history import copy_store

    fixture = Fixture(args.fixture)
    if not getattr(args, "map_from", None):
        raise SystemExit("evidence --adapter turn needs --map-from: the course map a planning run built for this fixture "
                         "(a folder with .magnesium/map.sqlite, or the map file itself)")
    place = adapter.place(fixture.folder, f"evidence-{fixture.name}-turn")
    store = getattr(args, "earlier_store", None)
    if store:
        if not (Path(store) / "state.sqlite").is_file():
            raise SystemExit(f"--earlier-store: no state.sqlite in {store}")
        copy_store(Path(store).resolve(), place.folder)
    source = map_into(place, args.map_from)
    view = adapter.map_view(place, fixture.target)
    if view is None:
        raise SystemExit(f"The map from {source} has no items for {fixture.target}")
    attempts = adapter.attempts(place)
    limit = moment(fixture.test_at)
    items = on_record(view, attempts, fixture.asked().get("items", []), limit)
    kept = [a for a in attempts if before(a, limit)]
    on_the_record = sum(1 for a in kept if a.get("from") == "record")
    placed = sum(1 for a in kept if a.get("from") != "record" and a.get("item"))
    rows = [[i["id"], i["label"], i["marked"], i["right_no_help_cold"], i["passes"], len(i["placed_on"]),
             f"{i['leaves_around_asked']} of {i['leaves_around']}" if i["placed_on"] else "",
             i["the_records_words"] or ("no answer under its tags" if not i["marked"] else "on no item of the map")] for i in items]
    no_pass = [i["id"] for i in items if i["marked"] >= 2 and not i["passes"]]
    no_clean = [i["id"] for i in items if i["marked"] >= 2 and not i["passes"] and not i["right_no_help_cold"]]
    one_of_several = [i["id"] for i in items if i["leaves_around"] >= 2 and i["leaves_around_asked"] == 1]
    unasked = [i["id"] for i in items if not i["marked"]]
    result = {"check": "evidence", "fixture": fixture.name, "adapter": adapter.name,
              "test": {"label": fixture.test_label, "at": fixture.test_at}, "fields": ON_RECORD, "map": source,
              "earlier_store": str(store) if store else None, "target": view.get("target"),
              "answers_before_the_test": {"all": len(kept), "on_the_record": on_the_record, "earlier_and_placed": placed},
              "items": items, "marked_often_never_blank_page": no_pass, "marked_often_never_right_alone": no_clean,
              "one_leaf_asked_of_several": one_of_several, "no_answer_under_its_tags": unasked}
    when = f"before {fixture.test_label} at {fixture.test_at}" if fixture.test_at else "with no test date, all answers"
    lines = [
        f"Check 2, evidence on the record: {fixture.name}, {when}.",
        f"{len(kept)} answers before the test in this copy: {on_the_record} on the record itself, "
        f"{placed} from before the record and placed on an item of the map.",
        "",
        table(["Item", "What was asked", "Marked", "Right, no help, cold", "Passes from a blank page", "Map items they sit on",
               "Leaves around them asked", "The record's words for the item with most of them"], rows, {1: 40, 7: 90}),
        "",
        ON_RECORD,
        f"Map: {source}.",
        f"Marked twice or more with no pass from a blank page: {named(no_pass)}.",
        f"Of those, never once right with no help and cold: {named(no_clean)}.",
        f"One leaf asked of several around it: {named(one_of_several)}.",
        f"No answer under its tags: {named(unasked)}.",
        "The record's words are the map's as it stands in this copy, so they count every earlier answer in the store, "
        "including any after the test.",
    ]
    if not on_the_record:
        lines.append("No answer in this copy is on the record itself, so no pass from a blank page is possible here: "
                     "the folder was studied before the record existed.")
    return result, "\n".join(lines)


def run(args, adapter) -> tuple[dict, str]:
    if adapter.name == "turn":
        return run_on_record(args, adapter)
    fixture = Fixture(args.fixture)
    progress, label_source = record_progress(args, adapter, fixture)
    attempts = fixture.attempts()
    cutoff = fixture.test_at
    limit = moment(cutoff)
    rows, items = [], []
    for item in fixture.asked().get("items", []):
        tags = item.get("record_tags", [])
        before = [a for a in attempts if matches(a, tags) and (limit is None or (answered(a) and answered(a) < limit))]
        clean = [a for a in before if a.get("mark") == "right" and a.get("help") == "none" and a.get("cold") is True]
        helped = [a for a in before if a.get("help") not in (None, "none")]
        last = max((a.get("answered_at", "") for a in before), default=None)
        labels = labels_from(progress, tags) if progress is not None else []
        label = "; ".join(labels) if labels else ("no skill of this name" if progress is not None else "no record")
        items.append({"id": item["id"], "label": item.get("label"), "record_tags": tags, "marked": len(before),
                      "blank_page": len(clean), "helped": len(helped), "last": last, "runtime_label": label,
                      "answers": [{k: a.get(k) for k in ("answered_at", "label", "kind", "mark", "help", "cold", "question")} for a in before]})
        rows.append([item["id"], item.get("label"), len(before), len(clean), len(helped), last or "never", label])
    warn = [i for i in items if i["marked"] >= 2 and i["blank_page"] == 0]
    result = {"check": "evidence", "fixture": fixture.name, "adapter": adapter.name,
              "test": {"label": fixture.test_label, "at": cutoff}, "fields": FIELDS, "label_source": label_source,
              "attempts_in_fixture": len(attempts), "items": items,
              "marked_often_never_blank_page": [i["id"] for i in warn]}
    when = f"before {fixture.test_label} at {cutoff}" if cutoff else "with no test date, all answers"
    lines = [
        f"Check 2, evidence: {fixture.name}, {when}. {len(attempts)} answers in the fixture's record.",
        "",
        table(["Item", "What was asked", "Marked", "Right, no help, cold", "Helped", "Last", "The runtime's label"], rows, {1: 40, 6: 70}),
        "",
        FIELDS,
        f"Label: {label_source}.",
        ("Marked twice or more with no blank-page pass: " + ", ".join(i["id"] for i in warn) + ".") if warn else
        "No item was marked twice or more without a blank-page pass.",
    ]
    return result, "\n".join(lines)
