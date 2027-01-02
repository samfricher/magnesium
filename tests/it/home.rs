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

#[test]
fn an_old_or_damaged_map_never_closes_the_space_and_an_empty_one_is_replaced() {
    let old = "CREATE TABLE meta(revision INTEGER NOT NULL) STRICT;
               INSERT INTO meta VALUES (0);
               CREATE TABLE targets(slug, at);
               CREATE VIEW facts_now AS SELECT slug, at FROM targets;";
    let planned = "INSERT INTO targets VALUES ('final', NULL);";
    let nothing_new = json!({"action": "write", "target": "final", "blocks": [{"title": "A", "tasks": ["task.none"]}]});
    let plan = json!({"action": "write", "target": "final", "facts": {"label": "Final exam"}});
    for (sql, damaged) in [
        (String::new(), None),
        (old.to_owned(), None),
        (format!("{old}{planned}"), Some("no such table: map")),
        ("torn".to_owned(), Some("file is not a database")),
    ] {
        let e = TestEnvironment::study();
        lessons::answered_before(&e, "slope", 2, "wrong", "missed");
        let map = e.control("map.sqlite");
        if sql == "torn" {
            fs::write(&map, "torn, and longer than the header of a database is").unwrap();
        } else {
            let conn = rusqlite::Connection::open(&map).unwrap();
            conn.execute_batch(&sql).unwrap();
        }
        let before = fs::read(&map).unwrap();
        let home = e.json(&["_internal", "home"]);
        let items = &home["record"]["schedule"]["items"];
        assert_eq!(items[0]["item"], "slope", "{home}");
        assert_eq!(home["plans"], json!([]));
        let said = home["map_problem"].as_str();
        let refused = v2::tool_output(&e, "plan", "course_map", nothing_new.clone());
        assert!(!refused.status.success(), "{refused:?}");
        assert_eq!(fs::read(&map).unwrap(), before, "{sql}");
        let written = v2::tool_output(&e, "plan", "course_map", plan.clone());
        assert_eq!(written.status.success(), damaged.is_none(), "{written:?}");
        if let Some(why) = damaged {
            let said = said.unwrap_or_default();
            assert!(said.contains("map cannot be read") && said.contains(why));
            assert_eq!(fs::read(&map).unwrap(), before);
        } else {
            assert_eq!(said, None, "{home}");
            let plans = e.json(&["_internal", "home"])["plans"].take();
            assert_eq!(plans[0]["title"], "Final exam");
        }
    }
}
