use crate::support::lesson::{Lesson, marked, task, with};
use serde_json::{Value, json};

fn study(l: &Lesson, item: &str, mark: &str) {
    l.says("the next one");
    l.asks(&[item]);
    l.replies("Do it.");
    l.says("here it is");
    l.answers(marked(item, mark));
    l.replies("Marked.");
}

fn ends(l: &Lesson) -> Value {
    l.says("that's enough for today");
    let told = l.turn(json!({"message": "talk", "end_sitting": true}));
    l.replies("Good place to stop.");
    told["closing"].clone()
}

fn shows(closing: &Value, lines: &str) {
    assert!(closing.as_str().unwrap().ends_with(lines), "{closing}");
}

const EARNED: &str = "Earned today: a pass on a.\nCan count from Fri 15 Jan: a.";
const BOTH: &str = "Earned today: a pass on a.\nCan count from tomorrow: b.";

#[test]
fn a_sitting_the_learner_ends_tells_the_tutor_what_it_earned() {
    let l = Lesson::new();
    l.says("hello");
    l.turn(json!({"message": "talk"}));
    l.replies("What shall we start with?");
    assert_eq!(ends(&l), Value::Null, "nothing was marked");
    study(&l, "a", "right");
    shows(&ends(&l), EARNED);
    study(&l, "b", "wrong");
    shows(&ends(&l), BOTH);
    let read = l.read(&["closing"]);
    assert_eq!(
        read["closing"]["lines"],
        json!(BOTH.split('\n').collect::<Vec<_>>())
    );
    assert!(read["sitting"]["ended_ms"].is_i64(), "{read}");
    l.says("one more thing");
    let read = l.read(&["closing"]);
    assert_eq!(
        read["sitting"]["ended_ms"],
        Value::Null,
        "the sitting goes on"
    );
}

#[test]
fn an_answer_sent_with_the_goodbye_is_in_the_closing_lines() {
    let l = Lesson::new();
    l.says("hello");
    l.asks(&["a"]);
    l.replies("Do it.");
    l.says("it is 2, and that's me done");
    let answers = [marked("a", "right")];
    let told = l.turn(json!({"message": "answer", "end_sitting": true, "answers": answers}));
    shows(&told["closing"], EARNED);
}

#[test]
fn three_hours_of_silence_begin_a_new_sitting_with_what_is_due() {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.answers(with(marked("a", "wrong"), json!({"posed": "as_source"})));
    l.replies("Not yet.");
    l.says("next");
    assert!(l.turn(json!({"message": "talk"})).get("state").is_none());
    l.replies("Go on.");
    l.wait(179);
    l.says("next");
    assert!(l.turn(json!({"message": "talk"})).get("state").is_none());
    l.replies("Go on.");
    l.wait(181);
    l.says("next");
    assert!(l.turn(json!({"message": "talk"}))["state"].is_array());
    l.replies("Go on.");
    l.days(1);
    l.says("next");
    let state = l.turn(json!({"message": "talk", "reply": task(&["b"])}))["state"].to_string();
    assert!(state.contains("again: a"), "{state}");
}
