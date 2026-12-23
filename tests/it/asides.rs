use crate::support::{TestEnvironment, run_hook, run_hook_off, v2};
use serde_json::{Value, json};

const THREAD: &str = "lesson";

fn prompt(e: &TestEnvironment, id: &str, text: &str) -> String {
    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    v2::context(&run_hook_off(e, "user-prompt-submit", input))
}

fn turn(e: &TestEnvironment, request: Value) -> Value {
    v2::tool(e, "claude", THREAD, "turn", request)
}

fn with_transcript(e: &TestEnvironment, event: &str, id: &str, text: &str, lines: &[Value]) {
    let path = e.workspace.join("transcript.jsonl");
    let whole: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(&path, whole.join("\n")).unwrap();
    let mut input =
        json!({"session_id": THREAD, "cwd": e.workspace, "transcript_path": path, "prompt_id": id});
    let more = match event {
        "stop" => {
            json!({"hook_event_name": "Stop", "stop_hook_active": false, "last_assistant_message": text})
        }
        _ => json!({"hook_event_name": "UserPromptSubmit", "prompt": text}),
    };
    input
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let output = run_hook_off(e, event, input);
    assert!(output.status.success(), "{output:?}");
}

fn asides(e: &TestEnvironment) -> Vec<String> {
    rusqlite::Connection::open(e.workspace.join(".magnesium/record.sqlite"))
        .unwrap()
        .prepare("SELECT text FROM messages WHERE kind = 'aside' ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn help_in_a_question_box_a_reply_cut_short_or_a_second_ending_is_all_kept() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(&e, "p1", "/magnesium:learn price ceilings");
    turn(&e, json!({"message": "talk"}));
    let user = |id: &str| json!({"type": "user", "promptId": id, "message": {"content": "x"}});
    let words = |text: &str| json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}});
    let boxed = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "AskUserQuestion",
        "input": {"questions": [{"question": "Who is short?", "options": [{"label": "Buyers", "description": "the price is too low"}]}]}}]}});
    let mut said = vec![user("p1"), boxed, words("Good.")];
    with_transcript(&e, "stop", "p1", "Good.", &said);
    assert_eq!(
        asides(&e),
        ["[A question box]\nWho is short?\n- Buyers: the price is too low"]
    );
    said.push(words("One more thing: count the unsold flats."));
    with_transcript(
        &e,
        "stop",
        "p1",
        "One more thing: count the unsold flats.",
        &said,
    );
    assert!(
        asides(&e)
            .iter()
            .any(|text| text.contains("count the unsold flats")),
        "{:?}",
        asides(&e)
    );
    said.push(user("p2"));
    with_transcript(&e, "user-prompt-submit", "p2", "why?", &said);
    let before = asides(&e).len();
    said.push(words("Because the first step is"));
    with_transcript(&e, "user-prompt-submit", "p3", "wait, let me try", &said);
    let kept = asides(&e);
    assert_eq!(kept.len(), before + 1, "{kept:?}");
    assert_eq!(kept.last().unwrap(), "Because the first step is");

    let notice = "<task-notification>the planner is done</task-notification>";
    said.extend([user("p3"), words("Look at who queues, and so")]);
    with_transcript(&e, "user-prompt-submit", "p4", notice, &said);
    let kept = asides(&e);
    assert_eq!(kept.len(), before + 2, "{kept:?}");
    assert_eq!(kept.last().unwrap(), "Look at who queues, and so");
    with_transcript(&e, "user-prompt-submit", "p5", "ok", &said);
    assert_eq!(asides(&e).len(), before + 2, "each is kept once");
}

#[test]
fn a_reply_given_while_the_session_was_off_is_not_kept_when_it_is_on_again() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", THREAD);
    let user = |id: &str| json!({"type": "user", "promptId": id, "message": {"content": "x"}});
    let words = |text: &str| json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}});
    let input = |id: &str, text: &str| json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "UserPromptSubmit", "prompt": text, "prompt_id": id});
    let off = run_hook_off(&e, "user-prompt-submit", input("p2", "PRIVATE_OFF_PROMPT"));
    assert!(off.status.success(), "{off:?}");
    let path = e.workspace.join("transcript.jsonl");
    let lines = [user("p2"), words("PRIVATE_OFF_REPLY"), user("p3")];
    std::fs::write(&path, lines.map(|line| line.to_string()).join("\n")).unwrap();
    let mut on = input("p3", "back to the lesson");
    on["transcript_path"] = json!(path);
    let output = run_hook(&e, "user-prompt-submit", on);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(asides(&e), Vec::<String>::new());
}
