use crate::workspace::Workspace;
use chrono::{Local, TimeZone};
use serde_json::{Value, json};
use std::process::ExitCode;

pub(crate) fn local_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn render(attempt: &Value) -> String {
    let text = |field: &str| attempt[field].as_str().unwrap_or_default();
    let number = |field: &str| attempt[field].as_f64().unwrap_or_default();
    let has = |field: &str| attempt[field] == true;
    let question = match (text("paper"), text("paper_question")) {
        ("", _) => text("question").to_owned(),
        (paper, "") => format!("{paper}: {}", text("question")),
        (paper, number) => format!("{paper} Q{number}: {}", text("question")),
    };
    let mut facts = Vec::new();
    if has("struck") {
        facts.push("struck out, not an answer".to_owned());
    }
    facts.push(match attempt["marks"].is_null() {
        true => text("mark").to_owned(),
        false => format!("{} {}/{}", text("mark"), number("marks"), number("out_of")),
    });
    facts.push(format!("help {}", text("help")));
    let confidence = attempt["confidence"].as_str().unwrap_or("none");
    facts.push(format!("confidence {confidence}"));
    facts.push(if has("cold") { "cold" } else { "not cold" }.to_owned());
    if let Some(seconds) = attempt["seconds"].as_i64() {
        facts.push(format!("{seconds} s"));
    }
    if let Some(outcome) = attempt["outcome"].as_str() {
        facts.push(
            match (attempt["pass"].as_u64(), text("next_day"), text("error")) {
                (Some(day), "", _) => format!("{outcome}, pass day {day}"),
                (Some(day), next, _) => format!("{outcome}, pass day {day}, next check {next}"),
                (None, _, "") => outcome.to_owned(),
                (None, _, error) => format!("{outcome}, a {error}"),
            },
        );
    }
    if let Some(kind) = attempt["kind"].as_str() {
        let stuck = if has("no_start") {
            ", no starting move"
        } else {
            ""
        };
        facts.push(format!("kind {kind}{stuck}"));
    }
    format!(
        "{}  {}\n    {}. Tests: {}\n",
        text("answered_at"),
        question.split_whitespace().collect::<Vec<_>>().join(" "),
        facts.join(", "),
        text("label")
    )
}

fn attempts_here() -> Result<Value, String> {
    let workspace = Workspace::needed_here()?;
    let mut rows =
        crate::record::answer_rows(&workspace, crate::study_day::now_ms())?.unwrap_or_default();
    rows.extend(crate::record::struck_rows(&workspace)?);
    rows.sort_by(|a, b| a["answered_at"].as_str().cmp(&b["answered_at"].as_str()));
    Ok(json!({"attempts": rows}))
}

pub(crate) fn print_attempts(as_json: bool) -> ExitCode {
    crate::cli::show(attempts_here(), as_json, |value| {
        match value["attempts"].as_array().map(Vec::as_slice) {
            None | Some([]) => "No answers recorded yet.\n".to_owned(),
            Some(attempts) => attempts.iter().map(render).collect(),
        }
    })
}
