use crate::support::lesson::{Lesson, course, marked, with};
use serde_json::{Value, json};

const GOES_ON: &str = "This lesson goes on from an earlier conversation";
const TAKES: usize = 10_000;

fn drills() -> Lesson {
    let mut l = course(40, &[("idea", "d1"), ("idea", "d2")], json!({}));
    l.opens_the_window();
    l
}

fn before_the_break() -> Lesson {
    let l = drills();
    l.says("/magnesium:learn the drills");
    let opening = json!({"ref": "Q1", "items": ["outline.d1"], "text": "Solve 2x + 1 = 7.",
        "key": "x = 3, by taking 1 and halving", "check_expr": "3"});
    let task = json!({"ref": "Q1", "items": ["outline.d1"], "posed": "as_source"});
    let reply = json!({"explained": [], "task": task});
    l.turn(json!({"message": "talk", "opening": [opening], "reply": reply}));
    l.replies("Q1. Solve $2x + 1 = 7$. Show each step.");
    l.says("can I divide first?\n\n(Study window)");
    l.teaches(json!({"explained": []}));
    l.replies("You can, if you divide every term.");
    l
}

fn right() -> Value {
    json!({"items": [{"item": "outline.d1", "mark": "right"}], "help": "none", "expr": "3"})
}

fn in_order(told: &str, parts: &[&str]) {
    let mut from = 0;
    for part in parts {
        let found = told[from..].find(part);
        from += found.unwrap_or_else(|| panic!("{part:?} is missing or out of place: {told}"));
    }
}

#[test]
fn a_new_conversation_is_handed_the_open_task_its_key_and_what_was_said_and_only_once() {
    let l = before_the_break();
    l.days(1);
    l.moves_to("second");
    let start = l.starts();
    assert!(start.contains("Target: Midterm (m)"), "{start}");
    assert!(
        !start.contains("Solve $2x"),
        "it comes with the message: {start}"
    );
    let handed = l.says("x = 3\n\n(Study window)\nConfidence: sure\nSource: closed");
    in_order(
        &handed,
        &[
            "call turn once",
            GOES_ON,
            "The open task is Q1 (outline.d1)",
            "set yesterday",
            "by taking 1 and halving (its check expects 3)",
            "Solve $2x + 1 = 7$.",
            "can I divide first?",
            "if you divide every term",
        ],
    );
    for left_out in [
        "/magnesium:learn the drills",
        "NOT ON THE RECORD",
        "Confidence: sure",
    ] {
        assert!(!handed.contains(left_out), "{left_out}: {handed}");
    }
    let told = l.answers(right());
    assert!(
        told["guidance"].as_str().unwrap().starts_with("# Lesson"),
        "{told}"
    );
    assert_eq!(told["state"], Value::Null, "the start said it: {told}");
    assert_eq!(l.outcome("outline.d1"), "pass");
    l.replies("Right.");
    let next = l.says("next\n\n(Study window)");
    assert!(!next.contains(GOES_ON), "{next}");
    let told = l.turn(json!({"message": "talk"}));
    assert_eq!(
        (&told["guidance"], &told["state"]),
        (&Value::Null, &Value::Null)
    );
    let threads = l.rows("SELECT count(DISTINCT thread) FROM turns");
    assert_eq!(threads[0][0], 1, "one lesson");
}

#[test]
fn an_answer_never_marked_is_handed_over_and_counts_for_the_day_it_was_sent() {
    let l = before_the_break();
    let sent =
        "x = 3, I halved\n\n(Study window)\nSent as: answer\nConfidence: sure\nSource: closed";
    l.says(sent);
    let day = l.today().to_string();
    l.days(1);
    l.moves_to("second");
    let handed = l.says("did you get my answer?\n\n(Study window)");
    in_order(
        &handed,
        &[
            "confidence sure, source closed, NOT ON THE RECORD YET]",
            "x = 3, I halved",
        ],
    );
    l.answers(right());
    let kept = l.rows("SELECT day, confidence, source FROM answers");
    assert_eq!(kept, [[json!(day), json!("sure"), json!("closed")]]);
    assert_eq!(l.outcome("outline.d1"), "pass");
    l.replies("Yes, and it is right.");
    l.moves_to("third");
    let handed = l.says("go on\n\n(Study window)");
    assert!(
        handed.contains(GOES_ON) && !handed.contains("NOT ON THE RECORD"),
        "{handed}"
    );
}

#[test]
fn a_lesson_with_no_task_open_says_so_and_never_hands_over_another_lessons_task() {
    let l = drills();
    l.says("/magnesium:learn the drills");
    l.teaches(json!({"explained": []}));
    l.replies("Dividing undoes multiplying.");
    let other = Lesson::beside(&l, "other");
    other.says("/magnesium:learn drill two");
    let task = json!({"ref": "OTHER", "items": ["outline.d2"], "posed": "as_source", "text": "Solve 3x = 12."});
    other.teaches(json!({"explained": [], "task": task}));
    other.replies("OTHER. Solve 3x = 12.");
    l.days(1);
    l.moves_to("second");
    let handed = l.says("can we go on?\n\n(Study window)");
    in_order(
        &handed,
        &[GOES_ON, "No task is open.", "Dividing undoes multiplying."],
    );
    assert!(
        !handed.contains("OTHER") && !handed.contains("3x = 12"),
        "{handed}"
    );
}

#[test]
fn a_name_used_again_never_brings_the_key_or_the_check_of_the_question_before_it() {
    let next = |item: &str, posed: &str, key: Option<&str>| {
        let l = before_the_break();
        l.says("x = 3");
        let task = json!({"ref": "Q1", "items": [item], "posed": posed});
        let mut request = json!({"message": "answer", "answers": [right()], "reply": {"explained": [], "task": task}});
        if let Some(key) = key {
            request["opening"] =
                json!([{"ref": "q1", "items": [item], "text": "Solve 3x = 12.", "key": key}]);
        }
        l.turn(request);
        l.replies("Right. Q1. Solve $3x = 12$.");
        l.moves_to("second");
        let handed = l.says("x = 4\n\n(Study window)");
        let told = l.turn(json!({"message": "answer", "answers": [with(right(), json!({"items": [{"item": item, "mark": "right"}], "expr": "4"}))]}));
        let first = handed.contains("by taking 1 and halving") || handed.contains("expects 3");
        (
            first,
            handed.contains("THE SECOND KEY"),
            told["recheck"].is_string(),
        )
    };
    assert_eq!(
        next("outline.d2", "as_source", Some("THE SECOND KEY")),
        (false, true, false)
    );
    assert_eq!(next("outline.d2", "as_source", None), (false, false, false));
    assert_eq!(
        next("outline.d1", "new_setting", None),
        (false, false, false)
    );
    assert_eq!(
        next("outline.d1", "as_source", None),
        (true, false, true),
        "set again, it keeps its own"
    );
}

#[test]
fn the_largest_lesson_is_handed_over_whole_enough_and_within_what_claude_code_takes() {
    for unit in ["a", "\u{1D6FC}", "\u{1F469}\u{200D}\u{1F52C}"] {
        let filled = |bytes: usize| unit.repeat(bytes / unit.len());
        let l = Lesson::in_the_window();
        l.says("/magnesium:learn the drills");
        let opening = |n: usize| json!({"ref": format!("Paper {n}"), "items": ["a"], "text": filled(1900), "key": format!("KEY-{n} {}", filled(3900))});
        let openings: Vec<Value> = (0..12).map(opening).collect();
        let task = json!({"ref": "Paper", "items": ["a"], "posed": "as_source"});
        l.turn(json!({"message": "talk", "opening": openings, "reply": {"explained": [], "task": task}}));
        l.replies(&format!("{}\n\nWHAT IS ASKED?", filled(60_000)));
        for n in 0..6 {
            l.says(&format!("marked {n} {}", filled(3_000)));
            l.turn(json!({"message": "question", "reply": {"explained": []}}));
            l.replies(&format!("{} HINT {n}?", filled(9_000)));
        }
        for n in 0..7 {
            l.says(&format!("UNMARKED-{n} {}", filled(40_000)));
        }
        l.days(1);
        l.moves_to("second");
        let handed = l.says("here is my answer\n\n(Study window)");
        let units = handed.encode_utf16().count();
        assert!(units <= TAKES, "{units}");
        in_order(
            &handed,
            &[
                "call turn once",
                GOES_ON,
                "The open task is Paper",
                "KEY-0 ",
                "WHAT IS ASKED?",
                "UNMARKED-6 ",
            ],
        );
        for part in [
            "HINT 5?",
            "UNMARKED-3 ",
            "left out for room, 3 NOT ON THE RECORD YET: record read from ",
        ] {
            assert!(handed.contains(part), "{part}: {handed}");
        }
    }
}

#[test]
fn a_compaction_gives_a_conversation_its_open_task_back() {
    let l = before_the_break();
    let told = l.compacts();
    assert!(
        told.contains("load it with context") && told.contains("Solve $2x + 1 = 7$."),
        "{told}"
    );
    l.says("x = 3\n\n(Study window)\nSource: closed");
    let answer = with(marked("outline.d1", "right"), json!({"expr": "4"}));
    let told = l.answers(answer);
    assert!(
        told["recheck"].as_str().unwrap().contains("expected 3"),
        "{told}"
    );
}
