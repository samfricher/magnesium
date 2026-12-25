from __future__ import annotations

import base64
import html
import json
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import story
from common import HERE, load

STYLE = """
:root{--ground:#fafaf8;--raised:#fff;--text:#1e2023;--quiet:#5c5e62;--edge:#e5e4df;--old:#2f3f86;--new:#9a4513;--read:Charter,"Iowan Old Style",Georgia,serif;--app:-apple-system,BlinkMacSystemFont,"SF Pro Text","Helvetica Neue",sans-serif;color-scheme:light}
*{box-sizing:border-box}
body{margin:0;background:var(--ground);color:var(--text);font:17px/1.6 var(--read);-webkit-font-smoothing:antialiased}
main{max-width:42rem;margin:0 auto;padding:4.5rem 1.5rem 3rem}
h1{font-size:2rem;line-height:1.22;font-weight:600;letter-spacing:-.01em;margin:0 0 1.75rem;text-wrap:balance}
h2{font-size:1.4rem;line-height:1.3;font-weight:600;margin:3.5rem 0 1.25rem}
h3{font-size:1.12rem;line-height:1.35;font-weight:600;margin:2.75rem 0 .4rem}
p{margin:0 0 1rem}
.label,.who,.moment,.pick,table,.note,.file{font-family:var(--app)}
.label{font-size:.82rem;font-weight:600;color:var(--quiet);margin:0 0 .15rem}
.hoped{color:var(--quiet)}
table{border-collapse:collapse}
.cases,.counts{width:100%;font-size:.88rem;line-height:1.45;margin:1.5rem 0}
td{padding:.65rem .9rem .65rem 0;border-top:1px solid var(--edge);vertical-align:top}
.cases td:nth-child(2){white-space:nowrap;font-weight:600}
.moment{font-size:.88rem;color:var(--quiet);margin:1.4rem 0 .5rem}
.said{max-width:88%;margin:0 0 .7rem;padding:.75rem 1.05rem;border-radius:16px;background:var(--raised);border:1px solid var(--edge);overflow-wrap:break-word}
.said>:last-child,.asked>:last-child{margin-bottom:0}
.who{font-size:.8rem;font-weight:600;margin:0 0 .2rem}
.old .who{color:var(--old)}.new .who{color:var(--new)}
.said.old,.said.new{border-bottom-left-radius:4px}
.said.student{margin-left:auto;background:#eeede8;border-color:transparent;font:15.5px/1.5 var(--app);border-bottom-right-radius:4px}
.student .who{color:var(--quiet)}
.before{color:var(--quiet)}
.asked{margin:1.2rem 0;padding:0 0 0 1.05rem;border-left:2px solid var(--edge)}
.counted{margin-top:3.5rem;padding-top:1.25rem;border-top:1px solid var(--edge)}
.note{font-size:.9rem;color:var(--quiet)}
a{color:var(--old)}
#read{max-width:74rem;margin:0 auto;padding:0 1.5rem 6rem}
#read>h2,#read>.lead{max-width:39rem;margin-left:auto;margin-right:auto}
.pick{position:sticky;top:0;z-index:1;display:flex;flex-wrap:wrap;align-items:center;gap:.5rem;padding:.8rem 0;margin-bottom:1.5rem;background:var(--ground);border-bottom:1px solid var(--edge)}
button,select{font:500 .88rem/1.3 var(--app);color:var(--text);background:var(--raised);border:1px solid var(--edge);border-radius:8px;padding:.5rem .8rem;cursor:pointer}
button:hover{border-color:#b9b8b2}
button[aria-pressed=true]{color:#fff;border-color:transparent;background:var(--old)}
button.new[aria-pressed=true]{background:var(--new)}
:focus-visible{outline:2px solid var(--old);outline-offset:2px}
.turn{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:2.5rem;align-items:start;margin-bottom:2rem}
.turn .said{max-width:none}.turn .student{margin-left:2.5rem}
.shot{position:sticky;top:5rem;padding:0;border-radius:10px;overflow:hidden;cursor:zoom-in}
.shot img{display:block;width:100%}
.mark,.gap{font:.82rem/1.45 var(--app);color:var(--quiet);margin:0 0 .4rem .2rem}
.gap{text-align:center;margin:2.5rem 0}
.file{font-size:.82rem;color:var(--quiet);border-top:1px solid var(--edge);margin-top:3rem;padding-top:.75rem}
.plan{max-width:46rem;margin:0 auto}
.plan h1{font-size:1.35rem;margin:2.5rem 0 1rem}.plan h2{font-size:1.15rem;margin:2.25rem 0 .75rem}.plan h3{font-size:1rem}
code,pre{font:.86em/1.5 ui-monospace,"SF Mono",Menlo,monospace}
pre{overflow-x:auto;white-space:pre-wrap;background:#f1f0ec;padding:.75rem .9rem;border-radius:8px}
ul,ol{padding-left:1.35rem;margin:0 0 1rem}
.said table,.plan table{display:block;overflow-x:auto}
th{text-align:left;padding:.4rem .9rem .4rem 0}
math{font-family:"STIX Two Math","Latin Modern Math",math}
.wide{display:block;overflow-x:auto;overflow-y:hidden;margin:.75rem 0;padding:.15rem 0}
dialog{border:0;padding:0;background:none;max-width:96vw;max-height:96vh}
dialog img{display:block;max-width:96vw;max-height:96vh;border-radius:10px}
dialog::backdrop{background:rgba(30,32,35,.55)}
[hidden]{display:none!important}
@media(max-width:48rem){main{padding-top:2.5rem}h1{font-size:1.6rem}.turn{grid-template-columns:minmax(0,1fr);gap:.5rem}.shot{position:static}.said{max-width:100%}}
"""

SCRIPT = """
const runs=[...document.querySelectorAll('[data-run]')],picks=[...document.querySelectorAll('[data-pick]')],choice=document.querySelector('select');
const show=(name)=>{runs.forEach(r=>r.hidden=r.dataset.run!==name);picks.forEach(p=>p.setAttribute('aria-pressed',p.dataset.pick===name))};
const settle=()=>{const here=picks.filter(p=>!choice||p.dataset.case===choice.value);picks.forEach(p=>p.hidden=!here.includes(p));if(here[0])show(here[0].dataset.pick)};
picks.forEach(p=>p.onclick=()=>{show(p.dataset.pick);const top=document.querySelector('.pick');if(top.getBoundingClientRect().top<=0)top.previousElementSibling.scrollIntoView({block:'end'})});
if(choice)choice.onchange=settle;settle();
const big=document.querySelector('dialog');
document.addEventListener('click',e=>{const shot=e.target.closest('.shot');if(shot){big.replaceChildren(shot.querySelector('img').cloneNode());big.showModal()}else if(big.open)big.close()});
"""


class Ink:
    def __init__(self):
        self.texts: list[str] = []

    def __call__(self, text: str) -> str:
        self.texts.append(text)
        return f"\x00{len(self.texts) - 1}\x00"

    def dry(self, page: str) -> str:
        for n, drawn in enumerate(drawn_all(self.texts)):
            page = page.replace(f"\x00{n}\x00", drawn, 1)
        return page


def drawn_all(texts: list[str]) -> list[str]:
    try:
        out = subprocess.run(["node", str(HERE / "draw.mjs")], input=json.dumps(texts), capture_output=True, text=True, timeout=120, check=True)
        return json.loads(out.stdout)
    except (OSError, subprocess.SubprocessError, json.JSONDecodeError) as error:
        why = (getattr(error, "stderr", None) or "").strip() or str(error)
        print(f"report.html shows raw Markdown and TeX, because draw.mjs failed. Run `npm ci` in app, then `compare.py review` on this folder.\n{why[:600]}", file=sys.stderr)
        return [f"<p style=\"white-space:pre-wrap\">{html.escape(text)}</p>" for text in texts]


def picture(path: Path) -> str:
    with tempfile.TemporaryDirectory() as folder:
        small, kind = Path(folder) / "small.jpg", "jpeg"
        if not shutil.which("sips") or subprocess.run(["sips", "-Z", "1400", "-s", "format", "jpeg", "-s", "formatOptions", "60", str(path), "--out", str(small)], capture_output=True).returncode:
            small, kind = path, "png"
        return f"data:image/{kind};base64,{base64.b64encode(small.read_bytes()).decode()}"


def bubble(ink: Ink, side: str, who: str, text: str, more: str = "") -> str:
    return f"<div class=\"said {side} {more}\"><p class=\"who\">{html.escape(who)}</p>{ink(text)}</div>"


def seen(tale: story.Tale, ink: Ink, shown: dict) -> str:
    side = shown["run"].split("-")[0]
    when, run = story.moment(shown), tale.label(shown["run"]).lower()
    said = [f"<p class=\"moment\">{html.escape(when if run in when.lower() else f'{when} ({run})')}:</p>"]
    if tale.kind == "lessons" and shown["before"]:
        other = "Student" if shown["who"] == "tutor" else f"{tale.version(shown['run'])} tutor"
        said.append(bubble(ink, "student" if shown["who"] == "tutor" else side, other, story.clip(shown["before"], 240, shown["who"] == "student"), "before"))
    who = "Student" if shown["who"] == "student" else story.speaker(tale, shown)
    return "".join([*said, bubble(ink, "student" if shown["who"] == "student" else side, who, story.tidy(shown["quote"]))])


def lesson(tale: story.Tale, ink: Ink, run: story.Run, pictures: dict[Path, str]) -> str:
    side, said = run.name.split("-")[0], []
    for row in load(run.folder / "lesson.json"):
        if row.get("gap"):
            said.append(f"<p class=\"gap\">{html.escape(row['gap'])}</p>")
            continue
        if not row["learner"] and not row["tutor"]:
            continue
        words = [bubble(ink, "student", "Student", row["learner"])] if row["learner"] else []
        words += [f"<p class=\"mark\">Marked {html.escape(str(mark.get('mark')))}: {html.escape(str(mark.get('label') or 'this answer'))}</p>" for mark in row["marks"] if mark.get("mark")]
        words.append(bubble(ink, side, f"{tale.version(run.name)} tutor", row["tutor"] or "(said nothing)"))
        shot = pictures.get(run.folder / row["picture"]) if row.get("picture") else None
        said.append(f"<div class=\"turn\"><div>{''.join(words)}</div>" + (f"<button class=\"shot\" aria-label=\"Enlarge the window at this moment\"><img alt=\"The window at this moment\" src=\"{shot}\"></button>" if shot else "") + "</div>")
    return "".join(said)


def plan(ink: Ink, run: story.Run) -> str:
    parts = re.split(r"^FILE (\S+)$", run.text, flags=re.M)[1:]
    return f"<div class=\"plan\">{''.join(f'<p class=file>{html.escape(name)}</p>{ink(text)}' for name, text in zip(parts[::2], parts[1::2]))}</div>"


def reading(tale: story.Tale, ink: Ink) -> str:
    runs = [run for case in tale.runs.values() for run in case.values()]
    if not runs:
        return ""
    pictures = {}
    if tale.kind == "lessons":
        paths = [run.folder / row["picture"] for run in runs for row in load(run.folder / "lesson.json") if row.get("picture") and (row.get("learner") or row.get("tutor")) and (run.folder / row["picture"]).is_file()]
        with ThreadPoolExecutor(6) as pool:
            pictures = dict(zip(paths, pool.map(picture, paths)))
    choice = f"<select aria-label=\"Case\">{''.join(f'<option value={json.dumps(html.escape(case), ensure_ascii=False)}>{html.escape(story.upper(tale.called(case)))}</option>' for case in tale.runs)}</select>" if len(tale.runs) > 1 else ""
    picks = "".join(f"<button class=\"{run.name.split('-')[0]}\" data-case=\"{html.escape(run.case)}\" data-pick=\"{html.escape(run.case)}/{run.name}\">{html.escape(tale.label(run.name))}</button>" for run in runs)
    bodies = "".join(f"<article data-run=\"{html.escape(run.case)}/{run.name}\" hidden>{lesson(tale, ink, run, pictures) if tale.kind == 'lessons' else plan(ink, run)}</article>" for run in runs)
    lead = "Pick one. The window is shown beside each moment, and opens larger when you click it." if tale.kind == "lessons" else "Pick one."
    return f"<section id=\"read\"><h2>Read the {tale.noun}s</h2><p class=\"lead\">{lead}</p><div class=\"pick\">{choice}{picks}</div>{bodies}</section><dialog></dialog>"


def build(tale: story.Tale) -> str:
    ink, text = Ink(), html.escape
    main = [f"<h1>{text(story.title(tale))}</h1>", f"<p class=\"label\">What was tried</p><p>{text(story.tried(tale))} <span class=\"hoped\">What we hoped to see, written beforehand: {text(tale.rule['better_means'].strip())}</span></p>",
            f"<p class=\"label\">How sure is it?</p><p>{text(story.sure(tale))}</p>"]
    cases = story.each_case(tale)
    if cases:
        main.append("<table class=\"cases\">" + "".join(f"<tr>{''.join(f'<td>{text(cell)}</td>' for cell in case)}</tr>" for case in cases) + "</table>")
    main.append("<h2>What was different</h2>" if tale.differences else "<p>No summary was written. The comparisons are in <a href=\"details.md\">details.md</a>.</p>")
    for n, difference in enumerate(tale.differences, 1):
        main += [f"<h3>{n}. {text(difference['title'].rstrip('.'))}</h3>", ink(difference["story"])]
        if difference["asked"].strip():
            main.append(f"<div class=\"asked\"><p class=\"label\">The real test asked</p>{ink(difference['asked'])}</div>")
        main += [seen(tale, ink, shown) for shown in difference["shown"]]
    main += [f"<p class=\"note\">{text(note)}</p>" for note in story.notes(tale)]
    counts = "".join("<table class=\"counts\">" + "".join(f"<tr>{''.join(f'<{tag}>{text(cell)}</{tag}>' for cell in row)}</tr>" for tag, row in zip(["th", *["td"] * len(rows)], rows)) + "</table>" for rows in story.tables(tale))
    main.append(f"<div class=\"counted\">{f'<p class=label>Counted, not judged</p><p>{text(story.counted(tale))}</p>' if story.counted(tale) else ''}{counts}<p class=\"note\">{text(story.LIMIT)} Every comparison is in <a href=\"details.md\">details.md</a>.</p></div>")
    body = ink.dry(f"<main>{''.join(main)}</main>{reading(tale, ink)}")
    return ("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">"
            "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'\">"
            f"<title>{text(story.VERDICTS[tale.whole.verdict])}: {tale.noun}s compared</title><style>{STYLE}</style></head><body>{body}<script>{SCRIPT}</script></body></html>")


def write(tale: story.Tale, to: Path) -> None:
    to.write_text(build(tale), encoding="utf-8")
