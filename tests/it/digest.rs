use std::fs;

use chrono::{Local, TimeDelta};
use serde_json::{Value, json};

use crate::support::{TestEnvironment, lessons, v2};

#[test]
fn the_digest_tells_of_each_target_what_is_planned_today_and_what_is_due() {
    let e = TestEnvironment::study();
    let study_day = Local::now() - TimeDelta::hours(4);
    let [before, today, after] =
        [-1, 0, 1].map(|days| (study_day + TimeDelta::days(days)).format("%A").to_string());
    let sessions = [
        format!("If it is {today} at 18:00, then I do a paper at my desk."),
        format!("If it is {before} to {after} at 7:30, then I do the checks."),
        "If it's 20:15 to 21:00, then I read.".to_owned(),
        format!("If it is {before} or {after} at 09:00, then I rest."),
        "If I miss one, then I do it the next morning.".to_owned(),
        "Some time next week.".to_owned(),
        format!("If it is {today} at noon, then I eat."),
        "If it is Thurs at 18:00, then I do a paper.".to_owned(),
        "None planned.".to_owned(),
        format!("- **If it is {today} at 21:30**, then I sleep."),
    ];
    v2::tool(
        &e,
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
    lessons::turn(
        &e,
        json!({"message": "talk", "target": "final", "problem": "a slide is a scan"}),
    );
    lessons::answered_before(&e, "task.a1", 2, "wrong", "missed");
    fs::write(e.workspace.join("AGENTS.md"), "setup text").unwrap();
    fs::write(e.workspace.join(".hidden"), "").unwrap();

    let digest = e.json(&["digest"]);

    assert_eq!(digest["problems"]["count"], 1);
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
        ("blocks", json!([{"title": "Section A", "done": false}])),
        (
            "planned_sessions_today",
            json!(["07:30", "18:00", "20:15", "21:30"]),
        ),
        ("checks_due", json!(1)),
        ("first_check", first),
    ] {
        assert_eq!(plan[field], value, "{field}: {plan}");
    }
    assert!(plan["days_left"].as_i64().unwrap() > 300_000, "{plan}");
    let home = e.json(&["_internal", "home"]);
    for (field, value) in home["plans"][0].as_object().unwrap() {
        assert_eq!(plan[field], *value, "{field}");
    }
    assert_eq!(home["record"]["schedule"], e.json(&["schedule", "--json"]));
    assert_eq!(plan["unreadable"].as_array().unwrap().len(), 2, "{plan}");
    for (row, session) in [(0, 5), (1, 6)] {
        assert_eq!(plan["unreadable"][row]["session"], sessions[session]);
    }
    let session = &digest["record"]["sessions"][0];
    assert_eq!(plan["session"], *session);
    assert_eq!(
        [&session["goal"], &session["target"], &session["days_ago"]],
        [&json!("Final exam"), &json!("final"), &json!(0)]
    );
}

#[test]
fn the_digest_of_an_empty_folder_is_empty_and_of_any_other_folder_says_so() {
    let e = TestEnvironment::new();
    assert_eq!(
        e.json(&["digest"]),
        json!({"active": false, "reason": "workspace_not_initialized"})
    );
    assert_eq!(e.json(&["_internal", "home"]), json!({"active": false}));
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

#[test]
fn after_a_reply_the_window_is_told_what_each_command_says_and_an_unreadable_map_hides_no_mark() {
    let e = TestEnvironment::study();
    let block = json!({"title": "Section A", "tasks": ["task.a1"], "minutes": 40});
    v2::tool(
        &e,
        "plan",
        "course_map",
        json!({"action": "write", "target": "final",
            "facts": {"label": "Final exam", "at": "2999-01-02 09:00"},
            "items": [{"kind": "task", "title": "sign of b", "ref": "a1"}],
            "blocks": [block]}),
    );
    lessons::prompt(&e, "p0", "/magnesium:papers final");
    let task = json!({"ref": "a1", "items": ["task.a1"], "posed": "as_source"});
    let setting = json!({"explained": [], "task": task});
    lessons::turn(
        &e,
        json!({"message": "talk", "target": "final", "reply": setting}),
    );
    lessons::stop(&e, "p0", "What is the sign of b?");
    lessons::answered_before(&e, "task.a1", 2, "wrong", "missed");
    let after = || e.json(&["_internal", "reply", "--lesson", lessons::THREAD]);
    let attempts = || e.json(&["attempts", "--json"])["attempts"].take();
    let lesson = e.json(&["lesson", "--json", "--conversation", lessons::THREAD]);
    let told = after();
    assert_eq!(told["plans"], e.json(&["_internal", "home"])["plans"]);
    assert_eq!(told["plans"][0]["title"], "Final exam");
    assert_eq!(told["lesson"], lesson["lesson"]);
    assert_eq!(
        told["lesson"]["open_task"]["text"],
        "What is the sign of b?"
    );
    assert_eq!(told["attempts"], attempts());
    assert_eq!(told["attempts"][0]["label"], "sign of b");
    fs::write(e.control("map.sqlite"), "torn").unwrap();
    let told = after();
    assert_eq!(told["plans"], Value::Null);
    assert_eq!(told["attempts"], attempts());
    assert_eq!(told["attempts"][0]["mark"], "wrong");
}
