#!/usr/bin/env python3
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
SCOPES = ("core", "python", "docs")


def commands(scope: str, *, fast: bool = False, nextest: bool = False) -> list[list[str]]:
    python = sys.executable
    if nextest:
        test_cmd = ["cargo", "nextest", "run", "--locked", "--no-fail-fast"]
    elif fast and shutil.which("cargo-nextest"):
        test_cmd = ["cargo", "nextest", "run", "--locked", "--status-level=fail"]
    else:
        test_cmd = ["cargo", "test", "--locked"]
    return {
        "core": [
            ["cargo", "fmt", "--all", "--check"],
            ["cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings"],
            test_cmd,
        ],
        "python": [
            [python, "-m", "unittest", "discover", "-s", "ci", "-p", "test_*.py"],
            [python, "-m", "unittest", "discover", "-s", "yardstick", "-t", "yardstick", "-p", "test_*.py"],
            [python, "workers/docling/tests/test_gate.py"],
            [python, "workers/docling/tests/test_worker.py"],
        ],
        "docs": [
            [python, "ci/check_markdown_links.py"],
            [python, "ci/check_help_text.py"],
        ],
    }[scope]


def selected_scopes(requested: list[str]) -> list[str]:
    selected = set(SCOPES) if not requested or "all" in requested else set(requested)
    return [scope for scope in SCOPES if scope in selected]


def environment(*, offline: bool, fast: bool = False) -> dict[str, str]:
    env = os.environ.copy()
    env.pop("MAGNESIUM_TEST_BINARY", None)
    if offline:
        env["CARGO_NET_OFFLINE"] = "true"
    if fast and "PROPTEST_CASES" not in env:
        env["PROPTEST_CASES"] = "16"
    return env


def run(command: list[str], env: dict[str, str]) -> str | None:
    shown = shlex.join(command)
    print(f"\n$ {shown}", flush=True)
    started = time.monotonic()
    try:
        code = subprocess.run(command, cwd=ROOT, env=env).returncode
    except FileNotFoundError:
        return f"Missing prerequisite: {command[0]}. See CONTRIBUTING.md."
    if code:
        return f"Failed: {shown} (exit {code})"
    print(f"  passed in {time.monotonic() - started:.1f} s", flush=True)
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scopes", nargs="*", metavar="SCOPE", help="all (default), core, python, or docs")
    parser.add_argument("--list", action="store_true", help="show the commands without running them")
    parser.add_argument("--offline", action="store_true", help="require Cargo's cached dependencies")
    runner = parser.add_mutually_exclusive_group()
    runner.add_argument("--fast", action="store_true", help="use cargo-nextest, fewer proptest cases, and parallel python/docs checks")
    runner.add_argument("--nextest", action="store_true", help="run every core test through cargo-nextest, which must be installed")
    args = parser.parse_args(argv)
    unknown = set(args.scopes) - {"all", *SCOPES}
    if unknown:
        parser.error(f"unknown scope: {', '.join(sorted(unknown))}")
    scopes = selected_scopes(args.scopes)
    steps = [command for scope in scopes for command in commands(scope, fast=args.fast, nextest=args.nextest)]
    if args.list:
        for command in steps:
            print(shlex.join(command))
        return 0
    if args.nextest and "core" in scopes and not shutil.which("cargo-nextest"):
        print("Missing prerequisite: cargo-nextest. See https://nexte.st.", file=sys.stderr)
        return 1
    env = environment(offline=args.offline, fast=args.fast)
    started = time.monotonic()
    if args.fast:
        non_core = [cmd for scope in scopes if scope != "core" for cmd in commands(scope, fast=True)]
        core_cmds = commands("core", fast=True) if "core" in scopes else []
        futures = []
        with ThreadPoolExecutor(max_workers=max(1, len(non_core))) as pool:
            for cmd in non_core:
                futures.append(pool.submit(run, cmd, env))
            for cmd in core_cmds:
                failure = run(cmd, env)
                if failure:
                    print(failure, file=sys.stderr)
                    return 1
            for fut in futures:
                failure = fut.result()
                if failure:
                    print(failure, file=sys.stderr)
                    return 1
    else:
        for command in steps:
            failure = run(command, env)
            if failure:
                print(failure, file=sys.stderr)
                return 1
    print(f"\nSelected local checks passed in {time.monotonic() - started:.0f} s. Live-model checks are separate.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
