use crate::support::{TestEnvironment, run_hook_off, v2};
use rusqlite::Connection;
use serde_json::{Value, json};

const THREAD: &str = "lesson";

fn prompt_in(e: &TestEnvironment, thread: &str, id: &str, text: &str) -> std::process::Output {
    let input = json!({"session_id": thread, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let output = run_hook_off(e, "user-prompt-submit", input);
    assert!(output.status.success(), "{output:?}");
    output
}

fn prompt(e: &TestEnvironment, id: &str, text: &str) -> String {
    v2::context(&prompt_in(e, THREAD, id, text))
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "turn", request)
}

fn stop(e: &TestEnvironment, id: &str, said: &str) {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "Stop", "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said});
    let output = run_hook_off(e, "stop", input);
    assert!(output.status.success(), "{output:?}");
}

fn record(e: &TestEnvironment) -> Connection {
    Connection::open(e.workspace.join(".magnesium/record.sqlite")).unwrap()
}

#[test]
fn a_typed_study_command_opens_the_lesson_and_each_turn_is_recorded_once_with_the_learners_words() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "task", "title": "drill one", "ref": "d1"}, {"kind": "task", "title": "drill two", "ref": "d2"}]}),
    );

    let notice = prompt(&e, "p1", "/magnesium:learn the first drill");
    assert!(notice.contains("call turn once"), "{notice}");
    assert!(!notice.contains("native_capture.ticket"), "{notice}");
    assert_eq!(v2::count(&e, "learning_events"), 1);
    let first = turn(
        &e,
        json!({"message": "talk", "reply": {"task": {"ref": "task.d1", "items": ["task.d1"], "posed": "as_source"}}}),
    );
    assert!(first.get("learner").is_none(), "{first}");
    assert!(first["state"].is_array(), "{first}");
    assert!(
        first["open_task"].as_str().unwrap().starts_with("task.d1"),
        "{first}"
    );
    stop(&e, "p1", "Here is drill one: solve it.");

    let notice = prompt(&e, "p2", "x equals two, I'm sure");
    assert!(notice.contains("call turn once"), "{notice}");
    assert!(notice.contains("Open task: task.d1"), "{notice}");
    let answered = turn(
        &e,
        json!({"message": "answer", "answer": {"items": [{"item": "task.d1", "mark": "right"}], "help": "none", "confidence": "sure", "source": "closed"}}),
    );
    let answer = answered["second_marking"]["answer"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        answered["recorded"][0]
            .as_str()
            .unwrap()
            .contains("never shown or asked before"),
        "{answered}"
    );
    stop(&e, "p2", "Right. Next, drill two.");

    let event: String = record(&e)
        .query_row(
            "SELECT learner_event FROM turns ORDER BY turn_no DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let words: String = Connection::open(e.workspace.join(".magnesium/state.sqlite"))
        .unwrap()
        .query_row(
            "SELECT text FROM learning_events WHERE event_id = ?1",
            [event],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(words, "x equals two, I'm sure");
    let linked: i64 = record(&e)
        .query_row(
            "SELECT count(*) FROM turns WHERE reply_event IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(linked, 2);

    let shown = v2::tool(
        &e,
        "claude",
        "marker",
        "turn",
        json!({"second_mark": {"answer": answer}}),
    );
    assert_eq!(shown["learner"], "x equals two, I'm sure", "{shown}");
    assert_eq!(shown["task"], "Here is drill one: solve it.", "{shown}");
    assert_eq!(shown["items"][0]["item"], "task.d1", "{shown}");
    assert!(!shown.to_string().contains("Right. Next"), "{shown}");
    assert!(!shown.to_string().contains("\"right\""), "{shown}");

    let settled = v2::tool(
        &e,
        "claude",
        "marker",
        "turn",
        json!({"second_mark": {"answer": answer, "items": [{"item": "task.d1", "mark": "right"}]}}),
    );
    assert_eq!(settled["settled"][0]["outcome"], "pass", "{settled}");

    let refused = v2::tool_output(
        &e,
        "claude",
        THREAD,
        "learning_step",
        json!({"schema": "learner-model/v2", "action": "update", "request_id": "old-way",
               "observations": [{"client_ref": "o", "kind": "learner_work", "description": "Right.", "events": []}]}),
    );
    assert!(
        String::from_utf8_lossy(&refused.stdout).contains("records with turn")
            || String::from_utf8_lossy(&refused.stderr).contains("records with turn"),
        "{refused:?}"
    );

    let counted = v2::tool(
        &e,
        "claude",
        THREAD,
        "record",
        json!({"action": "query", "sql": "SELECT count(*) FROM record.turns"}),
    );
    assert_eq!(counted["rows"][0][0], 2, "{counted}");
    let written = v2::tool_output(
        &e,
        "claude",
        THREAD,
        "record",
        json!({"action": "query", "sql": "DELETE FROM learning_events"}),
    );
    let said = String::from_utf8_lossy(&written.stdout).to_string()
        + &String::from_utf8_lossy(&written.stderr);
    assert!(
        said.contains("read-only") || said.contains("not authorized"),
        "{said}"
    );
    let found = v2::tool(
        &e,
        "claude",
        THREAD,
        "record",
        json!({"action": "search", "words": "equals two"}),
    );
    assert!(found.to_string().contains("x equals two"), "{found}");
}

#[test]
fn ordinary_text_in_a_session_never_turned_on_is_not_recorded() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let output = prompt_in(&e, "other", "p1", "private coding text");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(v2::count(&e, "learning_events"), 0);
    assert_eq!(v2::count(&e, "host_bindings"), 0);
    assert!(!e.workspace.join(".magnesium/record.sqlite").exists());
}
