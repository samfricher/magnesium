use crate::support::lesson::{Lesson, first_day, marked, task, with};
use chrono::Days;
use serde_json::{Value, json};

fn answered_with(more: Value) -> String {
    let l = Lesson::new();
    l.asks(&["a"]);
    l.wait(5);
    l.answers(with(marked("a", "right"), more));
    l.outcome("a")
}

#[test]
fn a_right_answer_is_a_pass_only_when_it_came_alone_and_from_memory() {
    for (how, outcome) in [
        (json!({}), "pass"),
        (json!({"help": "hint"}), "helped"),
        (json!({"help": "solution"}), "helped"),
        (json!({"source": "open"}), "practised"),
        (json!({"source": "peeked"}), "practised"),
        (json!({"source": null}), "practised"),
        (json!({"posed": "step_supplied"}), "practised"),
        (json!({"guess": true}), "practised"),
        (
            json!({"kind": "test", "test": "midterm", "sat_on": "2027-01-11"}),
            "test",
        ),
    ] {
        assert_eq!(answered_with(how.clone()), outcome, "{how}");
    }
}

#[test]
fn what_was_taught_earns_no_pass_until_a_later_study_day_and_six_hours_on() {
    let l = Lesson::new();
    l.teaches(json!({"explained": [{"item": "a", "form": ""}, {"item": "b", "form": ""}], "task": {"ref": "a", "items": ["a"], "posed": "as_source"}}));
    l.wait(5);
    l.answers(marked("a", "right"));
    assert_eq!(l.outcome("a"), "practised");

    l.wait(11 * 60);
    l.teaches(json!({"explained": [{"item": "c", "form": ""}]}));
    l.wait(4 * 60);
    assert_eq!(l.answers_alone("c", "right"), "practised");

    let outcome = l.answers_alone("b", "right");
    assert_eq!(outcome, "practised", "03:15 is still the same study day");

    l.days(1);
    assert_eq!(l.answers_alone("a", "right"), "pass");
    l.wait(60);
    assert_eq!(
        l.answers_alone("a", "right"),
        "practised",
        "asked and passed today already"
    );
}

#[test]
fn on_a_course_map_a_first_sight_right_answer_passes_and_without_one_an_id_named_beside_another_does_not()
 {
    let beside = json!({"explained": [{"item": "a", "form": ""}], "task": {"ref": "b", "items": ["b"], "posed": "as_source"}});
    let l = Lesson::new();
    l.teaches(beside);
    l.wait(5);
    l.answers(marked("b", "right"));
    assert_eq!(l.outcome("b"), "practised");

    let l = Lesson::mapped(
        json!({"target": "m", "facts": {"label": "Midterm", "at": "2027-03-01 09:00"},
        "items": [{"kind": "task", "title": "one", "ref": "a"}, {"kind": "task", "title": "two", "ref": "b"}]}),
    );
    l.teaches(json!({"explained": [{"item": "task.a", "form": ""}], "task": {"ref": "task.b", "items": ["task.b"], "posed": "as_source"}}));
    l.wait(5);
    l.answers(marked("task.b", "right"));
    assert_eq!(l.outcome("task.b"), "pass");
}

#[test]
fn a_mark_on_a_remark_is_taken_out_whatever_slips_came_before_it() {
    let passes = |l: &Lesson| l.plan("a")["pass_days"].as_array().unwrap().len();
    let marks = |l: &Lesson| l.read(&["attempts"])["attempts"].as_array().unwrap().len();
    let slip = json!({"items": [{"item": "a", "mark": "wrong", "error": "slip"}], "help": "none", "source": "closed"});
    let remark = |l: &Lesson| {
        l.asks(&["a"]);
        let gap = l.answers(marked("a", "wrong"));
        assert_eq!(passes(l), 0);
        let fix = json!({"answer": gap["answer"], "item": "a", "mark": "wrong", "no_answer": true});
        l.turn(json!({"message": "talk", "correct": [fix]}));
        fix
    };
    let l = Lesson::new();
    for _ in 0..2 {
        l.answers_alone("a", "right");
        l.days(1);
    }
    for _ in 0..2 {
        remark(&l);
        assert_eq!((passes(&l), marks(&l)), (2, 2));
        l.days(1);
    }
    l.asks(&["a"]);
    l.answers(slip);
    assert_eq!(
        passes(&l),
        2,
        "a first real slip after two remarks is still a slip"
    );
    l.days(1);
    let fix = remark(&l);
    assert_eq!(
        (passes(&l), marks(&l)),
        (2, 3),
        "a remark after a real slip is no second slip"
    );

    l.turn(json!({"message": "talk", "correct": [with(fix, json!({"no_answer": false}))]}));
    assert_eq!(
        (passes(&l), marks(&l)),
        (0, 4),
        "a mark taken out by mistake can be put back"
    );
}

#[test]
fn a_gap_starts_the_passes_again_a_slip_does_not_and_a_second_slip_is_a_gap() {
    let passes = |l: &Lesson| l.plan("a")["pass_days"].as_array().unwrap().len();
    let miss = |l: &Lesson, error: &str| {
        l.asks(&["a"]);
        l.wait(5);
        let part = json!({"item": "a", "mark": "wrong", "error": error});
        l.answers(json!({"items": [part], "help": "none", "source": "closed"}))["recorded"]
            .to_string()
    };
    let l = Lesson::new();
    l.answers_alone("a", "right");
    l.days(1);
    l.answers_alone("a", "right");
    assert_eq!(passes(&l), 2);
    l.days(1);
    miss(&l, "slip");
    assert_eq!(passes(&l), 2, "a slip clears nothing");
    l.days(1);
    let told = miss(&l, "slip");
    assert_eq!(passes(&l), 0, "the second slip is a gap: {told}");

    l.days(1);
    l.answers_alone("a", "right");
    l.days(1);
    miss(&l, "slip");
    l.days(1);
    l.answers_alone("a", "right");
    l.days(1);
    miss(&l, "slip");
    assert_eq!(passes(&l), 2, "a pass between two slips keeps them slips");
    l.days(1);
    miss(&l, "gap");
    assert_eq!(passes(&l), 0);
}

#[test]
fn an_idea_settles_on_two_days_or_on_three_after_a_miss_with_one_in_a_new_setting() {
    let pass = |l: &Lesson, posed: &str| {
        l.days(1);
        l.teaches(json!({"explained": [], "task": {"ref": "a", "items": ["a"], "posed": posed}}));
        l.wait(5);
        l.answers(marked("a", "right"));
        l.plan("a")["settled"] == true
    };
    let l = Lesson::new();
    assert!(!pass(&l, "as_source"));
    assert!(!pass(&l, "as_source"));
    assert!(pass(&l, "new_setting"));

    let l = Lesson::new();
    assert!(!pass(&l, "new_setting"));
    assert!(pass(&l, "as_source"));

    let l = Lesson::new();
    l.answers_alone("a", "wrong");
    assert!(!pass(&l, "new_setting"));
    assert!(!pass(&l, "as_source"));
    assert!(pass(&l, "as_source"));
}

#[test]
fn a_correction_takes_a_pass_back_or_gives_one_and_the_first_mark_stays_on_the_record() {
    let l = Lesson::new();
    l.asks(&["a"]);
    l.wait(5);
    let answer = l.answers(marked("a", "right"))["answer"].clone();
    let correct = |more: Value| {
        let fix = with(json!({"answer": answer, "item": "a"}), more);
        l.turn(json!({"message": "talk", "correct": [fix]}))
    };
    let wrong = json!({"mark": "wrong", "error": "gap", "note": "lost the sign"});
    correct(wrong.clone());
    assert_eq!(l.outcome("a"), "missed");
    correct(json!({"mark": "right"}));
    assert_eq!(l.outcome("a"), "pass");
    correct(json!({"mark": "right", "source": "open"}));
    assert_eq!(
        l.outcome("a"),
        "practised",
        "they had their notes open after all"
    );
    correct(json!({"mark": "right", "source": "closed"}));
    assert_eq!(l.outcome("a"), "pass");
    let first = l.rows("SELECT mark, outcome FROM answer_items");
    assert_eq!(first, [[json!("right"), json!("pass")]]);
    correct(wrong);
    l.days(1);
    let told = l.starts();
    assert!(
        told.contains("last answer wrong") && told.contains(": lost the sign"),
        "{told}"
    );
}

#[test]
fn a_dispute_is_kept_with_what_was_marked_and_said_until_it_is_looked_at() {
    let l = Lesson::new();
    l.asks(&["a"]);
    l.wait(5);
    let part = json!({"item": "a", "mark": "wrong", "note": "no base case"});
    l.answers(json!({"items": [part], "help": "none", "source": "closed"}));
    let told = l.turn(json!({"message": "talk", "dispute": [{"item": "a"}]}));
    let told = told["disputed"].to_string();
    assert!(
        told.contains("no base case") && told.contains("wrong"),
        "{told}"
    );
    let told = l.turn(json!({"message": "talk", "dispute": [{"item": "nothing"}]}));
    assert!(
        told["warnings"].to_string().contains("was not recorded"),
        "{told}"
    );
}

#[test]
fn a_test_counts_on_the_day_it_was_sat() {
    let l = Lesson::mapped(
        json!({"target": "m", "facts": {"label": "Midterm 1", "at": "2027-01-13 09:00"},
        "items": [{"kind": "task", "title": "one", "ref": "a"}]}),
    );
    let sat = |more: Value| {
        with(
            with(marked("task.a", "wrong"), json!({"kind": "test"})),
            more,
        )
    };
    let send = |more: Value| json!({"message": "answer", "answers": [sat(more)]});
    let refusal = l.refused(send(json!({"test": "midterm 1"})));
    assert!(refusal.contains("after today"), "{refusal}");
    l.days(7);
    let refusal = l.refused(send(json!({"test": "a quiz"})));
    assert!(refusal.contains("sat_on"), "{refusal}");
    let steps = &l.turn(send(json!({"test": "midterm 1"})))["exam_wrapper"]["steps"];
    assert_eq!(
        steps.as_array().map(Vec::len),
        Some(3),
        "what to do about marks lost on a test"
    );
    l.turn(send(json!({"test": "a quiz", "sat_on": "2027-01-15"})));
    let refusal = l.refused(send(json!({"test": "a quiz", "sat_on": "2027-02-15"})));
    assert!(refusal.contains("after today"), "{refusal}");
    let days: Vec<Value> = l.rows("SELECT day FROM answers").concat();
    let sat = |days: u64| {
        json!(
            first_day()
                .checked_add_days(Days::new(days))
                .unwrap()
                .to_string()
        )
    };
    assert_eq!(days, [sat(2), sat(4)]);
}

#[test]
fn a_part_of_the_open_task_takes_its_framing_and_an_answer_to_anything_else_says_its_own() {
    let l = Lesson::new();
    l.teaches(json!({"explained": [], "task": {"ref": "paper", "items": ["a", "b"], "posed": "step_supplied"}}));
    l.wait(5);
    let named =
        |item: &str, reference: &str| with(marked(item, "right"), json!({"ref": reference}));
    let refusal = l.refused(json!({"message": "answer", "answers": [named("c", "other")]}));
    assert!(refusal.contains("the open task is paper"), "{refusal}");
    assert_eq!(l.rows("SELECT 1 FROM answers"), Vec::<Vec<Value>>::new());
    l.turn(
        json!({"message": "answer", "answers": [named("a", "paper.q1"), named("b", "paper.q2")]}),
    );
    assert_eq!([l.outcome("a"), l.outcome("b")], ["practised", "practised"]);
    let refusal = l.refused(
        json!({"message": "answer", "answers": [marked("a", "right"), marked("b", "right")]}),
    );
    assert!(refusal.contains("names its question"), "{refusal}");
}

#[test]
fn a_task_sent_again_is_the_same_task_and_not_an_earlier_showing() {
    let l = Lesson::new();
    l.asks(&["a"]);
    l.days(1);
    l.teaches(with(task(&["a"]), json!({"hinted": []})));
    l.wait(5);
    l.answers(marked("a", "right"));
    assert_eq!(
        l.outcome("a"),
        "pass",
        "set yesterday, repeated today, never taught"
    );
    assert_eq!(l.rows("SELECT count(*) FROM tasks"), [[json!(1)]]);
}

#[test]
fn a_paper_returned_whole_is_marked_question_by_question_and_no_question_twice() {
    let l = Lesson::new();
    l.says("/magnesium:papers");
    l.turn(json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "mocka", "items": ["mean", "mode", "median"], "posed": "as_source"}}}));
    l.replies("Mock A.");
    l.says("Q1: 5, 4 S. Q2: 2 U. Q3: 1 G");
    let part = |reference: &str, item: &str, mark: &str, sure: &str| {
        with(
            marked(item, mark),
            json!({"ref": reference, "confidence": sure}),
        )
    };
    for (answers, why) in [
        (
            [
                part("q1", "mean", "right", "sure"),
                part("q2", "mode", "right", "sure"),
            ],
            "mocka.q1",
        ),
        (
            [
                part("mocka.q1", "mean", "right", "sure"),
                part("mocka.q1 ", "mean", "right", "sure"),
            ],
            "answered twice in one turn",
        ),
    ] {
        let refused = l.refused(json!({"message": "answer", "answers": answers}));
        assert!(refused.contains(why), "{refused}");
    }
    let answers = [
        part("mocka.q1", "mean", "right", "sure"),
        part("mocka.q2", "mode", "wrong", "unsure"),
        with(
            part("mocka.q3", "median", "right", "guess"),
            json!({"posed": "new_setting"}),
        ),
    ];
    l.turn(json!({"message": "answer", "answers": answers}));
    let kept = l.rows("SELECT a.ref, a.confidence, a.posed, m.item, m.outcome FROM answers a JOIN marks m ON m.answer_no = a.answer_no ORDER BY a.answer_no");
    assert_eq!(
        json!(kept),
        json!([
            ["mocka.q1", "sure", "as_source", "mean", "pass"],
            ["mocka.q2", "unsure", "as_source", "mode", "missed"],
            ["mocka.q3", "guess", "new_setting", "median", "pass"]
        ])
    );
    assert_eq!(l.read(&["lesson"])["lesson"]["open_task"], Value::Null);
}

#[test]
fn a_pass_after_a_miss_on_an_earlier_day_says_what_it_answers_and_how_long_it_held() {
    let l = Lesson::new();
    l.answers_alone("a", "wrong");
    l.days(3);
    l.answers_alone("a", "right");
    let attempts = l.read(&["attempts"])["attempts"].clone();
    let receipts: Vec<&str> = attempts
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["receipt"].as_str())
        .collect();
    assert_eq!(receipts.len(), 1, "{attempts}");
    assert!(
        receipts[0].contains("Not right on ") && receipts[0].contains("through the 3 days"),
        "{receipts:?}"
    );
}

#[test]
fn a_mark_lands_on_its_map_item_or_the_turn_is_refused() {
    let l = Lesson::mapped(
        json!({"target": "m", "facts": {"label": "Midterm", "at": "2027-03-01 09:00"},
        "items": [{"kind": "idea", "title": "one", "ref": "a"}]}),
    );
    l.asks(&["outline.a"]);
    l.answers(marked(" outline.a ", "right"));
    assert_eq!(l.outcome("outline.a"), "pass");
    let opening = json!({"ref": "o1", "items": ["outline.typo"], "text": "Find it.", "key": "3"});
    let refused = l.refused(json!({"message": "talk", "opening": [opening]}));
    assert!(refused.contains("outline.typo"), "{refused}");
}
