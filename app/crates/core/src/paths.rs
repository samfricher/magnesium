use std::env;
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn usual_folders() -> Vec<PathBuf> {
    let home = home();
    let mut folders = vec![
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        home.join(".claude/local"),
        home.join(".bun/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        versions.sort();
        if let Some(newest) = versions.last() {
            folders.push(newest.join("bin"));
        }
    }
    folders
}

fn shell_path() -> Option<String> {
    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "exec \"$0\" -ilc \"$1\" 2>/dev/null"])
        .arg(shell)
        .arg("printf '\\n__MG_PATH__%s__MG_PATH__\\n' \"$PATH\"");
    let (_, said, _) = run_to_end(command, Duration::from_secs(4)).ok()?;
    let found = said.split("__MG_PATH__").nth(1)?.trim();
    (!found.is_empty()).then(|| found.to_owned())
}

fn path_with(shell: impl FnOnce(&str) -> Option<String>) -> OsString {
    let current = env::var("PATH").unwrap_or_default();
    let from_shell = shell(&current).unwrap_or_default();
    let embedded = crate::runtime::embedded();
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in embedded
        .iter()
        .filter_map(|program| Some(program.parent()?.to_path_buf()))
        .chain(env::split_paths(&current))
        .chain(env::split_paths(&from_shell))
        .chain(usual_folders())
    {
        if !folder.as_os_str().is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env::join_paths(folders).unwrap_or_else(|_| OsString::from(current))
}

pub fn child_path() -> OsString {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| {
        path_with(|current| {
            let from_a_terminal = ["/.local/bin", "homebrew", "/.cargo/bin"]
                .iter()
                .any(|part| current.contains(part));
            if from_a_terminal { None } else { shell_path() }
        })
    })
    .clone()
}

fn quick_path() -> OsString {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| path_with(|_| None)).clone()
}

pub fn warm_up() {
    thread::spawn(|| {
        child_path();
    });
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    let search = |path: &OsString| {
        env::split_paths(path)
            .map(|folder| folder.join(name))
            .find(|candidate| candidate.is_file())
    };
    search(&quick_path()).or_else(|| search(&child_path()))
}

pub fn command(program: &Path) -> Command {
    let mut command = light_command(program);
    command.env("PATH", child_path());
    command.env("CLAUDE_CODE_SYNC_PLUGIN_INSTALL", "1");
    command
}

pub fn light_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", quick_path());
    command.env_remove("CLAUDECODE");
    command.env_remove("CLAUDE_CODE_ENTRYPOINT");
    command
}

pub fn run(command: Command, limit: Duration) -> Result<String, String> {
    let (status, out, err) = run_to_end(command, limit)?;
    if status.success() {
        Ok(out)
    } else {
        let message = err.trim();
        Err(if message.is_empty() {
            format!("it ended with {status}")
        } else {
            message.lines().last().unwrap_or(message).to_owned()
        })
    }
}

pub fn run_to_end(
    command: Command,
    limit: Duration,
) -> Result<(ExitStatus, String, String), String> {
    run_told(command, "", limit)
}

pub fn run_with(command: Command, told: &str, limit: Duration) -> Result<String, String> {
    run_told(command, told, limit).map(|(_, out, _)| out)
}

fn run_told(
    mut command: Command,
    told: &str,
    limit: Duration,
) -> Result<(ExitStatus, String, String), String> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = loop {
        match command.spawn() {
            Err(error)
                if error.kind() == ErrorKind::ExecutableFileBusy && started.elapsed() < limit =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            spawned => break spawned.map_err(|e| e.to_string())?,
        }
    };
    let told = told.to_owned();
    let stdin = child.stdin.take();
    thread::spawn(move || stdin.map(|mut stdin| stdin.write_all(told.as_bytes())));
    let out = read_all(child.stdout.take());
    let err = read_all(child.stderr.take());
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it took too long".into());
            }
            None => thread::sleep(Duration::from_millis(10)),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    Ok((status, out, err))
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_string(&mut text);
        }
        text
    })
}
