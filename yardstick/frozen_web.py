#!/usr/bin/env python3
from __future__ import annotations

import json
import re
import sqlite3
import sys
from pathlib import Path

PAGE, HITS, SNIPPET = 30_000, 8, 60
SERVER = "web"
TOOLS = ("web_search", "web_fetch")
NAMES = tuple(f"mcp__plugin_magnesium_{SERVER}__{tool}" for tool in TOOLS)
SCHEMAS = [
    {"name": "web_search", "description": "Search the web. Returns the titles, addresses and a snippet of the best matches.",
     "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}},
    {"name": "web_fetch", "description": "Read a web page or PDF at an address. Long ones come in parts: ask for the next `part`.",
     "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}, "part": {"type": "integer"}}, "required": ["url"]}},
]


class Web:
    def __init__(self, corpora: list[Path]):
        self.pages = {}
        self.db = sqlite3.connect(":memory:")
        self.db.execute("CREATE VIRTUAL TABLE pages USING fts5(title, text, url UNINDEXED, tokenize='porter unicode61')")
        for corpus in corpora:
            for page in json.loads((corpus / "pages.json").read_text(encoding="utf-8")):
                text = (corpus / page["file"]).read_text(encoding="utf-8", errors="replace")
                self.pages[plain(page["url"])] = page | {"text": text}
                parts = [p for p in text.split("\f") if p.strip()] or [text]
                self.db.executemany("INSERT INTO pages VALUES (?, ?, ?)", [(page["title"], part, page["url"]) for part in parts])

    def search(self, query: str) -> str:
        words = list(dict.fromkeys(re.findall(r"[^\W_]+", query.lower())))[:24]
        if not words:
            return "No results."
        rows = self.db.execute(f"SELECT url, title, snippet(pages, 1, '', '', ' … ', {SNIPPET}) FROM pages WHERE pages MATCH ? ORDER BY bm25(pages, 6.0, 1.0) LIMIT 200",
                               [" OR ".join(f'"{w}"' for w in words)])
        found = {}
        for url, title, snippet in rows:
            found.setdefault(url, f"{len(found) + 1}. {title}\n   {url}\n   {' '.join(snippet.split())}")
            if len(found) == HITS:
                break
        return "\n\n".join(found.values()) or "No results."

    def fetch(self, url: str, part: int = 1) -> str:
        page = self.pages.get(plain(url))
        if page is None:
            return f"404 Not Found: {url}"
        parts = max(1, -(-len(page["text"]) // PAGE))
        part = min(max(1, part), parts)
        return f"{page['title']}\n{page['url']}\nPart {part} of {parts}\n\n{page['text'][(part - 1) * PAGE:part * PAGE]}"

    def call(self, name: str, given: dict) -> str:
        return self.search(str(given.get("query", ""))) if name == "web_search" else self.fetch(str(given.get("url", "")), int(given.get("part") or 1))


def plain(url: str) -> str:
    return re.sub(r"^https?://(www\.)?", "", url.split("#")[0].strip()).rstrip("/").lower()


def answer(web: Web, asked: dict, log: Path) -> dict | None:
    method, given = asked.get("method"), asked.get("params") or {}
    if "id" not in asked:
        return None
    if method == "initialize":
        value = {"protocolVersion": given.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}}, "serverInfo": {"name": SERVER, "version": "1"}}
    elif method == "tools/list":
        value = {"tools": SCHEMAS}
    elif method == "tools/call":
        said = web.call(given.get("name", ""), given.get("arguments") or {})
        with log.open("a", encoding="utf-8") as out:
            out.write(json.dumps({"tool": given.get("name"), **(given.get("arguments") or {}), "found": not said.startswith(("No results", "404"))}, ensure_ascii=False) + "\n")
        value = {"content": [{"type": "text", "text": said}]}
    elif method == "ping":
        value = {}
    else:
        return {"jsonrpc": "2.0", "id": asked["id"], "error": {"code": -32601, "message": f"no {method}"}}
    return {"jsonrpc": "2.0", "id": asked["id"], "result": value}


def put_in(plugin: Path, corpora: list[Path], log: Path) -> None:
    servers = plugin / ".mcp.json"
    value = json.loads(servers.read_text(encoding="utf-8"))
    value["mcpServers"][SERVER] = {"command": sys.executable, "args": [str(Path(__file__).resolve()), str(log), *map(str, corpora)]}
    servers.write_text(json.dumps(value, indent=2), encoding="utf-8")
    real = {"WebSearch": NAMES[0], "WebFetch": NAMES[1]}
    changed = 0
    for agent in sorted((plugin / "agents").glob("*.md")):
        _, head, body = agent.read_text(encoding="utf-8").split("---\n", 2)
        lines = []
        for line in head.splitlines():
            key, _, tools = line.partition(":")
            if key in ("tools", "disallowedTools"):
                named = [t.strip() for t in tools.split(",")]
                changed += any(t in real for t in named)
                line = f"{key}: " + ", ".join([real.get(t, t) for t in named] + ([t for t in named if t in real] if key == "disallowedTools" else []))
            lines.append(line)
        agent.write_text("---\n" + "\n".join(lines) + "\n---\n" + body, encoding="utf-8")
    if not changed:
        raise SystemExit(f"No agent in {plugin} names WebSearch or WebFetch, so there is nothing to point at the frozen web")


def main(argv: list[str]) -> int:
    log, web = Path(argv[0]), Web([Path(p) for p in argv[1:]])
    for line in sys.stdin:
        if line.strip():
            said = answer(web, json.loads(line), log)
            if said:
                print(json.dumps(said, ensure_ascii=False), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
