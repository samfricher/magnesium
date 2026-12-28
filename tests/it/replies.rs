use crate::support::lesson::{Lesson, marked, task};
use serde_json::{Value, json};

fn wrong(l: &Lesson) {
    l.turn(json!({"answers": [marked("slope", "wrong")]}));
}

fn say(l: &Lesson, reply: &str) -> Value {
    l.try_tool("say", json!({"reply": reply})).unwrap()
}

fn answered(l: &Lesson) -> Value {
    json!(l.rows(
        "SELECT m.text, r.text FROM turns t JOIN messages m ON m.event_id = t.learner_event
          LEFT JOIN messages r ON r.event_id = t.reply_event ORDER BY t.turn_no"
    ))
}

fn asides(l: &Lesson) -> Value {
    json!(l.rows("SELECT text FROM messages WHERE kind = 'aside' ORDER BY message_no"))
}

fn asked() -> Lesson {
    let l = Lesson::in_the_window();
    l.says("/magnesium:learn slopes");
    l.turn(json!({"reply": task(&["slope"])}));
    l.says("2/5");
    l
}

#[test]
fn a_reply_sent_before_the_marks_asks_for_them_and_is_kept_with_its_message() {
    let l = asked();
    let refused = json!({"answers": [marked("slope", "sideways")]});
    assert!(l.try_tool("turn", refused).is_err());
    let told = say(&l, "Not quite.");
    assert!(
        told["next"].as_str().unwrap().contains("Call turn"),
        "{told}"
    );
    wrong(&l);
    assert_eq!(say(&l, "Not quite."), json!({"shown": true}));
    let call = json!({"type": "tool_use", "id": "say", "name": "mcp__plugin_magnesium_magnesium__say",
        "input": {"reply": "Not quite."}});
    let remark = json!({"type": "text", "text": "Let me see."});
    l.stops(
        "Not quite.",
        &["Let me see.", "One moment.", "Not quite."],
        &[
            json!({"type": "user", "promptId": "p0", "message": {"content": "slopes"}}),
            json!({"type": "user", "promptId": "p2", "message": {"content": "2/5"}}),
            json!({"type": "assistant", "message": {"content": [remark]}}),
            json!({"type": "assistant", "message": {"content": [call]}}),
            json!({"type": "assistant", "message": {"content": [call]}}),
        ],
    );
    assert_eq!(answered(&l)[1], json!(["2/5", "Not quite."]));
    assert_eq!(asides(&l), json!([["Let me see.\n\nOne moment."]]));
    assert_eq!(l.rows("SELECT count(*) FROM answers"), [[json!(1)]]);
}

#[test]
fn a_reply_the_learner_stopped_is_kept_and_their_next_words_are_their_own() {
    let l = asked();
    l.says("go on\n\n(Study window)\nSource: closed\nReply cut off: \"Because $y$\\n\\nrises\"");
    wrong(&l);
    l.stops("By 2.", &[], &[]);
    assert_eq!(asides(&l), json!([["Because $y$\n\nrises"]]));
    assert_eq!(answered(&l)[1], json!(["go on", "By 2."]));
}

#[test]
fn only_the_window_is_offered_a_reply_tool_that_only_it_can_show() {
    let l = Lesson::new();
    l.says("/magnesium:learn slopes");
    assert!(l.try_tool("say", json!({"reply": "Hello."})).is_err());
}
