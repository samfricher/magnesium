import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "find-break.sh"


class FindBreakTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        base = Path(scratch.name).resolve()
        self.repo = base / "repo"
        self.tmp = base / "tmp"
        self.tmp.mkdir()
        (self.repo / "scripts").mkdir(parents=True)
        shutil.copy(SCRIPT, self.repo / "scripts")
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env["TMPDIR"] = str(self.tmp)
        self.git("init", "-q")
        self.git("config", "core.hooksPath", str(self.repo / ".git" / "hooks"))
        self.commits = []
        for number in range(1, 7):
            (self.repo / "state").write_text("bad\n" if number >= 4 else "good\n")
            (self.repo / "step").write_text(f"{number}\n")
            self.git("add", ".")
            self.git("commit", "-qm", f"feat: step {number} (#{10 + number})")
            self.commits.append(self.git("rev-parse", "HEAD"))

    def git(self, *args):
        done = subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args],
            cwd=self.repo, env=self.env, check=True, capture_output=True, text=True)
        return done.stdout.strip()

    def find_break(self, good):
        return subprocess.run(["sh", "scripts/find-break.sh", good, "--", "grep", "-q", "good", "state"],
                              cwd=self.repo, env=self.env, capture_output=True, text=True)

    def assert_nothing_left(self):
        self.assertEqual(self.git("worktree", "list", "--porcelain").count("worktree "), 1)
        self.assertEqual(self.git("rev-parse", "HEAD"), self.commits[-1])
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(list(self.tmp.iterdir()), [])

    def test_names_the_fourth_commit(self):
        done = self.find_break(self.commits[0])
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn(f"the first bad commit is {self.commits[3]}", done.stdout)
        self.assertIn("feat: step 4 (#14)", done.stdout)
        self.assertIn("pull request #14", done.stdout)
        self.assert_nothing_left()

    def test_refuses_when_the_good_commit_already_fails(self):
        done = self.find_break(self.commits[4])
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("already fails at the good commit", done.stderr)
        self.assert_nothing_left()


if __name__ == "__main__":
    unittest.main()
