use super::store;
use super::turn::{self, Committed, SecondItem, SecondMark, TurnRequest};
use chrono::TimeZone;
use rusqlite::Connection;
use serde_json::{Value, json};

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;

fn noon() -> i64 {
    chrono::Local
        .with_ymd_and_hms(2026, 12, 1, 12, 0, 0)
        .unwrap()
        .timestamp_millis()
}

fn say(conn: &mut Connection, n: u32, request: Value, at: i64) -> Committed {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    turn::write(
        conn,
        "claude:lesson",
        &request,
        Some("m".into()),
        &format!("t{n}"),
        Some(&format!("e{n}")),
        false,
        at,
    )
    .unwrap()
}

fn outcome(committed: &Committed, item: &str) -> &'static str {
    let (_, marks) = committed.answer.as_ref().unwrap();
    marks
        .iter()
        .find(|(i, _, _)| i == item)
        .map(|(_, _, o)| o.outcome)
        .unwrap()
}

fn set(item: &str, task: &str) -> Value {
    json!({"message": "explain", "reply": {"explained": [item], "task": {"ref": task, "items": [item], "posed": "as_source"}}})
}

fn right(item: &str) -> Value {
    json!({"message": "answer", "answer": {"items": [{"item": item, "mark": "right"}], "help": "none"}})
}

#[test]
fn explained_in_one_turn_and_answered_in_the_next_is_practice_not_a_pass() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    let answered = say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    assert_eq!(outcome(&answered, "a"), "practised");
}

#[test]
fn a_right_answer_on_a_later_day_waits_for_a_second_marking_that_settles_it() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    say(
        &mut conn,
        3,
        json!({"message": "talk", "reply": {"task": {"ref": "d2", "items": ["a", "b"], "posed": "as_source"}}}),
        noon() + DAY,
    );
    let answered = say(
        &mut conn,
        4,
        json!({"message": "answer", "answer": {"items": [{"item": "a", "mark": "right"}, {"item": "b", "mark": "right"}], "help": "none", "source": "closed"}}),
        noon() + DAY + 5 * MINUTE,
    );
    assert_eq!(outcome(&answered, "a"), "awaiting_second");
    assert_eq!(outcome(&answered, "b"), "awaiting_second");
    let answer = answered.answer.as_ref().unwrap().0.clone();
    let settled = turn::settle(
        &mut conn,
        &SecondMark {
            answer: answer.clone(),
            items: vec![
                SecondItem {
                    item: "a".into(),
                    mark: turn::Mark::Right,
                },
                SecondItem {
                    item: "b".into(),
                    mark: turn::Mark::Partly,
                },
            ],
        },
        noon() + DAY + 9 * MINUTE,
    )
    .unwrap();
    assert_eq!(settled["settled"][0]["outcome"], "pass", "{settled}");
    assert_eq!(settled["settled"][1]["outcome"], "disputed", "{settled}");
    let again = turn::settle(
        &mut conn,
        &SecondMark {
            answer,
            items: vec![SecondItem {
                item: "a".into(),
                mark: turn::Mark::Wrong,
            }],
        },
        noon() + DAY + 10 * MINUTE,
    )
    .unwrap();
    assert_eq!(again["settled"][0]["already"], "pass", "{again}");
}

#[test]
fn help_a_supplied_step_or_an_open_source_is_never_a_pass() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "talk", "reply": {"task": {"ref": "d1", "items": ["a"], "posed": "step_supplied"}}}),
        noon(),
    );
    let stepped = say(&mut conn, 2, right("a"), noon() + DAY);
    assert_eq!(outcome(&stepped, "a"), "practised");
    say(
        &mut conn,
        3,
        json!({"message": "talk", "reply": {"task": {"ref": "d2", "items": ["b"], "posed": "as_source"}}}),
        noon() + 2 * DAY,
    );
    let helped = say(
        &mut conn,
        4,
        json!({"message": "answer", "answer": {"items": [{"item": "b", "mark": "right"}], "help": "hint"}}),
        noon() + 3 * DAY,
    );
    assert_eq!(outcome(&helped, "b"), "helped");
    say(
        &mut conn,
        5,
        json!({"message": "talk", "reply": {"task": {"ref": "d3", "items": ["c"], "posed": "as_source"}}}),
        noon() + 4 * DAY,
    );
    let open = say(
        &mut conn,
        6,
        json!({"message": "answer", "answer": {"items": [{"item": "c", "mark": "right"}], "help": "none", "source": "open"}}),
        noon() + 5 * DAY,
    );
    assert_eq!(outcome(&open, "c"), "practised");
}

#[test]
fn a_test_mark_is_kept_as_a_test_mark_with_its_note() {
    let mut conn = store::in_memory().unwrap();
    let test = say(
        &mut conn,
        1,
        json!({"message": "talk", "answer": {"items": [{"item": "a", "mark": "wrong", "note": "dropped the sign"}], "help": "none", "kind": "test", "test": "Midterm 2"}}),
        noon(),
    );
    assert_eq!(outcome(&test, "a"), "test");
    let note: String = conn
        .query_row("SELECT text FROM notes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(note, "dropped the sign");
}

#[test]
fn the_record_refuses_rewrites_and_deletes() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    say(
        &mut conn,
        2,
        json!({"message": "answer", "answer": {"items": [{"item": "a", "mark": "partly", "note": "stopped at the second step"}], "help": "none"}}),
        noon() + 5 * MINUTE,
    );
    let notes: i64 = conn
        .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(notes, 1);
    for sql in [
        "UPDATE turns SET message = 'talk'",
        "DELETE FROM turns",
        "DELETE FROM answers",
        "UPDATE answer_items SET outcome = 'pass'",
        "UPDATE answer_items SET mark = 'wrong'",
        "DELETE FROM touches",
        "UPDATE tasks SET ref = 'other'",
        "DELETE FROM notes",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql} was allowed");
    }
    let first: i64 = conn
        .query_row(
            "SELECT turn_no FROM turns ORDER BY turn_no LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE turns SET reply_event = 'r1' WHERE turn_no = ?1",
        [first],
    )
    .unwrap();
    assert!(
        conn.execute(
            "UPDATE turns SET reply_event = 'r2' WHERE turn_no = ?1",
            [first]
        )
        .is_err(),
        "a linked reply was relinked"
    );
}

#[test]
fn a_query_can_only_read() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES (1);")
        .unwrap();
    conn.authorizer(Some(super::search::authorize)).unwrap();
    assert!(conn.prepare("SELECT x FROM t").is_ok());
    for sql in [
        "INSERT INTO t VALUES (2)",
        "DELETE FROM t",
        "UPDATE t SET x = 3",
        "ATTACH DATABASE ':memory:' AS other",
        "DROP TABLE t",
        "PRAGMA query_only = 0",
        "CREATE TABLE u(y)",
    ] {
        assert!(conn.prepare(sql).is_err(), "{sql} was allowed");
    }
}

#[test]
fn an_excerpt_cuts_at_characters_whatever_the_case_folding() {
    let text = format!(
        "{}İstanbul ÇALIŞMA ß notes on the rank of a matrix",
        "é".repeat(300)
    );
    let piece = super::search::excerpt(&text, "rank");
    assert!(piece.contains("rank"), "{piece}");
    let piece = super::search::excerpt("İİİİ rank", "İ");
    assert!(piece.starts_with('İ'), "{piece}");
}
