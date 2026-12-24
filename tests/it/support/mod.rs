use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

pub mod clock;
pub mod lessons;
pub mod mcp;
pub mod snapshot;
pub mod sources;
pub mod v2;

pub const CONTROL_DIR: &str = ".magnesium";

pub const DEFERRED_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

static NEXT_TEST_ROOT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub struct TestEnvironment {
    pub root: PathBuf,
    pub workspace: PathBuf,
    global_data: PathBuf,
    fake_home: PathBuf,
    temp: PathBuf,
}

impl TestEnvironment {
    pub fn from_fixture(name: impl AsRef<Path>) -> io::Result<Self> {
        let root = unique_test_root()?;
        let workspace = root.join("workspace");
        let global_data = root.join("global-data");
        let fake_home = root.join("home");
        let temp = root.join("tmp");

        for directory in [&global_data, &fake_home, &temp] {
            fs::create_dir(directory)?;
        }

        let fixture = repo_root().join("tests/fixtures/workspaces").join(name);
        copy_tree(&fixture, &workspace)?;

        Ok(Self {
            root,
            workspace,
            global_data,
            fake_home,
            temp,
        })
    }

    pub fn command(&self) -> Command {
        self.command_in(&self.workspace)
    }

    pub fn command_in(&self, current_dir: &Path) -> Command {
        let mut command = Command::new(test_binary());
        command.env_clear();
        for variable in [
            "PATH",
            "PATHEXT",
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "SystemDrive",
            "LANG",
            "LC_ALL",
            "LC_CTYPE",
            "TZ",
            "RUST_BACKTRACE",
        ] {
            if let Some(value) = env::var_os(variable) {
                command.env(variable, value);
            }
        }
        for (variable, folder) in [
            ("HOME", &self.fake_home),
            ("USERPROFILE", &self.fake_home),
            ("XDG_DATA_HOME", &self.global_data),
            ("LOCALAPPDATA", &self.global_data),
            ("APPDATA", &self.global_data),
            ("TMPDIR", &self.temp),
            ("TEMP", &self.temp),
            ("TMP", &self.temp),
        ] {
            command.env(variable, folder);
        }
        command
            .current_dir(current_dir)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("MAGNESIUM_UNSAFE_NO_SYNC", "1")
            .env("MAGNESIUM_NO_BACKGROUND_INDEX", "1")
            .env("MAGNESIUM_SESSION", "on");
        command
    }

    pub fn study() -> Self {
        let environment = Self::from_fixture("basic").unwrap();
        v2::init(&environment);
        environment
    }

    pub fn control(&self, relative: &str) -> PathBuf {
        self.workspace.join(CONTROL_DIR).join(relative)
    }

    pub fn run(&self, arguments: &[&str]) -> process::Output {
        self.command().args(arguments).output().unwrap()
    }

    pub fn json(&self, arguments: &[&str]) -> Value {
        let output = self.run(arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    pub fn refused(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert!(!output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    pub fn data_dir(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.fake_home.join("Library/Application Support/magnesium")
        } else {
            self.global_data.join("magnesium")
        }
    }
}

impl Drop for TestEnvironment {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn unique_test_root() -> io::Result<PathBuf> {
    let parent = env::temp_dir().join("magnesium-tests");
    fs::create_dir_all(&parent)?;

    loop {
        let sequence = NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("{}-{sequence}", process::id()));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn test_binary() -> PathBuf {
    match env::var_os("MAGNESIUM_TEST_BINARY").map(PathBuf::from) {
        Some(configured) if configured.is_absolute() => configured,
        Some(configured) => repo_root().join(configured),
        None => PathBuf::from(env!("CARGO_BIN_EXE_magnesium")),
    }
}

pub fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn plugin_command(from: &str, at: &str) -> Vec<String> {
    let file = repo_root().join("claude-plugin").join(from);
    let whole: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let found = &whole.pointer(at).unwrap_or_else(|| panic!("{from}: {at}"));
    let words: Vec<String> = match found {
        Value::String(line) => line.split(' ').map(str::to_owned).collect(),
        server => std::iter::once(&server["command"])
            .chain(server["args"].as_array().unwrap())
            .map(|word| word.as_str().unwrap().to_owned())
            .collect(),
    };
    assert_eq!(words[0], "magnesium", "{from}: {at}");
    words[1..].to_vec()
}

pub fn run_hook(environment: &TestEnvironment, event: &str, input: Value) -> process::Output {
    spawn_hook(environment, &environment.workspace, event, input, &[])
}

pub fn run_hook_off(environment: &TestEnvironment, event: &str, input: Value) -> process::Output {
    let off = [("MAGNESIUM_SESSION", "off")];
    spawn_hook(environment, &environment.workspace, event, input, &off)
}

pub fn run_hook_in_window(
    environment: &TestEnvironment,
    event: &str,
    input: Value,
) -> process::Output {
    run_hook_in_window_with(environment, event, input, &[])
}

pub fn run_hook_in_window_with(
    environment: &TestEnvironment,
    event: &str,
    input: Value,
    variables: &[(&str, &str)],
) -> process::Output {
    let window = [&[("MAGNESIUM_SURFACE", "window")], variables].concat();
    spawn_hook(environment, &environment.workspace, event, input, &window)
}

pub fn run_hook_for_the_windows_engine(
    environment: &TestEnvironment,
    event: &str,
    input: Value,
) -> process::Output {
    let engine = [("MAGNESIUM_FACTS_BEFORE_REPLY", "1")];
    run_hook_in_window_with(environment, event, input, &engine)
}

pub fn run_hook_with_host_flag(
    environment: &TestEnvironment,
    current_dir: &Path,
    event: &str,
    input: Value,
    _host: &str,
) -> process::Output {
    spawn_hook(environment, current_dir, event, input, &[])
}

pub fn spawn_hook(
    environment: &TestEnvironment,
    current_dir: &Path,
    event: &str,
    mut input: Value,
    variables: &[(&str, &str)],
) -> process::Output {
    let name = match event {
        "session-start" => "SessionStart",
        "user-prompt-submit" => "UserPromptSubmit",
        "stop" => "Stop",
        _ => "SessionEnd",
    };
    for (field, value) in [
        ("hook_event_name", Value::from(name)),
        ("cwd", current_dir.to_str().into()),
    ] {
        if input.get(field).is_none() {
            input[field] = value;
        }
    }
    let mut child = environment
        .command_in(current_dir)
        .envs(variables.iter().copied())
        .args(plugin_command(
            "hooks/hooks.json",
            &format!("/hooks/{name}/0/hooks/0/command"),
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn hook process");
    let mut stdin = child.stdin.take().expect("piped hook stdin");
    stdin
        .write_all(input.to_string().as_bytes())
        .expect("write hook input");
    drop(stdin);
    child.wait_with_output().expect("wait for hook process")
}
