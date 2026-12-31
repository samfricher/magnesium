use std::fs;

use serde_json::{Value, json};

use crate::support::{TestEnvironment, lessons, v2};

#[test]
fn a_folder_that_is_no_study_folder_says_so_and_is_left_alone() {
    let e = TestEnvironment::new();
    assert_eq!(e.json(&["_internal", "home"]), json!({"active": false}));
    assert!(!e.control("").exists());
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
    let attempts = || e.json(&["attempts"])["attempts"].take();
    let lesson = e.json(&["lesson", "--conversation", lessons::THREAD]);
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
