use std::process::ExitCode;

use chrono::{Local, NaiveDate};
use serde_json::{Value, json};

use crate::sittings::{SittingNow, Sittings, local_day, now_ms};
use crate::workspace::Workspace;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FirstTried {
    pub(crate) forms: Vec<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) left: usize,
    pub(crate) up_next: Option<String>,
}

pub(crate) fn forms_and_problems(forms: usize, problems: usize) -> String {
    let count = forms + problems;
    let one = count == 1;
    let word = match (forms, problems) {
        (0, _) if one => "problem",
        (0, _) => "problems",
        (_, 0) if one => "form",
        (_, 0) => "forms",
        _ => "forms and problems",
    };
    format!("{count} {word}")
}

impl FirstTried {
    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let tried = match (self.forms.len(), self.problems.len()) {
            (0, 0) if self.left == 0 => return lines,
            (0, 0) => "Nothing tried for the first time today.".to_owned(),
            (forms, problems) => {
                format!(
                    "First tried today: {}.",
                    forms_and_problems(forms, problems)
                )
            }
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
            "first_tried": {
                "forms": self.first_tried.forms,
                "problems": self.first_tried.problems,
                "left": self.first_tried.left,
                "up_next": self.first_tried.up_next,
            },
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

pub(crate) fn closing(workspace: &Workspace, now: i64) -> Option<Closing> {
    crate::record::closing(workspace, now)
}

pub(crate) fn end_sitting(
    workspace: &Workspace,
    by: Option<&str>,
    now: i64,
) -> Result<(Option<String>, Option<Closing>), String> {
    let mut sittings = Sittings::open(workspace)?;
    let ended = sittings.end(by, now)?;
    Ok((ended, closing(workspace, now)))
}

pub(crate) fn stop_hook_lines(workspace: &Workspace, by: &str) -> Option<String> {
    if crate::mcp::catalog::window_surface() {
        return None;
    }
    stop_hook_lines_with(workspace, by, |now| {
        closing(workspace, now).map(|c| c.lines())
    })
}

fn stop_hook_lines_with(
    workspace: &Workspace,
    by: &str,
    lines_at: impl FnOnce(i64) -> Option<Vec<String>>,
) -> Option<String> {
    let mut sittings = Sittings::open_existing(workspace).ok()??;
    let now_state = sittings.now_state().ok()??;
    let ended = now_state.ended_ms?;
    let other = now_state
        .ended_by
        .as_deref()
        .is_some_and(|ender| ender != by);
    if other || now_state.shown_ms.is_some_and(|shown| shown >= ended) {
        return None;
    }
    let now = now_ms();
    let lines = lines_at(now)?;
    if !sittings.claim_end_shown(&now_state.id, now).ok()? {
        return None;
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn sitting_json(state: Option<&SittingNow>) -> Value {
    match state {
        Some(state) => json!({
            "started_ms": state.started_ms,
            "ended_ms": state.ended_ms,
        }),
        None => Value::Null,
    }
}

fn closing_value(workspace: &Workspace, now: i64) -> Result<Value, String> {
    let today = local_day(now);
    if workspace.upgrade_needed()? {
        return Ok(json!({"active": true, "upgrade_needed": true, "today": today.to_string()}));
    }
    let sitting = crate::sittings::now_state_read_only(workspace)
        .ok()
        .flatten();
    Ok(json!({
        "active": true,
        "today": today.to_string(),
        "sitting": sitting_json(sitting.as_ref()),
        "closing": closing(workspace, now).map(|closing| closing.to_json()),
    }))
}

pub(crate) fn print_closing(as_json: bool) -> ExitCode {
    let result = (|| {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        match Workspace::discover(&cwd).map_err(|e| e.to_string())? {
            Some(workspace) => closing_value(&workspace, Local::now().timestamp_millis()),
            None => Ok(json!({"active": false, "reason": "workspace_not_initialized"})),
        }
    })();
    match result {
        Ok(value) if as_json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Ok(value) if value["upgrade_needed"] == true => {
            println!(
                "An earlier version of Magnesium set this folder up. Run `magnesium init --upgrade-instructions` to upgrade it, then ask again."
            );
            ExitCode::SUCCESS
        }
        Ok(value) if value["active"] == true => {
            for line in value["closing"]["lines"].as_array().into_iter().flatten() {
                println!("{}", line.as_str().unwrap_or_default());
            }
            ExitCode::SUCCESS
        }
        Ok(_) => {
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
mod tests;
