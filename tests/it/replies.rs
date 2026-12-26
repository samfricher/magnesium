use crate::support::lesson::{Lesson, marked, task};
use serde_json::{Value, json};

fn said(l: &Lesson) -> Vec<Vec<Value>> {
    l.rows("SELECT kind, text FROM messages WHERE speaker = 'tutor' ORDER BY message_no")
}

fn answered(l: &Lesson) -> Vec<Vec<Value>> {
    l.rows(
        "SELECT m.text, r.text FROM turns t JOIN messages m ON m.event_id = t.learner_event
          LEFT JOIN messages r ON r.event_id = t.reply_event ORDER BY t.turn_no",
    )
}

fn asked() -> Lesson {
    let l = Lesson::in_the_window();
    l.says("/magnesium:learn slopes");
    let (done, over) =
        l.calls_turn(json!({"say": "What is the slope?", "reply": task(&["slope"])}));
    assert!(done.is_ok() && over, "{done:?}");
    l
}

#[test]
fn a_reply_given_in_a_turn_is_kept_with_its_message_and_ends_the_turn() {
    let l = asked();
    l.says("2/5");
    let marks = marked("slope", "wrong");
    let (done, over) = l.calls_turn(json!({"answers": [marks]}));
    assert!(done.unwrap()["recorded"].is_array() && !over);
    let (done, over) = l.calls_turn(json!({"say": "Not quite.", "reply": {"explained": []}}));
    assert!(done.is_ok() && over, "{done:?}");
    let kept = [["slopes", "What is the slope?"], ["2/5", "Not quite."]];
    assert_eq!(json!(answered(&l)), json!(kept));
    assert_eq!(l.rows("SELECT count(*) FROM answers"), [[json!(1)]]);
}

#[test]
fn a_reply_whose_turn_was_refused_is_kept_once_and_the_marks_are_still_asked_for() {
    let l = asked();
    l.says("2/5");
    let unknown = json!({"say": "Not quite.", "answers": [marked("slope", "sideways")]});
    let (done, over) = l.calls_turn(unknown);
    assert!(done.is_err() && !over);
    let (done, over) = l.calls_turn(json!({"answers": [marked("slope", "wrong")]}));
    assert!(done.is_ok() && over, "{done:?}");
    assert_eq!(answered(&l)[1], [json!("2/5"), json!("Not quite.")]);
    assert_eq!(said(&l).len(), 2);
}

#[test]
fn marks_that_were_refused_can_be_sent_again_before_the_reply_or_after_it() {
    let l = asked();
    l.says("2/5");
    let (done, _) = l.calls_turn(json!({"answers": [marked("slope", "sideways")]}));
    assert!(done.is_err());
    let (_, over) = l.calls_turn(json!({"answers": [marked("slope", "wrong")]}));
    assert!(!over);
    let (_, over) = l.calls_turn(json!({"say": "Not quite.", "reply": task(&["slope"])}));
    assert!(over);
    l.says("2/3");
    let (done, _) = l.calls_turn(json!({"answers": [marked("slope", "sideways")]}));
    assert!(done.is_err());
    let (_, over) = l.calls_turn(json!({"say": "Closer.", "reply": {"explained": []}}));
    assert!(!over);
    let (done, over) = l.calls_turn(json!({"answers": [marked("slope", "partly")]}));
    assert!(done.is_ok() && over, "{done:?}");
}

#[test]
fn a_reply_the_learner_stopped_is_kept_and_their_next_words_are_their_own() {
    let l = asked();
    l.says("why?");
    l.says(
        "ok, go on\n\n(Study window)\nSource: closed\nReply cut off: \"Because $y$\\n\\nrises\"",
    );
    let (_, over) = l.calls_turn(json!({"say": "By 2.", "reply": {"explained": []}}));
    assert!(over);
    let read = json!(["aside", "Because $y$\n\nrises"]);
    assert_eq!(json!(said(&l)[1]), read);
    assert_eq!(answered(&l)[1], [json!("ok, go on"), json!("By 2.")]);
}

#[test]
fn a_reply_put_in_a_turn_is_refused_where_nothing_shows_it() {
    let l = Lesson::new();
    l.says("/magnesium:learn slopes");
    assert!(l.refused(json!({"say": "Hello."})).contains("as text"));
    assert_eq!(said(&l), Vec::<Vec<Value>>::new());
}
