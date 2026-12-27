use crate::support::lesson::{Lesson, marked, task};
use serde_json::{Value, json};

fn say(reply: &str) -> (&'static str, Value) {
    ("say", json!({"reply": reply}))
}

fn wrong() -> (&'static str, Value) {
    ("turn", json!({"answers": [marked("slope", "wrong")]}))
}

fn over(told: &Value) -> bool {
    told["continue"] == false
}

fn said(l: &Lesson) -> Value {
    json!(l.rows("SELECT kind, text FROM messages WHERE speaker = 'tutor' ORDER BY message_no"))
}

fn answered(l: &Lesson) -> Value {
    json!(l.rows(
        "SELECT m.text, r.text FROM turns t JOIN messages m ON m.event_id = t.learner_event
          LEFT JOIN messages r ON r.event_id = t.reply_event ORDER BY t.turn_no"
    ))
}

fn asked() -> Lesson {
    let l = Lesson::in_the_window();
    l.says("/magnesium:learn slopes");
    assert_eq!(
        l.step(&[("turn", json!({"reply": task(&["slope"])}))]),
        Value::Null
    );
    assert!(over(&l.step(&[say("What is the slope?")])));
    l.says("2/5");
    l
}

#[test]
fn a_reply_ends_the_message_and_is_kept_with_it() {
    let l = asked();
    assert_eq!(l.step(&[wrong()]), Value::Null);
    assert!(over(&l.step(&[say("Not quite.")])));
    let kept = json!([["slopes", "What is the slope?"], ["2/5", "Not quite."]]);
    assert_eq!(answered(&l), kept);
    assert_eq!(l.rows("SELECT count(*) FROM answers"), [[json!(1)]]);
}

#[test]
fn a_reply_beside_marks_that_were_refused_or_never_sent_leaves_the_message_open_for_them() {
    for first in [
        vec![],
        vec![("turn", json!({"answers": [marked("slope", "sideways")]}))],
    ] {
        let l = asked();
        let step = [first, vec![say("Not quite.")]].concat();
        let told = l.step(&step);
        let context = told["hookSpecificOutput"]["additionalContext"].as_str();
        assert!(
            !over(&told) && context.unwrap().contains("call turn"),
            "{told}"
        );
        assert_eq!(l.step(&[wrong()]), Value::Null);
        let call = json!({"type": "tool_use", "id": "say", "name": "mcp__plugin_magnesium_magnesium__say",
            "input": {"reply": "Not quite."}});
        let done = json!({"type": "text", "text": "Recorded."});
        l.stops(
            "Recorded.",
            &[
                json!({"type": "user", "promptId": "p0", "message": {"content": "slopes"}}),
                json!({"type": "user", "promptId": "p2", "message": {"content": "2/5"}}),
                json!({"type": "assistant", "message": {"content": [call]}}),
                json!({"type": "assistant", "message": {"content": [done]}}),
            ],
        );
        assert_eq!(answered(&l)[1], json!(["2/5", "Not quite."]));
        assert_eq!(said(&l)[2], json!(["aside", "Recorded."]));
        assert_eq!(l.rows("SELECT count(*) FROM answers"), [[json!(1)]]);
    }
}

#[test]
fn a_reply_the_learner_stopped_is_kept_and_their_next_words_are_their_own() {
    let l = asked();
    l.says("go on\n\n(Study window)\nSource: closed\nReply cut off: \"Because $y$\\n\\nrises\"");
    l.step(&[wrong()]);
    assert!(over(&l.step(&[say("By 2.")])));
    assert_eq!(said(&l)[1], json!(["aside", "Because $y$\n\nrises"]));
    assert_eq!(answered(&l)[1], json!(["go on", "By 2."]));
}

#[test]
fn only_the_window_is_offered_a_reply_tool_that_only_it_can_show() {
    let l = Lesson::new();
    l.says("/magnesium:learn slopes");
    assert!(l.try_tool("say", json!({"reply": "Hello."})).is_err());
}
