from __future__ import annotations

import re

from formats import as_written

FENCE = re.compile(r"^[ \t]*(```|~~~).*?(?:^[ \t]*\1[ \t]*$|\Z)", re.M | re.S)
DISPLAY = re.compile(r"\$\$.*?\$\$", re.S)
INLINE = re.compile(r"\$[^$\n]+\$|`[^`\n]+`")
QUOTED = re.compile(r"^[ \t]*>[ \t]?", re.M)
TABLE_LINE = re.compile(r"^[ \t]*\|.*$", re.M)
READ_BACK = re.compile(r"^[ \t]*>[ \t]*(?:Read from|Marks come off).*(?:\n[ \t]*>.*)*", re.M)
SECTION = re.compile(r"^[ \t]*(#{1,6}[ \t].*|-{3,}|\*{3,})[ \t]*$", re.M)
QUESTION = re.compile(r"(?:[^.!?\n]|\.(?=\S))*\?")
LABEL = r"^[ \t]*(?:[-*][ \t]+)?\**(?:\([a-h1-9]\)|[a-h]\)|[1-9][.)]|\([ivx]+\))\**[ \t]+"
PART = re.compile(LABEL + r"\S")
TASK = (r"(?:calculate|choose|complete|compute|define|derive|describe|draw|evaluate|explain|fill in|find|give|name|pick|predict|prove|redo|reduce|rewrite|"
        r"show|simplify|solve|state|trace|try|type|work out|write)\b")
PART_ASKS = re.compile(rf"{LABEL}\**(?:what|which|why|how)(?: \w+)? (?:is|are|was|do|does|did|can|will|would|comes?)\b|(?:{LABEL}|[.:,] )\**(?:then |and )?{TASK}", re.I)
TOLD = re.compile(rf"(?:^|[.:,] )\**(?:now |then |next,? |so,? |you )?{TASK}", re.I)
STEM = re.compile(rf"\b{TASK}.*:\**[ \t]*$|\byour (?:task|turn)\b", re.I)
WELCOME = re.compile(r"New (?:to Magnesium|here)\?(?:[ \t]*Type [^\n.]*\.?)?")
SHOWN = re.compile(r"^[ \t]*\**worked example\b.*$|^[ \t]*(?:[-*]|\d+\.)[ \t]+\*\*[^*\n]*\?\*\*(?=[ \t]+\S)|^.*(?:→.*){2}\?\**[ \t]*$", re.I | re.M)
STUCK = re.compile(r"\bif you(?: get|'re| are) (?:stuck|unsure)\b[^\n]*", re.I)
CUE = re.compile(r"^[ \t]*(?:#{1,6}[ \t]+)?[>*_ ]*(?:your (?:turn|task)|next\b|now\b|try\b|over to you|task\b|one more:|same\b|here is (?:one|the next))", re.I)
HALF_BARE = re.compile(r"(\\[dt]?frac)\s*(\{[^{}]*\}|[0-9a-zA-Z])\s*(\{[^{}]*\}|[0-9a-zA-Z])")
LINK = re.compile(r"\]\([^)]*\)")
VALUE = re.compile(r"(?:(?<![=<>!≤≥])=(?!=)|≈|⇒|→|->|=>)[^\w\s(\[]{0,2}-?\d+(?:\.\d+)?(?![\d\w^(]|\.\d|[-+*/][a-zA-Z(\[])|\b(?:is|gives|get|leaves)-?\d|=[ab]>")
MENU = re.compile(r"\bwould you (?:rather|like|prefer)\b|\bdo you want\b|\bwant me to\b|\bshall (?:i|we)\b|\bshould (?:i|we)\b|\byour call\b|\bup to you\b|\blet me know\b"
                  r"|\bjust (?:say|tell me)\b|\bsay \W{0,4}(?:go|back|stop|next|when)\b|\bwhen you(?:'re| are) ready\b|\bpick (?:one|which)\b|\bwhich (?:one )?(?:would|do) you\b", re.I)

HOUSEKEEPING = {
    "minutes": r"\b(?:\d+|a few|a couple of|five|ten|fifteen|twenty|thirty|forty)[ -]?min(?:ute)?s?\b|\bat your pace\b|\bover time\b|\brunning (?:late|long)\b",
    "schedule": r"\b(?:schedule|re-?plan\w*|planner|sittings?|next block|this block|on the plan|the plan's|is due|are due|checks? due|due (?:today|tomorrow|now))\b"
                r"|\b\d{1,2}:\d{2}\b|\b\d{1,2} ?(?:am|pm)\b|\b(?:get some sleep|it's late)\b",
    "confidence": r"\bS/U/G\b|\*\*[SUG]\*\*|\bsure[/,] ?unsure\b|\bhow (?:sure|confident) (?:you are|are you)\b|\byour confidence\b|\bmark (?:it|each|every part) (?:sure|unsure|guess)\b",
    "conditions": r"\b(?:closed|open)[ -](?:book|notes)\b|\bfrom a blank page\b|\bnotes closed\b|\bwithout (?:your )?notes\b|\bset the window to\b"
                  r"|\bcounts? as (?:practice|a pass)\b|\b(?:won't|doesn't|does not|didn't|can't) count\b|\bso it counts\b",
}


def plain(text: str) -> str:
    return INLINE.sub("x", TABLE_LINE.sub("", text))


def questions(reply: str) -> list[str]:
    text = STUCK.sub("", SHOWN.sub("", DISPLAY.sub(" x ", FENCE.sub("\n", READ_BACK.sub("", WELCOME.sub("", reply))))))
    *earlier, heading, last = ["", *SECTION.split(text)]
    asked = [line for part in earlier[1::2] for line in QUESTION.findall(re.sub(r"^[ \t]*>.*$", "", plain(part), flags=re.M))]
    parts, rest, stem = [], [], heading
    for line in plain(QUOTED.sub("", last)).splitlines():
        if PART.match(line) and ("?" in line or PART_ASKS.search(line) or STEM.search(stem)):
            parts.append(line)
        elif line.strip():
            rest.append(line)
            stem = stem if PART.match(line) else line
    ends = QUESTION.findall("\n".join(rest)) + parts
    ends = ends or [line for line in rest if TOLD.search(line) and not line.lstrip().startswith(("- ", "* "))][-1:]
    return [line for line in (found.strip(" *_-\t#") for found in asked + ends) if len(line) > 2]


def written(text: str) -> str:
    return as_written(HALF_BARE.sub(lambda m: m.group(1) + "".join(part if part[0] == "{" else f"{{{part}}}" for part in m.groups()[1:]), text))


def words(text: str) -> int:
    return len(READ_BACK.sub("", text).split())


def paragraphs(text: str) -> list[str]:
    found, fenced = [[]], False
    for line in text.splitlines():
        edge = bool(re.match(r"^[ \t]*(?:```|~~~)", line))
        if not line.strip() and not fenced:
            found.append([])
            continue
        if re.match(r"^[ \t]*(?:#{1,6}[ \t]|-{3,}[ \t]*$)", line) and not fenced:
            found += [[line], []]
            continue
        found[-1].append(line)
        fenced ^= edge
    return ["\n".join(lines) for lines in found if lines]


def split(reply: str) -> tuple[str, str]:
    parts = paragraphs(reply)
    asks = questions(reply)
    holds = [n for n, part in enumerate(parts) if any(ask in plain(QUOTED.sub("", DISPLAY.sub(" x ", FENCE.sub("\n", part)))) for ask in asks)]
    if not holds:
        return reply, ""
    edges = [n for n, part in enumerate(parts) if SECTION.match(part)]
    at = holds[-1]
    opens = max([n for n in edges if n < at], default=-1)
    first = next(n for n in holds if n > opens)
    cue = next((n for n in range(max(opens, 0), first + 1) if CUE.match(parts[n])), None)
    start = first if cue is None else cue
    while start - 1 > opens and re.match(r"^[ \t]*(?:>|```|~~~)", parts[start - 1]) and not READ_BACK.match(parts[start - 1]):
        start -= 1
    return "\n\n".join(parts[:start]), "\n\n".join(parts[start:])


def first_value(reply: str) -> int | None:
    before, _ = split(READ_BACK.sub("", reply))
    seen = 0
    for line in before.splitlines():
        seen += len(line.split())
        if not SECTION.match(line) and VALUE.search(written(LINK.sub("]", line))):
            return seen
    return None


def found(text: str, patterns: list[str]) -> list[str]:
    forms = (text, written(text))
    hits = []
    for pattern in patterns:
        hit = next((m.group(0) for form in forms for m in [re.search(pattern, form, re.I)] if m), None)
        if hit:
            hits.append(hit.strip()[:60])
    return hits


def ending(reply: str) -> tuple[bool, str]:
    asks = questions(reply)
    if not asks:
        return False, "asks nothing"
    last = " ".join(paragraphs(reply)[-1:])
    menu = MENU.search(asks[-1]) or MENU.search(last)
    return (False, f"ends on a choice: {menu.group(0)}") if menu else (True, f"ends on a question: {asks[-1][:120]}")


def housekeeping(reply: str, allow=()) -> list[str]:
    text = re.sub(r"^[ \t]*>.*$", "", FENCE.sub("\n", reply), flags=re.M)
    found = []
    for name, pattern in HOUSEKEEPING.items():
        if name in allow:
            continue
        hits = sorted({m.group(0).strip() for m in re.finditer(pattern, text, re.I)})
        if hits:
            found.append(f"{name} ({', '.join(hits)})")
    return found
