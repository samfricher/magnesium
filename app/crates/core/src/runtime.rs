use std::collections::HashMap;
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::lock;
use crate::clock::now_ms;
use crate::{paths, study};

pub const PROGRAM_ENV: &str = "MAGNESIUM_APP_RUNTIME";
pub const TOOL_SERVER: [&str; 2] = ["_internal", "mcp-server"];
pub const SESSION_ON_ENV: &str = "MAGNESIUM_SESSION";
pub const SESSION_ON: &str = "on";

pub fn command(program: &Path) -> Command {
    let mut command = paths::light_command(program);
    command.env(SESSION_ON_ENV, SESSION_ON);
    command
}

pub fn embedded() -> Option<PathBuf> {
    let path = env::current_exe().ok()?.with_file_name("magnesium");
    path.is_file().then_some(path)
}

pub fn program() -> Option<PathBuf> {
    if let Some(named) = env::var_os(PROGRAM_ENV).filter(|v| !v.is_empty()) {
        let named = PathBuf::from(named);
        return named.is_file().then_some(named);
    }
    embedded().or_else(|| paths::find_program("magnesium"))
}

fn run<A: AsRef<OsStr>>(folder: &Path, args: &[A], seconds: u64) -> Result<String, String> {
    let program = program().ok_or("the magnesium program is not installed")?;
    let mut command = command(&program);
    command.current_dir(folder).args(args);
    paths::run(command, Duration::from_secs(seconds))
        .map_err(|e| e.trim_start_matches("magnesium: ").to_owned())
}

fn asked<A: AsRef<OsStr>>(folder: &Path, args: &[A]) -> Result<Value, String> {
    let out = run(folder, args, 10)?;
    serde_json::from_str(&out).map_err(|e| format!("its answer was not readable ({e})"))
}

#[derive(PartialEq)]
struct Stamp {
    quarter_hour: i64,
    files: Vec<(PathBuf, u64, SystemTime)>,
}

fn stamp(folder: &Path) -> Option<Stamp> {
    let control = study::enclosing_root(folder).join(".magnesium");
    let index = control.join("index/source-search.sqlite");
    let mut paths = vec![
        paths::home().join("Library/Application Support/magnesium/standing.jsonl"),
        index.with_extension("sqlite-wal"),
        index,
    ];
    for entry in control.read_dir().ok()? {
        paths.push(entry.ok()?.path());
    }
    paths.retain(|path| !path.to_string_lossy().ends_with("-shm"));
    paths.sort();
    let known = |path: PathBuf| {
        let found = path.metadata().ok()?;
        let holds_facts = found.is_file() && found.len() > 0;
        holds_facts.then_some((path, found.len(), found.modified().ok()?))
    };
    Some(Stamp {
        quarter_hour: now_ms() / (15 * 60 * 1000),
        files: paths.into_iter().filter_map(known).collect(),
    })
}

type Held = Arc<Mutex<Option<(Stamp, Value)>>>;

fn held(folder: &Path, args: &[&str]) -> Result<Value, String> {
    static HELD: LazyLock<Mutex<HashMap<(PathBuf, String), Held>>> = LazyLock::new(Mutex::default);
    let key = (folder.to_path_buf(), args.join(" "));
    let place = lock(&HELD).entry(key).or_default().clone();
    let mut place = lock(&place);
    let now = stamp(folder);
    if let Some((then, said)) = &*place
        && now.as_ref() == Some(then)
    {
        return Ok(said.clone());
    }
    let said = asked(folder, args)?;
    *place = now.map(|now| (now, said.clone()));
    Ok(said)
}

fn by_hand(
    folder: &Path,
    what: &str,
    named: impl IntoIterator<Item = String>,
) -> Result<Value, String> {
    let mut args = vec!["_internal".to_owned(), what.to_owned()];
    args.extend(named);
    asked(folder, &args)
}

pub fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn digest(folder: &Path) -> Result<Value, String> {
    held(folder, &["digest"])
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
        self.mark == other.mark
            && self.help == other.help
            && self.cold == other.cold
            && self.error == other.error
            && self.source == other.source
            && self.corrected == other.corrected
    }
}

const ATTEMPTS: [&str; 2] = ["attempts", "--json"];

fn marks_in(printed: Result<Value, String>) -> Option<Vec<Mark>> {
    serde_json::from_value(printed.ok()?["attempts"].take()).ok()
}

pub fn marks(folder: &Path) -> Option<Vec<Mark>> {
    marks_in(asked(folder, &ATTEMPTS))
}

pub fn held_marks(folder: &Path) -> Option<Vec<Mark>> {
    marks_in(held(folder, &ATTEMPTS))
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Checks {
    pub checks_due: usize,
    pub next_up: Option<NextUp>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct NextUp {
    pub name: String,
    pub day: Option<String>,
    pub block: Option<String>,
}

fn next_up(first: &Value) -> Option<NextUp> {
    let block = text(&first["block"]["title"]);
    let paper = first["paper"].as_array().is_some_and(|all| !all.is_empty());
    let name = text(&first["title"]).or_else(|| text(&first["item"]))?;
    Some(NextUp {
        name: block.clone().filter(|_| paper).unwrap_or(name),
        day: text(&first["last_day"]).filter(|_| !paper),
        block,
    })
}

fn checks_in(schedule: &Value) -> Checks {
    let items = schedule["items"].as_array().into_iter().flatten();
    Checks {
        checks_due: items.filter(|item| item["due_now"] == true).count(),
        next_up: next_up(&schedule["sitting"]["queue"][0]),
    }
}

pub fn checks(folder: &Path) -> Checks {
    held(folder, &["schedule", "--json"])
        .map(|schedule| checks_in(&schedule))
        .unwrap_or_default()
}

pub fn course_map(folder: &Path, target: Option<&str>) -> Result<Value, String> {
    let named = target.map(|target| format!("--target={target}"));
    let args = ["_internal", "map"].into_iter().chain(named.as_deref());
    held(folder, &args.collect::<Vec<_>>())
}

#[derive(Debug, Default, Deserialize)]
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

pub fn standing(folder: &Path, change: &StandingChange) -> Result<Value, String> {
    let named = [
        ("add", &change.add),
        ("end", &change.end),
        ("move", &change.moved),
    ];
    let named = named
        .into_iter()
        .filter_map(|(name, value)| Some(format!("--{name}={}", value.as_ref()?)));
    let everywhere = change.every_course.then(|| "--every-course".to_owned());
    let no_checks = change.no_checks.then(|| "--no-checks".to_owned());
    let mut kept = by_hand(folder, "standing", named.chain(everywhere).chain(no_checks))?;
    Ok(kept["standing"].take())
}

pub fn message(folder: &Path, event: &str) -> Result<Value, String> {
    by_hand(folder, "message", [format!("--event={event}")])
}

pub fn closing(folder: &Path, since_ms: i64) -> Option<Vec<String>> {
    let mut said = asked(folder, &["closing", "--json"]).ok()?;
    if said["sitting"]["ended_ms"].as_i64()? < since_ms {
        return None;
    }
    let lines: Vec<String> = serde_json::from_value(said["closing"]["lines"].take()).ok()?;
    (!lines.is_empty()).then_some(lines)
}

#[derive(Clone, Debug, Deserialize)]
pub struct OpenTask {
    pub text: String,
    pub posed_at_ms: i64,
    pub check: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Lesson {
    pub open_task: Option<OpenTask>,
}

pub fn lesson(folder: &Path, conversation: &str) -> Option<Lesson> {
    let args = ["lesson", "--json", "--conversation", conversation];
    let mut printed = asked(folder, &args).ok()?;
    serde_json::from_value(printed["lesson"].take()).ok()
}

pub fn init(folder: &Path) -> Result<(), String> {
    run(folder, &["init", "--json"], 30).map(drop)
}

pub fn version_of(program: &Path) -> Option<String> {
    let mut command = paths::light_command(program);
    command.arg("--version");
    let out = paths::run(command, Duration::from_secs(10)).ok()?;
    let version = out.trim().strip_prefix("magnesium ")?;
    Some(version.to_owned())
}

pub fn teaching(program: &Path, folder: &Path) -> Option<String> {
    let asked = json!({"stage": "window"});
    let mut command = command(program);
    command
        .current_dir(folder)
        .env(crate::claude::SURFACE_ENV, crate::claude::SURFACE)
        .args(["adapter", "call", "context"]);
    let out = paths::run_with(command, &asked.to_string(), Duration::from_secs(8)).ok()?;
    text(&serde_json::from_str::<Value>(&out).ok()?["text"])
}

pub fn searchable(folder: &Path, paths: &[String]) -> Option<Vec<Value>> {
    let mut args = vec!["searchable", "--json", "--"];
    args.extend(paths.iter().map(String::as_str));
    let out = run(folder, &args, 90).ok()?;
    let mut value: Value = serde_json::from_str(&out).ok()?;
    serde_json::from_value(value["files"].take()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_says_what_is_due_and_what_comes_first() {
        let mut schedule = json!({
            "sitting": {"queue": [
                {"item": "b", "title": "drill two", "last_day": "2026-12-03", "paper": [],
                    "block": {"n": 2, "title": "Certificates"}}]},
            "items": [
                {"item": "a", "due": "2026-12-05", "due_now": true},
                {"item": "b", "due": "2026-12-06", "due_now": true},
                {"item": "c", "due": "2026-12-06", "due_now": false}]});
        let said = |schedule: &Value| {
            let checks = checks_in(schedule);
            let next = checks.next_up.map(|next| (next.name, next.day));
            (checks.checks_due, next)
        };
        let day = Some("2026-12-03".to_owned());
        let first = Some(("drill two".to_owned(), day));
        assert_eq!(said(&schedule), (2, first));
        schedule["sitting"]["queue"][0]["paper"] = json!(["f25.q1", "f25.q2"]);
        let first = Some(("Certificates".to_owned(), None));
        assert_eq!(said(&schedule), (2, first));
        assert_eq!(said(&json!({"record": "none"})), (0, None));
    }
}
