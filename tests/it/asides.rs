use crate::support::{TestEnvironment, run_hook, run_hook_off, v2};
use serde_json::{Value, json};

const THREAD: &str = "lesson";

fn user(id: &str) -> Value {
    json!({"type": "user", "promptId": id, "message": {"content": "x"}})
}

fn words(text: &str) -> Value {
    json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
}

fn written(e: &TestEnvironment, lines: &[Value]) -> Value {
    let path = e.workspace.join("transcript.jsonl");
    let whole: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(&path, whole.join("\n")).unwrap();
    json!(path)
}

fn prompt(e: &TestEnvironment, id: &str, text: &str, lines: &[Value]) -> Value {
    json!({"session_id": THREAD, "prompt": text, "prompt_id": id, "transcript_path": written(e, lines)})
}

fn asides(e: &TestEnvironment) -> Vec<String> {
    v2::rows(
        e,
        "SELECT text FROM messages WHERE kind = 'aside' ORDER BY rowid",
    )
    .concat()
}

#[test]
fn help_in_a_question_box_a_reply_cut_short_or_a_second_ending_is_all_kept_once() {
    let e = TestEnvironment::study();
    let sent = |id: &str, text: &str, lines: &[Value]| {
        let output = run_hook_off(&e, "UserPromptSubmit", prompt(&e, id, text, lines));
        assert!(output.status.success(), "{output:?}");
    };
    let stopped = |id: &str, text: &str, lines: &[Value]| {
        let input = json!({"session_id": THREAD, "prompt_id": id, "stop_hook_active": false,
            "last_assistant_message": text, "transcript_path": written(&e, lines)});
        let output = run_hook_off(&e, "Stop", input);
        assert!(output.status.success(), "{output:?}");
    };
    sent("p1", "/magnesium:learn price ceilings", &[]);
    v2::tool(&e, THREAD, "turn", json!({"message": "talk"}));
    let boxed = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "AskUserQuestion",
        "input": {"questions": [{"question": "Who is short?", "options": [{"label": "Buyers", "description": "the price is too low"}]}]}}]}});
    let mut helper = words("A helper's notes.");
    helper["isSidechain"] = json!(true);
    let mut said = vec![
        user("p1"),
        boxed,
        helper,
        json!("not an entry"),
        words("Good."),
    ];
    stopped("p1", "Good.", &said);
    let mut kept = vec!["[A question box]\nWho is short?\n- Buyers: the price is too low"];
    assert_eq!(asides(&e), kept);

    let more = "One more thing: count the unsold flats.";
    said.push(words(more));
    stopped("p1", more, &said);
    assert!(asides(&e).iter().any(|text| text.contains(more)));

    said.push(user("p2"));
    sent("p2", "why?", &said);
    kept = vec![];
    let before = asides(&e);
    let notice = "<task-notification>the planner is done</task-notification>";
    for (next, text, cut) in [
        ("p3", "wait, let me try", "Because the first step is"),
        ("p4", notice, "Look at who queues, and so"),
    ] {
        said.push(words(cut));
        sent(next, text, &said);
        let mut photo = user(next);
        photo["message"]["content"] = json!("A".repeat(2 * 1024 * 1024));
        said.push(photo);
        kept.push(cut);
        assert_eq!(asides(&e)[before.len()..], kept);
    }
    sent("p5", "ok", &said);
    assert_eq!(asides(&e)[before.len()..], kept);
}

#[test]
fn a_reply_given_while_the_session_was_off_is_not_kept_when_it_is_on_again() {
    let e = TestEnvironment::study();
    v2::start(&e, THREAD);
    let off = run_hook_off(&e, "UserPromptSubmit", prompt(&e, "p2", "PRIVATE_OFF", &[]));
    assert!(off.status.success(), "{off:?}");
    let lines = [user("p2"), words("PRIVATE_OFF_REPLY"), user("p3")];
    let on = run_hook(
        &e,
        "UserPromptSubmit",
        prompt(&e, "p3", "back to the lesson", &lines),
    );
    assert!(on.status.success(), "{on:?}");
    assert_eq!(asides(&e), Vec::<String>::new());
}

#[test]
fn a_reply_after_the_windows_pause_is_kept_as_the_reply_to_the_learners_message() {
    const GO_ON: &str = "<study-window>Go on.</study-window>";
    let e = TestEnvironment::study();
    let sent = |id: &str, text: &str, lines: &[Value]| {
        let output = run_hook(&e, "UserPromptSubmit", prompt(&e, id, text, lines));
        assert!(output.status.success(), "{output:?}");
        output.stdout.len()
    };
    let pause = |said: &mut Vec<Value>, id: &str| {
        let mut go_on = user(id);
        go_on["message"]["content"] = json!(GO_ON);
        said.extend([words("Recorded."), go_on]);
        assert_eq!(sent(id, GO_ON, said), 0, "the tutor is told nothing more");
    };
    sent("p1", "/magnesium:learn price ceilings", &[]);
    v2::tool(&e, THREAD, "turn", json!({"message": "talk"}));
    let mut said = vec![user("p1")];
    pause(&mut said, "w1");
    said.extend([words("Because the first step"), user("p2")]);
    sent("p2", "wait", &said);
    assert_eq!(asides(&e), ["Because the first step"]);

    v2::tool(&e, THREAD, "turn", json!({"message": "talk"}));
    said.push(words("One moment."));
    pause(&mut said, "w2");
    let mut refused = words("API Error: 400");
    refused["isApiErrorMessage"] = json!(true);
    said.push(refused);
    pause(&mut said, "w3");
    sent("w3", "and the sellers?", &said);
    v2::tool(&e, THREAD, "turn", json!({"message": "question"}));
    said.extend([user("w3"), words("Look at who queues.")]);
    let input = json!({"session_id": THREAD, "prompt_id": "w3", "stop_hook_active": false,
        "last_assistant_message": "Look at who queues.", "transcript_path": written(&e, &said)});
    assert!(run_hook(&e, "Stop", input).status.success());
    said.push(user("p3"));
    sent("p3", "ok", &said);
    assert_eq!(asides(&e), ["Because the first step", "One moment."]);
    let replied =
        "SELECT l.text, r.text FROM turns t JOIN messages l ON l.event_id = t.learner_event
                     JOIN messages r ON r.event_id = t.reply_event";
    let both = ["wait", "and the sellers?"].map(|words| [words, "Look at who queues."]);
    assert_eq!(v2::rows(&e, replied), both);
}
