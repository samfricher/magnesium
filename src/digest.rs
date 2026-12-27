use std::fs;
use std::path::Path;
use std::process::ExitCode;

use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::course_map::{Map, Scoped, Target};
use crate::workspace::Workspace;

mod sessions;

const MAX_LISTED_FILES: usize = 60;
const MAX_SCANNED_ENTRIES: usize = 2000;
const MAX_RECENT_SESSIONS: usize = 3;
const SKIPPED_NAMES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];

pub(crate) fn print_digest() -> ExitCode {
    crate::cli::show(digest_here(), true, |_| String::new())
}

fn digest_here() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({"active": false, "reason": "workspace_not_initialized"}));
    };
    let now_ms = crate::study_day::now_ms();
    let today = crate::study_day::local_day(now_ms);
    let map = crate::course_map::current(&workspace)?;
    let sessions = recent_sessions(&workspace, map.as_ref(), now_ms)?;
    let mut plans = Vec::new();
    for target in map.iter().flat_map(|map| &map.targets) {
        let due = checks(&workspace, map.as_ref(), Some(&target.slug), now_ms)?;
        let path = format!("Study/{}/plan.md", target.slug);
        let planned = sessions::read(&target.sessions, today);
        let mut plan = plan_of(target, today);
        plan["path"] = json!(path);
        plan["when"] = json!(crate::course_map::when(target));
        plan["planned_sessions_today"] = json!(planned.today);
        plan["session"] = json!(
            sessions
                .iter()
                .find(|session| session["target"] == target.slug.as_str())
        );
        plan["unreadable"] = planned
            .unreadable
            .iter()
            .map(|(session, reason)| json!({"session": session, "reason": reason}))
            .collect();
        plan["checks_due"] = due["due"].clone();
        plan["first_check"] = due["first"].clone();
        plans.push(plan);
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

fn plan_of(target: &Target, today: NaiveDate) -> Value {
    let days_left = crate::course_map::days_left(target.at.as_deref(), today);
    json!({
        "target": target.slug,
        "title": target.label,
        "date": days_left.and(target.at.as_deref()).and_then(|at| at.get(..10)),
        "days_left": days_left,
        "length_minutes": target.length_minutes,
        "blocks": target.blocks.iter().map(|block| json!({
            "title": block.label(),
            "done": block.done.is_some(),
        })).collect::<Vec<_>>(),
    })
}

pub(crate) fn print_for_window() -> ExitCode {
    crate::cli::show(for_window(), true, |_| String::new())
}

fn for_window() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({"active": false}));
    };
    let now_ms = crate::study_day::now_ms();
    Ok(json!({
        "active": true,
        "plans": plans(&workspace, now_ms)?,
        "record": crate::record::for_window(&workspace, now_ms)?,
    }))
}

fn plans(workspace: &Workspace, now_ms: i64) -> Result<Vec<Value>, String> {
    let today = crate::study_day::local_day(now_ms);
    let map = crate::course_map::current(workspace)?;
    let targets = map.iter().flat_map(|map| &map.targets);
    Ok(targets.map(|target| plan_of(target, today)).collect())
}

pub(crate) fn after_a_reply(workspace: &Workspace, lesson: &str) -> Result<Value, String> {
    let now_ms = crate::study_day::now_ms();
    let thread = crate::lesson::thread_of(lesson)?;
    let mut found = crate::record::after_a_reply(workspace, &thread, now_ms)?;
    found["plans"] = json!(plans(workspace, now_ms).ok());
    Ok(found)
}

fn checks(
    workspace: &Workspace,
    map: Option<&Map>,
    target: Option<&str>,
    now_ms: i64,
) -> Result<Value, String> {
    let schedule = crate::record::schedule_value(workspace, target, now_ms)?;
    let scope = map
        .and_then(|map| Some((map, map.target(target?)?)))
        .map(|(map, target)| Scoped::new(map, target));
    let due: Vec<&Value> = schedule
        .iter()
        .filter_map(|schedule| schedule["ranked"].as_array())
        .flatten()
        .filter(|row| row["due_now"] == true)
        .filter(|row| {
            scope.as_ref().is_none_or(|scope| {
                let has = |ids: &[&str]| ids.iter().any(|id| row["item"] == *id);
                scope.items.is_empty() || has(&scope.items)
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

fn recent_sessions(
    workspace: &Workspace,
    map: Option<&Map>,
    now_ms: i64,
) -> Result<Vec<Value>, String> {
    let today = crate::study_day::local_day(now_ms);
    let conversations = crate::record::conversations(workspace)?;
    let sessions = conversations.into_iter().map(|found| {
        let target = map
            .zip(found.target.as_deref())
            .and_then(|(map, slug)| map.target(slug));
        let goal = target.map(|target| target.label.as_str());
        let last = crate::study_day::local_day(found.last_ms);
        json!({
            "goal": goal.or(found.target.as_deref()).unwrap_or("Lesson"),
            "target": found.target,
            "days_ago": (today - last).num_days(),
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
