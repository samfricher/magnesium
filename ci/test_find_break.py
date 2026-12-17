import os
import shlex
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

    def find_break(self, good, command=("grep", "-q", "good", "state"), env=None):
        return subprocess.run(["sh", "scripts/find-break.sh", good, "--", *command],
                              cwd=self.repo, env=env or self.env, capture_output=True, text=True)

    def git_that_words_it(self, replacement):
        bin_dir = self.tmp.parent / f"bin-{len(replacement)}"
        bin_dir.mkdir(exist_ok=True)
        out = self.tmp.parent / "git-out"
        stand_in = bin_dir / "git"
        stand_in.write_text(
            "#!/bin/sh\n"
            "case \" $* \" in *\" bisect \"*) ;; *) exec " + shlex.quote(shutil.which("git")) + " \"$@\" ;; esac\n"
            "c=0\n"
            + shlex.quote(shutil.which("git")) + " \"$@\" >" + shlex.quote(str(out)) + " 2>&1 || c=$?\n"
            "sed " + shlex.quote(f"s/ is the first bad commit$/ {replacement}/") + " " + shlex.quote(str(out)) + "\n"
            "rm -f " + shlex.quote(str(out)) + "\n"
            "exit $c\n")
        stand_in.chmod(0o755)
        env = dict(self.env)
        env["PATH"] = f"{bin_dir}{os.pathsep}{env['PATH']}"
        return env

    WORDINGS = ("is the first 'bad' commit", "broke it")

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

    def test_names_the_fourth_commit_however_git_words_it(self):
        for wording in self.WORDINGS:
            with self.subTest(wording=wording):
                done = self.find_break(self.commits[0], env=self.git_that_words_it(wording))
                self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
                self.assertIn(f"the first bad commit is {self.commits[3]}", done.stdout)
                self.assertIn("pull request #14", done.stdout)
                self.assert_nothing_left()

    def test_lists_the_skipped_commits_however_git_words_it(self):
        command = ("sh", "-c", "grep -qx 4 step && exit 125; grep -q good state")
        for wording in self.WORDINGS:
            with self.subTest(wording=wording):
                done = self.find_break(self.commits[0], command, env=self.git_that_words_it(wording))
                self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
                self.assertIn("did not name one first bad commit", done.stderr)
                self.assertIn(self.commits[3], done.stdout)
                self.assertIn(self.commits[4], done.stdout)
                self.assertNotIn("the first bad commit is", done.stdout)
                self.assert_nothing_left()

    def test_refuses_when_the_good_commit_already_fails(self):
        done = self.find_break(self.commits[4])
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("already fails at the good commit", done.stderr)
        self.assert_nothing_left()


if __name__ == "__main__":
    unittest.main()
