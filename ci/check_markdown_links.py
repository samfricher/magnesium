#!/usr/bin/env python3

from pathlib import Path
import re
import subprocess
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r"\]\(<?([^)#>\s]+)")


def missing() -> list[str]:
    found = []
    for name in subprocess.run(["git", "ls-files", "*.md"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.splitlines():
        page = ROOT / name
        for number, line in enumerate(page.read_text(encoding="utf-8").splitlines() if page.is_file() else [], 1):
            for target in LINK.findall(line):
                if "://" not in target and not target.startswith("mailto:") and not (page.parent / unquote(target)).exists():
                    found.append(f"{name}:{number}: missing {target}")
    return found


if __name__ == "__main__":
    raise SystemExit("\n".join(missing()) or 0)
