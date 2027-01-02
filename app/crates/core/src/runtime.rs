use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, io};

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::claude::{LESSON_ENV, SURFACE, SURFACE_ENV};
use crate::paths;
use crate::study::Course;

pub const PROGRAM_ENV: &str = "MAGNESIUM_APP_RUNTIME";
pub const TOOL_SERVER: [&str; 2] = ["_internal", "mcp-server"];

pub fn embedded() -> Option<PathBuf> {
    let path = env::current_exe().ok()?.with_file_name("magnesium");
    path.is_file().then_some(path)
}

pub fn program() -> Option<PathBuf> {
    match env::var_os(PROGRAM_ENV) {
        Some(named) => Some(PathBuf::from(named)).filter(|named| named.is_file()),
        None => embedded().or_else(|| paths::find_program("magnesium")),
    }
}

fn asked_within<T: DeserializeOwned>(
    folder: &Path,
    args: &[impl AsRef<OsStr>],
    seconds: u64,
) -> Result<T, String> {
    let program = program().ok_or("the magnesium program is not installed")?;
    let mut command = paths::command(&program);
    command.current_dir(folder).args(args);
    let out = paths::answer(command, "", Duration::from_secs(seconds))
        .map_err(|error| error.trim_start_matches("magnesium: ").to_owned())?;
    serde_json::from_str(&out).map_err(|error| format!("its answer was not readable ({error})"))
}

pub fn asked<T: DeserializeOwned>(folder: &Path, args: &[impl AsRef<OsStr>]) -> Result<T, String> {
    asked_within(folder, args, 10)
}

pub fn home(folder: &Path) -> Result<Course, String> {
    asked(folder, &["_internal", "home"])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    #[serde(rename(deserialize = "attempt_id"))]
    pub id: String,
    #[serde(rename(deserialize = "answered_at"))]
    pub at: String,
    pub label: String,
    pub mark: String,
    pub help: String,
    pub cold: bool,
    pub paper: Option<String>,
    pub pass: Option<u8>,
    pub next_day: Option<String>,
    pub needed: Option<u8>,
    #[serde(default)]
    pub settled: bool,
    #[serde(default)]
    pub new_setting: bool,
    pub error: Option<String>,
    pub source: Option<String>,
    pub receipt: Option<String>,
    pub corrected: bool,
}

impl Mark {
    pub fn same_answer(&self, other: &Mark) -> bool {
        (&self.mark, &self.help, self.cold, self.corrected)
            == (&other.mark, &other.help, other.cold, other.corrected)
            && (&self.error, &self.source) == (&other.error, &other.source)
    }
}

pub fn marks(folder: &Path) -> Option<Vec<Mark>> {
    #[derive(Deserialize)]
    struct Told {
        attempts: Vec<Mark>,
    }
    let told: Told = asked(folder, &["attempts", "--json"]).ok()?;
    Some(told.attempts)
}

pub fn course_map(folder: &Path, target: Option<String>) -> Result<Value, String> {
    let named = target.map(|target| format!("--target={target}"));
    let args = ["map".to_owned()];
    asked(folder, &args.into_iter().chain(named).collect::<Vec<_>>())
}

#[derive(Default, Deserialize)]
pub struct StandingChange {
    add: Option<String>,
    end: Option<String>,
    #[serde(rename = "move")]
    moved: Option<String>,
    #[serde(default)]
    every_course: bool,
    #[serde(default)]
    no_checks: bool,
}

pub fn standing(folder: &Path, change: StandingChange) -> Result<Value, String> {
    let named = |name: &str, value: Option<String>| value.map(|value| format!("--{name}={value}"));
    let flag = |name: &str, on: bool| on.then(|| format!("--{name}"));
    let args = [
        Some("_internal".to_owned()),
        Some("standing".to_owned()),
        named("add", change.add),
        named("end", change.end),
        named("move", change.moved),
        flag("every-course", change.every_course),
        flag("no-checks", change.no_checks),
    ];
    let mut kept: Value = asked(folder, &args.into_iter().flatten().collect::<Vec<_>>())?;
    Ok(kept["standing"].take())
}

pub fn message(folder: &Path, event: &str) -> Result<Value, String> {
    let event = format!("--event={event}");
    asked(folder, &["_internal", "message", &event])
}

pub fn closing(folder: &Path) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Told {
        closing: Option<Closing>,
    }
    #[derive(Deserialize)]
    struct Closing {
        lines: Vec<String>,
    }
    let told: Told = asked(folder, &["closing", "--json"]).ok()?;
    let lines = told.closing?.lines;
    (!lines.is_empty()).then_some(lines)
}

#[derive(Deserialize)]
pub struct OpenTask {
    pub text: String,
    pub posed_at_ms: i64,
    pub check: bool,
}

#[derive(Deserialize)]
pub struct Lesson {
    pub open_task: Option<OpenTask>,
}

#[derive(Deserialize)]
pub struct AfterReply {
    #[serde(rename = "attempts")]
    pub marks: Vec<Mark>,
    pub lesson: Option<Lesson>,
}

pub fn after_reply(folder: &Path, lesson: &str) -> Option<AfterReply> {
    let lesson = format!("--lesson={lesson}");
    asked(folder, &["_internal", "reply", &lesson]).ok()
}

pub fn keep_reply(folder: &Path, lesson: &str, ending: &Value) {
    if let Some(program) = program() {
        let mut command = paths::command(&program);
        command.current_dir(folder).args(["_internal", "hook"]);
        command.env(SURFACE_ENV, SURFACE).env(LESSON_ENV, lesson);
        let _ = paths::run(command, &ending.to_string(), Duration::from_secs(10));
    }
}

pub(crate) fn init_without_plugin(folder: &Path) -> Result<(), String> {
    let mut command = paths::command(&program().ok_or("Missing Magnesium runtime")?);
    command
        .current_dir(folder)
        .env("MAGNESIUM_NO_CLAUDE_PLUGIN", "1")
        .args(["init", "--json"]);
    paths::answer(command, "", Duration::from_secs(30)).map(drop)
}

pub fn init(folder: &Path) -> Result<(), String> {
    asked_within::<IgnoredAny>(folder, &["init", "--json"], 30).map(drop)
}

pub fn teaching(folder: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Told {
        text: String,
    }
    let mut command = paths::command(&program()?);
    command.current_dir(folder).env(SURFACE_ENV, SURFACE);
    command.args(["adapter", "call", "context"]);
    let out = paths::answer(command, r#"{"stage":"window"}"#, Duration::from_secs(8)).ok()?;
    let told: Told = serde_json::from_str(&out).ok()?;
    Some(told.text)
}

#[derive(Deserialize)]
pub struct Verdict {
    pub reason: Option<String>,
    pub word: Option<String>,
    pub detail: Option<String>,
}

pub fn searchable(folder: &Path, paths: &[String]) -> Option<Vec<Verdict>> {
    #[derive(Deserialize)]
    struct Told {
        files: Vec<Verdict>,
    }
    let mut args = vec!["searchable", "--json", "--"];
    args.extend(paths.iter().map(String::as_str));
    let told: Told = asked_within(folder, &args, 90).ok()?;
    Some(told.files)
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Installed {
    Ready { version: String },
    Missing,
    Failed,
}

pub fn installed() -> Installed {
    let Some(program) = program() else {
        return Installed::Missing;
    };
    let mut command = paths::command(&program);
    command.arg("--version");
    let said = paths::answer(command, "", Duration::from_secs(10)).unwrap_or_default();
    let Some(version) = said.trim().strip_prefix("magnesium ") else {
        return Installed::Failed;
    };
    if embedded().as_ref() == Some(&program)
        && let Err(why) = install(&program, &paths::home().join(".local/bin/magnesium"))
    {
        eprintln!("the magnesium program was not installed: {why}");
    }
    let version = version.to_owned();
    Installed::Ready { version }
}

fn install(source: &Path, target: &Path) -> io::Result<()> {
    let program = fs::read(source)?;
    if fs::read(target).is_ok_and(|there| there == program) {
        return Ok(());
    }
    let part = target.with_extension("part");
    fs::create_dir_all(target.parent().unwrap_or(target))?;
    fs::write(&part, program)?;
    fs::set_permissions(&part, fs::Permissions::from_mode(0o755))?;
    fs::rename(part, target)
}
