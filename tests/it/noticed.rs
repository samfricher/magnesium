use crate::support::lesson::{Lesson, course, marked, with};
use serde_json::{Value, json};

fn mapped() -> Lesson {
    let ideas = [("idea", "pairs"), ("idea", "order"), ("idea", "whole")];
    course(40, &ideas, json!({}))
}

fn lines(l: &Lesson, item: &str) -> Vec<Value> {
    let map = l.read(&["map", "--target", "m"]);
    let found = map["items"].as_array().unwrap().iter();
    let mut found = found.filter(|row| row["id"] == item);
    let row = found
        .next()
        .unwrap_or_else(|| panic!("{item} is not in {map}"));
    row["evidence"]["noticed"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn answered(l: &Lesson, item: &str, how: Value, saw: &str) -> Value {
    l.asks(&[item]);
    l.wait(5);
    let seen =
        json!([{"item": "outline.pairs", "saw": saw, "words": "halved it", "in_answer": "it"}]);
    let answer = with(marked(item, "right"), how);
    l.turn(json!({"message": "answer", "answers": [answer], "noticed": seen}))
}

#[test]
fn a_gap_shown_in_talk_brings_an_idea_back_tomorrow_and_a_strike_on_the_page_takes_it_out_again() {
    let l = mapped();
    l.says("/magnesium:learn counting");
    let gap = json!([{"item": "outline.pairs", "saw": "gap", "words": "why divide by two?"}]);
    let explained = json!({"explained": [{"item": "outline.pairs", "form": "two coins"}]});
    l.turn(json!({"message": "question", "noticed": gap, "reply": explained}));
    l.replies("Each pair is counted twice.");
    assert_eq!(l.due_in("outline.pairs"), 1);
    let shown = lines(&l, "outline.pairs");
    assert_eq!(shown[0]["words"], "two coins");
    assert_eq!(shown[1]["words"], "why divide by two?");
    let event = shown[1]["event"].as_str().unwrap();
    let opened = l.prints(&["_internal", "message", &format!("--event={event}")]);
    assert!(opened.contains("counting"), "{opened}");
    let line = format!("--line={}", shown[1]["line"]);
    l.prints(&["_internal", "strike", &line]);
    assert_eq!(l.plan("outline.pairs"), Value::Null);
    let turn = format!("--explained={}", shown[0]["turn"]);
    l.prints(&["_internal", "strike", &turn, "--item=outline.pairs"]);
    let struck = lines(&l, "outline.pairs");
    assert!(
        struck.iter().all(|line| line["struck"] == true),
        "{struck:?}"
    );
    l.prints(&["_internal", "strike", &line, "--back"]);
    assert_eq!(l.due_in("outline.pairs"), 1);
}

#[test]
fn a_step_done_right_inside_a_larger_answer_counts_only_when_that_answer_was_their_own_work() {
    for (how, credit) in [
        (json!({}), "pass"),
        (json!({"help": "hint"}), "helped"),
        (json!({"source": "open"}), "open"),
        (json!({"posed": "step_supplied"}), "supplied"),
        (json!({"guess": true}), "guess"),
    ] {
        let l = mapped();
        l.answers_alone("outline.pairs", "wrong");
        l.days(1);
        let told = answered(&l, "outline.whole", how.clone(), "used");
        assert_eq!(
            lines(&l, "outline.pairs")[0]["credit"],
            credit,
            "{how}: {told}"
        );
        let held = || {
            l.plan("outline.pairs")["pass_days"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(held(), usize::from(credit == "pass"), "{how}");
        let line = format!("--line={}", lines(&l, "outline.pairs")[0]["line"]);
        l.prints(&["_internal", "strike", &line]);
        assert_eq!(held(), 0, "struck out on the page: {how}");
    }
}

#[test]
fn a_step_taught_minutes_before_earns_nothing_and_steps_alone_never_settle_an_idea() {
    let l = mapped();
    l.teaches(json!({"explained": ["outline.pairs"]}));
    l.wait(5);
    answered(&l, "outline.whole", json!({}), "used");
    assert_eq!(lines(&l, "outline.pairs")[0]["credit"], "soon");
    l.answers_alone("outline.pairs", "wrong");
    for _ in 0..5 {
        l.days(3);
        answered(&l, "outline.whole", json!({"posed": "new_setting"}), "used");
        assert_eq!(lines(&l, "outline.pairs")[0]["credit"], "pass");
    }
    assert_eq!(l.plan("outline.pairs")["settled"], false);
}

#[test]
fn a_remark_about_an_idea_off_the_map_is_kept_beside_it_and_never_holds_back_the_turn() {
    let l = mapped();
    l.asks(&["outline.whole"]);
    l.wait(5);
    let noticed = json!([{"item": "a thing nobody named", "saw": "used", "words": "used it"}]);
    let answer = marked("outline.whole", "right");
    let told = l.turn(json!({"message": "answer", "answers": [answer], "noticed": noticed}));
    assert!(
        told["recorded"][0].as_str().unwrap().contains("a pass"),
        "{told}"
    );
    assert!(
        told["warnings"]
            .to_string()
            .contains("a thing nobody named"),
        "{told}"
    );
}
