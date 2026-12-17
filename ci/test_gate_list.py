import datetime
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "gate.sh"
SLEPT = Path(__file__).resolve().parents[1] / "scripts" / "slept-since.sh"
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


def pmset_line(moment, kind, text):
    return f"{moment:%Y-%m-%d %H:%M:%S} -0500 {kind:<20}\t{text}\n"


def sleep_line(moment, reason="Clamshell Sleep"):
    return pmset_line(moment, "Sleep", f"Entering Sleep state due to '{reason}':TCPKeepAlive=active Using Batt (Charge:58%) 177 secs")


class GateSleepTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        top = Path(scratch.name).resolve()
        self.repo = top / "repo"
        self.log = top / "pmset.log"
        self.log.write_text("")
        (self.repo / "scripts").mkdir(parents=True)
        (self.repo / "ci").mkdir()
        shutil.copy(SCRIPT, self.repo / "scripts")
        shutil.copy(SLEPT, self.repo / "scripts")
        (self.repo / "ci" / "check.py").write_text("import os, sys\nsys.exit(int(os.environ.get('STUB_CHECK_EXIT', '0')))\n")
        self.env = {key: value for key, value in os.environ.items() if not key.startswith(("GIT_", "MAGNESIUM_"))}
        self.env.update(GIT_CONFIG_GLOBAL=os.devnull, MAGNESIUM_SLEEP_LOG=str(self.log))
        self.git("init", "-q")
        self.commit("base")
        self.git("branch", "base")
        (self.repo / "README.md").write_text("x\n")
        self.commit("words")
        self.now = datetime.datetime.now().replace(microsecond=0)

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True, capture_output=True,
                              text=True).stdout.strip()

    def commit(self, message):
        self.git("add", ".")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", message)

    def gate(self, fails):
        done = subprocess.run(["sh", "scripts/gate.sh", "base"], cwd=self.repo,
                              env={**self.env, "STUB_CHECK_EXIT": "1" if fails else "0"}, capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def stamped(self):
        return (self.repo / ".git" / "magnesium-gate" / self.git("rev-parse", "HEAD^{tree}")).exists()

    def test_a_failure_the_mac_slept_through_is_void_and_exits_75(self):
        later = self.now + datetime.timedelta(minutes=5)
        self.log.write_text(pmset_line(self.now - datetime.timedelta(hours=1), "Wake", "Wake from Normal Sleep")
                            + sleep_line(later) + sleep_line(later + datetime.timedelta(minutes=3), "Maintenance Sleep"))
        code, said = self.gate(fails=True)
        self.assertEqual(code, 75, said)
        self.assertIn(f"the Mac went to sleep during the run (Clamshell Sleep at {later:%H:%M:%S})", said)
        self.assertIn("run the gate again with the lid open", said)
        self.assertNotIn("FAILED", said)
        self.assertFalse(self.stamped())

    def test_a_sleep_before_the_start_or_a_dark_wake_leaves_a_plain_failure(self):
        cases = [
            sleep_line(self.now - datetime.timedelta(minutes=10)),
            pmset_line(self.now + datetime.timedelta(minutes=5), "DarkWake", "DarkWake from Deep Idle [CDNP] : due to smc.sysState.Wake"),
            pmset_line(self.now + datetime.timedelta(minutes=5), "Assertions", "PID 1(x) Created PreventUserIdleSystemSleep \"Entering Sleep state\""),
        ]
        for text in cases:
            with self.subTest(text=text):
                self.log.write_text(text)
                code, said = self.gate(fails=True)
                self.assertEqual(code, 1, said)
                self.assertIn("gate: FAILED", said)
                self.assertNotIn("went to sleep", said)
                self.assertFalse(self.stamped())

    def test_a_pass_the_mac_slept_through_still_passes_and_stamps(self):
        self.log.write_text(sleep_line(self.now + datetime.timedelta(minutes=5)))
        code, said = self.gate(fails=False)
        self.assertEqual(code, 0, said)
        self.assertIn("gate: passed", said)
        self.assertNotIn("went to sleep", said)
        self.assertTrue(self.stamped())


if __name__ == "__main__":
    unittest.main()
