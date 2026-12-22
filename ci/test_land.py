import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"

GH = r'''#!PYTHON
import json, os, subprocess, sys

bare = os.environ["STUB_GH_REPO"]
data_path = os.environ["STUB_GH_DATA"]
with open(os.environ["STUB_GH_LOG"], "a") as log:
    log.write(json.dumps(sys.argv[1:]) + "\n")
data = json.load(open(data_path))


def git(*args, ok=False):
    done = subprocess.run(["git", "--git-dir", bare, *args], capture_output=True, text=True)
    if done.returncode != 0 and not ok:
        sys.exit(f"stub gh: git {args} failed: {done.stderr}")
    return done


def option(name):
    return sys.argv[sys.argv.index(name) + 1]


kind, verb, number = sys.argv[1:4]
pr = data[number]
head = git("rev-parse", f"refs/heads/{pr['headRefName']}").stdout.strip()
base = f"refs/heads/{pr['baseRefName']}"
if verb == "view":
    field = option("--json")
    if field == "headRefOid":
        value = head
    elif field == "mergeable":
        clean = git("merge-tree", "--write-tree", base, head, ok=True).returncode == 0
        value = "MERGEABLE" if clean else "CONFLICTING"
    else:
        value = pr[field]
    print(json.dumps(value) if isinstance(value, bool) else value)
elif verb == "merge":
    if option("--match-head-commit") != head:
        sys.exit("stub gh: the head does not match")
    done = git("merge-tree", "--write-tree", base, head, ok=True)
    if done.returncode != 0:
        sys.exit("stub gh: not mergeable")
    tree = done.stdout.split()[0]
    message = option("--subject") + "\n\n" + open(option("--body-file")).read()
    old = git("rev-parse", base).stdout.strip()
    new = git("commit-tree", tree, "-p", old, "-m", message).stdout.strip()
    git("update-ref", base, new, old)
    pr["state"] = "MERGED"
    json.dump(data, open(data_path, "w"))
'''

GATE = '''#!/bin/sh
set -eu
echo "$1" >>"$GATE_LOG"
[ "${GATE_FAILS:-0}" = 0 ] || exit 1
[ -z "${GATE_CODE:-}" ] || exit "$GATE_CODE"
d="$(git rev-parse --git-common-dir)/magnesium-gate"
mkdir -p "$d"
t=$(git rev-parse 'HEAD^{tree}')
printf 'tree %s\\nbase %s\\nparts stub:0\\nseconds 0\\n' "$t" "$1" >"$d/$t"
if [ -n "${GATE_THEN:-}" ]; then sh -c "$GATE_THEN"; fi
'''


class LandTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.top = Path(scratch.name).resolve()
        self.bare = self.top / "origin.git"
        self.seed = self.top / "seed"
        self.repo = self.top / "repo"
        self.bin = self.top / "bin"
        self.bin.mkdir()
        self.log = self.top / "gh.log"
        self.gate_log = self.top / "gate.log"
        self.data = self.top / "prs.json"
        self.env = {key: value for key, value in os.environ.items() if not key.startswith(("GIT_", "MAGNESIUM_"))}
        self.env.update({
            "PATH": f"{self.bin}{os.pathsep}{self.env['PATH']}",
            "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.com",
            "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.com",
            "GIT_CONFIG_GLOBAL": str(self.top / "gitconfig"),
            "STUB_GH_REPO": str(self.bare), "STUB_GH_DATA": str(self.data), "STUB_GH_LOG": str(self.log),
            "GATE_LOG": str(self.gate_log),
            "MAGNESIUM_LAND_GATE": f"sh {self.top / 'gate.sh'}",
        })
        (self.top / "gitconfig").write_text("[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n")
        self.program(self.bin / "gh", GH.replace("PYTHON", sys.executable))
        self.program(self.top / "gate.sh", GATE)
        self.run_git(self.top, "init", "-q", "--bare", str(self.bare))
        self.bare_git("symbolic-ref", "HEAD", "refs/heads/rebuild")
        self.run_git(self.top, "init", "-q", str(self.seed))
        (self.seed / "scripts").mkdir()
        for name in ("land.sh", "gate.sh", "worktree-new.sh"):
            shutil.copy(SCRIPTS / name, self.seed / "scripts")
        (self.seed / "scripts" / "working-branch").write_text("rebuild\n")
        (self.seed / ".gitignore").write_text("/.worktrees\n")
        (self.seed / "a.txt").write_text("a\n")
        (self.seed / "b.txt").write_text("b\n")
        self.commit("base")
        self.run_git(self.seed, "push", "-q", str(self.bare), "HEAD:refs/heads/rebuild")
        self.prs = {}

    def program(self, path, text):
        path.write_text(text)
        path.chmod(0o755)

    def run_git(self, where, *args):
        done = subprocess.run(["git", *args], cwd=where, env=self.env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout.strip()

    def bare_git(self, *args):
        return self.run_git(self.top, "--git-dir", str(self.bare), *args)

    def commit(self, message):
        self.run_git(self.seed, "add", "-A")
        self.run_git(self.seed, "commit", "-qm", message)
        return self.run_git(self.seed, "rev-parse", "HEAD")

    def open_pr(self, number, ref, files, body="## Why\nbecause\n## Testing\nran it\n"):
        self.run_git(self.seed, "checkout", "-q", "-B", ref, self.bare_git("rev-parse", "refs/heads/rebuild"))
        for name, text in files.items():
            (self.seed / name).write_text(text)
        head = self.commit(f"change {ref}")
        self.run_git(self.seed, "push", "-q", str(self.bare), f"HEAD:refs/heads/{ref}")
        self.prs[str(number)] = {"title": f"Title {ref}", "body": body, "headRefName": ref, "baseRefName": "rebuild",
                                 "state": "OPEN", "isCrossRepository": False}
        self.data.write_text(json.dumps(self.prs))
        return head

    def clone(self):
        self.run_git(self.top, "clone", "-q", str(self.bare), str(self.repo))
        self.run_git(self.repo, "config", "core.hooksPath", str(self.repo / ".git" / "hooks"))

    def land(self, *args, **env):
        return subprocess.run(["sh", "scripts/land.sh", *args], cwd=self.repo, env={**self.env, **env},
                              capture_output=True, text=True)

    def gh_calls(self, verb):
        if not self.log.exists():
            return []
        calls = [json.loads(line) for line in self.log.read_text().splitlines()]
        return [call for call in calls if call[1] == verb]

    def refs(self):
        return self.bare_git("for-each-ref", "--format=%(refname) %(objectname)")

    def test_two_clean_pull_requests_land_with_the_tested_trees(self):
        one = self.open_pr(1, "one", {"a.txt": "a one\n"})
        two = self.open_pr(2, "two", {"b.txt": "b two\n"})
        self.clone()
        done = self.land("1", "2")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(len(self.gate_log.read_text().splitlines()), 1)
        landed = self.bare_git("rev-parse", "refs/heads/rebuild")
        self.assertEqual(self.bare_git("show", f"{landed}:a.txt"), "a one")
        self.assertEqual(self.bare_git("show", f"{landed}:b.txt"), "b two")
        self.assertEqual(self.bare_git("log", "--format=%s", "-2", landed).splitlines(), ["Title two (#2)", "Title one (#1)"])
        self.assertEqual(self.bare_git("log", "--format=%b", "-1", landed), "## Why\nbecause")
        self.assertEqual(self.bare_git("rev-parse", "refs/heads/one"), one)
        self.assertEqual(self.bare_git("rev-parse", "refs/heads/two"), two)
        merges = self.gh_calls("merge")
        self.assertEqual([call[2] for call in merges], ["1", "2"])
        self.assertEqual([call[call.index("--match-head-commit") + 1] for call in merges], [one, two])
        self.assertFalse(any(self.repo.joinpath(".worktrees").iterdir()))
        self.assertFalse((self.repo / ".git" / "magnesium-land").exists())

    def test_a_conflict_stops_with_the_files_named_and_continue_finishes(self):
        self.open_pr(1, "one", {"a.txt": "a one\n"})
        two = self.open_pr(2, "two", {"a.txt": "a two\n"})
        self.clone()
        done = self.land("1", "2")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("a.txt", done.stderr)
        scratch = next(self.repo.joinpath(".worktrees").iterdir())
        self.assertIn(str(scratch), done.stderr)
        self.assertEqual(self.gh_calls("merge"), [])
        self.assertFalse(self.gate_log.exists())
        (scratch / "a.txt").write_text("a one and two\n")
        self.run_git(scratch, "add", "a.txt")
        self.run_git(scratch, "commit", "-q", "--no-edit")
        done = self.land("--continue")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        landed = self.bare_git("rev-parse", "refs/heads/rebuild")
        self.assertEqual(self.bare_git("show", f"{landed}:a.txt"), "a one and two")
        pushed = self.bare_git("rev-parse", "refs/heads/two")
        self.assertEqual(self.bare_git("rev-parse", f"{pushed}^1"), two)
        self.assertEqual(self.bare_git("rev-parse", f"{pushed}^2"), self.bare_git("rev-parse", f"{landed}^1"))
        self.assertEqual(self.bare_git("rev-parse", f"{pushed}^{{tree}}"), self.bare_git("rev-parse", f"{landed}^{{tree}}"))

    def test_a_failing_gate_stops_before_any_push(self):
        self.open_pr(1, "one", {"a.txt": "a one\n"})
        self.clone()
        before = self.refs()
        done = self.land("1", GATE_FAILS="1")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("nothing was pushed", done.stderr)
        self.assertEqual(self.refs(), before)
        self.assertEqual(self.gh_calls("merge"), [])

    def test_a_gate_the_mac_slept_through_keeps_the_land_and_continue_gates_again(self):
        self.open_pr(1, "one", {"a.txt": "a one\n"})
        self.clone()
        before = self.refs()
        done = self.land("1", GATE_CODE="75")
        self.assertEqual(done.returncode, 75, done.stdout + done.stderr)
        self.assertIn("went to sleep during the gate", done.stderr)
        self.assertIn("scripts/land.sh --continue", done.stderr)
        self.assertNotIn("the gate failed", done.stderr)
        self.assertEqual(self.refs(), before)
        self.assertTrue((self.repo / ".git" / "magnesium-land" / "state").exists())
        done = self.land("--continue")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(len(self.gate_log.read_text().splitlines()), 2)
        self.assertEqual(self.bare_git("show", "refs/heads/rebuild:a.txt"), "a one")
        self.assertFalse((self.repo / ".git" / "magnesium-land").exists())

    def test_a_head_that_moved_since_the_gate_is_refused(self):
        self.open_pr(1, "one", {"a.txt": "a one\n"})
        later = self.open_pr(9, "later", {"a.txt": "a later\n"})
        self.clone()
        before = self.bare_git("rev-parse", "refs/heads/rebuild")
        done = self.land("1", GATE_THEN=f"git --git-dir '{self.bare}' update-ref refs/heads/one {later}")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("moved since the gate", done.stderr)
        self.assertEqual(self.bare_git("rev-parse", "refs/heads/rebuild"), before)
        self.assertEqual(self.bare_git("rev-parse", "refs/heads/one"), later)
        self.assertEqual(self.gh_calls("merge"), [])


if __name__ == "__main__":
    unittest.main()
