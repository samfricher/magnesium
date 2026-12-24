use std::fs;
use std::path::Path;
use std::process::ExitCode;

use chrono::{Local, NaiveDate, TimeZone};
use serde_json::{Value, json};

use crate::course_map::Map;
use crate::workspace::Workspace;

mod sessions;

const MAX_LISTED_FILES: usize = 60;
const MAX_SCANNED_ENTRIES: usize = 2000;
const MAX_TEXT_CHARS: usize = 300;
const MAX_RECENT_SESSIONS: usize = 3;
const SKIPPED_NAMES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
const WINDOW_FEATURES: u64 = 9;

pub(crate) fn print_digest() -> ExitCode {
    let found = digest_here().map(|mut digest| {
        digest["window_features"] = json!(WINDOW_FEATURES);
        digest
    });
    crate::cli::show(found, true, |_| String::new())
}

fn digest_here() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({"active": false, "reason": "workspace_not_initialized"}));
    };
    let now_ms = crate::study_day::now_ms();
    let today = local_date(now_ms).ok_or("the clock is out of range")?;
    let map = crate::course_map::map_now(&workspace);
    let sessions = recent_sessions(&workspace, map.as_ref(), today)?;
    let mut plans = Vec::new();
    for target in map.iter().flat_map(|map| &map.targets) {
        let due = checks(&workspace, map.as_ref(), Some(&target.slug), now_ms)?;
        let path = format!("Study/{}/plan.md", target.slug);
        let planned = sessions::read(&target.sessions, today);
        let page = fs::read_to_string(workspace.root().join(&path)).unwrap_or_default();
        let line_of = |session: &str| {
            page.lines()
                .position(|line| line.strip_prefix("- ") == Some(session))
                .map(|index| index + 1)
        };
        let days_left = crate::course_map::days_left(target.at.as_deref(), today);
        let blocks = map.as_ref().and_then(|map| map.blocks.get(&target.slug));
        plans.push(json!({
            "target": target.slug,
            "path": path,
            "title": target.label,
            "when": crate::course_map::when(target),
            "date": days_left.and(target.at.as_deref()).and_then(|at| at.get(..10)),
            "days_left": days_left,
            "blocks": blocks.into_iter().flatten().map(|block| block.label()).collect::<Vec<_>>(),
            "planned_sessions_today": planned.today,
            "session": sessions.iter().find(|session| session["target"] == target.slug.as_str()),
            "unreadable": planned.unreadable.iter().map(|(session, reason)| json!({
                "file": path,
                "section": "Sessions",
                "line": line_of(session),
                "reason": reason,
            })).collect::<Vec<_>>(),
            "checks_due": due["due"],
            "first_check": due["first"],
        }));
    }
    let mut digest = json!({
        "active": true,
        "today": today.to_string(),
        "study_folder": workspace.root().to_string_lossy(),
        "files": files(workspace.root()),
        "plans": plans,
        "record": {
            "sessions": &sessions[..sessions.len().min(MAX_RECENT_SESSIONS)],
            "checks": checks(&workspace, None, None, now_ms)?,
        },
    });
    if let Some(problems) = crate::problems::on_file(&workspace) {
        digest["problems"] = problems;
    }
    Ok(digest)
}

fn checks(
    workspace: &Workspace,
    map: Option<&Map>,
    target: Option<&str>,
    now_ms: i64,
) -> Result<Value, String> {
    let schedule = crate::record::schedule_value(workspace, target, now_ms)?;
    let scope = map.zip(target).map(|(map, target)| map.in_scope(target));
    let due: Vec<&Value> = schedule
        .iter()
        .filter_map(|schedule| schedule["ranked"].as_array())
        .flatten()
        .filter(|row| row["due_now"] == true)
        .filter(|row| {
            scope.as_ref().is_none_or(|scope| {
                let has = |ids: &[String]| ids.iter().any(|id| row["item"] == id.as_str());
                !has(&scope.cut) && (scope.items.is_empty() || has(&scope.items))
            })
        })
        .collect();
    Ok(json!({
        "due": due.len(),
        "first": due.first().map(|row| json!({
            "item": row["item"],
            "title": row["title"],
            "more_due": due.len() - 1,
        })),
    }))
}

fn local_date(ms: i64) -> Option<NaiveDate> {
    let time = Local.timestamp_millis_opt(ms).single()?;
    Some(time.date_naive())
}

fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(MAX_TEXT_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

fn recent_sessions(
    workspace: &Workspace,
    map: Option<&Map>,
    today: NaiveDate,
) -> Result<Vec<Value>, String> {
    let conversations = crate::record::conversations(workspace)?;
    let sessions = conversations.into_iter().map(|found| {
        let target = map
            .zip(found.target.as_deref())
            .and_then(|(map, slug)| map.target(slug));
        let goal = target.map(|target| target.label.as_str());
        let last = local_date(found.last_ms);
        json!({
            "goal": clip(goal.or(found.target.as_deref()).unwrap_or("Lesson")),
            "target": found.target,
            "status": "active",
            "last_active": last.map(|day| day.to_string()),
            "days_ago": last.map(|day| (today - day).num_days()),
            "has_pending_task": found.open_task,
        })
    });
    Ok(sessions.collect())
}

fn files(root: &Path) -> Value {
    let mut listed = Vec::new();
    let mut scanned = 0;
    let mut entries_of = |folder: &Path| -> Vec<(String, bool)> {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries
            .take(MAX_SCANNED_ENTRIES - scanned)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                Some((name, entry.file_type().ok()?.is_dir()))
            })
            .collect();
        scanned += names.len();
        names.retain(|(name, _)| !name.starts_with('.'));
        names.sort();
        names
    };
    let shown = |path: String, is_dir: bool| if is_dir { path + "/" } else { path };
    let mut top = entries_of(root);
    top.retain(|(name, _)| !SKIPPED_NAMES.contains(&name.as_str()));
    let mut inside = Vec::new();
    for (name, is_dir) in top {
        if is_dir {
            for (child, is_dir) in entries_of(&root.join(&name)) {
                inside.push(shown(format!("{name}/{child}"), is_dir));
            }
        }
        listed.push(shown(name, is_dir));
    }
    listed.append(&mut inside);
    let count = listed.len();
    listed.truncate(MAX_LISTED_FILES);
    listed.sort();
    json!({
        "count": count,
        "listed": listed,
        "truncated": count > listed.len() || scanned >= MAX_SCANNED_ENTRIES,
    })
}
