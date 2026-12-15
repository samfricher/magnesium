use std::collections::BTreeMap;

use chrono::TimeZone;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{block_minutes, overrun, read};
use crate::course_map::{PlanBlock, PlanFacts};
use crate::record::store;
use crate::record::turn::{self, Row, TurnRequest};

const MINUTE: i64 = 60 * 1000;

fn noon() -> i64 {
    chrono::Local
        .with_ymd_and_hms(2026, 12, 1, 12, 0, 0)
        .unwrap()
        .timestamp_millis()
}

fn say(conn: &mut Connection, n: u32, request: Value, at: i64) {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = Row::New {
        id: &id,
        target: Some("m".into()),
        learner_event: Some(&event),
        reported: false,
    };
    turn::write(
        conn,
        "claude:lesson",
        &turn::checked(&request).unwrap(),
        row,
        turn::Said::default(),
        at,
    )
    .unwrap();
}

fn block(n: i64, minutes: i64, items: &[&str]) -> PlanBlock {
    PlanBlock {
        n,
        title: format!("Section {n}"),
        minutes: Some(minutes),
        items: items.iter().map(|i| (*i).to_owned()).collect(),
    }
}

fn two_blocks() -> PlanFacts {
    PlanFacts::of_blocks(vec![
        block(1, 10, &["task.d1", "a", "b"]),
        block(2, 10, &["task.d2", "c"]),
    ])
}

fn set(task: &str, items: &[&str]) -> Value {
    json!({"message": "talk", "reply": {"explained": [], "task": {"ref": task, "items": items, "posed": "as_source"}}})
}

fn answer(item: &str, mark: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed"}]})
}

fn talk() -> Value {
    json!({"message": "talk"})
}

#[test]
fn the_minutes_before_an_answer_go_to_the_block_whose_items_it_answered() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("task.d1", &["a", "b"]), noon());
    say(&mut conn, 2, answer("a", "right"), noon() + 6 * MINUTE);
    say(
        &mut conn,
        3,
        set("task.d2", &["c"]),
        noon() + 6 * MINUTE + 1,
    );
    say(&mut conn, 4, answer("c", "wrong"), noon() + 15 * MINUTE);
    assert_eq!(
        block_minutes(&conn, &two_blocks(), 0),
        BTreeMap::from([(1, 6), (2, 8)])
    );
    assert_eq!(
        block_minutes(&conn, &two_blocks(), noon() + 6 * MINUTE),
        BTreeMap::from([(1, 0), (2, 8)]),
        "minutes are counted from when the schedule was last written"
    );
}

#[test]
fn a_message_with_no_answer_counts_for_the_block_of_the_open_task_or_of_what_was_explained() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("task.d1", &["a"]), noon());
    say(&mut conn, 2, talk(), noon() + 4 * MINUTE);
    say(
        &mut conn,
        3,
        json!({"message": "question", "reply": {"explained": ["c"]}}),
        noon() + 7 * MINUTE,
    );
    assert_eq!(
        block_minutes(&conn, &two_blocks(), 0),
        BTreeMap::from([(1, 4), (2, 3)])
    );
}

#[test]
fn a_long_silence_and_the_time_after_a_sitting_ends_are_not_counted() {
    let mut conn = store::in_memory().unwrap();
    let mut at = noon();
    say(&mut conn, 1, set("task.d1", &["a"]), at);
    at += 5 * MINUTE;
    say(&mut conn, 2, talk(), at);
    at += 200 * MINUTE;
    say(&mut conn, 3, talk(), at);
    at += 4 * MINUTE;
    say(
        &mut conn,
        4,
        json!({"message": "talk", "end_sitting": true}),
        at,
    );
    at += 30 * MINUTE;
    say(&mut conn, 5, talk(), at);
    at += 3 * MINUTE;
    say(&mut conn, 6, talk(), at);
    assert_eq!(
        block_minutes(&conn, &two_blocks(), 0),
        BTreeMap::from([(1, 12)])
    );
}

#[test]
fn a_planning_run_is_asked_for_at_twice_a_blocks_minutes_and_once_a_sitting() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("task.d1", &["a"]), noon());
    say(&mut conn, 2, talk(), noon() + 19 * MINUTE);
    let mut facts = two_blocks();
    assert!(
        overrun(&conn, "m", &facts, noon() + 19 * MINUTE).is_none(),
        "nineteen minutes on a ten-minute block is not twice"
    );
    say(&mut conn, 3, talk(), noon() + 21 * MINUTE);
    let now = noon() + 21 * MINUTE;
    let (brief, why) = overrun(&conn, "m", &facts, now).unwrap();
    assert_eq!(
        why,
        "block 1, Section 1, was planned for 10 minutes and has taken about 21"
    );
    assert!(
        brief.starts_with("Re-plan m: block 1, Section 1"),
        "{brief}"
    );
    assert!(
        brief.contains("block 1 21 of 10; block 2 0 of 10"),
        "{brief}"
    );
    assert!(
        brief.contains("Keep a task for every form not tried yet"),
        "{brief}"
    );

    facts.replan_asked_ms = Some(noon() + 20 * MINUTE);
    assert!(
        overrun(&conn, "m", &facts, now).is_none(),
        "asked once this sitting already"
    );
    facts.replan_asked_ms = Some(noon() - 600 * MINUTE);
    assert!(
        overrun(&conn, "m", &facts, now).is_some(),
        "asked in an earlier sitting and still not rewritten"
    );
    facts.past = true;
    assert!(
        overrun(&conn, "m", &facts, now).is_none(),
        "no new plan for a test already sat"
    );
    facts.past = false;
    facts.written_ms = None;
    assert!(overrun(&conn, "m", &facts, now).is_none());
}

#[test]
fn a_slip_clears_no_pass_for_the_plan_and_a_gap_does() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("task.d1", &["a"]), noon());
    say(&mut conn, 2, answer("a", "right"), noon() + 5 * MINUTE);
    assert_eq!(read(&conn, None).latest["a"], (true, noon() + 5 * MINUTE));
    let missed = |error: &str| {
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "wrong", "error": error}],
               "posed": "as_source", "help": "none", "source": "closed"}]})
    };
    say(&mut conn, 3, missed("slip"), noon() + 9 * MINUTE);
    let evidence = read(&conn, None);
    assert_eq!(
        evidence.latest["a"],
        (true, noon() + 5 * MINUTE),
        "a slip is the right method with an arithmetic error: the pass stands, so a skipped task stays skipped"
    );
    assert_eq!(evidence.marked["a"], noon() + 9 * MINUTE);
    say(&mut conn, 4, missed("gap"), noon() + 12 * MINUTE);
    assert_eq!(read(&conn, None).latest["a"], (false, noon() + 12 * MINUTE));
}

#[test]
fn the_latest_mark_on_an_item_decides_and_practice_changes_nothing() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("task.d1", &["a", "b"]), noon());
    say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}, {"item": "b", "mark": "wrong"}],
               "help": "none", "source": "closed"}]}),
        noon() + 5 * MINUTE,
    );
    let evidence = read(&conn, None);
    assert_eq!(evidence.latest["a"], (true, noon() + 5 * MINUTE));
    assert_eq!(evidence.latest["b"], (false, noon() + 5 * MINUTE));
    assert_eq!(evidence.answered["task.d1"], noon() + 5 * MINUTE);
    say(
        &mut conn,
        3,
        json!({"message": "answer", "answers": [{"items": [{"item": "b", "mark": "right"}],
               "posed": "as_source", "help": "none", "source": "closed"}]}),
        noon() + 8 * MINUTE,
    );
    let evidence = read(&conn, None);
    assert_eq!(
        evidence.latest["b"],
        (false, noon() + 5 * MINUTE),
        "a right answer just after the miss is practice, not a pass"
    );
    assert_eq!(evidence.marked["b"], noon() + 8 * MINUTE);
    let without = read(&conn, Some(2));
    assert!(
        !without.latest.contains_key("a"),
        "the turn left out is not read"
    );
}
