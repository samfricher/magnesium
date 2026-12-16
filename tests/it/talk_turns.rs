use crate::support::{TestEnvironment, run_hook_with_host_flag, v2};
use serde_json::{Value, json};

fn prompt(e: &TestEnvironment, prompt_id: &str, text: &str) {
    let input = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"UserPromptSubmit","prompt_id":prompt_id,"prompt":text});
    let output = run_hook_with_host_flag(e, &e.workspace, "user-prompt-submit", input, "claude");
    assert!(output.status.success(), "{output:?}");
}

fn stop(e: &TestEnvironment, prompt_id: &str, reply: &str) {
    let input = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"Stop","prompt_id":prompt_id,"stop_hook_active":false,"last_assistant_message":reply});
    let output = run_hook_with_host_flag(e, &e.workspace, "stop", input, "claude");
    assert!(output.status.success(), "{output:?}");
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", "conv", "turn", request)
}

fn answers() -> Value {
    json!([{"items": [{"item": "roots", "mark": "right"}], "help": "none", "source": "closed"}])
}

fn answers_kept(e: &TestEnvironment) -> i64 {
    rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap()
}

fn lesson_with_a_task(e: &TestEnvironment) {
    v2::init(e);
    prompt(e, "p0", "/magnesium:learn quadratics");
    turn(
        e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d1", "items": ["roots"], "posed": "as_source"}}}),
    );
    stop(e, "p0", "Solve x² − 7x + 10 = 0.");
}

#[test]
fn talk_and_an_answer_waiting_together_can_be_marked() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    lesson_with_a_task(&e);
    prompt(&e, "p1", "hang on");
    prompt(&e, "p2", "x = 2 or x = 5");
    let marked = turn(&e, json!({"message": "answer", "answers": answers()}));
    assert!(marked["answer"].is_string(), "{marked}");
    assert_eq!(answers_kept(&e), 1);
}
