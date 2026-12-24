use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::paths;

pub const PROGRAM_ENV: &str = "MAGNESIUM_APP_RUNTIME";
pub const EMBEDDED_ENV: &str = "MAGNESIUM_APP_BUNDLED";
pub const SESSION_ON_ENV: &str = "MAGNESIUM_SESSION";
pub const SESSION_ON: &str = "on";

pub fn command(program: &Path) -> Command {
    let mut command = paths::light_command(program);
    command.env(SESSION_ON_ENV, SESSION_ON);
    command
}

pub fn embedded() -> Option<PathBuf> {
    let named = env::var_os(EMBEDDED_ENV).filter(|v| !v.is_empty());
    let path = match named {
        Some(named) => PathBuf::from(named),
        None => env::current_exe().ok()?.with_file_name("magnesium"),
    };
    path.is_file().then_some(path)
}

pub fn program() -> Option<PathBuf> {
    if let Some(named) = env::var_os(PROGRAM_ENV).filter(|v| !v.is_empty()) {
        let named = PathBuf::from(named);
        return named.is_file().then_some(named);
    }
    embedded().or_else(|| paths::find_program("magnesium"))
}

fn run(folder: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    let program = program().ok_or("the magnesium program is not installed")?;
    let mut command = command(&program);
    command.current_dir(folder).args(args);
    paths::run(command, limit)
}

pub fn digest(folder: &Path) -> Result<Value, String> {
    let out = run(folder, &["digest"], Duration::from_secs(10))?;
    serde_json::from_str(&out).map_err(|e| format!("its digest was not readable ({e})"))
}

pub fn attempts(folder: &Path) -> Option<Vec<Value>> {
    let out = run(folder, &["attempts", "--json"], Duration::from_secs(10)).ok()?;
    let value: Value = serde_json::from_str(&out).ok()?;
    value["attempts"].as_array().cloned()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub id: String,
    pub at: String,
    pub label: String,
    pub mark: String,
    pub help: String,
    pub cold: bool,
    pub paper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needed: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_setting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub record: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corrected: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
}

impl Mark {
    pub fn same_answer(&self, other: &Mark) -> bool {
        (
            &self.mark,
            &self.help,
            self.cold,
            &self.error,
            &self.source,
            self.corrected,
        ) == (
            &other.mark,
            &other.help,
            other.cold,
            &other.error,
            &other.source,
            other.corrected,
        )
    }
}

pub fn marks_from(printed: &str) -> Option<Vec<Mark>> {
    let value: Value = serde_json::from_str(printed).ok()?;
    let rows = value["attempts"].as_array()?;
    Some(
        rows.iter()
            .filter_map(|row| {
                let text = |key: &str| {
                    row[key]
                        .as_str()
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .map(str::to_owned)
                };
                Some(Mark {
                    id: text("attempt_id")?,
                    at: text("answered_at").unwrap_or_default(),
                    label: text("label").unwrap_or_default(),
                    mark: text("mark")?,
                    help: text("help").unwrap_or_else(|| "none".to_owned()),
                    cold: row["cold"].as_bool().unwrap_or(false),
                    paper: text("paper"),
                    pass: row["pass"].as_u64().and_then(|n| u8::try_from(n).ok()),
                    next_day: text("next_day"),
                    needed: row["needed"].as_u64().and_then(|n| u8::try_from(n).ok()),
                    settled: row["settled"] == true,
                    new_setting: row["new_setting"] == true,
                    error: text("error"),
                    source: text("source"),
                    receipt: text("receipt"),
                    record: row["from"] == "record",
                    corrected: row["corrected"] == true,
                    struck: row["struck"] == true,
                })
            })
            .collect(),
    )
}

pub fn marks(folder: &Path) -> Option<Vec<Mark>> {
    let out = run(folder, &["attempts", "--json"], Duration::from_secs(10)).ok()?;
    marks_from(&out)
}

pub fn strike(folder: &Path, answer: &str, struck: bool) -> Result<Option<String>, String> {
    let mut args = vec!["_internal", "strike-answer"];
    if !struck {
        args.push("--back");
    }
    args.push(answer);
    let printed = run(folder, &args, Duration::from_secs(15))?;
    let value: Value = serde_json::from_str(&printed).map_err(|e| e.to_string())?;
    Ok(value["conversation"].as_str().map(str::to_owned))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Unchecked {
    pub never_passed: u32,
    pub fit: u32,
    pub cannot: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NextUp {
    pub name: String,
    pub why: String,
    pub day: Option<String>,
    pub block: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordChecks {
    pub recorded: bool,
    pub begins: bool,
    pub due: u32,
    pub sitting: u32,
    pub next: Option<NextUp>,
    pub pace_minutes: Option<f64>,
    pub unchecked: Option<Unchecked>,
}

pub fn record_checks_from(printed: &str) -> Option<RecordChecks> {
    let value: Value = serde_json::from_str(printed).ok()?;
    if value.get("record").is_some() {
        return Some(RecordChecks::default());
    }
    let today = value["today"].as_str()?;
    let items = value["items"].as_array()?;
    let due = items
        .iter()
        .filter(|item| item["on_list"] == true)
        .filter(|item| item["due"].as_str().is_some_and(|day| day <= today))
        .count();
    let sitting = value["sitting"]["checks"].as_array().map_or(0, Vec::len);
    let filled = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|words| !words.is_empty())
            .map(str::to_owned)
    };
    let next = value["sitting"]["queue"]
        .as_array()
        .and_then(|queue| queue.first())
        .and_then(|entry| {
            let block = filled(&entry["block"]["title"]);
            let paper = entry["paper"]
                .as_array()
                .is_some_and(|questions| !questions.is_empty());
            let name = filled(&entry["title"]).or_else(|| filled(&entry["item"]))?;
            Some(NextUp {
                name: block.clone().filter(|_| paper).unwrap_or(name),
                why: filled(&entry["why"])?,
                day: filled(&entry["last_day"]).filter(|_| !paper),
                block,
            })
        });
    let count = |value: &Value| value.as_u64().and_then(|n| u32::try_from(n).ok());
    let unchecked = value["unchecked"].as_object().and_then(|found| {
        Some(Unchecked {
            never_passed: count(&found["never_passed"])?,
            fit: count(&found["fit"])?,
            cannot: found["cannot"]
                .as_array()?
                .iter()
                .filter_map(|row| row["title"].as_str().or(row["item"].as_str()))
                .map(str::to_owned)
                .collect(),
        })
    });
    Some(RecordChecks {
        recorded: true,
        begins: value["sitting"]["begins"] == true,
        due: u32::try_from(due).unwrap_or(u32::MAX),
        sitting: u32::try_from(sitting).unwrap_or(u32::MAX),
        next,
        pace_minutes: value["pace_minutes"].as_f64().filter(|m| *m > 0.0),
        unchecked,
    })
}

pub fn record_checks(folder: &Path) -> Option<RecordChecks> {
    let out = run(folder, &["schedule", "--json"], Duration::from_secs(10)).ok()?;
    record_checks_from(&out)
}

pub fn course_map(folder: &Path, target: Option<&str>) -> Option<Value> {
    let out = run(folder, &["map", "--json"], Duration::from_secs(10)).ok()?;
    let overview: Value = serde_json::from_str(&out).ok()?;
    let targets = overview["targets"].as_array().cloned().unwrap_or_default();
    if overview["map"] == "none" || targets.is_empty() {
        return Some(json!({"map": "none", "noticed_beside": overview["noticed_beside"]}));
    }
    let slug = target
        .filter(|wanted| {
            targets
                .iter()
                .any(|t| t["target"].as_str() == Some(*wanted))
        })
        .map(str::to_owned)
        .or_else(|| nearest_target(&targets))?;
    let out = run(
        folder,
        &["map", "--target", &slug, "--json"],
        Duration::from_secs(10),
    )
    .ok()?;
    let mut view: Value = serde_json::from_str(&out).ok()?;
    view["targets"] = Value::Array(targets);
    Some(view)
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct LineStruck {
    pub line: Option<i64>,
    pub turn: Option<i64>,
    pub item: Option<String>,
    pub struck: bool,
}

pub fn strike_line(folder: &Path, asked: &LineStruck) -> Result<(), String> {
    let mut args = vec!["_internal".to_owned(), "strike".to_owned()];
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
    asked_of(folder, &args).map(drop)
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct StandingChange {
    pub add: Option<String>,
    pub end: Option<String>,
    #[serde(rename = "move")]
    pub moved: Option<String>,
    #[serde(default)]
    pub every_course: bool,
}

pub fn standing(folder: &Path, change: &StandingChange) -> Result<Value, String> {
    let mut args = vec!["_internal".to_owned(), "standing".to_owned()];
    for (name, value) in [
        ("add", &change.add),
        ("end", &change.end),
        ("move", &change.moved),
    ] {
        if let Some(value) = value {
            args.push(format!("--{name}={value}"));
        }
    }
    if change.every_course {
        args.push("--every-course".to_owned());
    }
    asked_of(folder, &args).map(|value| value["standing"].clone())
}

pub fn message(folder: &Path, event: &str) -> Result<Value, String> {
    asked_of(
        folder,
        &[
            "_internal".to_owned(),
            "message".to_owned(),
            format!("--event={event}"),
        ],
    )
}

fn asked_of(folder: &Path, args: &[String]) -> Result<Value, String> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let out = run(folder, &args, Duration::from_secs(10))
        .map_err(|e| e.trim_start_matches("magnesium: ").to_owned())?;
    serde_json::from_str(&out).map_err(|e| format!("its answer was not readable ({e})"))
}

pub fn nearest_target(targets: &[Value]) -> Option<String> {
    let slug = |t: &Value| t["target"].as_str().map(str::to_owned);
    targets
        .iter()
        .filter(|t| t["days_left"].as_i64().is_some_and(|d| d >= 0))
        .min_by_key(|t| t["days_left"].as_i64())
        .or_else(|| targets.last())
        .and_then(slug)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Closing {
    pub lines: Vec<String>,
    pub ended_ms: Option<i64>,
}

pub fn closing(folder: &Path) -> Option<Closing> {
    let out = run(folder, &["closing", "--json"], Duration::from_secs(10)).ok()?;
    closing_from(&out)
}

pub fn closing_from(printed: &str) -> Option<Closing> {
    let value: Value = serde_json::from_str(printed).ok()?;
    if value["active"].as_bool() != Some(true) {
        return None;
    }
    let lines = value["closing"]["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    Some(Closing {
        lines,
        ended_ms: value["sitting"]["ended_ms"].as_i64(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub step: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OpenTask {
    pub kind: String,
    pub text: String,
    pub posed_at_ms: i64,
    #[serde(default)]
    pub whole_reply: bool,
    #[serde(default)]
    pub check: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Lesson {
    pub goal: String,
    #[serde(default)]
    pub steps: Vec<Step>,
    pub open_task: Option<OpenTask>,
    #[serde(default)]
    pub answers_only: bool,
    #[serde(default)]
    pub last_day: Option<String>,
    #[serde(default)]
    pub days_ago: Option<i64>,
}

pub fn lesson(folder: &Path, conversation: Option<&str>) -> Option<Option<Lesson>> {
    let mut args = vec!["lesson", "--json"];
    if let Some(conversation) = conversation {
        args.extend(["--conversation", conversation]);
    }
    let out = run(folder, &args, Duration::from_secs(10)).ok()?;
    lesson_from(&out)
}

pub fn lesson_from(printed: &str) -> Option<Option<Lesson>> {
    let value: Value = serde_json::from_str(printed).ok()?;
    let lesson = value.get("lesson")?;
    if lesson.is_null() {
        return Some(None);
    }
    serde_json::from_value(lesson.clone()).ok().map(Some)
}

pub fn init(folder: &Path) -> Result<(), String> {
    run(folder, &["init", "--json"], Duration::from_secs(30)).map(|_| ())
}

pub fn version_of(program: &Path) -> Option<String> {
    let mut command = paths::light_command(program);
    command.arg("--version");
    let out = paths::run(command, Duration::from_secs(10)).ok()?;
    let version = out.trim().strip_prefix("magnesium ")?;
    Some(version.to_owned())
}

pub fn version() -> Option<String> {
    version_of(&program()?)
}

fn release(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
}

pub fn tool_server_args(version: &str) -> [String; 8] {
    [
        "_internal",
        "mcp-server",
        "--plugin-version",
        release(version),
        "--adapter-protocol-version",
        "2",
        "--host-kind",
        "claude",
    ]
    .map(str::to_owned)
}

pub fn teaching(program: &Path, version: &str, folder: &Path) -> Option<String> {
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
        .args(tool_server_args(version));
    let out = paths::run_with(command, &asked, Duration::from_secs(8)).ok()?;
    let answer = out
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|answer| answer["id"] == 2)?;
    let served: Value =
        serde_json::from_str(answer["result"]["content"][0]["text"].as_str()?).ok()?;
    let text = served["text"].as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn searchable(folder: &Path, paths: &[String]) -> Option<Vec<Value>> {
    let mut args = vec!["searchable", "--json", "--"];
    args.extend(paths.iter().map(String::as_str));
    let out = run(folder, &args, Duration::from_secs(90)).ok()?;
    let value: Value = serde_json::from_str(&out).ok()?;
    let files = value["files"].as_array().cloned()?;
    (files.len() == paths.len()).then_some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed() -> String {
        json!({"attempts": [
            {"attempt_id": "a-1", "answered_at": "2026-11-12 09:41", "question": "What is b in x² − 5x + 6 = 0?",
             "paper": null, "paper_question": null, "mark": "wrong", "marks": null, "out_of": null, "help": "none",
             "confidence": null, "cold": true, "seconds": null, "label": "sign of b",
             "observation_id": "o-1", "response_event_id": "e-1", "session_id": "s-1", "kind": "reading coefficients", "no_start": false},
            {"attempt_id": "a-2", "answered_at": "2026-11-12 09:44", "question": "What is b in x² + 3x − 4 = 0?",
             "paper": null, "paper_question": null, "mark": "right", "marks": null, "out_of": null, "help": "hint",
             "confidence": "sure", "cold": false, "seconds": 41, "label": "sign of b",
             "observation_id": "o-2", "response_event_id": "e-2", "session_id": "s-1", "kind": null, "no_start": false},
            {"attempt_id": "a-3", "answered_at": "2026-11-12 10:02", "question": "Find Km",
             "paper": "Diagnostic", "paper_question": "3", "mark": "right", "marks": 4.0, "out_of": 4.0, "help": "none",
             "confidence": "unsure", "cold": true, "seconds": 300, "label": "reading Km from a plot",
             "observation_id": "o-3", "response_event_id": "e-3", "session_id": null, "kind": "recall", "no_start": true},
            {"attempt_id": "a-4", "answered_at": "2026-11-12 10:05", "question": "Units of Vmax",
             "paper": null, "paper_question": null, "mark": "declined", "marks": null, "out_of": null, "help": "none",
             "confidence": null, "cold": false, "seconds": null, "label": "units of a rate",
             "observation_id": "o-4", "response_event_id": "e-4", "session_id": "s-1", "kind": null, "no_start": false}
        ]})
        .to_string()
    }

    #[test]
    fn marks_are_read_from_what_the_runtime_prints() {
        let marks = marks_from(&printed()).expect("the rows");
        assert_eq!(marks.len(), 4);
        assert_eq!(
            marks[0],
            Mark {
                id: "a-1".into(),
                at: "2026-11-12 09:41".into(),
                label: "sign of b".into(),
                mark: "wrong".into(),
                help: "none".into(),
                cold: true,
                paper: None,
                pass: None,
                next_day: None,
                needed: None,
                settled: false,
                new_setting: false,
                error: None,
                source: None,
                receipt: None,
                record: false,
                corrected: false,
                struck: false,
            }
        );
        assert_eq!(
            (
                marks[1].mark.as_str(),
                marks[1].help.as_str(),
                marks[1].cold
            ),
            ("right", "hint", false)
        );
        assert_eq!(marks[2].paper.as_deref(), Some("Diagnostic"));
        assert_eq!(marks[3].mark, "declined");
    }

    #[test]
    fn a_record_pass_carries_the_receipt_the_runtime_prints_with_it() {
        let printed = json!({"attempts": [
            {"attempt_id": "a-3:task.d1", "answered_at": "2026-12-06 10:00", "label": "drill one", "mark": "right",
             "help": "none", "cold": true, "from": "record", "pass": 1,
             "receipt": "Not right on Tue 10 Nov: sign of b. It held through the 4 days since you last answered it."},
            {"attempt_id": "a-4:task.d2", "answered_at": "2026-12-06 10:05", "label": "drill two", "mark": "right",
             "help": "none", "cold": true, "from": "record", "pass": 1, "receipt": "  "}
        ]})
        .to_string();
        let marks = marks_from(&printed).unwrap();
        assert!(
            marks[0]
                .receipt
                .as_deref()
                .is_some_and(|text| text.starts_with("Not right on Tue 10 Nov"))
        );
        assert_eq!(marks[1].receipt, None);
    }

    #[test]
    fn a_runtime_without_the_command_gives_none_and_not_an_error() {
        assert_eq!(marks_from("error: unknown command: attempts\n"), None);
        assert_eq!(marks_from(""), None);
        assert_eq!(marks_from("{\"error\": \"no such command\"}"), None);
        assert_eq!(marks_from("{\"attempts\": []}"), Some(Vec::new()));
    }

    #[test]
    fn a_record_row_brings_its_pass_day_and_next_day_with_it() {
        let printed = serde_json::json!({"attempts": [
            {"attempt_id": "a-1:task.d1", "answered_at": "2026-12-06 10:00", "label": "drill one", "mark": "right",
             "help": "none", "cold": true, "paper": null, "from": "record", "outcome": "pass", "pass": 2, "next_day": "2026-12-09"},
            {"attempt_id": "a-2:task.d2", "answered_at": "2026-12-06 10:05", "label": "drill two", "mark": "right",
             "help": "none", "cold": true, "paper": null, "from": "record", "outcome": "pass", "pass": null}
        ]})
        .to_string();
        let marks = marks_from(&printed).unwrap();
        assert_eq!(marks[0].pass, Some(2));
        assert_eq!(marks[0].next_day.as_deref(), Some("2026-12-09"));
        assert_eq!(marks[1].pass, None);
        assert_eq!(marks[1].next_day, None);
    }

    #[test]
    fn a_record_row_says_when_an_item_is_settled_and_whether_a_miss_was_a_slip() {
        let printed = serde_json::json!({"attempts": [
            {"attempt_id": "a-1:task.d1", "answered_at": "2026-12-06 10:00", "label": "drill one", "mark": "right",
             "help": "none", "cold": true, "from": "record", "outcome": "pass", "pass": 2, "next_day": "2026-12-09",
             "needed": 2, "settled": true, "new_setting": false, "error": null},
            {"attempt_id": "a-2:task.d2", "answered_at": "2026-12-06 10:05", "label": "drill two", "mark": "right",
             "help": "none", "cold": true, "from": "record", "outcome": "pass", "pass": 1, "next_day": "2026-12-07",
             "needed": 2, "settled": false, "new_setting": true},
            {"attempt_id": "a-3:task.d3", "answered_at": "2026-12-06 10:09", "label": "drill three", "mark": "wrong",
             "help": "none", "cold": false, "from": "record", "outcome": "missed", "error": "slip"},
            {"attempt_id": "a-4:task.d4", "answered_at": "2026-12-06 10:12", "label": "drill four", "mark": "right",
             "help": "none", "cold": false, "from": "record", "outcome": "practised", "source": "peeked"}
        ]})
        .to_string();
        let marks = marks_from(&printed).unwrap();
        assert_eq!(
            (marks[0].needed, marks[0].settled, marks[0].new_setting),
            (Some(2), true, false)
        );
        assert_eq!(
            (marks[1].needed, marks[1].settled, marks[1].new_setting),
            (Some(2), false, true)
        );
        assert_eq!(marks[2].error.as_deref(), Some("slip"));
        assert_eq!(marks[0].error, None);
        assert_eq!(marks[3].source.as_deref(), Some("peeked"));
        assert_eq!(marks[0].source, None);
    }

    #[test]
    fn the_records_schedule_gives_home_its_checks() {
        let printed = serde_json::json!({
            "today": "2026-12-06",
            "pace_minutes": 4.5,
            "minutes_a_check": 6.0,
            "sitting": {"begins": true, "checks": ["task.d2", "task.d1"], "queue": [
                {"item": "task.d2", "title": "drill two", "why": "again", "last_day": "2026-12-03", "paper": [],
                 "block": {"n": 2, "title": "Certificates"}},
                {"item": "task.d1", "title": "drill one", "why": "due", "paper": [], "block": null}]},
            "items": [
                {"item": "task.d1", "title": "drill one", "on_list": true, "due": "2026-12-05"},
                {"item": "task.d2", "title": "drill two", "on_list": true, "due": "2026-12-06"},
                {"item": "task.d3", "title": "drill three", "on_list": true, "due": "2026-12-07"},
                {"item": "task.d4", "title": "drill four", "on_list": false, "due": null}
            ]
        })
        .to_string();
        assert_eq!(
            record_checks_from(&printed),
            Some(RecordChecks {
                recorded: true,
                begins: true,
                due: 2,
                sitting: 2,
                next: Some(NextUp {
                    name: "drill two".to_owned(),
                    why: "again".to_owned(),
                    day: Some("2026-12-03".to_owned()),
                    block: Some("Certificates".to_owned()),
                }),
                pace_minutes: Some(4.5),
                unchecked: None
            })
        );
        let paper = json!({"today": "2026-12-06", "items": [], "sitting": {"checks": [], "queue": [
            {"item": "f25.q1", "title": "Question 1", "why": "new", "last_day": "2026-12-01", "paper": ["f25.q1", "f25.q2"], "block": {"n": 9, "title": "Mock final"}}]}})
        .to_string();
        let next = record_checks_from(&paper).unwrap().next.unwrap();
        assert_eq!((next.name.as_str(), next.day), ("Mock final", None));
        let short = json!({"today": "2026-12-06", "items": [], "sitting": {"checks": []},
            "unchecked": {"never_passed": 3, "fit": 1, "cannot": [{"item": "a", "title": "Sign of b"}, {"item": "b", "title": null}]}})
        .to_string();
        assert_eq!(
            record_checks_from(&short).unwrap().unchecked,
            Some(Unchecked {
                never_passed: 3,
                fit: 1,
                cannot: vec!["Sign of b".to_owned(), "b".to_owned()]
            })
        );
        assert_eq!(
            record_checks_from("{\"record\": \"none\"}"),
            Some(RecordChecks::default())
        );
        assert_eq!(record_checks_from("not json"), None);
    }

    #[test]
    fn a_row_the_window_cannot_stand_behind_is_left_out() {
        let printed = json!({"attempts": [
            {"answered_at": "2026-11-12 09:41", "mark": "right", "help": "none", "cold": true, "label": "no id"},
            {"attempt_id": "a-9", "answered_at": "2026-11-12 09:41", "help": "none", "cold": true, "label": "no mark"},
            {"attempt_id": "a-10", "mark": "right", "label": "  "},
        ]})
        .to_string();
        let marks = marks_from(&printed).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(
            (marks[0].id.as_str(), marks[0].help.as_str(), marks[0].cold),
            ("a-10", "none", false)
        );
        assert_eq!(marks[0].label, "");
    }
}
