from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
GH = f'''#!{sys.executable}
import json, os, subprocess, sys

def git(*args):
    return subprocess.run(["git", "--git-dir", os.environ["ORIGIN"], *args], capture_output=True, text=True, check=True).stdout.strip()

def option(name):
    return sys.argv[sys.argv.index(name) + 1]

if sys.argv[1] == "api":
    sys.exit(print(os.environ["STUB_HOSTED"]))
if sys.argv[1] == "run":
    open(os.environ["HOSTED_CALLS"], "a").write(" ".join(sys.argv[2:9]) + "\\n")
    sys.exit(print("77") if sys.argv[2] == "list" else os.environ.get("CANCEL_FAILS"))
verb, number = sys.argv[2:4]
pulls = json.load(open(os.environ["PULLS"]))
pull = pulls[number]
head = git("rev-parse", pull["headRefName"])
if verb == "view":
    known = {{"headRefOid": head, "mergeable": "MERGEABLE", **pull}}
    for value in map(known.get, option("--json").split(",")):
        print(json.dumps(value) if isinstance(value, bool) else value)
else:
    assert option("--match-head-commit") == head
    tree = git("merge-tree", "--write-tree", "rebuild", head).split()[0]
    message = option("--subject") + "\\n\\n" + open(option("--body-file")).read()
    git("update-ref", "refs/heads/rebuild", git("commit-tree", tree, "-p", "rebuild", "-m", message))
    json.dump(pulls | {{number: pull | {{"state": "MERGED"}}}}, open(os.environ["PULLS"], "w"))
'''
CHECK = '''import os, pathlib, subprocess, sys
open(os.environ["GATED"], "a").write(" ".join(part for part in sys.argv[1:] if part[0] != "-") + "\\n")
subprocess.run(os.environ.get("MEANWHILE", "true"), shell=True, check=True)
sys.exit(pathlib.Path("docs/broken.md").exists())
'''
STAND_INS = {
    "pmset": "",
    "npm": "mkdir -p node_modules && echo 1 >node_modules/.package-lock.json",
    "node": 'if [ "$1" = -v ]; then echo "${NODE_IS:-1}"; else echo smoke >>"$GATED"; fi',
}
PART = 'echo "$1" >>"$GATED"\n[ "$1" != "${FAILS:-}" ]\n'
EVERY = {"yardstick docs", "scripts", "core", "--pages", "--rust", "--headless", "smoke"}


class Gates(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.top = Path(scratch.name).resolve()
        self.origin, self.repo, self.pulls = self.top / "origin.git", self.top / "repo", {}
        (self.top / "bin").mkdir()
        for name, text in {"gh": GH, **{name: f"#!/bin/sh\n{text}\n" for name, text in STAND_INS.items()}}.items():
            (self.top / "bin" / name).write_text(text)
            (self.top / "bin" / name).chmod(0o755)
        (self.top / "gitconfig").write_text("[user]\n\tname = t\n\temail = t@example.com\n")
        kept = {name: value for name, value in os.environ.items() if not name.startswith(("GIT_", "MAGNESIUM_"))}
        self.env = kept | {"PATH": f"{self.top / 'bin'}{os.pathsep}{kept['PATH']}", "GIT_CONFIG_GLOBAL": str(self.top / "gitconfig"), "ORIGIN": str(self.origin),
                           "PULLS": str(self.top / "pulls.json"), "GATED": str(self.top / "gated"), "HOSTED_CALLS": str(self.top / "hosted"), "STUB_HOSTED": "success  Core (Linux x64)\ncancelled  Core (macOS ARM64)"}
        self.git("init", "-q", "--bare", str(self.origin), where=self.top)
        self.git("clone", "-q", str(self.origin), str(self.repo), where=self.top)
        self.git("checkout", "-q", "-b", "rebuild")
        shutil.copytree(SCRIPTS, self.repo / "scripts")
        self.write({"ci/check.py": CHECK, "app/scripts/check.sh": PART, "app/scripts/prove.sh": (SCRIPTS.parent / "app/scripts/prove.sh").read_text(), "scripts/working-branch": "rebuild\n", ".gitignore": "/.worktrees\nnode_modules/\n", "docs/a.md": "a\n"})
        self.git("push", "-q", "origin", "HEAD")

    def git(self, *args, where=None):
        return subprocess.run(["git", *args], cwd=where or self.repo, env=self.env, capture_output=True, text=True, check=True).stdout.strip()

    def write(self, files):
        for name, text in files.items():
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / name).write_text(text)
        self.git("add", "-A")
        self.git("commit", "-qm", "change")

    def pull(self, number, start, files):
        self.git("checkout", "-q", "-B", f"p{number}", start)
        self.write(files)
        self.git("push", "-q", "-f", "origin", "HEAD")
        self.pulls[number] = {"title": f"Title {number}", "body": "## Why\nbecause\n## Testing\nran it\n", "headRefName": f"p{number}", "baseRefName": "rebuild", "state": "OPEN", "isCrossRepository": False}
        Path(self.env["PULLS"]).write_text(json.dumps(self.pulls))
        self.git("checkout", "-q", "rebuild")

    def script(self, name, *args, **env):
        done = subprocess.run(["sh", f"scripts/{name}.sh", *args], cwd=self.repo, env=self.env | env, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        return done.returncode, done.stdout + done.stderr

    def landed(self):
        return self.git("log", "--format=%s", "rebuild", where=self.origin).splitlines()

    def gated(self):
        path = Path(self.env["GATED"])
        return len(path.read_text().splitlines()) if path.exists() else 0

    def ran(self, name, *args, code=0, **env):
        before = self.gated()
        got, said = self.script(name, *args, **env)
        self.assertEqual(got, code, said)
        return set(Path(self.env["GATED"]).read_text().splitlines()[before:])

    def test_a_stack_lands_as_the_files_that_were_gated(self):
        self.pull("1", "rebuild", {"docs/a.md": "one\n"})
        self.pull("2", "p1", {"docs/a.md": "two\n", "docs/b.md": "b\n"})
        self.assertEqual(self.script("land", "--dry-run", "1", "2")[0], 0)
        self.assertEqual(self.landed(), ["change"])
        code, said = self.script("land", "1", "2")
        self.assertEqual((code, self.landed()), (0, ["Title 2 (#2)", "Title 1 (#1)", "change"]), said)
        self.assertEqual(self.gated(), 1)
        self.assertEqual(self.git("show", "rebuild:docs/a.md", where=self.origin), "two")
        self.assertEqual(self.git("log", "-1", "--format=%b", "rebuild", where=self.origin), "## Why\nbecause")
        self.assertEqual(len(self.git("worktree", "list").splitlines()), 1)

    def test_nothing_lands_when_the_gate_is_red_or_a_branch_moved_during_it(self):
        self.pull("1", "rebuild", {"docs/a.md": "one\n"})
        self.pull("2", "rebuild", {"docs/broken.md": "x\n"})
        self.assertEqual(self.script("land", "1", "2")[0], 1)
        for moved in ("rebuild", "p1"):
            self.pull("1", "rebuild", {"docs/a.md": f"{moved}\n"})
            code, said = self.script("land", "1", MEANWHILE=f'git push -q origin "$(git commit-tree origin/{moved}^{{tree}} -p origin/{moved} -m moved):refs/heads/{moved}"')
            self.assertEqual(code, 1)
            self.assertIn("moved since the gate", said)
        self.assertNotIn("Title 1 (#1)", self.landed())

    def test_the_headless_window_never_gets_pages_left_over_in_the_shell(self):
        self.write({"app/scripts/check.sh": '[ "$1" != --headless ] || [ -z "${MAGNESIUM_HEADLESS_DIST:-}" ]\n'})
        self.git("push", "-q", "origin", "HEAD")
        (self.repo / "app/node_modules").mkdir()
        self.write({"app/crates/x.rs": "x\n"})
        code, said = self.script("gate", MAGNESIUM_HEADLESS_DIST="/old/pages")
        self.assertEqual(code, 0, said)
        self.assertIn("headless passed", said)

    def test_a_pull_request_that_conflicts_is_named_and_leaves_nothing_behind(self):
        self.pull("1", "rebuild", {"docs/a.md": "one\n"})
        self.pull("2", "rebuild", {"docs/a.md": "two\n"})
        code, said = self.script("land", "1", "2")
        self.assertEqual((code, self.gated(), self.landed()), (1, 0, ["change"]))
        self.assertIn("#2 conflicts", said)
        self.assertEqual(len(self.git("worktree", "list").splitlines()), 1)

    def test_landing_removes_only_worktrees_that_nobody_could_miss(self):
        (self.repo / ".git/info/exclude").write_text("AGENTS.md\ntarget/\n")
        (self.repo / "AGENTS.md").write_text("rules\n")
        cases = ("clean", "untracked file", "edited AGENTS.md", "commit that did not land", "process", "started from it")
        trees = {name: self.top / f"tree-{number}" for number, name in enumerate(cases, 1)}
        for number, (name, tree) in enumerate(trees.items(), 1):
            self.pull(str(number), "rebuild", {f"docs/{number}.md": "x\n"})
            self.git("worktree", "add", "-q", str(tree), f"p{number}")
            (tree / "AGENTS.md").write_text("rules\n")
            (tree / "target").mkdir()
            (tree / "target/built").write_text("x")
        (trees["untracked file"] / "notes.txt").write_text("mine\n")
        (trees["edited AGENTS.md"] / "AGENTS.md").write_text("mine\n")
        self.git("commit", "-q", "--allow-empty", "-m", "later", where=trees["commit that did not land"])
        working = subprocess.Popen(["sleep", "300"], cwd=trees["process"])
        self.addCleanup(working.wait)
        self.addCleanup(working.kill)
        numbers = [str(number) for number in range(1, len(cases) + 1)]
        done = subprocess.run(["sh", str(self.repo / "scripts/land.sh"), *numbers], cwd=trees["started from it"], env=self.env | {"CANCEL_FAILS": "refused"}, capture_output=True, text=True)
        self.assertEqual((done.returncode, len(self.landed())), (0, len(cases) + 1), done.stdout + done.stderr)
        kept = {name for name, tree in trees.items() if (tree / "docs/a.md").exists()}
        self.assertEqual(kept, set(cases[1:] if shutil.which("lsof") else cases), done.stdout)
        calls = Path(self.env["HOSTED_CALLS"]).read_text()
        self.assertIn(f"list --branch p1 --commit {self.git('rev-parse', 'p1', where=self.origin)} --event pull_request\ncancel 77\n", calls)

    def test_the_changed_files_choose_the_parts_and_an_unknown_file_chooses_all(self):
        everything = {"npm-ci", "words", "scripts", "pages", "smoke", "rust", "core", "headless"}
        for name, parts in {"docs/b.md": {"words"}, "scripts/x.sh": {"words", "scripts"}, "app/src/x.ts": {"npm-ci", "pages", "smoke", "headless"}, "app/public/x.js": {"npm-ci", "pages", "smoke", "headless"}, "app/crates/x.rs": {"npm-ci", "rust", "headless"},
                            "src/x.rs": {"npm-ci", "core", "rust", "headless"}, "LICENSE": everything}.items():
            self.git("checkout", "-q", "-B", "try", "origin/rebuild")
            self.write({name: "x\n"})
            said = self.script("gate", "--list")[1]
            self.assertEqual({line.split(":")[0] for line in said.splitlines()} - {"gate"}, parts, name)
        said = self.script("gate", "--fast")[1]
        self.assertIn("LICENSE", said)
        self.assertIn("npm-ci passed", said)
        self.assertTrue(Path(self.env["GATED"]).exists())

    def test_hosted_checks_run_on_the_working_branch_and_on_pull_requests_into_it(self):
        workflow = (SCRIPTS.parent / ".github/workflows/ci.yml").read_text()
        pushed, ignored = (re.search(rf"^    {key}: \[(.*)\]$", workflow, re.M)[1].split(", ") for key in ("branches", "branches-ignore"))
        working = (SCRIPTS / "working-branch").read_text().strip()
        self.assertIn(working, pushed)
        self.assertNotIn(working, ignored)

    def test_an_install_needs_green_hosted_checks_and_the_real_window(self):
        for code, env in ((1, {"STUB_HOSTED": "failure  Core (Linux x64)"}), (75, {"STUB_HOSTED": "success  Docs\nin_progress  Core (Linux x64)"}), (75, {"STUB_HOSTED": ""}), (1, {"FAILS": "--window"})):
            got, said = self.script("install-gate", **env)
            self.assertEqual(got, code, said)
        stamp = self.repo / ".git/magnesium-install-gate" / self.git("rev-parse", "HEAD")
        self.assertFalse(stamp.exists())
        self.assertEqual(self.script("install-gate")[0], 0)
        self.assertTrue(stamp.exists())

    def test_only_a_check_that_passed_on_the_same_files_and_tools_is_left_out(self):
        subprocess.run([self.top / "bin/npm"], cwd=self.repo / "app", check=True)
        self.write({"docs/a.md": "b\n"})
        self.assertEqual(self.ran("gate"), {"yardstick docs"})
        self.assertEqual(self.ran("gate"), set())
        self.assertEqual(self.ran("gate", "--all"), EVERY - {"yardstick docs"})
        self.assertEqual(self.ran("gate", "--all"), set())
        for changed in ({"NODE_IS": "2"}, {"RUSTFLAGS": "-O"}, {"PROPTEST_CASES": "1"}):
            self.assertEqual(self.ran("gate", "--all", **changed), EVERY, changed)
        lock = self.repo / "app/node_modules/.package-lock.json"
        lock.write_text("2\n")
        self.assertEqual(self.ran("gate", "--all"), EVERY)
        (self.repo / "docs/new.md").write_text("x\n")
        self.assertEqual(self.ran("gate", "--all"), EVERY)
        (self.repo / "docs/new.md").unlink()
        self.assertEqual(self.ran("gate", "--all"), set())
        self.assertEqual(self.ran("gate", "--all", "--again"), EVERY)
        self.assertIn("--rust", self.ran("gate", "--all", "--again", code=1, FAILS="--rust"))
        self.assertFalse((self.repo / ".git/magnesium-gate" / self.git("rev-parse", "HEAD^{tree}")).exists())
        self.assertEqual(self.ran("gate", "--all"), {"--rust"})
        self.write({"docs/a.md": "c\n"})
        self.assertEqual(self.ran("gate", MEANWHILE="echo x >docs/new.md"), {"yardstick docs"})
        (self.repo / "docs/new.md").unlink()
        self.assertEqual(self.ran("gate"), {"yardstick docs"})

    def test_an_install_runs_what_the_gate_did_not_and_always_the_window(self):
        subprocess.run([self.top / "bin/npm"], cwd=self.repo / "app", check=True)
        self.write({"docs/a.md": "b\n"})
        self.ran("gate")
        self.git("push", "-q", "origin", "HEAD")
        self.assertEqual(self.ran("install-gate"), EVERY - {"yardstick docs"} | {"--window"})
        self.assertEqual(self.ran("install-gate"), {"--window"})
        self.assertEqual(self.ran("install-gate", "--again"), EVERY | {"--window"})


class AtOnce(unittest.TestSuite):
    def run(self, result, debug=False):
        def alone(test):
            own = unittest.TestResult()
            test.run(own)
            return own

        tests = list(self)
        with ThreadPoolExecutor(4) as pool:
            for test, own in zip(tests, pool.map(alone, tests)):
                result.startTest(test)
                for kept, seen in ((result.failures, own.failures), (result.errors, own.errors), (result.skipped, own.skipped)):
                    kept.extend(seen)
                if own.wasSuccessful() and not own.skipped:
                    result.addSuccess(test)
                result.stopTest(test)
        return result


def load_tests(loader, found, pattern):
    return AtOnce(test for group in found for test in group)


if __name__ == "__main__":
    unittest.main()
