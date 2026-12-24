#!/usr/bin/env python3
from __future__ import annotations

import argparse
import itertools
import shutil
import statistics
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import earlier
import lesson_faults
import model
import reader
from common import HERE, PRIVATE, RESULTS, load, now_local, save, table
from course_world import Folder, begun

BOOKS, PLANTED = HERE / "moments.json", HERE / "planted.json"
PAIRS, CLEAR = 10, 0.1


def moments_in(path: Path, only: list[str] | None) -> list[tuple[Path, dict]]:
    spec = load(path)
    root = PRIVATE / "plans" if spec.get("plans") else path.parent
    found = [(root, scene) for scene in spec["scenes"] if not only or scene["id"] in only]
    for _, scene in found:
        if not (root / scene["folder"]).is_dir():
            raise SystemExit(f"{scene['id']} needs {root / scene['folder']}. Run `python3 yardstick/planning.py fetch` first.")
    return found


def pictures(root: Path, scene: dict) -> list[Path]:
    return [root / source for source in (scene.get("files") or {}).values() if Path(source).suffix.lower() in reader.PICTURES]


def judged(root: Path, scene: dict, turns: list[dict], args) -> list[list[dict]]:
    before, out = list(scene.get("before") or []), []
    for turn in turns:
        out.append(lesson_faults.faults(root / scene["folder"], before, turn["learner"], turn["tutor"], pictures(root, scene), Path(args.kept) / "faults"))
        before.append(turn)
    return out


def row_of(side: str, root: Path, scene: dict, n: int, turns: list[dict], args, **more) -> dict:
    return {"side": side, "moment": scene["id"], "title": scene["title"], "run": n, "turns": turns, "faults": judged(root, scene, turns, args), **more}


def replay(place: Folder, root: Path, scene: dict, args) -> tuple[list[dict], float]:
    files, before, messages = scene.get("files") or {}, scene.get("before") or [], scene["messages"]
    place.window = scene.get("surface") == "window"
    place.make(root / scene["folder"])
    place.read("init", "--json")
    if scene.get("seed"):
        at, now = datetime.fromisoformat(scene["seed"]["at"]).astimezone(), now_local()
        files, before, messages = earlier.mover(at, now)[2]([files, before, messages])
        for kind in ("map", "record"):
            earlier.put(root / scene["seed"][kind], place.store / f"{kind}.sqlite", at, now)
    for to, source in files.items():
        (place.folder / to).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root / source, place.folder / to)
    if before:
        place.had(before)
    place.sign_in()
    turns, talk = [], None
    try:
        talk = place.talk(args.model, args.effort, resume=bool(before))
        for n, words in enumerate(messages):
            words = words if n or before else begun(words)
            reply = talk.say(words, 900)
            if reply.error or not reply.text.strip():
                raise RuntimeError(reply.error or "an empty reply")
            turns.append({"learner": words, "tutor": reply.text})
    finally:
        if talk:
            talk.close()
        place.sign_out()
    return turns, talk.spent


def live(job: tuple, args) -> dict:
    side, binary, (root, scene), n = job
    place = Folder(Path(tempfile.gettempdir()) / "magnesium-lesson-check" / f"{side}-{scene['id']}-{n}", binary)
    try:
        turns, spent = replay(place, root, scene, args)
    except Exception as failed:
        return {"side": side, "moment": scene["id"], "run": n, "error": f"{type(failed).__name__}: {failed}"[:300]}
    shutil.rmtree(place.root, ignore_errors=True)
    return row_of(side, root, scene, n, turns, args, cost_usd=spent)


def again(args) -> list[dict]:
    known = {scene["id"]: (root, scene) for path in args.moments for root, scene in moments_in(path, args.only)}
    rows = [r for r in load(args.saved) if r["moment"] in known]
    return model.ask_all(lambda r: r if r.get("error") else {**r, "faults": judged(*known[r["moment"]], r["turns"], args)}, rows)


def prove(args) -> int:
    known, spec = {scene["id"]: (root, scene) for root, scene in moments_in(BOOKS, None)}, load(PLANTED)
    cases = [(name, None, words) for name, words in spec["replies"].items()] + [(p["moment"], p["kind"], spec["replies"][p["moment"]].replace(p["was"], p["now"])) for p in spec["planted"]]

    def work(case: tuple) -> list[dict]:
        root, scene = known[case[0]]
        return [f for f in judged(root, scene, [{"learner": scene["messages"][0], "tutor": case[2]}], args)[0] if f["upheld"]]

    told = list(zip(cases, model.ask_all(work, cases)))
    caught = [bool(found) for (_, kind, _), found in told if kind]
    alarms = [(name, f) for (name, kind, _), found in told if not kind for f in found]
    print(table(["Moment", "Fault put in", "Faults found"], [[name, kind or "-", ", ".join(f["kind"] for f in found) or "-"] for (name, kind, _), found in told]))
    print(f"\nCaught {sum(caught)} of {len(caught)} planted faults. {len(alarms)} faults found in {len(spec['replies'])} replies with none put in.")
    for name, f in alarms:
        print(f"  {name}, {f['kind']}: {f['why']}")
    print(f"Judges {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f}.")
    return 0 if all(caught) and len(alarms) <= 1 else 1


def count(row: dict) -> int:
    return sum(f["upheld"] for turn in row["faults"] for f in turn)


def fair(rows: list[dict]) -> list[dict]:
    return [r for r in rows if not r.get("error")]


def by_kind(rows: list[dict]) -> str:
    sides = list(dict.fromkeys(r["side"] for r in rows))
    found = {side: Counter(f["kind"] for r in fair(rows) if r["side"] == side for turn in r["faults"] for f in turn if f["upheld"]) for side in sides}
    replies = {side: sum(len(r["faults"]) for r in fair(rows) if r["side"] == side) for side in sides}
    body = [[kind, *(found[side][kind] for side in sides)] for kind in lesson_faults.KINDS]
    clean = [sum(not any(f["upheld"] for f in turn) for r in fair(rows) if r["side"] == side for turn in r["faults"]) for side in sides]
    return table(["Fault", *sides], [*body, ["all faults", *(sum(found[s].values()) for s in sides)], ["replies with none", *(f"{c} of {replies[s]}" for c, s in zip(clean, sides))]])


def shared(rows: list[dict]) -> list[dict]:
    both = set.intersection(*({r["moment"] for r in fair(rows) if r["side"] == side} for side in {r["side"] for r in rows}))
    return [r for r in rows if r["moment"] in both]


def compare(rows: list[dict]) -> str:
    gaps = []
    for name in dict.fromkeys(r["moment"] for r in rows):
        old, new = ([count(r) for r in fair(rows) if r["moment"] == name and r["side"] == side] for side in ("old", "new"))
        if old and new:
            gaps.append(statistics.mean(new) - statistics.mean(old))
    if not gaps:
        return "No moment was answered by both."
    moved = [g for g in gaps if g][:18]
    seen = abs(sum(moved))
    flips = [abs(sum(g * s for g, s in zip(moved, signs))) >= seen - 1e-9 for signs in itertools.product((1, -1), repeat=len(moved))]
    odds, gap = sum(flips) / len(flips), sum(gaps) / len(gaps)
    word = ("The new tutor makes fewer faults." if gap < 0 else "The new tutor makes more faults.") if odds <= CLEAR else "Not settled. Read the pairs, or add runs and moments."
    return f"Faults a moment: {gap:+.2f} for the new tutor over {len(gaps)} moments. Luck alone does this {100 * odds:.0f}% of the time. {word}"


def pairs(rows: list[dict]) -> str:
    chosen = []
    for name in dict.fromkeys(r["moment"] for r in fair(rows)):
        old, new = (next((r for r in fair(rows) if r["moment"] == name and r["side"] == side), None) for side in ("old", "new"))
        if old and new:
            chosen.append((abs(count(old) - count(new)), old, new))
    out = ["# The same moment, two tutors", "The moments where they differ most come first."]
    for _, old, new in sorted(chosen, key=lambda c: -c[0])[:PAIRS]:
        out.append(f"\n---\n\n## {old['title']}\n\n**You said**\n\n{quoted(old['turns'][-1]['learner'])}")
        for name, row in (("Before", old), ("After", new)):
            told = [f"- **{f['kind']}**: {f['why']}" for turn in row["faults"] for f in turn if f["upheld"]]
            out.append(f"\n### {name}\n\n{quoted(row['turns'][-1]['tutor'])}\n\nFaults found: {'none' if not told else ''}\n" + "\n".join(told))
    return "\n".join(out) + "\n"


def quoted(words: str) -> str:
    return "\n".join(f"> {line}" for line in words.strip().splitlines())


def played(args) -> list[dict]:
    moments = [m for path in args.moments for m in moments_in(path, args.only)]
    sides = [("new", args.binary)] + ([("old", args.against)] if args.against else [])
    jobs = [(side, binary, moment, n) for n in range(1, args.runs + 1) for moment in moments for side, binary in sides]
    rows = []
    with ThreadPoolExecutor(args.parallel) as pool:
        for row in pool.map(lambda job: live(job, args), jobs):
            rows.append(row)
            save(Path(args.out) / "lesson-check.json", rows)
    if args.as_it_was:
        real = [(root, scene) for root, scene in moments if scene.get("was")]
        rows += model.ask_all(lambda m: row_of("old", *m, 1, [{"learner": m[1]["messages"][0], "tutor": m[1]["was"]["reply"]}], args), real)
    return rows


def run(args) -> int:
    rows, out = again(args) if args.saved else played(args), Path(args.out)
    save(out / "lesson-check.json", rows)
    if len({r["side"] for r in rows}) > 1 and shared(rows):
        print(f"On the {len({r['moment'] for r in shared(rows)})} moments both tutors answered:\n\n{by_kind(shared(rows))}\n\n{compare(rows)}\n")
        (out / "pairs.md").write_text(pairs(rows), encoding="utf-8")
        print(f"Replies side by side: {out / 'pairs.md'}\n\nAll moments:\n")
    print(by_kind(rows))
    for r in rows:
        for f in (f for turn in r.get("faults", []) for f in turn if f["upheld"]):
            print(f"\n{r['side']}, {r['moment']}, {f['kind']}: {f['why']}")
    failed = [f"{r['side']} {r['moment']}: {r['error']}" for r in rows if r.get("error")]
    if failed:
        print("\nNot counted, because the run failed: " + "; ".join(failed))
    print(f"\nLessons ${sum(r.get('cost_usd') or 0 for r in rows):.2f}. Judges {model.SPENT['calls']} calls, ${model.SPENT['usd']:.2f}. Written to {out / 'lesson-check.json'}")
    return 0


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(prog="yardstick/lesson_check.py", description="Replay moments on one tutor or two, and count the real faults in what it says.")
    p.add_argument("--binary", type=Path)
    p.add_argument("--against", type=Path, help="the tutor to compare it with")
    p.add_argument("--as-it-was", action="store_true", help="compare with the reply the learner really got, where the moment keeps it")
    p.add_argument("--saved", type=Path, help="judge the replies of an earlier lesson-check.json again and play nothing")
    p.add_argument("--prove", action="store_true", help="judge good replies beside the same replies with one fault put in each")
    p.add_argument("--moments", type=Path, nargs="+", default=[BOOKS], help="scenes.json files; the default is readers of two books")
    p.add_argument("--only", nargs="*")
    p.add_argument("--runs", type=int, default=2)
    p.add_argument("--parallel", type=int, default=3)
    p.add_argument("--model", default=model.SONNET)
    p.add_argument("--effort", default="medium")
    p.add_argument("--kept", type=Path, default=PRIVATE / "lesson-check")
    p.add_argument("--out", type=Path, default=RESULTS / "lessons")
    args = p.parse_args(argv)
    if args.prove:
        return prove(args)
    if not args.binary and not args.saved:
        p.error("name a --binary to play, --saved replies to judge again, or --prove")
    return run(args)


if __name__ == "__main__":
    raise SystemExit(main())
