from __future__ import annotations

import re

KINDS = ("steps", "compare", "predict")
OPEN = re.compile(r"^ {0,3}(`{3,}|~{3,})\s*(steps|compare|predict)\s*$")
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})")
GAP = r"(?:\?|_{2,}|\.{3}\s*\?|\[\s*\?\s*\]|\{\s*\?\s*\})"
BLANK = re.compile(r"(?:^|(?<=\s)|(?<==)|(?<=\\[,;:!]))" + GAP + r"(?=\s|\$|$)")
ALONE = re.compile(GAP)
STEP = re.compile(r"^\s*(\*\*)?(?:(step)\s+[0-9]+(\*\*)?\s*[.):]|[0-9]+[.)])(\*\*)?\s+(.*)$", re.I)
BULLET = re.compile(r"^[-*+•]\s+")
UNFINISHED = re.compile(r"(?::|=\s*(?:\{\s*\})?\s*\$?)$")
CASE = re.compile(r"^\s*#{2,3}\s+(.*)$")


FRACTION = re.compile(r"\\[dt]?frac\s*\{([^{}]*)\}\s*\{([^{}]*)\}|\\[dt]?frac\s*(\d)\s*(\d)")
DROPPED = re.compile(r"\\(?:left|right|,|;|!|quad|qquad|displaystyle|mathrm|operatorname|text|cdot|times)|[\s$*{}\\]")


def as_written(text: str) -> str:
    plain = FRACTION.sub(lambda m: f"{m.group(1) or m.group(3)}/{m.group(2) or m.group(4)}", text or "")
    plain = plain.replace("²", "^2").replace("−", "-").replace("–", "-")
    return DROPPED.sub("", plain)


def closes(line: str, fence: str) -> bool:
    trimmed = line.lstrip()
    return trimmed.startswith(fence) and trimmed.lstrip(fence[0]).strip() == ""


def blocks(text: str) -> list[dict]:
    lines = (text or "").split("\n")
    out = []
    at = 0
    while at < len(lines):
        fence = FENCE.match(lines[at])
        if not fence:
            at += 1
            continue
        opened = OPEN.match(lines[at])
        end = next((n for n in range(at + 1, len(lines)) if closes(lines[n], fence.group(1))), None)
        body = "\n".join(lines[at + 1: len(lines) if end is None else end])
        if end is None and body.endswith("\n"):
            body = body[:-1]
        if opened:
            out.append({"kind": opened.group(2), "body": body, "closed": end is not None})
        at = len(lines) if end is None else end + 1
    return out


def steps_of(body: str, closed: bool = True) -> dict:
    lines = body.split("\n")
    numbered = any(STEP.match(line) for line in lines)
    by_line = not numbered and (closed or len([line for line in lines if line.strip()]) > 2)
    intro, texts, worded = [], [], False
    for line in lines:
        item = STEP.match(line) if numbered else None
        words = line.strip()
        if item:
            bold_kept = item.group(1) and not item.group(3) and not item.group(4)
            texts.append(("**" if bold_kept else "") + item.group(5).strip())
            worded = worded or bool(item.group(2))
            continue
        if not by_line and not texts:
            intro.append(line)
            continue
        if not words:
            continue
        if by_line:
            begins = not texts or not line[:1].isspace()
        else:
            begins = bool(ALONE.fullmatch(words)) and not UNFINISHED.search(texts[-1])
        if begins:
            texts.append(BULLET.sub("", words) if by_line else words)
        else:
            texts[-1] += "\n" + words
    steps = []
    for at, text in enumerate(texts):
        wanted = re.sub(r"\s+", " ", BLANK.sub("", text)).strip()
        steps.append({"n": at + 1, "text": text, "blank": wanted != re.sub(r"\s+", " ", text), "wanted": wanted})
    written = "numbered" if numbered and not worded else "written as Step N" if numbered else "on unnumbered lines"
    return {"intro": "\n".join(intro).strip(), "steps": steps, "written": written}


def cases_of(body: str) -> dict:
    intro, cases = [], []
    for line in body.split("\n"):
        head = CASE.match(line)
        if head:
            cases.append({"title": head.group(1).strip(), "body": ""})
        elif cases:
            cases[-1]["body"] += line + "\n"
        else:
            intro.append(line)
    return {"intro": "\n".join(intro).strip(), "cases": [{"title": c["title"], "body": c["body"].strip()} for c in cases]}


def well_formed(block: dict) -> tuple[bool, str]:
    kind, body = block["kind"], block["body"]
    if kind == "steps":
        read = steps_of(body, block.get("closed", True))
        steps = read["steps"]
        blank = [s["n"] for s in steps if s["blank"]]
        named = "numbered steps" if read["written"] == "numbered" or not steps else f"steps {read['written']}"
        return len(steps) >= 2 and len(blank) == 1, f"{len(steps)} {named}, {len(blank)} left blank"
    if kind == "compare":
        cases = cases_of(body)["cases"]
        filled = [c for c in cases if c["body"]]
        return len(cases) >= 2 and len(filled) == len(cases), f"{len(cases)} cases under headings, {len(filled)} with words under them"
    if kind == "predict":
        return bool(body.strip()), "a set-up to predict" if body.strip() else "an empty block"
    return False, f"unknown format {kind}"
