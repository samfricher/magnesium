use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{paths, plan};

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

fn run(folder: &Path, args: &[&str], seconds: u64) -> Result<String, String> {
    let program = program().ok_or("the magnesium program is not installed")?;
    let mut command = command(&program);
    command.current_dir(folder).args(args);
    paths::run(command, Duration::from_secs(seconds))
}

fn asked(folder: &Path, args: &[&str]) -> Result<Value, String> {
    let out = run(folder, args, 10)?;
    serde_json::from_str(&out).map_err(|e| format!("its answer was not readable ({e})"))
}

fn by_hand(folder: &Path, args: &[&str]) -> Result<Value, String> {
    let args = [&["_internal"], args].concat();
    asked(folder, &args).map_err(|e| e.trim_start_matches("magnesium: ").to_owned())
}

pub fn text(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn digest(folder: &Path) -> Result<Value, String> {
    asked(folder, &["digest"])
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
    #[serde(default = "on_record")]
    pub record: bool,
    #[serde(default)]
    pub corrected: bool,
    #[serde(default)]
    pub struck: bool,
}

fn on_record() -> bool {
    true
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

pub fn marks(folder: &Path) -> Option<Vec<Mark>> {
    let mut printed = asked(folder, &["attempts", "--json"]).ok()?;
    serde_json::from_value(printed["attempts"].take()).ok()
}

pub fn strike(folder: &Path, answer: &str, struck: bool) -> Result<Option<String>, String> {
    let back: &[&str] = if struck { &[] } else { &["--back"] };
    let args = [&["_internal", "strike-answer"], back, &[answer]].concat();
    Ok(text(&asked(folder, &args)?["conversation"]))
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Checks {
    pub checks_due: usize,
    pub checks_alone: Option<usize>,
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
    let today = schedule["today"].as_str();
    let items = schedule["items"].as_array().into_iter().flatten();
    let alone = schedule["sitting"]["checks"].as_array();
    Checks {
        checks_due: items
            .filter(|item| item["on_list"] == true)
            .filter(|item| item["due"].is_string() && item["due"].as_str() <= today)
            .count(),
        checks_alone: Some(alone.map_or(0, Vec::len)),
        next_up: next_up(&schedule["sitting"]["queue"][0]),
    }
}

pub fn checks(folder: &Path) -> Checks {
    asked(folder, &["schedule", "--json"])
        .map(|schedule| checks_in(&schedule))
        .unwrap_or_default()
}

pub fn course_map(folder: &Path, target: Option<&str>) -> Option<Value> {
    let mut overview = asked(folder, &["map", "--json"]).ok()?;
    let targets = overview["targets"].take();
    let all = targets.as_array().map(Vec::as_slice).unwrap_or_default();
    let Some(chosen) = all
        .iter()
        .find(|known| target.is_some() && known["target"].as_str() == target)
        .or_else(|| plan::nearest(all))
    else {
        return Some(json!({"map": "none", "noticed_beside": overview["noticed_beside"]}));
    };
    let args = ["map", "--target", chosen["target"].as_str()?, "--json"];
    let mut view = asked(folder, &args).ok()?;
    view["targets"] = targets;
    Some(view)
}

#[derive(Debug, Deserialize)]
pub struct LineStruck {
    line: Option<i64>,
    turn: Option<i64>,
    item: Option<String>,
    struck: bool,
}

pub fn strike_line(folder: &Path, asked: &LineStruck) -> Result<(), String> {
    let mut args = vec!["strike".to_owned()];
    match (asked.line, asked.turn, &asked.item) {
        (Some(line), _, _) => args.push(format!("--line={line}")),
        (None, Some(turn), Some(item)) => {
            args.push(format!("--explained={turn}"));
            args.push(format!("--item={item}"));
        }
        _ => return Err("nothing was named to strike".to_owned()),
    }
    if !asked.struck {
        args.push("--back".to_owned());
    }
    by_hand(folder, &args.iter().map(String::as_str).collect::<Vec<_>>()).map(drop)
}

#[derive(Debug, Default, Deserialize)]
pub struct StandingChange {
    add: Option<String>,
    end: Option<String>,
    #[serde(rename = "move")]
    moved: Option<String>,
    #[serde(default)]
    every_course: bool,
}

pub fn standing(folder: &Path, change: &StandingChange) -> Result<Value, String> {
    let mut args = vec!["standing".to_owned()];
    let named = [
        ("add", &change.add),
        ("end", &change.end),
        ("move", &change.moved),
    ];
    for (name, value) in named {
        args.extend(value.iter().map(|value| format!("--{name}={value}")));
    }
    if change.every_course {
        args.push("--every-course".to_owned());
    }
    by_hand(folder, &args.iter().map(String::as_str).collect::<Vec<_>>())
        .map(|mut value| value["standing"].take())
}

pub fn message(folder: &Path, event: &str) -> Result<Value, String> {
    by_hand(folder, &["message", &format!("--event={event}")])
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
    #[serde(default)]
    pub check: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Lesson {
    pub goal: String,
    pub open_task: Option<OpenTask>,
    #[serde(default)]
    pub answers_only: bool,
    pub last_day: Option<String>,
}

pub fn lesson(folder: &Path, conversation: Option<&str>) -> Option<Lesson> {
    let mut args = vec!["lesson", "--json"];
    if let Some(conversation) = conversation {
        args.extend(["--conversation", conversation]);
    }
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
    let asked = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "magnesium-window", "version": env!("CARGO_PKG_VERSION")},
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "context",
            "arguments": {"action": "instructions", "host": "claude", "stage": "window"},
        }}),
    ]
    .map(|line| format!("{line}\n"))
    .concat();
    let mut command = command(program);
    command
        .current_dir(folder)
        .env(crate::claude::SURFACE_ENV, crate::claude::SURFACE)
        .args(TOOL_SERVER);
    let out = paths::run_with(command, &asked, Duration::from_secs(8)).ok()?;
    let answer = out
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|answer| answer["id"] == 2)?;
    let served = answer["result"]["content"][0]["text"].as_str()?;
    text(&serde_json::from_str::<Value>(served).ok()?["text"])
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
            "today": "2026-12-06",
            "sitting": {"checks": ["b", "a"], "queue": [
                {"item": "b", "title": "drill two", "last_day": "2026-12-03", "paper": [],
                    "block": {"n": 2, "title": "Certificates"}}]},
            "items": [
                {"item": "a", "on_list": true, "due": "2026-12-05"},
                {"item": "b", "on_list": true, "due": "2026-12-06"},
                {"item": "c", "on_list": true, "due": "2026-12-07"},
                {"item": "d", "on_list": true, "due": null},
                {"item": "e", "on_list": false, "due": "2026-12-01"}]});
        let said = |schedule: &Value| {
            let checks = checks_in(schedule);
            let next = checks.next_up.map(|next| (next.name, next.day));
            (checks.checks_due, checks.checks_alone, next)
        };
        let day = Some("2026-12-03".to_owned());
        let first = Some(("drill two".to_owned(), day));
        assert_eq!(said(&schedule), (2, Some(2), first));
        schedule["sitting"]["queue"][0]["paper"] = json!(["f25.q1", "f25.q2"]);
        let first = Some(("Certificates".to_owned(), None));
        assert_eq!(said(&schedule), (2, Some(2), first));
        assert_eq!(said(&json!({"record": "none"})), (0, Some(0), None));
    }
}
