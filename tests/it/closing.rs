use crate::support::lesson::{Lesson, marked, task};
use serde_json::{Value, json};

fn study(l: &Lesson, item: &str, mark: &str) -> String {
    l.says("the next one");
    l.asks(&[item]);
    l.replies("Do it.");
    l.says("here it is");
    l.answers(marked(item, mark));
    l.replies("Marked.")
}

fn ends(l: &Lesson) -> String {
    l.says("that's enough for today");
    l.turn(json!({"message": "talk", "end_sitting": true}));
    l.replies("Good place to stop.")
}

const EARNED: &str = "Earned today: a pass on a.\nCan count from Fri 15 Jan: a.";
const BOTH: &str = "Earned today: a pass on a.\nCan count from tomorrow: b.";

#[test]
fn a_sitting_the_learner_ends_shows_what_it_earned_once_under_that_reply() {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.turn(json!({"message": "talk"}));
    l.replies("What shall we start with?");
    assert_eq!(ends(&l), "", "nothing was marked");
    assert_eq!(study(&l, "a", "right"), "", "nobody ended the sitting");
    assert_eq!(ends(&l), EARNED);
    assert_eq!(l.replies("Good place to stop."), "", "once");
    study(&l, "b", "wrong");
    assert_eq!(ends(&l), BOTH);
    assert_eq!(l.prints(&["closing"]), format!("{BOTH}\n"));
    l.says("one more thing");
    let read = l.read(&["closing"]);
    assert_eq!(
        read["sitting"]["ended_ms"],
        Value::Null,
        "the sitting goes on"
    );
    assert_eq!(l.replies("Go on."), "");
}

#[test]
fn an_answer_sent_with_the_goodbye_is_in_the_closing_lines_and_an_end_talked_past_is_dropped() {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.asks(&["a"]);
    l.replies("Do it.");
    l.says("it is 2, and that's me done");
    let answers = [marked("a", "right")];
    l.turn(json!({"message": "answer", "end_sitting": true, "answers": answers}));
    l.says("actually, one more");
    assert_eq!(
        l.replies("Go on."),
        "",
        "the learner went on before any reply"
    );
    assert_eq!(ends(&l), EARNED);
}

#[test]
fn three_hours_of_silence_begin_a_new_sitting_with_what_is_due() {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.turn(json!({"message": "answer", "answers": [with_task("a", "wrong")]}));
    l.replies("Not yet.");
    l.says("next");
    assert!(l.turn(json!({"message": "talk"})).get("state").is_none());
    l.replies("Go on.");
    let began = || {
        l.read(&["closing"])["sitting"]["started_ms"]
            .as_i64()
            .unwrap()
    };
    let first = began();
    l.wait(179);
    l.says("next");
    assert_eq!(began(), first);
    assert!(l.turn(json!({"message": "talk"})).get("state").is_none());
    l.replies("Go on.");
    l.wait(181);
    l.says("next");
    assert!(began() > first);
    assert!(l.turn(json!({"message": "talk"}))["state"].is_array());
    l.replies("Go on.");
    l.days(1);
    l.says("next");
    let state = l.turn(json!({"message": "talk", "reply": task(&["b"])}))["state"].to_string();
    assert!(state.contains("again: a"), "{state}");
}

fn with_task(item: &str, mark: &str) -> Value {
    crate::support::lesson::with(marked(item, mark), json!({"posed": "as_source"}))
}
