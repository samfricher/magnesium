use std::process::ExitCode;

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{Value, json};

use crate::cli::show;
use crate::workspace::{NOT_A_STUDY_FOLDER, Workspace};

const LINE_CHARS: usize = 64;
const NAMES_IN_LINE: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Closing {
    pub(crate) today: NaiveDate,
    pub(crate) earned: Vec<String>,
    pub(crate) proved: Vec<String>,
    pub(crate) next: Vec<(NaiveDate, Vec<String>)>,
    pub(crate) first_tried: FirstTried,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct FirstTried {
    pub(crate) problems: Vec<String>,
    pub(crate) left: usize,
    pub(crate) up_next: Option<String>,
}

impl FirstTried {
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let tried = match self.problems.len() {
            0 if self.left == 0 => return lines,
            0 => "Nothing tried for the first time today.".to_owned(),
            1 => "First tried today: 1 problem.".to_owned(),
            count => format!("First tried today: {count} problems."),
        };
        lines.push(match self.left {
            0 => format!("{tried} None is left untried."),
            left => format!("{tried} {left} not tried yet."),
        });
        if let Some(next) = &self.up_next {
            lines.push(fit("Next: ", std::slice::from_ref(next), "."));
        }
        lines
    }
}

impl Closing {
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let done = "Settled today: ";
        let first = match (self.earned.is_empty(), self.proved.is_empty()) {
            (true, true) => None,
            (false, true) => Some(fit("Earned today: a pass on ", &self.earned, ".")),
            (true, false) => Some(fit(done, &self.proved, ".")),
            (false, false) => Some(fit(
                done,
                &self.proved,
                &format!(", and a pass on {} more.", self.earned.len()),
            )),
        };
        lines.extend(first);
        lines.extend(self.first_tried.lines());
        if let Some((day, skills)) = self.next.first() {
            lines.push(fit(
                &format!("Can count from {}: ", self.day_words(*day)),
                skills,
                ".",
            ));
        }
        lines
    }

    fn day_words(&self, day: NaiveDate) -> String {
        if self.today.succ_opt() == Some(day) {
            "tomorrow".to_owned()
        } else {
            day.format("%a %-d %b").to_string()
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "lines": self.lines(),
            "earned": self.earned,
            "proved": self.proved,
            "next": self
                .next
                .iter()
                .map(|(day, skills)| json!({"day": day.to_string(), "skills": skills}))
                .collect::<Vec<_>>(),
            "first_tried": self.first_tried,
        })
    }
}

fn names(shown: &[String], rest: usize) -> String {
    match (shown, rest) {
        ([], _) => String::new(),
        ([one], 0) => one.clone(),
        (shown, 0) => format!(
            "{} and {}",
            shown[..shown.len() - 1].join(", "),
            shown[shown.len() - 1]
        ),
        (shown, rest) => format!("{} and {rest} more", shown.join(", ")),
    }
}

fn fit(prefix: &str, skills: &[String], suffix: &str) -> String {
    let length = |text: &str| text.chars().count();
    let most = skills.len().min(NAMES_IN_LINE);
    for shown in (1..=most).rev() {
        let line = format!(
            "{prefix}{}{suffix}",
            names(&skills[..shown], skills.len() - shown)
        );
        if length(&line) <= LINE_CHARS {
            return line;
        }
    }
    let Some(first) = skills.first() else {
        return format!("{prefix}{suffix}");
    };
    let rest = match skills.len() - 1 {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let suffix = if rest.is_empty() && suffix == "." {
        ""
    } else {
        suffix
    };
    let room = LINE_CHARS.saturating_sub(length(prefix) + length(&rest) + length(suffix) + 1);
    format!("{prefix}{}…{rest}{suffix}", clip_at_word(first, room))
}

pub(crate) fn clip_at_word(name: &str, room: usize) -> String {
    let mut kept = String::new();
    for word in name.split_whitespace() {
        let next = if kept.is_empty() {
            word.to_owned()
        } else {
            format!("{kept} {word}")
        };
        if next.chars().count() > room {
            break;
        }
        kept = next;
    }
    if kept.is_empty() {
        kept = name.chars().take(room).collect();
    }
    kept.trim_end_matches([',', ';', ':']).to_owned()
}

pub(crate) fn end_sitting(workspace: &Workspace, by: &str, now_ms: i64) -> bool {
    crate::sittings::end(workspace, by, now_ms).is_ok()
        && crate::record::closing(workspace, now_ms).is_some()
}

pub(crate) fn stop_hook_lines(workspace: &Workspace, by: &str) -> Option<String> {
    if crate::mcp::catalog::window_surface() {
        return None;
    }
    let sitting = crate::sittings::latest(workspace).ok()??;
    let ended_ms = sitting.ended_ms?;
    if sitting.ended_by.is_some_and(|ender| ender != by)
        || sitting.shown_ms.is_some_and(|shown| shown >= ended_ms)
    {
        return None;
    }
    let now_ms = crate::study_day::now_ms();
    let lines = crate::record::closing(workspace, now_ms)?.lines();
    let first = crate::sittings::claim_end_shown(workspace, now_ms) == Ok(true);
    (first && !lines.is_empty()).then(|| lines.join("\n"))
}

fn closing_here() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({"active": false, "reason": "workspace_not_initialized"}));
    };
    let now_ms = crate::study_day::now_ms();
    let sitting = crate::sittings::latest(&workspace).ok().flatten();
    Ok(json!({
        "active": true,
        "today": crate::study_day::local_day(now_ms).to_string(),
        "sitting": sitting.map(|sitting| json!({
            "started_ms": sitting.started_ms,
            "ended_ms": sitting.ended_ms,
        })),
        "closing": crate::record::closing(&workspace, now_ms).map(|closing| closing.to_json()),
    }))
}

pub(crate) fn print_closing(as_json: bool) -> ExitCode {
    let found = closing_here().and_then(|value| {
        if as_json || value["active"] == true {
            Ok(value)
        } else {
            Err(NOT_A_STUDY_FOLDER.to_owned())
        }
    });
    show(found, as_json, |value| {
        value["closing"]["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|line| format!("{}\n", line.as_str().unwrap_or_default()))
            .collect()
    })
}

#[cfg(test)]
mod tests;
