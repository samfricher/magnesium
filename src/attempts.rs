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

fn number(value: &Value) -> String {
    value.as_f64().map(|n| n.to_string()).unwrap_or_default()
}

fn render(attempts: &[Value]) -> String {
    if attempts.is_empty() {
        return "No answers recorded yet.\n".into();
    }
    let mut text = String::new();
    for a in attempts {
        let mark = match a["marks"].is_null() {
            true => a["mark"].as_str().unwrap_or("").to_owned(),
            false => format!(
                "{} {}/{}",
                a["mark"].as_str().unwrap_or(""),
                number(&a["marks"]),
                number(&a["out_of"])
            ),
        };
        let question = match (a["paper"].as_str(), a["paper_question"].as_str()) {
            (Some(paper), Some(number)) if !number.is_empty() => format!(
                "{paper} Q{number}: {}",
                a["question"].as_str().unwrap_or("")
            ),
            (Some(paper), _) => format!("{paper}: {}", a["question"].as_str().unwrap_or("")),
            (None, _) => a["question"].as_str().unwrap_or("").to_owned(),
        };
        let mut facts = vec![
            mark,
            format!("help {}", a["help"].as_str().unwrap_or("")),
            format!("confidence {}", a["confidence"].as_str().unwrap_or("none")),
            if a["cold"] == true {
                "cold"
            } else {
                "not cold"
            }
            .to_owned(),
        ];
        if a["struck"] == true {
            facts.insert(0, "struck out, not an answer".to_owned());
        }
        if let Some(seconds) = a["seconds"].as_i64() {
            facts.push(format!("{seconds} s"));
        }
        if let Some(outcome) = a["outcome"].as_str() {
            facts.push(match (a["pass"].as_u64(), a["error"].as_str()) {
                (Some(day), _) => match a["next_day"].as_str() {
                    Some(next) => format!("{outcome}, pass day {day}, next check {next}"),
                    None => format!("{outcome}, pass day {day}"),
                },
                (None, Some(error)) => format!("{outcome}, a {error}"),
                (None, None) => outcome.to_owned(),
            });
        }
        if let Some(kind) = a["kind"].as_str() {
            facts.push(match a["no_start"] == true {
                true => format!("kind {kind}, no starting move"),
                false => format!("kind {kind}"),
            });
        }
        text.push_str(&format!(
            "{}  {}\n    {}. Tests: {}\n",
            a["answered_at"].as_str().unwrap_or(""),
            question.split_whitespace().collect::<Vec<_>>().join(" "),
            facts.join(", "),
            a["label"].as_str().unwrap_or("")
        ));
    }
    text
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
        render(value["attempts"].as_array().map_or(&[], Vec::as_slice))
    })
}
