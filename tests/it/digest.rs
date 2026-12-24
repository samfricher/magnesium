use std::fs;

use chrono::{Datelike, Local, Weekday};
use serde_json::{Value, json};

use crate::support::{TestEnvironment, lessons, v2};

fn day(weekday: Weekday) -> &'static str {
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ][weekday.num_days_from_monday() as usize]
}

#[test]
fn the_digest_tells_of_each_target_what_is_planned_today_and_what_is_due() {
    let e = TestEnvironment::study();
    let today = Local::now().weekday();
    let (before, after) = (day(today.pred()), day(today.succ()));
    let today = day(today);
    let sessions = [
        format!("If it is {today} at 18:00, then I do a paper at my desk."),
        format!("If it is {before} to {after} at 7:30, then I do the checks."),
        "If it's 20:15 to 21:00, then I read.".to_owned(),
        format!("If it is {before} or {after} at 09:00, then I rest."),
        "If I miss one, then I do it the next morning.".to_owned(),
        "Some time next week.".to_owned(),
        format!("If it is {today} at noon, then I eat."),
    ];
    v2::tool(
        &e,
        "claude",
        "plan",
        "course_map",
        json!({
            "action": "write",
            "target": "final",
            "facts": {"label": "Final exam", "at": "2999-01-02 09:00", "sessions": sessions},
            "items": [{"kind": "task", "title": "sign of b", "ref": "a1"},
                      {"kind": "task", "title": "units of a rate", "ref": "a2"}],
            "blocks": [{"title": "Section A", "tasks": ["task.a1"], "minutes": 40, "opens_with": "test"}]
        }),
    );
    lessons::prompt(&e, "p0", "/magnesium:papers final");
    lessons::turn(&e, json!({"message": "talk", "target": "final"}));
    lessons::answered_before(&e, "task.a1", 2, "wrong", "missed");
    fs::write(e.workspace.join("AGENTS.md"), "setup text").unwrap();
    fs::write(e.workspace.join(".hidden"), "").unwrap();

    let digest = e.json(&["digest"]);

    assert_eq!(digest["window_features"], 9);
    assert_eq!(
        digest["files"],
        json!({"count": 3, "listed": ["Study/", "Study/final/", "lesson.md"], "truncated": false})
    );
    let first = json!({"item": "task.a1", "title": "sign of b", "more_due": 0});
    assert_eq!(
        digest["record"]["checks"],
        json!({"due": 1, "first": first})
    );
    let plan = &digest["plans"][0];
    for (field, value) in [
        ("target", json!("final")),
        ("title", json!("Final exam")),
        ("date", json!("2999-01-02")),
        ("blocks", json!(["Section A"])),
        ("planned_sessions_today", json!(["07:30", "18:00", "20:15"])),
        ("checks_due", json!(1)),
        ("first_check", first),
    ] {
        assert_eq!(plan[field], value, "{field}: {plan}");
    }
    assert!(plan["days_left"].as_i64().unwrap() > 300_000, "{plan}");
    let page = fs::read_to_string(e.workspace.join("Study/final/plan.md")).unwrap();
    let unreadable: Vec<&str> = plan["unreadable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let line = row["line"].as_u64().unwrap() as usize;
            page.lines().nth(line - 1).unwrap()
        })
        .collect();
    assert_eq!(
        unreadable,
        [&sessions[5], &sessions[6]].map(|line| format!("- {line}"))
    );
    let session = &digest["record"]["sessions"][0];
    assert_eq!(plan["session"], *session);
    assert_eq!(
        [&session["goal"], &session["target"], &session["days_ago"]],
        [&json!("Final exam"), &json!("final"), &json!(0)]
    );
}

#[test]
fn the_digest_of_an_empty_folder_is_empty_and_of_any_other_folder_says_so() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    assert_eq!(
        e.json(&["digest"]),
        json!({"active": false, "reason": "workspace_not_initialized", "window_features": 9})
    );
    assert!(!e.control("").exists());
    v2::init(&e);
    let digest = e.json(&["digest"]);
    assert_eq!(digest["plans"], json!([]));
    assert_eq!(
        digest["record"],
        json!({"sessions": [], "checks": {"due": 0, "first": null}})
    );
    assert_eq!(digest.get("problems"), None::<&Value>);
}
