use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::tempfile;

use crate::runtime;

const USUAL: [&str; 6] = [
    ".local/bin",
    ".cargo/bin",
    ".claude/local",
    ".bun/bin",
    "/opt/homebrew/bin",
    "/usr/local/bin",
];

static QUICK_PATH: LazyLock<OsString> = LazyLock::new(|| path_with(None));
static FULL_PATH: LazyLock<OsString> = LazyLock::new(|| {
    let path = env::var("PATH").unwrap_or_default();
    let from_a_terminal = ["/.local/bin", "homebrew", "/.cargo/bin"];
    let from_a_terminal = from_a_terminal.iter().any(|part| path.contains(part));
    path_with((!from_a_terminal).then(shell_path).flatten())
});

pub fn home() -> PathBuf {
    env::home_dir().unwrap_or_else(|| "/".into())
}

fn shell_path() -> Option<String> {
    let mut shell = Command::new(env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into()));
    shell.args(["-ilc", "printf '__MG_PATH__%s__MG_PATH__' \"$PATH\""]);
    let said = run(shell, "", Duration::from_secs(4)).ok()?.out;
    said.split("__MG_PATH__").nth(1).map(str::to_owned)
}

fn path_with(shell: Option<String>) -> OsString {
    let own = runtime::embedded().and_then(|program| program.parent().map(Path::to_path_buf));
    let path = env::var_os("PATH").unwrap_or_default();
    let shell = shell.unwrap_or_default();
    let named = env::split_paths(&path).chain(env::split_paths(&shell));
    let usual = USUAL.map(|folder| home().join(folder));
    let all = own.into_iter().chain(named).chain(usual);
    env::join_paths(all.filter(|folder| folder.is_absolute())).unwrap_or(path)
}

pub fn warm_up() {
    thread::spawn(|| LazyLock::force(&FULL_PATH));
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    [&QUICK_PATH, &FULL_PATH].into_iter().find_map(|path| {
        env::split_paths(&**path)
            .map(|folder| folder.join(name))
            .find(|program| program.is_file())
    })
}

pub fn full_command(program: &Path) -> Command {
    let mut command = command(program);
    command.env("PATH", &*FULL_PATH);
    command.env("CLAUDE_CODE_SYNC_PLUGIN_INSTALL", "1");
    command
}

pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    let beside = program.parent().map(Path::to_path_buf).into_iter();
    let path = env::join_paths(beside.chain(env::split_paths(&*QUICK_PATH)));
    command.env("PATH", path.as_ref().unwrap_or(&QUICK_PATH));
    command.env_remove("CLAUDECODE");
    command.env_remove("CLAUDE_CODE_ENTRYPOINT");
    command
}

pub struct Ended {
    pub status: ExitStatus,
    pub out: String,
    pub err: String,
}

pub fn run(mut command: Command, told: &str, limit: Duration) -> Result<Ended, String> {
    let mut ended = || -> io::Result<Option<Ended>> {
        let (mut input, mut out, mut err) = (tempfile()?, tempfile()?, tempfile()?);
        input.write_all(told.as_bytes())?;
        input.rewind()?;
        command.stdin(input).stdout(out.try_clone()?);
        let mut child = command.stderr(err.try_clone()?).spawn()?;
        let Some(status) = wait_or_kill(&mut child, limit) else {
            return Ok(None);
        };
        let (out, err) = (written(&mut out)?, written(&mut err)?);
        Ok(Some(Ended { status, out, err }))
    };
    let ended = ended().map_err(|error| error.to_string())?;
    ended.ok_or_else(|| "it took too long".to_owned())
}

pub fn answer(command: Command, told: &str, limit: Duration) -> Result<String, String> {
    let Ended { status, out, err } = run(command, told, limit)?;
    if status.success() {
        return Ok(out);
    }
    Err(last_words(&err).map_or_else(|| format!("it ended with {status}"), str::to_owned))
}

pub fn last_words(said: &str) -> Option<&str> {
    said.lines().map(str::trim).rfind(|line| !line.is_empty())
}

pub fn written(file: &mut File) -> io::Result<String> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn within<T>(limit: Duration, mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if let Some(found) = look() {
            return Some(found);
        }
        let nap = started.elapsed() / 8;
        thread::sleep(nap.clamp(Duration::from_millis(1), Duration::from_millis(100)));
    }
    None
}

pub fn wait_or_kill(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let status = within(limit, || child.try_wait().ok().flatten());
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    status
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_program_finds_what_was_installed_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let script = |name: &str, text: &str| {
            let path = folder.path().join(name);
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        script("its-own-node", "#!/bin/sh\necho signed in\n");
        let claude = script("claude", "#!/usr/bin/env its-own-node\n");
        let said = answer(command(&claude), "", Duration::from_secs(10));
        assert_eq!(said.as_deref(), Ok("signed in\n"));
    }

    #[test]
    fn a_program_that_leaves_another_running_is_heard_at_once() {
        let began = Instant::now();
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "sleep 20 & echo heard"]);
        let said = answer(shell, "", Duration::from_secs(10)).unwrap();
        assert_eq!(said.trim(), "heard");
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
