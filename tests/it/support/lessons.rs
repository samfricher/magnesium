use super::{TestEnvironment, run_hook_off, v2};
use chrono::TimeZone;
use rusqlite::Connection;
use serde_json::{Value, json};

pub const THREAD: &str = "lesson";

pub fn map(e: &TestEnvironment, target: &str, label: &str, tasks: &[(&str, &str)]) -> Value {
    let items: Vec<Value> = tasks
        .iter()
        .map(|(reference, title)| json!({"kind": "task", "title": title, "ref": reference}))
        .collect();
    v2::tool(
        e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": target,
               "facts": {"label": label, "at": "2999-01-02 09:00"}, "items": items}),
    )
}

pub fn prompt(e: &TestEnvironment, id: &str, text: &str) -> String {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
    v2::context(&output)
}

pub fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "turn", request)
}

pub fn stop_in(e: &TestEnvironment, thread: &str, id: &str, said: &str) -> Value {
    let input = json!({"session_id": thread, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or(json!({}))
}

pub fn stop(e: &TestEnvironment, id: &str, said: &str) -> Value {
    stop_in(e, THREAD, id, said)
}

pub fn record(e: &TestEnvironment) -> Connection {
    Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap()
}

fn task(item: &str) -> Value {
    json!({"task": {"ref": item, "items": [item], "posed": "as_source"}})
}

pub fn study(e: &TestEnvironment, from: usize, answers: &[(&str, &str)]) -> Value {
    let mut last = Value::Null;
    let Some((first, _)) = answers.first() else {
        return last;
    };
    prompt(e, &format!("p{from}"), "/magnesium:learn the next one");
    turn(e, json!({"message": "talk", "reply": task(first)}));
    for (at, (item, mark)) in answers.iter().enumerate() {
        let id = format!("p{}", from + at);
        stop(e, &id, &format!("Here is {item}: solve it."));
        prompt(e, &format!("p{}", from + at + 1), "my answer, I'm sure");
        let mut request = json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": mark}],
            "help": "none", "confidence": "sure", "source": "closed"}]});
        if let Some((next, _)) = answers.get(at + 1) {
            request["reply"] = task(next);
        }
        last = turn(e, request);
    }
    last
}

pub fn answered_before(e: &TestEnvironment, item: &str, hours_ago: i64, mark: &str, outcome: &str) {
    let at = chrono::Local::now().timestamp_millis() - hours_ago * 60 * 60 * 1000;
    let day = chrono::Local
        .timestamp_millis_opt(at)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string();
    let conn = record(e);
    let id = format!("before-{item}-{hours_ago}");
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
