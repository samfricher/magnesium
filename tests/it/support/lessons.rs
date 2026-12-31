use super::{TestEnvironment, clock::study_day_of, lesson::noon_of, run_hook, v2};
use chrono::{Days, Local};
use serde_json::{Value, json};

pub(crate) const THREAD: &str = "lesson";

pub(crate) fn map(e: &TestEnvironment) {
    let map = json!({"action": "write", "target": "m",
        "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
        "items": [{"kind": "task", "title": "sign of b", "ref": "d1"}]});
    v2::tool(e, "map", "course_map", map);
}

pub(crate) fn prompt(e: &TestEnvironment, id: &str, text: &str) -> String {
    let input = json!({"session_id": THREAD, "prompt": text, "prompt_id": id});
    let output = run_hook(e, "UserPromptSubmit", input);
    assert!(output.status.success(), "{output:?}");
    v2::context(&output)
}

pub(crate) fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, THREAD, "turn", request)
}

pub(crate) fn stop(e: &TestEnvironment, id: &str, said: &str) -> Value {
    let input = json!({"session_id": THREAD, "prompt_id": id, "last_assistant_message": said});
    let output = run_hook(e, "Stop", input);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or(json!({}))
}

pub(crate) fn answered_before(
    e: &TestEnvironment,
    item: &str,
    days_ago: u64,
    mark: &str,
    outcome: &str,
) {
    let day = study_day_of(Local::now().timestamp_millis()) - Days::new(days_ago);
    let at = noon_of(day);
    let day = day.to_string();
    let conn = v2::record(e);
    let id = format!("before-{item}-{days_ago}");
    conn.execute(
        "INSERT INTO turns(turn_id, thread, at_ms, day, message, record_json) VALUES(?1, 'earlier', ?2, ?3, 'answer', '{}')",
        rusqlite::params![id, at, day],
    )
    .unwrap();
    let turn_no = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO answers(answer_id, turn_no, kind, posed, help, at_ms, day) VALUES(?1, ?2, 'practice', 'as_source', 'none', ?3, ?4)",
        rusqlite::params![format!("{id}-a"), turn_no, at, day],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(?1, ?2, ?3, ?4, 'seeded')",
        rusqlite::params![conn.last_insert_rowid(), item, mark, outcome],
    )
    .unwrap();
}
