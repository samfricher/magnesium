import contextlib
import io
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from ci import check


class FakeRun:

    def __init__(self, failing=(), missing=()):
        self.failing, self.missing, self.calls = set(failing), set(missing), []

    def __call__(self, command, cwd, env):
        self.calls.append((command, cwd, env))
        if command[0] in self.missing:
            raise FileNotFoundError(command[0])
        return subprocess.CompletedProcess(command, 1 if tuple(command[:2]) in self.failing else 0)


def run_check(*argv, fake=None):
    fake = fake or FakeRun()
    out, err = io.StringIO(), io.StringIO()
    with mock.patch.object(check.subprocess, "run", fake), \
            contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = check.main(list(argv))
    return code, out.getvalue(), err.getvalue(), fake.calls


class CheckRunnerTests(unittest.TestCase):
    def test_list_shows_every_command_and_runs_none(self):
        code, out, _, calls = run_check("--list")
        self.assertEqual((code, calls), (0, []))
        for expected in ("cargo fmt --all --check", "cargo clippy --locked --all-targets -- -D warnings",
                         "cargo test --locked", "ci/check_markdown_links.py", "ci/check_help_text.py",
                         "workers/docling/tests/test_gate.py"):
            self.assertIn(expected, out)

    def test_scopes_run_once_each_in_a_fixed_order(self):
        self.assertEqual(check.selected_scopes(["docs", "core", "docs"]), ["core", "docs"])
        self.assertEqual(check.selected_scopes([]), list(check.SCOPES))
        self.assertEqual(check.selected_scopes(["python", "all"]), list(check.SCOPES))

    def test_every_command_runs_from_the_repository_root(self):
        code, _, _, calls = run_check()
        self.assertEqual(code, 0)
        self.assertEqual([command for command, _, _ in calls],
                         [command for scope in check.SCOPES for command in check.commands(scope)])
        self.assertEqual({cwd for _, cwd, _ in calls}, {check.ROOT})

    def test_a_scope_without_core_runs_no_cargo(self):
        _, _, _, calls = run_check("python", "docs")
        self.assertTrue(calls)
        self.assertFalse([command for command, _, _ in calls if command[0] == "cargo"])

    def test_a_failed_command_is_named_and_stops_the_run(self):
        code, _, err, calls = run_check(fake=FakeRun(failing={("cargo", "clippy")}))
        self.assertEqual(code, 1)
        self.assertIn("Failed: cargo clippy", err)
        self.assertEqual(calls[-1][0][:2], ["cargo", "clippy"])

    def test_a_missing_prerequisite_is_a_failure(self):
        code, _, err, _ = run_check(fake=FakeRun(missing={"cargo"}))
        self.assertEqual(code, 1)
        self.assertIn("Missing prerequisite: cargo", err)

    def test_unknown_scope_is_rejected_before_any_command_runs(self):
        fake = FakeRun()
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            run_check("release", fake=fake)
        self.assertEqual(fake.calls, [])

    def test_the_tests_never_inherit_another_build_of_the_program(self):
        with mock.patch.dict(check.os.environ, {"MAGNESIUM_TEST_BINARY": "/elsewhere/magnesium"}):
            _, _, _, calls = run_check("core", "--offline")
        for _, _, env in calls:
            self.assertNotIn("MAGNESIUM_TEST_BINARY", env)
            self.assertEqual(env["CARGO_NET_OFFLINE"], "true")

    def test_fast_mode_sets_proptest_cases_and_uses_nextest_when_installed(self):
        with mock.patch.object(check.shutil, "which", return_value="/opt/homebrew/bin/cargo-nextest"):
            code, _, _, calls = run_check("core", "--fast")
        self.assertEqual(code, 0)
        self.assertIn(["cargo", "nextest", "run", "--locked", "--status-level=fail"], [cmd for cmd, _, _ in calls])
        for _, _, env in calls:
            self.assertEqual(env["PROPTEST_CASES"], "16")

    def test_nextest_mode_runs_every_random_case_and_every_test_after_a_failure(self):
        with mock.patch.object(check.shutil, "which", return_value="/opt/homebrew/bin/cargo-nextest"), \
                mock.patch.dict(check.os.environ):
            check.os.environ.pop("PROPTEST_CASES", None)
            code, _, _, calls = run_check("core", "--nextest")
        self.assertEqual(code, 0)
        self.assertEqual([cmd for cmd, _, _ in calls],
                         check.commands("core")[:-1] + [["cargo", "nextest", "run", "--locked", "--no-fail-fast"]])
        for _, _, env in calls:
            self.assertNotIn("PROPTEST_CASES", env)

    def test_nextest_mode_fails_before_any_command_when_nextest_is_missing(self):
        with mock.patch.object(check.shutil, "which", return_value=None):
            code, _, err, calls = run_check("core", "--nextest")
        self.assertEqual((code, calls), (1, []))
        self.assertIn("Missing prerequisite: cargo-nextest", err)


RUST_TEST = re.compile(
    r"^[ \t]*#\[(?:\w+::)*test(?:\(.*\))?\]\n"
    r"(?:[ \t]*#\[.*\]\n)*"
    r"[ \t]*(?:pub(?:\(.*?\))? )?(?:async )?fn (\w+)",
    re.M,
)


def rust_tests(folder):
    return {
        "::".join((*path.relative_to(folder).with_suffix("").parts, name)): path
        for path in sorted(folder.rglob("*.rs"))
        for name in RUST_TEST.findall(path.read_text(encoding="utf-8"))
    }


class RustTestNamesTests(unittest.TestCase):
    def test_indented_async_and_public_tests_are_found_and_helpers_are_not(self):
        source = """
#[test]
#[cfg(unix)]
fn at_the_top() {}

#[tokio::test]
async fn waits() {}

#[cfg(test)]
fn helper() {}

#[cfg(test)]
mod tests {
    fn indented_helper() {}

    #[test]
    #[cfg(unix)]
    #[ignore = "slow"]
    fn in_a_module() {}

    #[tokio::test(flavor = "multi_thread")]
    async fn waits_in_a_module() {}

    #[test]
    pub fn public() {}

    #[test]
    pub(crate) fn public_in_the_crate() {}
}
"""
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "outer" / "inner.rs"
            path.parent.mkdir()
            path.write_text(source, encoding="utf-8")
            found = rust_tests(Path(folder))
        self.assertEqual(found, {f"outer::inner::{name}": path for name in (
            "at_the_top", "waits", "in_a_module", "waits_in_a_module", "public", "public_in_the_crate")})


class NextestConfigTests(unittest.TestCase):
    def setUp(self):
        config = tomllib.loads((ROOT / ".config/nextest.toml").read_text(encoding="utf-8"))
        self.rules = config["profile"]["default"]["overrides"]
        self.library, self.program = rust_tests(ROOT / "src"), rust_tests(ROOT / "tests/it")

    def test_every_named_test_or_module_is_still_there(self):
        for rule in self.rules:
            library, program = rule["filter"].split("binary(it)")
            for part, names in ((library, self.library), (program, self.program)):
                for pattern in re.findall(r"test\(/(.+?)/\)", part):
                    self.assertTrue([name for name in names if re.search(pattern, name)], pattern)

    def test_the_tests_that_take_turns_under_cargo_test_take_turns_under_nextest(self):
        rule = next(rule for rule in self.rules if rule["test-group"] == "sources")
        patterns = re.findall(r"test\(/(.+?)/\)", rule["filter"])
        guarded = [name for name, path in self.program.items() if "source_test_guard()" in path.read_text(encoding="utf-8")]
        self.assertTrue(guarded)
        for name in guarded:
            self.assertTrue(any(re.search(pattern, name) for pattern in patterns), name)


if __name__ == "__main__":
    unittest.main()
