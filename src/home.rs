use std::process::ExitCode;

use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::course_map::Target;
use crate::workspace::Workspace;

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

pub(crate) fn print_home() -> ExitCode {
    crate::cli::show(for_window())
}

fn for_window() -> Result<Value, String> {
    let Some(workspace) = Workspace::here()? else {
        return Ok(json!({"active": false}));
    };
    let now_ms = crate::study_day::now_ms();
    let plans = plans(&workspace, now_ms);
    Ok(json!({
        "active": true,
        "map_problem": plans.as_ref().err(),
        "plans": plans.as_deref().unwrap_or_default(),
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
