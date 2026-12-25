#!/usr/bin/env python3
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shlex
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
TESTS = [sys.executable, "-m", "unittest", "discover", "-s"]
SCRIPTS = [*TESTS, "ci"]
YARDSTICK = [*TESTS, "yardstick/tests", "-t", "yardstick"]
SCOPES = {
    "core": [
        ["cargo", "fmt", "--all", "--check"],
        ["cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
        ["cargo", "test", "--locked"],
    ],
    "python": [SCRIPTS, YARDSTICK],
    "scripts": [SCRIPTS],
    "yardstick": [YARDSTICK],
    "docs": [[sys.executable, "ci/check_markdown_links.py"]],
}


def main() -> int:
    parser = argparse.ArgumentParser(description="Run the repository's checks.")
    parser.add_argument("scopes", nargs="*", help="core, scripts, yardstick or docs, or python for scripts and yardstick (default: all of them)")
    parser.add_argument("--nextest", action="store_true", help="run the core tests with cargo-nextest")
    args = parser.parse_args()
    if unknown := set(args.scopes) - set(SCOPES):
        parser.error(f"unknown scope: {', '.join(sorted(unknown))}")
    env = {name: value for name, value in os.environ.items() if name != "MAGNESIUM_TEST_BINARY"}
    for scope in args.scopes or ("core", "python", "docs"):
        for command in SCOPES[scope]:
            if args.nextest and command[1] == "test":
                command = ["cargo", "nextest", "run", "--locked", "--no-fail-fast"]
            print(f"\n$ {shlex.join(command)}", flush=True)
            if code := subprocess.run(command, cwd=ROOT, env=env).returncode:
                print(f"Failed with exit {code}: {shlex.join(command)}", file=sys.stderr)
                return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
