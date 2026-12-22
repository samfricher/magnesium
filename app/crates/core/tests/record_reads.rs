#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use chrono::{Days, Local};
use serde_json::{Value, json};

use mg_core::{Store, plan, runtime, study};

fn stand_in(dir: &Path) {
    let program = dir.join("magnesium");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{dir}/calls'\ncase \"$1\" in\n  digest|progress|schedule|attempts|lesson) cat '{dir}'/\"$1\".json ;;\n  *) echo \"unknown command: $1\" >&2; exit 2 ;;\nesac\n",
        dir = dir.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe { std::env::set_var(runtime::PROGRAM_ENV, &program) };
}

fn says(dir: &Path, command: &str, value: &Value) {
    std::fs::write(dir.join(format!("{command}.json")), value.to_string()).unwrap();
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn older_progress(today: &str) -> Value {
    json!({
        "active": true,
        "today": today,
        "plans": [{"plan": "exam", "from": "record",
            "skills": [{"skill": "an older skill", "passes": 1, "proven": false, "due": true, "next_on": today,
                "passed_by": ["a-older"], "last_answer": "a-older", "quick_check": true}],
            "progress": {"passes": 1, "of": 3, "proven": 0, "skills": 1, "level": 4, "to_next": 1}}],
        "other": {"skills": [], "progress": {"proven": 0, "in_progress": 0}},
        "due": {"redos": 2, "checks": 4, "checks_alone": 3},
        "first_check": {"id": "older-check", "question": "A question the older store kept"},
        "posed_check": null,
        "days": [today],
        "today_counts": {"answered": 1, "started": 1, "passes": 1, "due_tomorrow": 0},
        "pass_receipts": {"a-older": {"text": "A receipt from the older store."}},
    })
}

#[test]
fn what_the_window_says_of_progress_is_read_from_the_record_and_never_from_the_older_store() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().canonicalize().unwrap();
    let folder = dir.join("Course");
    std::fs::create_dir_all(folder.join("Study/exam/papers")).unwrap();
    std::fs::write(folder.join("Study/exam/papers/Mock A.pdf"), b"%PDF-1.4").unwrap();
    std::fs::write(folder.join("Study/exam/papers/Mock B.pdf"), b"%PDF-1.4").unwrap();
    std::fs::write(
        folder.join("Study/exam/plan.md"),
        "# Exam: study plan\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Exam |\n",
    )
    .unwrap();
    let store = Store::at(dir.join("window"));
    let today = Local::now().date_naive();
    let day = |back: u64| today.checked_sub_days(Days::new(back)).unwrap().to_string();
    stand_in(&dir);

    says(
        &dir,
        "digest",
        &json!({
            "active": true, "window_features": 5, "study_folder": folder,
            "plans": [{"target": "exam", "title": "Exam", "date": null, "days_left": 9, "path": "Study/exam/plan.md",
                "redos_due": 2, "first_due": {"paper": "Mock A", "question": "3"}, "gap_log_from": "record"}],
            "record": {"sessions": []},
        }),
    );
    says(&dir, "progress", &older_progress(&today.to_string()));
    says(
        &dir,
        "schedule",
        &json!({
            "today": today.to_string(), "test_day": null, "pace_minutes": 6.4, "minutes_a_check": 8.5,
            "items": [
                {"item": "week5.3", "title": "Standard error of a mean", "on_list": true, "due": day(1), "last": {"day": day(3)}},
                {"item": "week5.4", "title": "When x-bar is normal", "on_list": true, "due": day(0), "last": {"day": day(2)}},
                {"item": "week6.1", "title": "A t interval", "on_list": true, "due": "2999-01-01", "last": {"day": day(1)}},
            ],
            "sitting": {"begins": true, "checks": ["week5.4", "week5.3"], "queue": [
                {"item": "week5.4", "title": "When x-bar is normal", "why": "again", "last_day": day(2), "paper": [], "block": null},
                {"item": "week5.3", "title": "Standard error of a mean", "why": "due", "last_day": day(3), "paper": [], "block": null}]},
            "unchecked": null,
        }),
    );
    says(
        &dir,
        "attempts",
        &json!({"attempts": [
            {"attempt_id": "a-older", "answered_at": format!("{} 10:00", day(30)), "label": "an older skill",
             "mark": "right", "help": "none", "cold": true, "from": "earlier"},
            {"attempt_id": "a-1:week5.3", "answered_at": format!("{} 19:00", day(3)), "label": "Standard error of a mean",
             "mark": "right", "help": "none", "cold": true, "from": "record", "pass": 1, "needed": 2, "next_day": day(1),
             "receipt": "Not right on Mon 1 Dec: divided by n. It held through the 2 days since you last answered it."},
            {"attempt_id": "a-2:week6.1", "answered_at": format!("{} 19:30", day(1)), "label": "A t interval",
             "mark": "partly", "help": "none", "cold": false, "from": "record", "paper": "Mock A", "paper_question": "2"},
        ]}),
    );
    says(
        &dir,
        "lesson",
        &json!({"lesson": {"thread": "t-1", "goal": "exam", "status": "active", "learning_on": true, "steps": [],
            "open_task": null, "answers_only": false, "last_day": day(1)}}),
    );

    let home = serde_json::to_value(study::home(&folder, &store)).unwrap();
    assert_eq!(home["state"], "ready", "{home:#}");
    assert_eq!(home["exam"]["title"], "Exam", "{home:#}");
    assert_eq!(
        (&home["checks_due"], &home["checks_alone"]),
        (&json!(2), &json!(2)),
        "the checks due are the record's ask-again list: {home:#}"
    );
    assert_eq!(
        home["next_up"],
        json!({"name": "When x-bar is normal", "why": "again", "day": day(2), "block": null}),
        "what is named first is the first in the record's line: {home:#}"
    );
    assert_eq!(
        home["pace_minutes"],
        json!(6.4),
        "the minutes are what his own checks have taken, not what the schedule allows a check: {home:#}"
    );
    for older in [
        "redos_due",
        "first_redo",
        "first_check",
        "first_check_id",
        "posed_check",
    ] {
        assert!(
            home.get(older).is_none_or(Value::is_null),
            "{older} was read from the older store: {home:#}"
        );
    }
    assert_eq!(
        home["opening"],
        json!({"checks": 2}),
        "the record says the next message begins a sitting, and what it starts with: {home:#}"
    );
    assert_eq!(
        home["last"]["goal"], "Exam",
        "the last lesson is the record's: {home:#}"
    );
    let sat: Vec<(&str, bool)> = home["papers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|paper| (paper["name"].as_str().unwrap(), paper["sat"] == true))
        .collect();
    assert_eq!(
        sat,
        [("Mock B", false), ("Mock A", true)],
        "a paper answered on the record is sat: {home:#}"
    );

    let marks = runtime::marks(&folder).expect("the answers list");
    let pass = marks.iter().find(|mark| mark.pass == Some(1)).unwrap();
    assert_eq!(
        pass.receipt.as_deref(),
        Some(
            "Not right on Mon 1 Dec: divided by n. It held through the 2 days since you last answered it."
        ),
        "{pass:#?}"
    );
    let earlier = marks.iter().find(|mark| mark.id == "a-older").unwrap();
    assert_eq!(
        (earlier.pass, earlier.receipt.as_deref()),
        (None, None),
        "an earlier answer is no pass on the record: {earlier:#?}"
    );

    let cards = serde_json::to_value(study::library(
        &[folder.to_string_lossy().into_owned()],
        &store,
    ))
    .unwrap();
    assert_eq!(cards[0]["due"], 2, "{cards:#}");
    assert!(cards[0].get("proofs").is_none(), "{cards:#}");
    plan::read(&folder);

    says(
        &dir,
        "schedule",
        &json!({
            "today": today.to_string(), "pace_minutes": null, "minutes_a_check": 10.7,
            "items": [{"item": "week5.3", "title": "Standard error of a mean", "on_list": true, "due": day(1), "last": {"day": day(3)}}],
            "sitting": {"begins": false, "checks": ["week5.3"]},
        }),
    );
    let home = serde_json::to_value(study::home(&folder, &store)).unwrap();
    assert_eq!(home["checks_due"], 1, "{home:#}");
    assert!(
        home["pace_minutes"].is_null(),
        "with no check timed yet, no minutes are said: {home:#}"
    );
    assert!(
        home["opening"].is_null(),
        "a sitting the record has under way opens with nothing: {home:#}"
    );

    says(&dir, "schedule", &json!({"record": "none"}));
    says(&dir, "attempts", &json!({"attempts": []}));
    says(&dir, "lesson", &json!({"lesson": null}));
    let home = serde_json::to_value(study::home(&folder, &store)).unwrap();
    assert_eq!(
        (&home["checks_due"], &home["checks_alone"]),
        (&json!(0), &json!(0)),
        "with no record nothing is due, whatever the older store holds: {home:#}"
    );
    assert!(home["next_up"].is_null(), "{home:#}");
    assert!(home["opening"].is_null(), "{home:#}");
    assert!(home["last"].is_null(), "{home:#}");

    let asked = calls(&dir);
    assert!(!asked.is_empty());
    assert!(
        asked.iter().all(|call| !call.starts_with("progress")),
        "the window asked for the older store's progress: {asked:#?}"
    );
}
