import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "worktree-new.sh"
COPIES = '#!/bin/sh\nexec /bin/cp -R "$2" "$3"\n'
FAILS_HALF_WAY = '#!/bin/sh\nmkdir "$3"\necho half > "$3/half"\necho "cp: no room" >&2\nexit 1\n'
BACK_DATES = "#!/bin/sh\ntouch -t 202001010000 main.rs 'a name.rs'\n"


class WorktreeNewTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.repo = Path(scratch.name).resolve() / "repo"
        self.bin = self.repo.parent / "bin"
        self.bin.mkdir()
        (self.repo / "scripts").mkdir(parents=True)
        shutil.copy(SCRIPT, self.repo / "scripts")
        for name in ("main.rs", "a name.rs"):
            (self.repo / name).write_text("fn main() {}\n")
        (self.repo / ".gitignore").write_text("/target\n/.worktrees\n")
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env["PATH"] = f"{self.bin}{os.pathsep}{self.env['PATH']}"
        self.git("init", "-q")
        self.git("config", "core.hooksPath", str(self.repo / ".git" / "hooks"))
        self.git("add", ".")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-qm", "one")
        self.program(self.repo / ".git" / "hooks" / "post-checkout", BACK_DATES)
        (self.repo / "target").mkdir()
        (self.repo / "target" / "built").write_text("old code\n")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True, capture_output=True)

    def program(self, path, text):
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)
        path.chmod(0o755)

    def new_worktree(self, cp):
        self.program(self.bin / "cp", cp)
        done = subprocess.run(["sh", "scripts/worktree-new.sh", "try/it", "HEAD"], cwd=self.repo, env=self.env,
                              capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        made = self.repo / ".worktrees" / "try-it"
        self.assertEqual(done.stdout.splitlines()[-1], str(made))
        return made, done.stderr

    def test_every_source_is_newer_than_the_copied_output(self):
        made, _ = self.new_worktree(COPIES)
        output = (made / "target" / "built").stat().st_mtime_ns
        for name in ("main.rs", "a name.rs", ".gitignore"):
            self.assertGreaterEqual((made / name).stat().st_mtime_ns, output, name)

    def test_untracked_agent_instructions_come_from_the_main_checkout(self):
        (self.repo / "AGENTS.md").write_text("read me\n")
        first, _ = self.new_worktree(COPIES)
        self.assertEqual((first / "AGENTS.md").read_text(), "read me\n")
        self.assertFalse((first / "CLAUDE.md").exists())
        (self.repo / "AGENTS.md").write_text("newer\n")
        subprocess.run(["sh", "scripts/worktree-new.sh", "from/another", "HEAD"], cwd=first, env=self.env,
                       check=True, capture_output=True)
        self.assertEqual((first / ".worktrees" / "from-another" / "AGENTS.md").read_text(), "newer\n")

    def test_the_working_branch_file_names_where_a_worktree_starts(self):
        (self.repo / "scripts" / "working-branch").write_text("next\n")
        self.git("update-ref", "refs/remotes/origin/old", "HEAD")
        self.git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/old")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "two")
        self.git("update-ref", "refs/remotes/origin/next", "HEAD")
        self.git("checkout", "-q", "HEAD~1")
        self.program(self.bin / "cp", COPIES)
        done = subprocess.run(["sh", "scripts/worktree-new.sh", "from/file"], cwd=self.repo, env=self.env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        subject = subprocess.run(["git", "log", "-1", "--format=%s", "from/file"], cwd=self.repo, env=self.env, capture_output=True, text=True)
        self.assertEqual(subject.stdout.strip(), "two")
        self.assertIn("start from origin/old, not origin/next", done.stderr)
        self.assertIn("git remote set-head origin next", done.stderr)

    def test_a_copy_that_fails_half_way_is_removed_and_reported(self):
        made, said = self.new_worktree(FAILS_HALF_WAY)
        self.assertFalse((made / "target").exists())
        self.assertIn("target was not copied", said)
        self.assertIn("no room", said)


if __name__ == "__main__":
    unittest.main()
