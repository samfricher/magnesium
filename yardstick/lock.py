#!/usr/bin/env python3
from __future__ import annotations

import argparse
import hashlib
from pathlib import Path

from common import HERE, load, save

HELDOUT = HERE / "heldout"
LOCK = "LOCK.json"
LEFT_OUT = {LOCK, ".DS_Store"}
NOTE = "sha256 of every file in this folder, line ends as LF. After a change made on purpose, write it again with: python3 yardstick/lock.py"


def digests(folder: Path) -> dict[str, str]:
    files = sorted(p for p in Path(folder).rglob("*") if p.is_file() and p.name not in LEFT_OUT)
    return {p.relative_to(folder).as_posix(): hashlib.sha256(p.read_bytes().replace(b"\r\n", b"\n")).hexdigest() for p in files}


def changed(folder: Path) -> list[str]:
    path = Path(folder) / LOCK
    locked = load(path).get("sha256", {}) if path.is_file() else {}
    now = digests(folder)
    return sorted(name for name in set(locked) | set(now) if locked.get(name) != now.get(name))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Write the hashes of the held-out files again, after a change made on purpose.")
    parser.add_argument("folder", nargs="?", type=Path, default=HELDOUT)
    folder = parser.parse_args(argv).folder
    if not folder.is_dir():
        parser.error(f"no folder {folder}")
    now = digests(folder)
    save(folder / LOCK, {"note": NOTE, "sha256": now})
    print(f"Locked {len(now)} files in {folder}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
