use std::process::ExitCode;

use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::course_map::{Course, Target};
use crate::workspace::Workspace;

fn plan_of(target: &Target, course: &Course, today: NaiveDate) -> Value {
    let solved = |n: i64| {
        let blocks = course.target(Some(&target.slug)).map(|own| &own.solved);
        let mut blocks = blocks.into_iter().flatten();
        blocks
            .find(|block| block.n == n)
            .map_or(0, |block| block.tasks.len())
    };
    let days_left = crate::course_map::days_left(target.at.as_deref(), today);
    json!({
        "target": target.slug,
        "title": target.label,
        "date": days_left.and(target.at.as_deref()).and_then(|at| at.get(..10)),
        "days_left": days_left,
        "length_minutes": target.length_minutes,
        "blocks": target.blocks.iter().map(|block| json!({
            "title": block.title,
            "done": block.done.is_some(),
            "solutions_given": solved(block.n),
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
    let Some(map) = crate::course_map::current(workspace)? else {
        return Ok(Vec::new());
    };
    let marks = crate::record::plan_evidence(workspace)?.unwrap_or_default();
    let course = Course::of(map).after_answers(&marks);
    let targets = course.map.targets.iter();
    Ok(targets
        .map(|target| plan_of(target, &course, today))
        .collect())
}

pub(crate) fn after_a_reply(workspace: &Workspace, lesson: &str) -> Result<Value, String> {
    let now_ms = crate::study_day::now_ms();
    let thread = crate::lesson::thread_of(lesson)?;
    let mut found = crate::record::after_a_reply(workspace, &thread, now_ms)?;
    found["plans"] = json!(plans(workspace, now_ms).ok());
    Ok(found)
}
