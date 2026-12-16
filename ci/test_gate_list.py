import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "gate.sh"
APP = ["npm-ci"]


class GateListTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.repo = Path(scratch.name).resolve() / "repo"
        (self.repo / "scripts").mkdir(parents=True)
        shutil.copy(SCRIPT, self.repo / "scripts")
        (self.repo / ".gitignore").write_text("node_modules/\n")
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.env["GIT_CONFIG_GLOBAL"] = os.devnull
        self.git("init", "-q")
        self.git("add", ".")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "base")
        self.git("branch", "base")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True, capture_output=True)

    def parts(self, *changed):
        made = []
        for name in changed:
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("x\n")
            made.append(path)
        done = subprocess.run(["sh", "scripts/gate.sh", "--list", "base"], cwd=self.repo, env=self.env,
                              capture_output=True, text=True)
        for path in made:
            path.unlink()
        self.assertEqual(done.returncode, 0, done.stderr)
        return [line.split(":")[0] for line in done.stdout.splitlines() if not line.startswith("gate:")]

    def test_the_parts_follow_the_changed_files(self):
        cases = [
            (["README.md"], ["words"]),
            (["ci/x.py", ".github/workflows/ci.yml"], ["words"]),
            (["app/src/a.ts"], APP + ["pages", "smoke", "headless"]),
            (["app/index.html"], APP + ["pages", "smoke", "headless"]),
            (["app/crates/mg-core/src/lib.rs"], APP + ["rust", "headless"]),
            (["src/main.rs"], APP + ["rust", "core", "headless"]),
            (["claude-plugin/skills/x.md"], APP + ["words", "rust", "core", "headless"]),
            (["app/src/a.ts", "Cargo.toml", "docs/x.md"], APP + ["words", "pages", "smoke", "rust", "core", "headless"]),
            (["assets/logo.png"], APP + ["words", "pages", "smoke", "rust", "core", "headless"]),
            ([], []),
        ]
        for changed, expected in cases:
            with self.subTest(changed=changed):
                self.assertEqual(self.parts(*changed), expected)

    def test_a_file_no_rule_covers_runs_every_part_and_is_named(self):
        for name in ("assets/x", "app/README", "newdir/a.txt"):
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / name).write_text("x\n")
        done = subprocess.run(["sh", "scripts/gate.sh", "--list", "base"], cwd=self.repo, env=self.env,
                              capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)
        names = [line.split(":")[0] for line in done.stdout.splitlines() if not line.startswith("gate:")]
        self.assertEqual(names, APP + ["words", "pages", "smoke", "rust", "core", "headless"])
        said = [line for line in done.stdout.splitlines() if "no rule covers" in line]
        self.assertEqual(len(said), 1)
        for name in ("assets/x", "app/README", "newdir/a.txt"):
            self.assertIn(name, said[0])

    def test_npm_ci_runs_only_without_node_modules_or_with_a_new_lock(self):
        (self.repo / "app" / "node_modules").mkdir(parents=True)
        self.assertEqual(self.parts("app/src/a.ts"), ["pages", "smoke", "headless"])
        self.assertEqual(self.parts("app/package-lock.json"), ["npm-ci", "pages", "smoke", "headless"])

    def test_committed_changes_count_as_well_as_untracked_ones(self):
        (self.repo / "tests").mkdir()
        (self.repo / "tests" / "it.rs").write_text("x\n")
        self.git("add", ".")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "test")
        self.assertEqual(self.parts(), APP + ["rust", "core", "headless"])

    def test_a_change_the_base_already_has_by_squash_needs_no_part(self):
        commit = ["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm"]
        (self.repo / "src").mkdir()
        (self.repo / "src" / "main.rs").write_text("x\n")
        self.git("add", ".")
        self.git(*commit, "feature")
        self.git("checkout", "-q", "base")
        self.git("checkout", "-q", "@{-1}", "--", "src/main.rs")
        self.git(*commit, "feature (#1)")
        self.git("checkout", "-q", "-")
        self.assertEqual(self.parts(), [])
        (self.repo / "src" / "main.rs").write_text("y\n")
        self.assertEqual(self.parts(), APP + ["rust", "core", "headless"])

    def test_an_unknown_base_says_to_fetch(self):
        done = subprocess.run(["sh", "scripts/gate.sh", "--list", "nowhere"], cwd=self.repo, env=self.env,
                              capture_output=True, text=True)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("git fetch origin", done.stderr)
        self.assertFalse((self.repo / ".git" / "magnesium-gate").exists())


if __name__ == "__main__":
    unittest.main()
