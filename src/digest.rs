use crate::workspace::Workspace;
use chrono::{Local, NaiveDate, TimeZone};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

mod sessions;

const MAX_LISTED_FILES: usize = 60;
const MAX_SCANNED_ENTRIES: usize = 2000;
const MAX_TEXT_CHARS: usize = 300;
const MAX_RECENT_SESSIONS: usize = 3;
const MAX_PLAN_BYTES: u64 = 256 * 1024;
const SKIPPED_NAMES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

pub(crate) const WINDOW_FEATURES: u64 = 6;

fn with_window_features(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.insert("window_features".into(), json!(WINDOW_FEATURES));
    }
    value
}

pub(crate) fn print_digest() -> ExitCode {
    let result = (|| {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        match Workspace::discover(&cwd).map_err(|e| e.to_string())? {
            Some(workspace) => digest(&workspace, Local::now().timestamp_millis()),
            None => Ok(json!({"active":false,"reason":"workspace_not_initialized"})),
        }
    })();
    match result {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&with_window_features(value)).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("magnesium: {e}");
            ExitCode::FAILURE
        }
    }
}

fn digest(workspace: &Workspace, now_ms: i64) -> Result<Value, String> {
    let mut value = read_digest(workspace, now_ms)?;
    if let Some(problems) = crate::problems::on_file(workspace)
        && let Some(object) = value.as_object_mut()
    {
        object.insert("problems".to_owned(), problems);
    }
    Ok(value)
}

fn read_digest(workspace: &Workspace, now_ms: i64) -> Result<Value, String> {
    let today = local_date(now_ms).ok_or("the clock is out of range")?;
    if workspace.upgrade_needed()? {
        return Ok(json!({
            "active": true,
            "upgrade_needed": true,
            "today": today.to_string(),
            "study_folder": workspace.root().to_string_lossy(),
        }));
    }
    let view = crate::course_map::record_view(workspace);
    let sessions = sessions(workspace, view.as_ref(), today)?;
    let mut plans = plans(workspace.root(), today, &sessions);
    for plan in &mut plans {
        let Some(target) = plan["target"].as_str().map(str::to_owned) else {
            continue;
        };
        let known = view
            .as_ref()
            .is_some_and(|view| view.targets.iter().any(|found| found.slug == target));
        if !known {
            continue;
        }
        let schedule = crate::record::schedule_value(workspace, Some(&target), now_ms)?;
        let checks = checks(schedule.as_ref(), view.as_ref(), Some(&target));
        plan["checks_due"] = checks["due"].clone();
        plan["first_check"] = checks["first"].clone();
    }
    let now = crate::record::schedule_value(workspace, None, now_ms)?;
    let recent = sessions
        .iter()
        .take(MAX_RECENT_SESSIONS)
        .map(|s| s.value.clone())
        .collect::<Vec<_>>();
    Ok(json!({
        "active": true,
        "today": today.to_string(),
        "study_folder": workspace.root().to_string_lossy(),
        "files": files(workspace.root()),
        "plans": plans,
        "record": {
            "sessions": recent,
            "checks": checks(now.as_ref(), view.as_ref(), None),
        },
    }))
}

fn checks(
    schedule: Option<&Value>,
    view: Option<&crate::course_map::RecordView>,
    target: Option<&str>,
) -> Value {
    let target = target.and_then(|slug| view?.targets.iter().find(|found| found.slug == slug));
    let due: Vec<&Value> = schedule
        .and_then(|value| value["ranked"].as_array())
        .into_iter()
        .flatten()
        .filter(|row| row["due_now"] == true)
        .filter(|row| {
            target.is_none_or(|target| {
                row["item"].as_str().is_some_and(|item| {
                    !target.cut.contains(item)
                        && (target.scope.is_empty() || target.scope.contains(item))
                })
            })
        })
        .collect();
    json!({
        "due": due.len(),
        "first": due.first().map(|row| json!({
            "item": row["item"],
            "title": row["title"],
            "more_due": due.len() - 1,
        })),
    })
}

fn local_date(ms: i64) -> Option<NaiveDate> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.date_naive())
}

fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

fn files(root: &Path) -> Value {
    let mut listed = Vec::new();
    let mut count = 0usize;
    let mut scanned = 0usize;
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, prefix, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut names = entries
            .filter_map(Result::ok)
            .take(MAX_SCANNED_ENTRIES.saturating_sub(scanned))
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let kind = entry.file_type().ok()?;
                Some((name, kind.is_dir()))
            })
            .collect::<Vec<_>>();
        scanned += names.len();
        names.sort();
        let mut children = Vec::new();
        for (name, is_dir) in names {
            if name.starts_with('.') || (depth == 0 && SKIPPED_NAMES.contains(&name.as_str())) {
                continue;
            }
            let path = format!("{prefix}{name}");
            count += 1;
            if listed.len() < MAX_LISTED_FILES {
                listed.push(if is_dir {
                    format!("{path}/")
                } else {
                    path.clone()
                });
            }
            if is_dir && depth == 0 {
                children.push((dir.join(&name), format!("{path}/"), depth + 1));
            }
        }
        stack.extend(children.into_iter().rev());
    }
    listed.sort();
    json!({
        "count": count,
        "listed": listed,
        "truncated": count > listed.len() || scanned >= MAX_SCANNED_ENTRIES,
    })
}

struct Session {
    target: Option<String>,
    value: Value,
}

fn sessions(
    workspace: &Workspace,
    view: Option<&crate::course_map::RecordView>,
    today: NaiveDate,
) -> Result<Vec<Session>, String> {
    Ok(crate::record::conversations(workspace)?
        .into_iter()
        .map(|found| {
            let title = found.target.as_deref().and_then(|slug| {
                view?
                    .targets
                    .iter()
                    .find(|target| target.slug == slug)
                    .map(|target| target.label.clone())
            });
            let last = local_date(found.last_ms);
            Session {
                value: json!({
                    "goal": clip(&title.or_else(|| found.target.clone()).unwrap_or_else(|| "Lesson".to_owned())),
                    "target": found.target,
                    "status": "active",
                    "last_active": last.map(|d| d.to_string()),
                    "days_ago": last.map(|d| (today - d).num_days()),
                    "has_pending_task": found.open_task,
                }),
                target: found.target,
            }
        })
        .collect())
}

fn plans(root: &Path, today: NaiveDate, sessions: &[Session]) -> Vec<Value> {
    let study = root.join("Study");
    let Ok(entries) = fs::read_dir(&study) else {
        return Vec::new();
    };
    let mut targets = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect::<Vec<_>>();
    targets.sort();
    targets
        .into_iter()
        .filter_map(|target| {
            let dir = study.join(&target);
            let plan = read_small(&dir.join("plan.md"))?;
            let gaps = read_small(&dir.join("gap-log.md"));
            Some(plan_digest(
                &target,
                &plan,
                gaps.as_deref().unwrap_or_default(),
                today,
                sessions,
            ))
        })
        .collect()
}

pub(crate) fn read_small(path: &Path) -> Option<String> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_PLAN_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

pub(crate) fn plan_test_date(root: &Path, plan: &str) -> Option<NaiveDate> {
    let text = read_small(&root.join("Study").join(plan).join("plan.md"))?;
    let facts = Table::parse(section(&text, "Facts"));
    facts
        .rows
        .iter()
        .find(|row| {
            facts
                .cell(row, "Item")
                .is_some_and(|c| c.eq_ignore_ascii_case("When"))
        })
        .and_then(|row| facts.cell(row, "Value"))
        .filter(|value| !is_placeholder(value))
        .and_then(first_date)
}

fn plan_digest(
    target: &str,
    plan: &str,
    gaps: &str,
    today: NaiveDate,
    sessions: &[Session],
) -> Value {
    let facts = Table::parse(section(plan, "Facts"));
    let fact = |name: &str| {
        facts
            .rows
            .iter()
            .find(|row| {
                facts
                    .cell(row, "Item")
                    .is_some_and(|c| c.eq_ignore_ascii_case(name))
            })
            .and_then(|row| facts.cell(row, "Value"))
            .filter(|value| !is_placeholder(value))
            .map(str::to_owned)
    };
    let title = fact("Target");
    let when = fact("When");
    let date = when.as_deref().and_then(first_date);
    let plan_blocks = Table::parse(section(plan, "Blocks"));
    let blocks = plan_blocks
        .rows
        .iter()
        .filter_map(|row| plan_blocks.cell(row, "Block"))
        .filter(|block| !is_placeholder(block))
        .collect::<Vec<_>>();
    let score_rows = Table::parse(section(gaps, "Scores"));
    let scores = score_rows
        .rows
        .iter()
        .filter_map(|row| {
            let paper = score_rows
                .cell(row, "Paper")
                .filter(|p| !is_placeholder(p))?;
            let score = score_rows
                .cell(row, "Score")
                .filter(|s| !is_placeholder(s))?;
            let date = score_rows.cell(row, "Date").filter(|d| !is_placeholder(d));
            Some(json!({"paper": paper, "date": date, "score": score}))
        })
        .collect::<Vec<_>>();
    let session = sessions
        .iter()
        .find(|s| s.target.as_deref() == Some(target))
        .map(|s| s.value.clone());
    let planned = sessions::read(&plan_file(target), plan, today);
    json!({
        "target": target,
        "path": plan_file(target),
        "title": title,
        "when": when,
        "date": date.map(|d| d.to_string()),
        "days_left": date.map(|d| (d - today).num_days()),
        "blocks": blocks,
        "scores": scores,
        "planned_sessions_today": planned.today,
        "session": session,
        "unreadable": planned
            .unreadable
            .iter()
            .map(Unreadable::to_json)
            .collect::<Vec<_>>(),
    })
}

pub(crate) fn gap_log_file(target: &str) -> String {
    format!("Study/{target}/gap-log.md")
}

fn plan_file(target: &str) -> String {
    format!("Study/{target}/plan.md")
}

struct Unreadable {
    file: String,
    section: Option<&'static str>,
    line: Option<usize>,
    reason: String,
}

impl Unreadable {
    fn at(file: &str, section: &'static str, line: usize, reason: String) -> Self {
        Self {
            file: file.to_owned(),
            section: Some(section),
            line: Some(line),
            reason,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "file": self.file,
            "section": self.section,
            "line": self.line,
            "reason": self.reason,
        })
    }
}

pub(crate) fn says_closed(status: &str) -> bool {
    let status = status.replace(['*', '_'], "").trim().to_lowercase();
    status == "closed" || status == "3 of 3"
}

pub(crate) struct Section<'a> {
    pub(crate) text: &'a str,
    pub(crate) first_line: usize,
}

pub(crate) fn section<'a>(text: &'a str, name: &str) -> Section<'a> {
    let mut start = None;
    let mut offset = 0;
    let mut first_line = 0;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some(start) = start {
                return Section {
                    text: &text[start..offset],
                    first_line,
                };
            }
            if heading.contains(name) {
                start = Some(offset + line.len());
                first_line = index + 2;
            }
        }
        offset += line.len();
    }
    Section {
        text: start.map_or("", |s| &text[s..]),
        first_line,
    }
}

pub(crate) struct Row {
    pub(crate) line: usize,
    pub(crate) cells: Vec<String>,
}

pub(crate) struct Table {
    pub(crate) header: Vec<String>,
    pub(crate) header_line: usize,
    pub(crate) rows: Vec<Row>,
    pub(crate) later_rows: Vec<usize>,
}

impl Table {
    pub(crate) fn parse(section: Section) -> Self {
        let mut lines = section
            .text
            .lines()
            .enumerate()
            .map(|(index, line)| (section.first_line + index, line.trim()))
            .skip_while(|(_, line)| !line.starts_with('|'));
        let mut rows = lines
            .by_ref()
            .take_while(|(_, line)| line.starts_with('|'))
            .map(|(line, text)| Row {
                line,
                cells: split_cells(text),
            })
            .filter(|row| !is_separator(&row.cells))
            .collect::<Vec<_>>()
            .into_iter();
        let later_rows = lines
            .filter(|(_, text)| text.starts_with('|') && !is_separator(&split_cells(text)))
            .map(|(line, _)| line)
            .collect();
        let header = rows.next();
        Self {
            header_line: header.as_ref().map_or(0, |row| row.line),
            header: header.map(|row| row.cells).unwrap_or_default(),
            rows: rows.collect(),
            later_rows,
        }
    }

    pub(crate) fn column(&self, name: &str) -> Option<usize> {
        self.header
            .iter()
            .position(|h| h.eq_ignore_ascii_case(name))
    }

    pub(crate) fn cell<'a>(&self, row: &'a Row, name: &str) -> Option<&'a str> {
        row.cells.get(self.column(name)?).map(String::as_str)
    }
}

pub(crate) fn split_cells(line: &str) -> Vec<String> {
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = match inner.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => inner,
    };
    let mut cells = vec![String::new()];
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            chars.next();
            cells.last_mut().expect("one cell").push('|');
        } else if ch == '|' {
            cells.push(String::new());
        } else {
            cells.last_mut().expect("one cell").push(ch);
        }
    }
    cells.iter().map(|cell| cell.trim().to_owned()).collect()
}

fn is_separator(cells: &[String]) -> bool {
    cells
        .iter()
        .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
}

pub(crate) fn is_placeholder(cell: &str) -> bool {
    cell.is_empty() || cell.starts_with('<')
}

pub(crate) fn first_date(text: &str) -> Option<NaiveDate> {
    text.char_indices()
        .filter_map(|(i, _)| text.get(i..i + 10))
        .find_map(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

pub(crate) fn names_target(goal: &str, target: &str, title: Option<&str>) -> bool {
    let goal = goal.to_lowercase();
    let spaced = target.replace(['-', '_'], " ").to_lowercase();
    goal.contains(&target.to_lowercase())
        || goal.contains(&spaced)
        || title.is_some_and(|t| !t.is_empty() && goal.contains(&t.to_lowercase()))
}

#[cfg(test)]
mod tests;
