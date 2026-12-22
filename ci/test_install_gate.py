import datetime
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "install-gate.sh"
SLEPT = Path(__file__).resolve().parents[1] / "scripts" / "slept-since.sh"
GH = """#!/usr/bin/env python3
import os, subprocess, sys
args = sys.argv[1:]
fixtures = os.environ["GH_FIXTURES"]
if args[:2] == ["repo", "view"]:
    print("owner/repo")
    sys.exit(0)
if args[0] != "api":
    sys.exit(2)
path = args[1]
query = args[args.index("--jq") + 1]
name = "checks.json" if "/check-runs" in path else "job-" + path.rsplit("/", 1)[1] + ".json"
with open(os.path.join(fixtures, name)) as data:
    sys.exit(subprocess.run(["jq", "-r", query], stdin=data).returncode)
"""
MAGNESIUM = '#!/bin/sh\necho "magnesium 0.2.0+$MAGNESIUM_COMMIT"\n'


def run(name, status="completed", conclusion="success", run_id=1):
    return {"id": run_id, "name": name, "status": status, "conclusion": conclusion}


@unittest.skipUnless(shutil.which("jq"), "the stub gh needs jq")
class InstallGateTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        base = Path(scratch.name).resolve()
        self.origin = base / "origin.git"
        self.repo = base / "repo"
        self.bin = base / "bin"
        self.fixtures = base / "fixtures"
        for folder in (self.bin, self.fixtures, self.repo / "scripts"):
            folder.mkdir(parents=True)
        self.program(self.bin / "gh", GH)
        self.program(self.bin / "magnesium", MAGNESIUM)
        shutil.copy(SCRIPT, self.repo / "scripts")
        shutil.copy(SLEPT, self.repo / "scripts")
        (self.repo / "scripts" / "working-branch").write_text("rebuild\n")
        self.sleep_log = base / "pmset.log"
        self.sleep_log.write_text("")
        self.env = {key: value for key, value in os.environ.items() if not key.startswith(("GIT_", "MAGNESIUM_"))}
        self.env.update(MAGNESIUM_SLEEP_LOG=str(self.sleep_log),PATH=f"{self.bin}{os.pathsep}{self.env['PATH']}", GH_FIXTURES=str(self.fixtures),
                        INSTALL_GATE_PROVE="echo proved-here", MAGNESIUM_COMMIT="0000000")
        subprocess.run(["git", "init", "-q", "--bare", str(self.origin)], check=True, env=self.env)
        self.git("init", "-q", "-b", "rebuild")
        self.git("config", "core.hooksPath", str(self.repo / ".git" / "hooks"))
        self.git("remote", "add", "origin", str(self.origin))
        self.first = self.commit("one", "feat: one (#1)")
        self.head = self.commit("two", "feat: two (#2)")
        self.git("push", "-q", "origin", "rebuild")
        self.checks([run("Core (Linux x64)")])

    def git(self, *args):
        done = subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args],
            cwd=self.repo, env=self.env, check=True, capture_output=True, text=True)
        return done.stdout.strip()

    def commit(self, text, subject):
        (self.repo / "file").write_text(text)
        self.git("add", ".")
        self.git("commit", "-qm", subject)
        return self.git("rev-parse", "HEAD")

    def program(self, path, text):
        path.write_text(text)
        path.chmod(0o755)

    def checks(self, runs, jobs=()):
        (self.fixtures / "checks.json").write_text(json.dumps({"check_runs": runs}))
        for job_id, job in jobs:
            (self.fixtures / f"job-{job_id}.json").write_text(json.dumps(job))

    def gate(self, *args):
        done = subprocess.run(["sh", "scripts/install-gate.sh", *args], cwd=self.repo, env=self.env,
                              capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def stamp(self, sha):
        return self.repo / ".git" / "magnesium-install-gate" / sha

    def test_refuses_a_dirty_checkout(self):
        (self.repo / "loose").write_text("x")
        code, said = self.gate()
        self.assertEqual(code, 1, said)
        self.assertIn("not clean", said)
        self.assertNotIn("proved-here", said)

    def test_refuses_a_head_that_is_not_origin_rebuild(self):
        ahead = self.commit("three", "feat: three")
        code, said = self.gate()
        self.assertEqual(code, 1, said)
        self.assertIn(ahead, said)
        self.assertIn(self.head, said)
        self.assertIn("not origin/rebuild", said)

    def test_a_failed_linux_job_is_red(self):
        self.checks([run("Core (Linux x64)", conclusion="failure"), run("Python and docs", run_id=2)])
        code, said = self.gate()
        self.assertEqual(code, 1, said)
        self.assertIn("FAILED    Core (Linux x64): failure", said)
        self.assertNotIn("proved-here", said)
        self.assertFalse(self.stamp(self.head).exists())

    def test_a_macos_job_cancelled_before_starting_has_no_runner_and_is_not_red(self):
        self.checks([run("Core (Linux x64)"), run("Core (macOS ARM64)", conclusion="cancelled", run_id=7)],
                    jobs=[(7, {"runner_name": "", "runner_id": 0, "steps": []})])
        code, said = self.gate()
        self.assertEqual(code, 0, said)
        self.assertIn("no runner Core (macOS ARM64)", said)
        self.assertIn("proved-here", said)

    def test_running_linux_jobs_exit_75_without_waiting(self):
        self.checks([run("Core (Linux x64)", status="in_progress", conclusion=None)])
        code, said = self.gate()
        self.assertEqual(code, 75, said)
        self.assertIn("still running", said)
        self.assertNotIn("proved-here", said)

    def test_green_writes_the_stamp(self):
        code, said = self.gate()
        self.assertEqual(code, 0, said)
        self.assertIn(f"{self.head} is safe to install", said)
        self.assertIn("take the screen", said)
        self.assertTrue(self.stamp(self.head).exists())

    def test_red_prints_find_break_from_the_installed_commit(self):
        self.env.update(INSTALL_GATE_PROVE="false", MAGNESIUM_COMMIT=self.first)
        code, said = self.gate()
        self.assertEqual(code, 1, said)
        self.assertIn(f"scripts/find-break.sh {self.first} -- false", said)
        self.assertFalse(self.stamp(self.head).exists())

    def test_red_falls_back_to_the_newest_ancestor_stamp(self):
        self.env.update(INSTALL_GATE_PROVE="false", MAGNESIUM_COMMIT="abcdef0")
        self.stamp(self.first).parent.mkdir()
        self.stamp(self.first).write_text("passed\n")
        code, said = self.gate("--no-hosted")
        self.assertEqual(code, 1, said)
        self.assertIn(f"scripts/find-break.sh {self.first} -- false", said)

    def slept(self, minutes, kind="Sleep", text="Entering Sleep state due to 'Clamshell Sleep':TCPKeepAlive=active"):
        moment = datetime.datetime.now().replace(microsecond=0) + datetime.timedelta(minutes=minutes)
        self.sleep_log.write_text(f"{moment:%Y-%m-%d %H:%M:%S} -0500 {kind:<20}\t{text}\n")
        return moment

    def test_a_window_failure_the_mac_slept_through_is_void_and_exits_75(self):
        self.env.update(INSTALL_GATE_PROVE="false")
        moment = self.slept(5)
        code, said = self.gate("--no-hosted")
        self.assertEqual(code, 75, said)
        self.assertIn(f"the Mac went to sleep during the real-window run (Clamshell Sleep at {moment:%H:%M:%S})", said)
        self.assertNotIn("find-break", said)
        self.assertFalse(self.stamp(self.head).exists())

    def test_a_sleep_before_the_window_or_a_dark_wake_leaves_a_plain_failure(self):
        self.env.update(INSTALL_GATE_PROVE="false")
        for minutes, kind, text in ((-10, "Sleep", "Entering Sleep state due to 'Clamshell Sleep':"),
                                    (5, "DarkWake", "DarkWake from Deep Idle [CDNP] : due to smc.sysState.Wake")):
            with self.subTest(kind=kind):
                self.slept(minutes, kind, text)
                code, said = self.gate("--no-hosted")
                self.assertEqual(code, 1, said)
                self.assertIn("failed the local gate", said)
                self.assertNotIn("went to sleep", said)

    def test_a_window_pass_the_mac_slept_through_still_stamps(self):
        self.slept(5)
        code, said = self.gate("--no-hosted")
        self.assertEqual(code, 0, said)
        self.assertIn("safe to install", said)
        self.assertTrue(self.stamp(self.head).exists())


if __name__ == "__main__":
    unittest.main()
