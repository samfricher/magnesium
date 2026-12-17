use crate::workspace::Workspace;
use chrono::{Local, TimeZone};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::process::ExitCode;

pub(crate) fn local_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn number(value: &Value) -> String {
    value
        .as_f64()
        .map(|n| {
            if n.fract() == 0.0 {
                format!("{n:.0}")
            } else {
                n.to_string()
            }
        })
        .unwrap_or_default()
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

fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn placed(label: &str, items: &BTreeMap<String, String>) -> Option<String> {
    let wanted = plain(label);
    if wanted.is_empty() {
        return None;
    }
    let mut found = items
        .iter()
        .filter(|(id, title)| id.as_str() == label.trim() || plain(title) == wanted)
        .map(|(id, _)| id.clone());
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

pub(crate) fn earlier(workspace: &Workspace) -> Result<Vec<Value>, String> {
    let placing = crate::course_map::placing(workspace);
    earlier_with(workspace, placing.as_ref())
}

pub(crate) fn earlier_with(
    workspace: &Workspace,
    placing: Option<&crate::course_map::Placing>,
) -> Result<Vec<Value>, String> {
    Ok(crate::record::earlier_answers(workspace)?
        .into_iter()
        .map(|mut row| {
            let (item, by) = placing
                .map(|placing| {
                    placing.of(
                        row["attempt_id"].as_str().unwrap_or(""),
                        row["label"].as_str().unwrap_or(""),
                    )
                })
                .unwrap_or_default();
            row["from"] = json!("earlier");
            row["item"] = json!(item);
            row["placed_by"] = json!(by);
            row
        })
        .collect())
}

fn attempts_here() -> Result<Option<Vec<Value>>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let Some(workspace) = Workspace::discover(&cwd).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let mut rows = earlier(&workspace)?;
    rows.extend(
        crate::record::answer_rows(&workspace, crate::sittings::now_ms())?.unwrap_or_default(),
    );
    rows.extend(crate::record::struck_rows(&workspace)?);
    rows.sort_by(|a, b| {
        a["answered_at"]
            .as_str()
            .cmp(&b["answered_at"].as_str())
            .then((a["from"] == "record").cmp(&(b["from"] == "record")))
    });
    Ok(Some(rows))
}

pub(crate) fn print_attempts(as_json: bool) -> ExitCode {
    match attempts_here() {
        Ok(Some(attempts)) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "attempts": attempts }))
                        .unwrap_or_default()
                );
            } else {
                print!("{}", render(&attempts));
            }
            ExitCode::SUCCESS
        }
        Ok(None) => {
            eprintln!("magnesium: this folder is not a Magnesium study folder");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn each_attempt_reads_as_one_line_with_its_mark_help_and_confidence() {
        let text = super::render(&[
            json!({"answered_at":"2026-11-09 18:02","question":"Solve 2x² − 5x − 3 = 0","paper":null,"paper_question":null,"mark":"wrong","marks":null,"out_of":null,"help":"none","confidence":null,"cold":false,"seconds":null,"label":"sign of b in the quadratic formula"}),
            json!({"answered_at":"2026-11-10 09:15","question":"Find the mean of X","paper":"MockA","paper_question":"3b","mark":"partly","marks":2.0,"out_of":4.0,"help":"none","confidence":"sure","cold":true,"seconds":540,"label":"expected value"}),
        ]);
        assert_eq!(
            text,
            "2026-11-09 18:02  Solve 2x² − 5x − 3 = 0\n    wrong, help none, confidence none, not cold. Tests: sign of b in the quadratic formula\n\
             2026-11-10 09:15  MockA Q3b: Find the mean of X\n    partly 2/4, help none, confidence sure, cold, 540 s. Tests: expected value\n"
        );
        assert_eq!(super::render(&[]), "No answers recorded yet.\n");
    }
}
