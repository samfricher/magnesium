use crate::support::{TestEnvironment, run_hook_with_host_flag, v2};
use serde_json::{Value, json};

const TALK_LEAD: &str = "(This is not an answer to the task, so please don't mark it.)";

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

fn refused(e: &TestEnvironment, request: Value) -> String {
    let output = v2::tool_output(e, "claude", "conv", "turn", request);
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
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
fn a_message_sent_as_talk_is_recorded_without_marks() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    lesson_with_a_task(&e);
    prompt(&e, "p1", &format!("{TALK_LEAD}\n\nis it 2 and 5?"));
    let said = refused(&e, json!({"message": "answer", "answers": answers()}));
    assert!(
        said.contains("as talk") && said.contains("without answers"),
        "{said}"
    );
    assert_eq!(answers_kept(&e), 0);
    let talked = turn(
        &e,
        json!({"message": "question", "reply": {"hinted": ["roots"]}}),
    );
    assert!(talked["turn"].is_string(), "{talked}");
    assert_eq!(answers_kept(&e), 0);
}

#[test]
fn talk_and_an_answer_waiting_together_can_be_marked() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    lesson_with_a_task(&e);
    prompt(&e, "p1", &format!("{TALK_LEAD}\n\nhang on"));
    prompt(&e, "p2", "x = 2 or x = 5");
    let marked = turn(&e, json!({"message": "answer", "answers": answers()}));
    assert!(marked["answer"].is_string(), "{marked}");
    assert_eq!(answers_kept(&e), 1);
}

#[test]
fn talk_reported_by_a_host_without_hooks_carries_no_marks_either() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    turn(
        &e,
        json!({"message": "talk", "learner_text": "/magnesium:learn quadratics", "reply": {"explained": [], "task": {"ref": "d1", "items": ["roots"], "posed": "as_source"}}}),
    );
    let said = refused(
        &e,
        json!({"message": "answer", "learner_text": format!("{TALK_LEAD}\n\nis it 2 and 5?"), "answers": answers()}),
    );
    assert!(said.contains("as talk"), "{said}");
    assert_eq!(answers_kept(&e), 0);
}
