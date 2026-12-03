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

#[test]
fn with_no_course_map_the_tutor_names_items_itself() {
    let unnamed: TurnRequest = serde_json::from_value(
        json!({"message": "answer", "answer": {"items": [], "help": "none"}}),
    )
    .unwrap();
    assert_eq!(
        turn::check_shape(&unnamed),
        Err(turn::NAME_ITEMS.to_owned())
    );
    let own: TurnRequest = serde_json::from_value(right("variance-definition")).unwrap();
    let empty = std::collections::BTreeMap::new();
    let mut mapped = std::collections::BTreeMap::new();
    mapped.insert("l4.3".to_owned(), "Variance".to_owned());
    let check = |items| {
        turn::check_items(
            &own,
            &turn::Validation {
                items,
                targets: &[],
            },
        )
    };
    assert!(check(None).is_ok());
    assert!(check(Some(&empty)).is_ok());
    assert!(check(Some(&mapped)).is_err());
    let conn = store::in_memory().unwrap();
    let lines = super::facts::state_lines(&conn, None, Some("test-1"), noon());
    assert!(lines.iter().any(|line| line == super::facts::OWN_IDS));
}

fn fresh(item: &str) -> Value {
    json!({"message": "answer", "answer": {"items": [{"item": item, "mark": "right"}], "help": "none", "posed": "as_source"}})
}

fn correct(answer: &str, item: &str, mark: &str) -> Value {
    json!({"message": "talk", "correct": [{"answer": answer, "item": item, "mark": mark, "note": "the sum was 34, not 35"}]})
}

fn marks_of(conn: &Connection, answer: &str, item: &str) -> (String, String) {
    conn.query_row(
        "SELECT m.mark, m.outcome FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE a.answer_id = ?1 AND m.item = ?2",
        [answer, item],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn second(conn: &mut Connection, answer: &str, item: &str, mark: turn::Mark, at: i64) -> Value {
    turn::settle(
        conn,
        &SecondMark {
            answer: answer.into(),
            items: vec![SecondItem {
                item: item.into(),
                mark,
            }],
        },
        at,
    )
    .unwrap()
}

#[test]
fn a_pass_the_tutor_finds_was_marked_wrongly_is_withdrawn_by_a_correction() {
    let mut conn = store::in_memory().unwrap();
    let answered = say(&mut conn, 1, fresh("mean"), noon());
    let answer = answered.answer.as_ref().unwrap().0.clone();
    second(
        &mut conn,
        &answer,
        "mean",
        turn::Mark::Right,
        noon() + MINUTE,
    );
    assert_eq!(marks_of(&conn, &answer, "mean").1, "pass");
    let corrected = say(
        &mut conn,
        2,
        correct(&answer, "mean", "partly"),
        noon() + 5 * MINUTE,
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "missed");
    assert_eq!(
        marks_of(&conn, &answer, "mean"),
        ("partly".to_owned(), "missed".to_owned())
    );
    let first: String = conn
        .query_row(
            "SELECT mark FROM answer_items WHERE item = 'mean'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(first, "right");
    let request: TurnRequest = serde_json::from_value(correct(&answer, "mean", "wrong")).unwrap();
    let again = turn::write(
        &mut conn,
        "claude:lesson",
        &request,
        None,
        "t3",
        Some("e3"),
        false,
        noon() + 6 * MINUTE,
    );
    assert!(again.is_err_and(|e| e.contains("corrected once already")));
    assert!(
        conn.execute("UPDATE corrections SET mark = 'right'", [])
            .is_err()
    );
    assert!(
        conn.execute("UPDATE corrections SET outcome = 'pass'", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM corrections", []).is_err());
}

#[test]
fn a_wrong_mark_corrected_to_right_waits_for_a_second_marking_or_meets_the_one_given() {
    let mut conn = store::in_memory().unwrap();
    let missed = say(
        &mut conn,
        1,
        json!({"message": "answer", "answer": {"items": [{"item": "a", "mark": "wrong"}, {"item": "b", "mark": "partly"}], "help": "none", "posed": "as_source"}}),
        noon(),
    );
    let answer = missed.answer.as_ref().unwrap().0.clone();
    let corrected = say(
        &mut conn,
        2,
        correct(&answer, "a", "right"),
        noon() + MINUTE,
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "awaiting_second");
    let settled = second(
        &mut conn,
        &answer,
        "a",
        turn::Mark::Right,
        noon() + 2 * MINUTE,
    );
    assert_eq!(settled["settled"][0]["outcome"], "pass", "{settled}");
    assert_eq!(marks_of(&conn, &answer, "a").1, "pass");

    let mut conn = store::in_memory().unwrap();
    let answered = say(&mut conn, 1, fresh("c"), noon());
    let answer = answered.answer.as_ref().unwrap().0.clone();
    second(&mut conn, &answer, "c", turn::Mark::Partly, noon() + MINUTE);
    assert_eq!(marks_of(&conn, &answer, "c").1, "disputed");
    let agreed = say(
        &mut conn,
        2,
        correct(&answer, "c", "partly"),
        noon() + 2 * MINUTE,
    );
    assert_eq!(agreed.corrected[0].outcome.outcome, "missed");
}
