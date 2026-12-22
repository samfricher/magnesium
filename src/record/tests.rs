use super::store;
use super::turn::{self, Committed, Row, TurnRequest};
use chrono::TimeZone;
use rusqlite::Connection;
use serde_json::{Value, json};

pub(super) const MINUTE: i64 = 60 * 1000;
pub(super) const DAY: i64 = 24 * 60 * MINUTE;

pub(super) fn noon() -> i64 {
    chrono::Local
        .with_ymd_and_hms(2026, 12, 1, 12, 0, 0)
        .unwrap()
        .timestamp_millis()
}

pub(super) fn say(conn: &mut Connection, n: u32, request: Value, at: i64) -> Committed {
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
    .unwrap()
}

fn outcome(committed: &Committed, item: &str) -> &'static str {
    committed.answers[0]
        .marks
        .iter()
        .find(|(i, _, _, _)| i == item)
        .map(|(_, _, o, _)| o.outcome)
        .unwrap()
}

pub(super) fn set(item: &str, task: &str) -> Value {
    json!({"message": "explain", "reply": {"explained": [item], "task": {"ref": task, "items": [item], "posed": "as_source"}}})
}

pub(super) fn right(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed"}]})
}

#[test]
fn explained_in_one_turn_and_answered_in_the_next_is_practice_not_a_pass() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    let answered = say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    assert_eq!(outcome(&answered, "a"), "practised");
}

#[test]
fn practice_on_the_day_an_item_was_shown_is_no_review_for_the_forecast() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    let same_day = say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    assert_eq!(outcome(&same_day, "a"), "practised");
    say(&mut conn, 3, set("a", "d2"), noon() + DAY - 2 * 60 * MINUTE);
    let too_soon = say(&mut conn, 4, right("a"), noon() + DAY);
    assert_eq!(outcome(&too_soon, "a"), "practised");
    let reviews = |conn: &Connection, now: i64| {
        let events = super::state::events(conn, now);
        super::fit::reviews(&events["a"])
            .iter()
            .map(|(review, _, _)| (review.rating, review.delta_t))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        reviews(&conn, noon() + DAY),
        [],
        "neither a same-day answer nor one under six hours after a showing is a check"
    );

    say(&mut conn, 5, set("a", "d3"), noon() + 2 * DAY);
    let passed = say(
        &mut conn,
        6,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed"}]}),
        noon() + 3 * DAY,
    );
    assert_eq!(outcome(&passed, "a"), "pass");
    assert_eq!(
        reviews(&conn, noon() + 3 * DAY),
        [(3, 0.0)],
        "the first pass is the first review"
    );
}

#[test]
fn a_right_answer_on_a_later_day_is_a_pass_in_the_same_turn() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    say(
        &mut conn,
        3,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d2", "items": ["a", "b"], "posed": "as_source"}}}),
        noon() + DAY,
    );
    let answered = say(
        &mut conn,
        4,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}, {"item": "b", "mark": "right"}], "help": "none", "source": "closed"}]}),
        noon() + DAY + 5 * MINUTE,
    );
    assert_eq!(outcome(&answered, "a"), "pass");
    assert_eq!(outcome(&answered, "b"), "pass");
    let answer = answered.answers[0].id.clone();
    assert_eq!(marks_of(&conn, &answer, "a").1, "pass");
    assert!(
        conn.execute("UPDATE answer_items SET outcome = 'missed'", [])
            .is_err()
    );
    assert!(
        conn.execute("UPDATE answer_items SET outcome = 'pass'", [])
            .is_err()
    );
}

#[test]
fn help_a_supplied_step_or_an_open_source_is_never_a_pass() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d1", "items": ["a"], "posed": "step_supplied"}}}),
        noon(),
    );
    let stepped = say(&mut conn, 2, right("a"), noon() + DAY);
    assert_eq!(outcome(&stepped, "a"), "practised");
    say(
        &mut conn,
        3,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d2", "items": ["b"], "posed": "as_source"}}}),
        noon() + 2 * DAY,
    );
    let helped = say(
        &mut conn,
        4,
        json!({"message": "answer", "answers": [{"items": [{"item": "b", "mark": "right"}], "help": "hint", "source": "closed"}]}),
        noon() + 3 * DAY,
    );
    assert_eq!(outcome(&helped, "b"), "helped");
    say(
        &mut conn,
        5,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d3", "items": ["c"], "posed": "as_source"}}}),
        noon() + 4 * DAY,
    );
    let open = say(
        &mut conn,
        6,
        json!({"message": "answer", "answers": [{"items": [{"item": "c", "mark": "right"}], "help": "none", "source": "open"}]}),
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
        json!({"message": "talk", "answers": [{"items": [{"item": "a", "mark": "wrong", "note": "dropped the sign"}], "help": "none", "kind": "test", "test": "Midterm 2", "sat_on": "2026-12-01"}]}),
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
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "partly", "note": "stopped at the second step"}], "help": "none", "source": "closed"}]}),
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
        json!({"message": "answer", "answers": [{"items": [], "help": "none", "source": "closed"}]}),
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
                kept: None,
            },
        )
    };
    assert!(check(None).is_ok());
    assert!(check(Some(&empty)).is_ok());
    assert!(check(Some(&mapped)).is_err());
    let conn = store::in_memory().unwrap();
    let lines = super::facts::state_lines(&conn, None, None, Some("test-1"), noon(), Some(false));
    assert!(lines.iter().any(|line| line == super::facts::OWN_IDS));
}

fn fresh(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]})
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

fn sent(conn: &mut Connection, n: u32, request: Value, at: i64) -> Result<Committed, String> {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = Row::New {
        id: &id,
        target: None,
        learner_event: Some(&event),
        reported: false,
    };
    turn::write(
        conn,
        "claude:lesson",
        &turn::checked(&request)?,
        row,
        turn::Said::default(),
        at,
    )
}

#[test]
fn a_turn_the_disk_has_no_room_for_leaves_no_part_of_itself_and_can_be_sent_again() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    let rows = |conn: &Connection| -> Vec<i64> {
        ["turns", "answers", "answer_items", "notes", "tasks"]
            .iter()
            .map(|table| {
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                    .unwrap()
            })
            .collect()
    };
    let before = rows(&conn);
    let room = |conn: &Connection, pages: i64| {
        conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    let pages: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    let items = |n: std::ops::Range<u32>| {
        n.map(|i| json!({"item": format!("item-{i}"), "mark": "wrong", "note": "x".repeat(150)}))
            .collect::<Vec<_>>()
    };
    let answer = json!({"message": "answer", "answers": [
        {"items": items(0..12), "help": "none", "source": "closed"}]});
    room(&conn, pages);
    let refused = sent(&mut conn, 2, answer.clone(), noon() + 5 * MINUTE)
        .err()
        .unwrap();
    assert!(refused.contains("full"), "{refused}");
    assert_eq!(rows(&conn), before);
    room(&conn, pages + 1000);
    sent(&mut conn, 2, answer, noon() + 5 * MINUTE).unwrap();
    assert_eq!(rows(&conn)[2], before[2] + 12);
}

#[test]
fn a_pass_the_tutor_finds_was_marked_wrongly_is_withdrawn_by_a_correction() {
    let mut conn = store::in_memory().unwrap();
    let answered = say(&mut conn, 1, fresh("mean"), noon());
    let answer = answered.answers[0].id.clone();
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
fn a_correction_always_takes_effect_and_the_latest_one_stands() {
    let mut conn = store::in_memory().unwrap();
    let missed = say(
        &mut conn,
        1,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "wrong"}, {"item": "b", "mark": "partly"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon(),
    );
    let answer = missed.answers[0].id.clone();
    let corrected = say(
        &mut conn,
        2,
        correct(&answer, "a", "right"),
        noon() + MINUTE,
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "pass");
    assert_eq!(
        marks_of(&conn, &answer, "a"),
        ("right".to_owned(), "pass".to_owned())
    );
    let again = sent(
        &mut conn,
        3,
        correct(&answer, "a", "partly"),
        noon() + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(again.corrected[0].outcome.outcome, "missed");
    assert_eq!(
        marks_of(&conn, &answer, "a"),
        ("partly".to_owned(), "missed".to_owned())
    );
    let kept: i64 = conn
        .query_row(
            "SELECT count(*) FROM corrections WHERE item = 'a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 2);
    assert_eq!(marks_of(&conn, &answer, "b").1, "missed");
    let unknown = sent(
        &mut conn,
        4,
        correct(&answer, "z", "right"),
        noon() + 3 * MINUTE,
    );
    assert!(unknown.is_err_and(|e| e.contains("did not use z")));
}

#[test]
fn a_mark_the_learner_disputes_is_recorded_whether_or_not_it_is_corrected() {
    let mut conn = store::in_memory().unwrap();
    let missed = say(
        &mut conn,
        1,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "wrong", "note": "sign of the exponent"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon(),
    );
    let answer = missed.answers[0].id.clone();
    let disputed = say(
        &mut conn,
        2,
        json!({"message": "talk", "dispute": [{"item": "a"}]}),
        noon() + MINUTE,
    );
    assert_eq!(disputed.disputed.len(), 1);
    assert_eq!(disputed.disputed[0].answer, answer);
    assert_eq!(disputed.disputed[0].mark, "wrong");
    assert_eq!(
        disputed.disputed[0].note.as_deref(),
        Some("sign of the exponent")
    );
    let result = super::facts::result(
        &conn,
        None,
        &disputed,
        &serde_json::from_value(json!({"message": "talk", "dispute": [{"item": "a"}]})).unwrap(),
        noon() + MINUTE,
    );
    assert!(
        result["disputed"]["marks"][0].as_str().is_some_and(
            |line| line.contains("marked wrong") && line.contains("sign of the exponent")
        ),
        "{result}"
    );
    assert_eq!(marks_of(&conn, &answer, "a").1, "missed");
    let from_window = turn::said_in(&format!(
        "I think the mark on the exponent rule is wrong.\n\nMark disputed: {answer}:a"
    ));
    assert_eq!(from_window.disputes.len(), 1);
    let request: TurnRequest = serde_json::from_value(
        json!({"message": "talk", "correct": [{"answer": answer, "item": "a", "mark": "right"}]}),
    )
    .unwrap();
    let row = Row::New {
        id: &crate::ids::TurnId::parse("t3").unwrap(),
        target: None,
        learner_event: Some("e3"),
        reported: false,
    };
    let clicked = turn::write(
        &mut conn,
        "claude:lesson",
        &turn::checked(&request).unwrap(),
        row,
        from_window,
        noon() + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(clicked.disputed.len(), 1);
    assert_eq!(clicked.corrected[0].outcome.outcome, "pass");
    let (disputes, corrections): (i64, i64) = conn
        .query_row(
            "SELECT (SELECT count(*) FROM disputes), (SELECT count(*) FROM corrections)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((disputes, corrections), (2, 1));
    assert!(conn.execute("DELETE FROM disputes", []).is_err());
    assert!(conn.execute("UPDATE disputes SET item = 'b'", []).is_err());
    let nothing = say(
        &mut conn,
        4,
        json!({"message": "talk", "dispute": [{"item": "never-marked"}]}),
        noon() + 3 * MINUTE,
    );
    assert!(nothing.disputed.is_empty());
    assert!(nothing.warnings[0].contains("no answer marked on it"));
}

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_record_whose_tasks_say_how_their_key_was_checked_still_opens_and_keeps_it() {
    let root = std::env::temp_dir().join(crate::ids::new_id("keys-test").unwrap());
    std::fs::create_dir_all(root.join(".magnesium")).unwrap();
    let _folder = Folder(root.clone());
    let workspace = crate::workspace::Workspace::discover(&root)
        .unwrap()
        .unwrap();
    let old = r#"{"message":"talk","reply":{"explained":[],"task":{"ref":"d1","items":["a"],"posed":"as_source","key":"computed","receipt":"cmp_0000000000000001"}}}"#;
    {
        let conn = store::open(&workspace).unwrap();
        conn.execute(
            "INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES (1, 't0', 'claude:lesson', ?1, '2026-12-01', 'talk', ?2)",
            rusqlite::params![noon() - MINUTE, old],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO tasks(task_no, turn_no, thread, ref, posed, key) VALUES (1, 1, 'claude:lesson', 'd1', 'as_source', 'computed');
             INSERT INTO task_items(task_no, item) VALUES (1, 'a');
             INSERT INTO computes(receipt, at_ms) VALUES ('cmp_0000000000000001', 1000);",
        )
        .unwrap();
    }
    let read = store::open_read(&workspace).unwrap().unwrap();
    assert_eq!(
        super::facts::open_task(&read, "claude:lesson")
            .as_deref()
            .map(|t| t.contains("d1")),
        Some(true)
    );
    drop(read);
    let mut conn = store::open(&workspace).unwrap();
    let answered = say(&mut conn, 2, right("a"), noon());
    assert!(answered.warnings.is_empty(), "{:?}", answered.warnings);
    say(&mut conn, 3, task_only("a", "d2"), noon() + MINUTE);
    let keys: Vec<(String, Option<String>, Option<i64>)> = conn
        .prepare("SELECT ref, key, closed_turn FROM tasks ORDER BY task_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(
        keys,
        vec![
            ("d1".to_owned(), Some("computed".to_owned()), Some(2)),
            ("d2".to_owned(), None, None),
        ]
    );
    let kept: String = conn
        .query_row("SELECT record_json FROM turns WHERE turn_no = 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(kept, old);
    for refused in [
        "UPDATE tasks SET key = 'written' WHERE ref = 'd1'",
        "UPDATE tasks SET key = 'computed' WHERE ref = 'd2'",
        "DELETE FROM computes",
        "UPDATE computes SET at_ms = 0",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
}

#[test]
fn a_task_that_still_says_how_its_key_was_checked_is_refused_naming_the_field() {
    for field in [
        json!({"key": "computed"}),
        json!({"receipt": "cmp_0000000000000001"}),
    ] {
        let mut task = json!({"ref": "d1", "items": ["a"], "posed": "as_source"});
        let name = field.as_object().unwrap().keys().next().unwrap().clone();
        task[&name] = field[&name].clone();
        let refused = serde_json::from_value::<TurnRequest>(
            json!({"message": "talk", "reply": {"explained": [], "task": task}}),
        )
        .unwrap_err()
        .to_string();
        assert!(
            refused.contains(&format!("unknown field `{name}`")),
            "{refused}"
        );
    }
}

#[test]
fn a_record_made_with_second_markings_is_decided_by_the_tutors_mark_and_keeps_every_row() {
    let conn = store::in_memory_as_first_made().unwrap();
    conn.execute_batch(
        "INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES
           (1, 't1', 'claude:lesson', 1000, '2026-12-01', 'answer', '{}'),
           (2, 't2', 'claude:lesson', 2000, '2026-12-01', 'talk', '{}');
         INSERT INTO tasks(task_no, turn_no, thread, ref, posed) VALUES (1, 1, 'claude:lesson', 'd1', 'as_source');
         INSERT INTO answers(answer_no, answer_id, turn_no, kind, posed, help, at_ms, day) VALUES
           (1, 'a1', 1, 'practice', 'as_source', 'none', 1000, '2026-12-01');
         INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES
           (1, 'waiting', 'right', 'awaiting_second', 'from a blank page, never shown or asked before'),
           (1, 'argued', 'right', 'disputed', 'marked right, a second marking found partly: no pass'),
           (1, 'agreed', 'right', 'pass', 'from a blank page; a second marking agreed'),
           (1, 'fixed', 'right', 'pass', 'from a blank page; a second marking agreed'),
           (1, 'lost', 'wrong', 'missed', 'wrong');
         INSERT INTO second_marks(answer_no, item, mark, at_ms) VALUES (1, 'argued', 'partly', 1500), (1, 'agreed', 'right', 1500);
         INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms) VALUES
           (1, 'fixed', 2, 'partly', 'missed', 'partly', 'the sum was 34', 2000),
           (1, 'lost', 2, 'right', 'awaiting_second', 'from a blank page, never shown or asked before', NULL, 2000);",
    )
    .unwrap();
    let mut conn = store::brought_up_to_date(conn).unwrap();
    let outcome = |item: &str| marks_of(&conn, "a1", item);
    assert_eq!(outcome("waiting"), ("right".to_owned(), "pass".to_owned()));
    assert_eq!(outcome("argued"), ("right".to_owned(), "pass".to_owned()));
    assert_eq!(outcome("agreed"), ("right".to_owned(), "pass".to_owned()));
    assert_eq!(outcome("fixed"), ("partly".to_owned(), "missed".to_owned()));
    assert_eq!(outcome("lost"), ("right".to_owned(), "pass".to_owned()));
    let (answers, corrections, seconds): (i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT count(*) FROM answer_items), (SELECT count(*) FROM corrections), (SELECT count(*) FROM second_marks)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((answers, corrections, seconds), (5, 2, 2));
    let note: String = conn
        .query_row(
            "SELECT note FROM corrections WHERE item = 'fixed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(note, "the sum was 34");
    for refused in [
        "UPDATE answer_items SET outcome = 'pass' WHERE item = 'waiting'",
        "UPDATE answer_items SET outcome = 'disputed' WHERE item = 'waiting'",
        "UPDATE corrections SET outcome = 'pass' WHERE item = 'lost'",
        "DELETE FROM corrections",
        "DELETE FROM answer_items",
        "UPDATE tasks SET key = 'computed'",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
    let again = sent(&mut conn, 3, correct("a1", "argued", "partly"), 3000).unwrap();
    assert_eq!(again.corrected[0].outcome.outcome, "missed");
    let once_more = store::brought_up_to_date(conn).unwrap();
    assert_eq!(
        marks_of(&once_more, "a1", "argued"),
        ("partly".to_owned(), "missed".to_owned())
    );
}

pub(super) fn wrong(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "wrong"}], "help": "none", "source": "closed"}]})
}

pub(super) fn target(
    test_in_days: i64,
    minutes: Option<i64>,
    tasks: Vec<(&str, Vec<&str>)>,
) -> crate::course_map::RecordTarget {
    let test = crate::sittings::local_day(noon()) + chrono::Duration::days(test_in_days);
    crate::course_map::RecordTarget {
        slug: "m".into(),
        label: "Midterm".into(),
        at: Some(format!("{test} 09:00")),
        next_block: minutes.map(|_| (1, "Block one".into())),
        next_minutes: minutes,
        next_tasks: tasks
            .into_iter()
            .map(|(t, covers)| {
                (
                    t.to_owned(),
                    covers.into_iter().map(str::to_owned).collect(),
                )
            })
            .collect(),
        hours: None,
        cut: Default::default(),
        scope: Default::default(),
        shares: Default::default(),
        topics: Default::default(),
        rule_at: None,
    }
}

pub(super) fn pass_on(conn: &mut Connection, n: &mut u32, item: &str, at: i64, posed: &str) {
    *n += 1;
    say(
        conn,
        *n,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("p{n}"), "items": [item], "posed": posed}}}),
        at,
    );
    *n += 1;
    say(conn, *n, right(item), at + MINUTE);
}

#[test]
fn with_three_days_left_and_thirty_items_due_the_opener_fits_its_minutes_and_names_the_rest() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for i in 0..30 {
        let item = format!("i{i:02}");
        let at = noon() + i * 9 * MINUTE;
        n += 1;
        say(&mut conn, n, set(&item, &format!("d{i}")), at);
        n += 1;
        say(&mut conn, n, wrong(&item), at + MINUTE);
    }
    let now = noon() + DAY;
    let goal = target(
        4,
        Some(60),
        vec![
            ("task.d1", vec!["task.d1", "i00", "i01"]),
            ("task.d2", vec!["task.d2", "i02"]),
        ],
    );
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    assert_eq!(schedule.due().len(), 30);
    let sitting = schedule.sitting(Some(&goal), None, super::schedule::pace(&conn, now), false);
    assert_eq!((sitting.minutes, sitting.check_minutes), (60, 20));
    assert_eq!(sitting.carried.len(), 3, "{:?}", sitting.carried);
    assert_eq!(sitting.checks.len(), 2, "{:?}", sitting.checks);
    assert_eq!(sitting.later.len(), 25);
    let lines = super::schedule::sitting_lines(&conn, None, Some("m"), now, now, false);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Also due, for a larger task to carry: ")
                && l.ends_with("and 23 more.")),
        "{lines:?}"
    );
}

#[test]
fn a_due_item_answered_inside_a_larger_task_earns_its_pass_with_no_question_of_its_own() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    let before = super::schedule::compute(&conn, None, noon() + DAY, noon() + DAY);
    assert!(before.items["x"].due_on(before.today));
    say(
        &mut conn,
        3,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "q4", "items": ["x", "y"], "posed": "as_source"}}}),
        noon() + DAY,
    );
    say(
        &mut conn,
        4,
        json!({"message": "answer", "answers": [{"items": [{"item": "x", "mark": "right"}, {"item": "y", "mark": "partly"}], "help": "none", "source": "closed"}]}),
        noon() + DAY + 9 * MINUTE,
    );
    let after = super::schedule::compute(
        &conn,
        None,
        noon() + DAY + 11 * MINUTE,
        noon() + DAY + 11 * MINUTE,
    );
    let x = &after.items["x"];
    assert_eq!(x.passes.len(), 1);
    assert!(!x.due_on(after.today));
    assert!(after.items["y"].on_list());
}

#[test]
fn an_item_that_was_missed_settles_on_three_pass_days_one_in_a_new_setting_and_stays_listed() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    n += 2;
    for day in 1..=3 {
        pass_on(&mut conn, &mut n, "x", noon() + day * DAY, "as_source");
    }
    let now = noon() + 3 * DAY + 5 * MINUTE;
    let three = super::schedule::compute(&conn, None, now, now);
    assert_eq!(three.items["x"].passes.len(), 3);
    assert!(three.items["x"].new_setting_needed);
    assert!(three.items["x"].on_list());
    pass_on(&mut conn, &mut n, "x", noon() + 6 * DAY, "new_setting");
    let now = noon() + 6 * DAY + 5 * MINUTE;
    let settled = super::schedule::compute(&conn, None, now, now);
    assert!(settled.items["x"].settled);
    assert!(settled.items["x"].on_list());
    assert!(
        super::schedule::status(&settled.items["x"], settled.today)
            .unwrap()
            .starts_with("settled, passes on 4 days"),
        "{:?}",
        super::schedule::status(&settled.items["x"], settled.today)
    );
}

#[test]
fn with_the_test_close_an_item_passed_today_stays_listed_and_is_due_on_the_test_day() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 2;
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    let goal = target(2, None, vec![]);
    let due =
        super::schedule::compute(&conn, Some(&goal), noon() + 2 * MINUTE, noon() + 2 * MINUTE);
    assert_eq!(
        due.items["x"].due,
        Some(due.today + chrono::Duration::days(1))
    );
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "as_source");
    let now = noon() + DAY + 5 * MINUTE;
    let after = super::schedule::compute(&conn, Some(&goal), now, now);
    assert!(after.items["x"].on_list(), "{:?}", after.items["x"]);
    assert!(!after.items["x"].settled, "{:?}", after.items["x"]);
    assert_eq!(
        after.items["x"].due,
        Some(after.today + chrono::Duration::days(1)),
        "{:?}",
        after.items["x"]
    );
}

#[test]
fn opening_tasks_are_written_at_a_sittings_start_and_the_end_of_a_sitting_takes_none() {
    let task = json!({"ref": "o1", "items": ["x"], "text": "Find E(X) for the new die.", "key": "E(X) = 3.5"});
    let at_start: TurnRequest =
        serde_json::from_value(json!({"message": "talk", "opening": [task.clone()]})).unwrap();
    assert!(
        super::turn::check_shape(&at_start).is_ok(),
        "a task and its key are written before the task is posed, at any turn"
    );
    let at_end: TurnRequest =
        serde_json::from_value(json!({"message": "talk", "end_sitting": true, "opening": [task]}))
            .unwrap();
    let refused = super::turn::check_shape(&at_end).unwrap_err();
    assert!(refused.contains("end_sitting takes none"), "{refused}");
}

#[test]
fn the_end_of_a_sitting_keeps_no_opening_task_and_says_what_is_due_next() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    let ending = json!({"message": "talk", "end_sitting": true});
    let ended = say(&mut conn, 3, ending.clone(), noon() + 2 * MINUTE);
    let request: TurnRequest = serde_json::from_value(ending).unwrap();
    let result = super::facts::result(&conn, None, &ended, &request, noon() + 2 * MINUTE);
    let said = result["sitting_ended"].as_str().unwrap();
    assert!(!said.contains("opening"), "{said}");
    assert!(said.contains("Due at the next sitting: x"), "{said}");
    let kept: i64 = conn
        .query_row("SELECT count(*) FROM openings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 0);
}

#[test]
fn a_sitting_nobody_ended_opens_on_its_due_checks_and_asks_for_each_task_and_key_first() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    say(
        &mut conn,
        3,
        json!({"message": "talk"}),
        noon() + 2 * MINUTE,
    );
    let later = noon() + DAY;
    let first = say(&mut conn, 4, json!({"message": "talk"}), later);
    let talk: TurnRequest = serde_json::from_value(json!({"message": "talk"})).unwrap();
    let result = super::facts::result(&conn, None, &first, &talk, later);
    let state: Vec<String> = result["state"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect();
    let ask = state
        .iter()
        .find(|line| line.starts_with("Ask these first"))
        .unwrap_or_else(|| panic!("no due checks in {state:#?}"));
    assert!(ask.contains('x'), "{ask}");
    assert!(
        ask.contains("First send in `opening` the task and key of each one"),
        "the line asks for each task and key before the first is posed: {ask}"
    );
    assert!(
        !state.iter().any(|line| line.starts_with("Opening tasks")),
        "nothing was written yet: {state:#?}"
    );
}

#[test]
fn an_opening_task_written_this_sitting_gives_its_words_and_key_back_when_it_is_posed() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    say(&mut conn, 3, set("y", "d2"), noon() + 2 * MINUTE);
    say(&mut conn, 4, wrong("y"), noon() + 3 * MINUTE);
    let later = noon() + DAY;
    let writing = json!({"message": "talk", "opening": [
        {"ref": "o1", "items": ["x"], "text": "Find E(X) for the new die.", "key": "E(X) = 3.5"}]});
    let wrote = say(&mut conn, 5, writing.clone(), later);
    let request: TurnRequest = serde_json::from_value(writing).unwrap();
    let result = super::facts::result(&conn, None, &wrote, &request, later);
    assert_eq!(
        result["opening"], "Due to ask on its own with no task written: y.",
        "{result}"
    );
    let posing = json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "o1", "items": ["x"], "posed": "new_setting"}}});
    let posed = say(&mut conn, 6, posing.clone(), later + MINUTE);
    let request: TurnRequest = serde_json::from_value(posing).unwrap();
    let result = super::facts::result(&conn, None, &posed, &request, later + MINUTE);
    let written = &result["written"];
    assert_eq!(written["task"], "Find E(X) for the new die.", "{result}");
    assert_eq!(written["key"], "E(X) = 3.5", "{result}");
    let other = json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d9", "items": ["y"], "posed": "as_source"}}});
    let set = say(&mut conn, 7, other.clone(), later + 2 * MINUTE);
    let request: TurnRequest = serde_json::from_value(other).unwrap();
    let result = super::facts::result(&conn, None, &set, &request, later + 2 * MINUTE);
    assert!(result.get("written").is_none(), "{result}");
}

#[test]
fn the_evidence_counts_each_item_as_the_record_decided_it() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    n += 1;
    say(&mut conn, n, set("a", "d1"), noon());
    n += 1;
    say(&mut conn, n, right("a"), noon() + 5 * MINUTE);
    pass_on(&mut conn, &mut n, "a", noon() + DAY, "new_setting");
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d3", "items": ["b"], "posed": "as_source"}}}),
        noon() + DAY + 10 * MINUTE,
    );
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "answer", "answers": [{"items": [{"item": "b", "mark": "wrong", "note": "halved the width"}], "help": "none", "source": "closed"}]}),
        noon() + DAY + 12 * MINUTE,
    );
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "explain", "reply": {"worked": ["c"]}}),
        noon() + DAY + 15 * MINUTE,
    );
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "talk", "answers": [{"items": [{"item": "d", "mark": "partly", "note": "wrong t*"}], "help": "none", "kind": "test", "test": "Quiz 2", "sat_on": "2026-12-02"}]}),
        noon() + DAY + 20 * MINUTE,
    );
    let found = super::evidence::read(&conn, None, None, noon() + DAY + 30 * MINUTE);
    let a = &found.items["a"];
    assert_eq!((a.answers, a.passes, a.practised, a.shown), (2, 1, 1, 1));
    let b = &found.items["b"];
    assert_eq!((b.answers, b.missed, b.passes), (1, 1, 0));
    assert_eq!(b.note.as_deref(), Some("halved the width"));
    assert!(b.facts.contains("1 answer, no pass"), "{}", b.facts);
    let c = &found.items["c"];
    assert_eq!((c.answers, c.shown), (0, 1));
    let d = &found.items["d"];
    assert_eq!(d.answers, 0);
    assert_eq!(d.tests.len(), 1);
    assert_eq!(
        (d.tests[0].0.as_str(), d.tests[0].1.as_str()),
        ("Quiz 2", "partly")
    );
    assert_eq!(found.practice_at.len(), 3);
    assert!(!b.due);
    let later = super::evidence::read(&conn, None, None, noon() + 3 * DAY);
    assert!(
        later.items["b"].due,
        "a miss comes back on the ask-again list"
    );
    assert!(
        !later.items["c"].due,
        "an item only shown is not asked again"
    );
}

#[test]
fn the_learners_own_lines_are_read_as_sureness_and_a_peek() {
    let said = turn::said_in(
        "x = 2\n\nConfidence: Unsure\n\nSource: peeked\n\nPhoto of my working: a.png",
    );
    assert_eq!(said.confidence, Some(turn::Sureness::Unsure));
    assert_eq!(said.source, Some(turn::SourceState::Peeked));
    let plain = turn::said_in("I am not sure about the source of this.");
    assert_eq!(plain.confidence, None);
    assert!(plain.source.is_none() && plain.disputes.is_empty());
    assert_eq!(
        turn::said_in("x = 2\n\nSource: closed").source,
        Some(turn::SourceState::Closed)
    );
    assert_eq!(
        turn::said_in("Photo of my working: a.png\n\nsource: Open").source,
        Some(turn::SourceState::Open)
    );
    assert_eq!(
        turn::said_in("Source: closed\n\nSource: peeked").source,
        Some(turn::SourceState::Peeked),
        "once the window saw a look, the answer keeps it"
    );
    assert_eq!(
        turn::said_in("Source: peeked\n\nSource: closed").source,
        Some(turn::SourceState::Peeked)
    );
    assert_eq!(
        turn::said_in("Source: open\n\nSource: closed").source,
        Some(turn::SourceState::Closed),
        "otherwise the last line said is the one that holds"
    );
    assert_eq!(turn::said_in("Source: somewhere").source, None);
}

#[test]
fn sureness_is_set_against_what_happened_on_a_later_day() {
    let mut conn = store::in_memory().unwrap();
    let answer = |item: &str, mark: &str, sure: &str| json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed", "confidence": sure, "posed": "as_source"}]});
    let later = |item: &str, mark: &str| json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed", "posed": "as_source"}]});
    say(&mut conn, 1, answer("a", "right", "sure"), noon());
    say(&mut conn, 2, answer("b", "wrong", "guess"), noon() + MINUTE);
    say(
        &mut conn,
        3,
        answer("c", "right", "sure"),
        noon() + 2 * MINUTE,
    );
    say(&mut conn, 4, later("a", "wrong"), noon() + DAY);
    say(&mut conn, 5, later("b", "right"), noon() + DAY + MINUTE);
    let rows = super::evidence::sureness(&conn);
    assert_eq!(
        rows,
        json!([
            {"said": "sure", "parts": 2, "right": 2, "asked_later": 1, "held": 0},
            {"said": "guess", "parts": 1, "right": 0, "asked_later": 1, "held": 1}
        ])
    );
}

#[test]
fn each_pass_is_counted_as_its_day_a_first_sight_pass_too_and_a_miss_starts_the_count_again() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, wrong("x"), noon() + MINUTE);
    n += 2;
    for day in 1..=2 {
        pass_on(&mut conn, &mut n, "x", noon() + day * DAY, "as_source");
    }
    pass_on(
        &mut conn,
        &mut n,
        "y",
        noon() + 2 * DAY + 60 * MINUTE,
        "as_source",
    );
    let now = noon() + 3 * DAY;
    let days = super::schedule::pass_day_of(&conn, now);
    let mut counted: Vec<(String, usize)> = days
        .iter()
        .map(|((_, item), day)| (item.clone(), *day))
        .collect();
    counted.sort();
    assert_eq!(
        counted,
        [
            ("x".to_owned(), 1),
            ("x".to_owned(), 2),
            ("y".to_owned(), 1)
        ]
    );
    n += 1;
    say(&mut conn, n, set("x", "d9"), noon() + 3 * DAY);
    n += 1;
    say(&mut conn, n, wrong("x"), noon() + 3 * DAY + MINUTE);
    pass_on(&mut conn, &mut n, "x", noon() + 4 * DAY, "as_source");
    let again = super::schedule::pass_day_of(&conn, noon() + 5 * DAY);
    assert_eq!(
        again.values().max(),
        Some(&2),
        "a miss starts the count again: {again:?}"
    );
    assert_eq!(again.values().filter(|d| **d == 1).count(), 3, "{again:?}");
}

pub(super) fn wrong_and(item: &str, sure: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "wrong"}], "help": "none", "source": "closed", "confidence": sure}]})
}

pub(super) fn miss(conn: &mut Connection, n: &mut u32, item: &str, at: i64) {
    *n += 1;
    say(conn, *n, set(item, &format!("d{n}")), at);
    *n += 1;
    say(conn, *n, wrong(item), at + MINUTE);
}

fn ask_again(conn: &mut Connection, n: &mut u32, item: &str, at: i64) {
    *n += 1;
    say(
        conn,
        *n,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("c{n}"), "items": [item], "posed": "as_source"}}}),
        at,
    );
}

fn due_order(schedule: &super::schedule::Schedule) -> Vec<String> {
    schedule.due().iter().map(|p| p.item.clone()).collect()
}

#[test]
fn a_due_item_never_passed_is_asked_before_one_passed_twice_at_seven_three_and_one_days() {
    for days_to_test in [7, 3, 1] {
        let mut conn = store::in_memory().unwrap();
        let mut n = 0;
        miss(&mut conn, &mut n, "old", noon());
        pass_on(&mut conn, &mut n, "old", noon() + DAY, "as_source");
        pass_on(&mut conn, &mut n, "old", noon() + 2 * DAY, "as_source");
        miss(&mut conn, &mut n, "new", noon() + 4 * DAY);
        let now = noon() + 5 * DAY;
        let goal = target(5 + days_to_test, None, vec![]);
        let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
        let order = due_order(&schedule);
        assert_eq!(
            order.first().map(String::as_str),
            Some("new"),
            "{days_to_test} days before the test: {order:?}"
        );
        if days_to_test == 1 {
            assert_eq!(order, ["new", "old"], "the day before the test");
        }
        let mut ranked: Vec<_> = schedule.items.values().collect();
        ranked.sort_by(|a, b| super::schedule::order(a, b));
        assert_eq!(
            ranked.iter().map(|p| p.item.as_str()).collect::<Vec<_>>(),
            ["new", "old"],
            "{days_to_test} days before the test"
        );
    }
}

#[test]
fn due_checks_come_sure_and_wrong_first_then_never_passed_then_one_pass_then_more() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "twice", noon());
    pass_on(&mut conn, &mut n, "twice", noon() + DAY, "as_source");
    pass_on(&mut conn, &mut n, "twice", noon() + 2 * DAY, "as_source");
    miss(&mut conn, &mut n, "once", noon() + 3 * DAY);
    pass_on(&mut conn, &mut n, "once", noon() + 4 * DAY, "as_source");
    let day = noon() + 4 * DAY + 60 * MINUTE;
    miss(&mut conn, &mut n, "never-wrong", day);
    n += 1;
    say(&mut conn, n, set("never-right", "r1"), day + 10 * MINUTE);
    n += 1;
    let practised = say(&mut conn, n, right("never-right"), day + 12 * MINUTE);
    assert_eq!(outcome(&practised, "never-right"), "practised");
    n += 1;
    say(&mut conn, n, set("sure", "s1"), day + 20 * MINUTE);
    n += 1;
    say(&mut conn, n, wrong_and("sure", "sure"), day + 22 * MINUTE);
    let now = noon() + 40 * DAY + 60 * MINUTE;
    let schedule = super::schedule::compute(&conn, None, now, now);
    assert_eq!(
        due_order(&schedule),
        ["sure", "never-right", "never-wrong", "once", "twice"]
    );
}

#[test]
fn a_test_later_today_is_still_the_test_until_its_time_has_passed() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon() - DAY);
    let today = crate::sittings::local_day(noon());
    let mut goal = target(0, None, vec![]);
    goal.at = Some(format!("{today} 14:30"));
    let nine = noon() - 3 * 60 * MINUTE;
    let morning = super::schedule::compute(&conn, Some(&goal), nine, nine);
    assert_eq!(morning.test_day, Some(today));
    let sitting = morning.sitting(Some(&goal), None, None, false);
    assert_ne!(sitting.minutes_from, "no plan and no test date");
    assert!(morning.items["x"].due_on(today));
    let three = noon() + 3 * 60 * MINUTE;
    assert_eq!(
        super::schedule::compute(&conn, Some(&goal), three, three).test_day,
        None,
        "half an hour after the test began it is no longer ahead"
    );
    goal.at = Some(today.to_string());
    assert_eq!(
        super::schedule::compute(&conn, Some(&goal), three, three).test_day,
        Some(today),
        "a test with a date and no time counts for the whole day"
    );
}

#[test]
fn on_the_last_day_and_the_test_day_an_item_never_passed_is_due_again_two_hours_after_it_was_worked()
 {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon());
    let worked = noon() + MINUTE;
    let tomorrow = target(1, None, vec![]);
    let week = target(7, None, vec![]);
    let soon = worked + 119 * MINUTE;
    let rested = worked + 120 * MINUTE;
    let at = |goal, now| super::schedule::compute(&conn, Some(goal), now, now);
    assert!(!at(&tomorrow, soon).items["x"].due_on(at(&tomorrow, soon).today));
    assert!(at(&tomorrow, rested).items["x"].due_on(at(&tomorrow, rested).today));
    assert!(
        !at(&week, rested).items["x"].due_on(at(&week, rested).today),
        "a week out the same item waits for another day"
    );
    ask_again(&mut conn, &mut n, "x", rested);
    n += 1;
    let again = say(&mut conn, n, right("x"), rested + 4 * MINUTE);
    assert_eq!(
        outcome(&again, "x"),
        "practised",
        "the same day is practice, never a pass"
    );
    let after = rested + 5 * MINUTE;
    let then = super::schedule::compute(&conn, Some(&tomorrow), after, after);
    assert!(!then.items["x"].due_on(then.today));

    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let nine = noon() - 3 * 60 * MINUTE;
    miss(&mut conn, &mut n, "y", nine);
    let today = crate::sittings::local_day(noon());
    let mut goal = target(0, None, vec![]);
    goal.at = Some(format!("{today} 14:30"));
    let eleven = nine + MINUTE + 120 * MINUTE;
    let on_the_day = super::schedule::compute(&conn, Some(&goal), eleven, eleven);
    assert!(on_the_day.items["y"].due_on(today));
}

fn right_with(item: &str, more: Value) -> Value {
    let mut answer =
        json!({"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed"});
    answer
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    json!({"message": "answer", "answers": [answer]})
}

fn rechecked(answer: impl Fn(&str) -> Value, explained_first: bool) -> (Connection, i64) {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let nine = noon() - 3 * 60 * MINUTE;
    miss(&mut conn, &mut n, "x", nine);
    let rested = nine + MINUTE + 120 * MINUTE;
    if explained_first {
        n += 1;
        say(
            &mut conn,
            n,
            json!({"message": "question", "reply": {"explained": ["x"]}}),
            rested - 5 * MINUTE,
        );
    }
    ask_again(&mut conn, &mut n, "x", rested);
    n += 1;
    let again = say(&mut conn, n, answer("x"), rested + 4 * MINUTE);
    assert_ne!(outcome(&again, "x"), "pass", "the same day is never a pass");
    (conn, rested + 4 * MINUTE)
}

#[test]
fn on_the_last_day_an_item_answered_right_and_unaided_after_its_rest_is_not_asked_again_that_day() {
    let tomorrow = target(1, None, vec![]);
    let due_after = |conn: &Connection, answered: i64| {
        let later = answered + 121 * MINUTE;
        let then = super::schedule::compute(conn, Some(&tomorrow), later, later);
        then.items["x"].due_on(then.today)
    };

    let (conn, answered) = rechecked(right, false);
    assert!(
        !due_after(&conn, answered),
        "right, unaided and rested: one more check two hours on would only repeat it"
    );
    let next_day = answered + DAY;
    let then = super::schedule::compute(&conn, Some(&tomorrow), next_day, next_day);
    assert!(
        then.items["x"].due_on(then.today),
        "it is still never passed, so it is due on the test day, when a right answer can count"
    );

    let (conn, answered) = rechecked(wrong, false);
    assert!(due_after(&conn, answered), "missed again, it comes back");
    let (conn, answered) = rechecked(|item| right_with(item, json!({"help": "hint"})), false);
    assert!(
        due_after(&conn, answered),
        "right with a hint, it comes back"
    );
    let (conn, answered) = rechecked(|item| right_with(item, json!({"source": "open"})), false);
    assert!(
        due_after(&conn, answered),
        "right with the source open, it comes back"
    );
    let (conn, answered) = rechecked(right, true);
    assert!(
        due_after(&conn, answered),
        "right five minutes after it was explained again is not a rested answer, so it comes back"
    );
}

#[test]
fn a_re_check_on_the_last_day_is_said_to_be_one_with_what_a_right_answer_does() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let nine = noon() - 3 * 60 * MINUTE;
    miss(&mut conn, &mut n, "x", nine);
    let tomorrow = target(1, Some(60), vec![]);
    let view = crate::course_map::RecordView {
        targets: vec![tomorrow],
        ..Default::default()
    };
    let now = nine + MINUTE + 120 * MINUTE;
    let lines =
        super::schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false).join("\n");
    assert!(
        lines.contains("asked again today because the test is close: a right answer now is practice, not a pass, and it is not asked again today"),
        "{lines}"
    );
    let next_day = now + DAY;
    let lines =
        super::schedule::sitting_lines(&conn, Some(&view), Some("m"), next_day, next_day, false)
            .join("\n");
    assert!(
        lines.contains("x") && !lines.contains("asked again today"),
        "due on a later day, it is an ordinary check: {lines}"
    );
}

#[test]
fn a_check_is_costed_from_answers_to_checks_and_never_above_half_the_minutes_for_checks() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for i in 0..8 {
        miss(
            &mut conn,
            &mut n,
            &format!("i{i}"),
            noon() + i * (15 * MINUTE + MINUTE / 2),
        );
    }
    let now = noon() + DAY;
    let goal = target(4, Some(60), vec![]);
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    let sitting = schedule.sitting(Some(&goal), None, super::schedule::pace(&conn, now), false);
    assert_eq!(sitting.check_minutes, 20);
    assert!(sitting.per_check <= 10.0, "{}", sitting.per_check);
    assert_eq!(sitting.checks.len(), 2, "{:?}", sitting.checks);

    for i in 0..3 {
        let at = now + i * 20 * MINUTE;
        ask_again(&mut conn, &mut n, &format!("i{i}"), at);
        n += 1;
        say(&mut conn, n, wrong(&format!("i{i}")), at + 3 * MINUTE);
    }
    let later = now + 61 * MINUTE;
    assert_eq!(super::schedule::pace(&conn, later), Some(3.0));
    let schedule = super::schedule::compute(&conn, Some(&goal), later, later);
    let sitting = schedule.sitting(
        Some(&goal),
        None,
        super::schedule::pace(&conn, later),
        false,
    );
    assert_eq!(sitting.per_check, 4.0);
    assert_eq!(sitting.checks.len(), 5, "{:?}", sitting.checks);
}

#[test]
fn items_never_passed_that_cannot_all_be_checked_before_the_test_are_counted_for_the_page_and_not_told_to_the_tutor()
 {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for i in 0..12 {
        miss(
            &mut conn,
            &mut n,
            &format!("i{i:02}"),
            noon() + i * 9 * MINUTE,
        );
    }
    let now = noon() + DAY;
    let goal = target(2, Some(60), vec![]);
    let view = crate::course_map::RecordView {
        targets: vec![goal],
        ..Default::default()
    };
    let lines = super::schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false);
    let said = lines.join("\n");
    assert!(!said.contains("cannot"), "{said}");
    assert!(!said.contains("minutes"), "{said}");
    let value = super::schedule::to_json(&conn, Some(&view), Some("m"), now);
    assert_eq!(value["unchecked"]["never_passed"], 12, "{value}");
    assert_eq!(
        value["unchecked"]["cannot"].as_array().map(Vec::len),
        Some(10)
    );
    let text = super::schedule::text(&value);
    assert!(
        text.contains("so 10 cannot: ") && text.contains("i11"),
        "{text}"
    );
}

#[test]
fn the_forecast_orders_the_checks_and_is_said_to_nobody() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon());
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "as_source");
    let now = noon() + 5 * DAY;
    let value = super::schedule::to_json(&conn, None, None, now);
    let row = &value["items"][0];
    for gone in ["estimate", "readiness", "gain_per_minute"] {
        assert!(row.get(gone).is_none(), "{gone} is still given: {row}");
    }
    assert!(
        row["forecast"]["recall_today"].as_f64().is_some(),
        "the forecast is kept for the schedule command: {row}"
    );
    assert_eq!(value["spacing"]["model"], "FSRS-6", "{value}");
    assert_eq!(row["pass_days"].as_array().map(Vec::len), Some(1));
    assert_eq!(row["last"]["mark"], "right", "{row}");
    assert_eq!(row["due_now"], true, "{row}");
    let lines = super::schedule::sitting_lines(&conn, None, None, now, now, false);
    assert!(
        lines.iter().all(|l| !l.contains("estimate")
            && !l.contains('%')
            && !l.contains("recall")
            && !l.contains("stability")
            && !l.contains("0.")),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("x, passes on 1 of 3 days") && l.contains("last answer right")),
        "{lines:#?}"
    );
    let text = super::schedule::text(&value);
    assert!(
        !text.contains("gain") && !text.contains("estimate") && !text.contains("recall"),
        "{text}"
    );
}

#[test]
fn ties_go_to_the_section_with_the_larger_share_and_then_to_the_item_waiting_longest() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "small-old", noon());
    miss(&mut conn, &mut n, "big-new", noon() + DAY);
    miss(&mut conn, &mut n, "big-old", noon() + 10 * MINUTE);
    miss(&mut conn, &mut n, "unweighted", noon() - DAY);
    let now = noon() + 2 * DAY;
    let mut goal = target(30, None, vec![]);
    goal.shares = [("small-old", 0.2), ("big-new", 0.5), ("big-old", 0.5)]
        .into_iter()
        .map(|(item, share)| (item.to_owned(), share))
        .collect();
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    assert_eq!(
        due_order(&schedule),
        ["big-old", "big-new", "small-old", "unweighted"]
    );
}

#[test]
fn a_planned_task_is_ranked_by_what_it_carries_and_checks_are_mixed_only_within_a_rank() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "passed", noon());
    pass_on(&mut conn, &mut n, "passed", noon() + DAY, "as_source");
    for (at, item) in ["a1", "a2", "b1", "never", "also-never"]
        .into_iter()
        .enumerate()
    {
        miss(
            &mut conn,
            &mut n,
            item,
            noon() + DAY + (at as i64 + 1) * 5 * MINUTE,
        );
    }
    n += 1;
    say(&mut conn, n, set("sure", "s1"), noon() + DAY + 60 * MINUTE);
    n += 1;
    say(
        &mut conn,
        n,
        wrong_and("sure", "sure"),
        noon() + DAY + 61 * MINUTE,
    );
    let now = noon() + 2 * DAY + 2 * 60 * MINUTE;
    let goal = target(
        30,
        Some(180),
        vec![
            ("task.review", vec!["task.review", "passed"]),
            ("task.pair", vec!["task.pair", "never", "also-never"]),
            ("task.top", vec!["task.top", "sure"]),
        ],
    );
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    let sections = [("a1", "A"), ("a2", "A"), ("b1", "B")]
        .into_iter()
        .map(|(item, section)| (item.to_owned(), section.to_owned()))
        .collect();
    let sitting = schedule.sitting(Some(&goal), Some(&sections), None, false);
    let tasks: Vec<&str> = sitting.tasks.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(tasks, ["task.top", "task.pair", "task.review"]);
    assert_eq!(sitting.tasks[1].1, ["never", "also-never"]);
    assert_eq!(sitting.checks, ["a1", "b1", "a2"]);
}

#[test]
fn only_items_in_the_tests_scope_count_as_never_checked_before_it() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for i in 0..6 {
        miss(
            &mut conn,
            &mut n,
            &format!("in{i}"),
            noon() + i * 9 * MINUTE,
        );
        miss(
            &mut conn,
            &mut n,
            &format!("out{i}"),
            noon() + i * 9 * MINUTE + 4 * MINUTE,
        );
    }
    let now = noon() + DAY;
    let mut goal = target(2, Some(60), vec![]);
    goal.scope = (0..6).map(|i| format!("in{i}")).collect();
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    let sitting = schedule.sitting(Some(&goal), None, None, false);
    let unchecked = sitting.unchecked.expect("six in scope, room for two");
    assert_eq!((unchecked.never_passed, unchecked.fit), (6, 2));
    assert!(unchecked.cannot.iter().all(|item| item.starts_with("in")));
    let roomy = target(9, Some(60), vec![]);
    let schedule = super::schedule::compute(&conn, Some(&roomy), now, now);
    assert!(
        schedule
            .sitting(Some(&roomy), None, None, false)
            .unchecked
            .is_none(),
        "with eight sittings left twelve checks fit"
    );
}

fn listed(conn: &Connection, goal: Option<crate::course_map::RecordTarget>, now: i64) -> Value {
    let view = goal.map(|goal| crate::course_map::RecordView {
        targets: vec![goal],
        ..Default::default()
    });
    let slug = view.as_ref().map(|_| "m");
    super::schedule::to_json(conn, view.as_ref(), slug, now)
}

fn row_of(value: &Value, item: &str) -> Value {
    value["items"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["item"] == item))
        .cloned()
        .unwrap_or_else(|| panic!("{item} is not in {value}"))
}

fn day_after(days: i64) -> String {
    (crate::sittings::local_day(noon()) + chrono::Duration::days(days)).to_string()
}

fn slipped(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "partly", "error": "slip", "note": "dropped a minus sign in the last line"}], "help": "none", "source": "closed"}]})
}

#[test]
fn a_first_right_answer_from_a_blank_page_is_a_pass_and_is_due_again() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    let row = row_of(&listed(&conn, None, noon() + DAY), "x");
    assert_eq!(row["on_list"], true, "{row}");
    assert_eq!(row["pass_days"].as_array().map(Vec::len), Some(1), "{row}");
    assert_eq!(row["due"], day_after(4), "with no test: {row}");
    assert_eq!(row["due_now"], false, "{row}");
    let later = row_of(&listed(&conn, None, noon() + 4 * DAY), "x");
    assert_eq!(later["due_now"], true, "{later}");
    let goal = target(30, None, vec![]);
    let tested = row_of(&listed(&conn, Some(goal), noon() + DAY), "x");
    assert_eq!(tested["due"], day_after(2), "with a test ahead: {tested}");
}

#[test]
fn a_right_answer_the_learner_was_unsure_of_comes_due_sooner_than_a_sure_one() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for (item, sure) in [("firm", "sure"), ("shaky", "unsure")] {
        n += 1;
        say(
            &mut conn,
            n,
            json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("p{n}"), "items": [item], "posed": "as_source"}}}),
            noon(),
        );
        n += 1;
        say(
            &mut conn,
            n,
            json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "right"}], "help": "none", "source": "closed", "confidence": sure}]}),
            noon() + MINUTE,
        );
    }
    let listed = listed(&conn, None, noon() + DAY);
    let due = |item: &str| row_of(&listed, item)["due"].as_str().unwrap().to_owned();
    assert!(due("shaky") < due("firm"), "{listed}");
    assert_eq!(
        row_of(&listed, "shaky")["pass_days"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn an_item_never_missed_or_helped_settles_on_its_second_pass_day_in_a_new_setting() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    pass_on(&mut conn, &mut n, "y", noon(), "as_source");
    let first = listed(&conn, None, noon() + DAY);
    assert_eq!(row_of(&first, "x")["on_list"], true, "{first}");
    assert_eq!(row_of(&first, "x")["settled"], false, "{first}");
    assert!(
        row_of(&first, "x")["status"]
            .as_str()
            .is_some_and(|s| s.contains("new setting")),
        "the second pass is asked for in a new setting: {first}"
    );
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "new_setting");
    pass_on(&mut conn, &mut n, "y", noon() + DAY, "as_source");
    let second = listed(&conn, None, noon() + DAY + 5 * MINUTE);
    assert_eq!(row_of(&second, "x")["settled"], true, "{second}");
    assert_eq!(row_of(&second, "x")["on_list"], true, "{second}");
    assert_eq!(
        row_of(&second, "y")["settled"],
        false,
        "two days with no new setting do not settle it: {second}"
    );
}

#[test]
fn an_item_that_was_missed_or_helped_settles_on_three_pass_days_since() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon());
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "as_source");
    pass_on(&mut conn, &mut n, "x", noon() + 2 * DAY, "new_setting");
    let two = listed(&conn, None, noon() + 2 * DAY + 5 * MINUTE);
    assert_ne!(row_of(&two, "x")["settled"], true, "{two}");
    pass_on(&mut conn, &mut n, "x", noon() + 5 * DAY, "as_source");
    let three = listed(&conn, None, noon() + 5 * DAY + 5 * MINUTE);
    assert_eq!(
        row_of(&three, "x")["on_list"],
        true,
        "settled is not gone: {three}"
    );
    assert_eq!(row_of(&three, "x")["settled"], true, "{three}");
}

#[test]
fn after_each_pass_the_next_check_falls_due_after_a_longer_gap() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let mut day = 0;
    let mut gaps = Vec::new();
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    for passes in 1..=5 {
        let row = row_of(&listed(&conn, None, noon() + day * DAY + 5 * MINUTE), "x");
        assert_eq!(
            row["pass_days"].as_array().map(Vec::len),
            Some(passes),
            "{row}"
        );
        let due =
            chrono::NaiveDate::parse_from_str(row["due"].as_str().unwrap(), "%Y-%m-%d").unwrap();
        let gap = (due - crate::sittings::local_day(noon() + day * DAY)).num_days();
        gaps.push(gap);
        day += gap;
        pass_on(&mut conn, &mut n, "x", noon() + day * DAY, "new_setting");
    }
    assert!(gaps.windows(2).all(|pair| pair[1] > pair[0]), "{gaps:?}");
    assert_eq!(gaps[0], 4, "{gaps:?}");
}

#[test]
fn a_slip_leaves_two_earlier_passes_standing_and_earns_none_while_a_gap_clears_them() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for item in ["x", "y"] {
        miss(&mut conn, &mut n, item, noon());
        pass_on(&mut conn, &mut n, item, noon() + DAY, "as_source");
        pass_on(&mut conn, &mut n, item, noon() + 2 * DAY, "as_source");
    }
    ask_again(&mut conn, &mut n, "x", noon() + 5 * DAY);
    n += 1;
    let slip = say(&mut conn, n, slipped("x"), noon() + 5 * DAY + MINUTE);
    assert_eq!(outcome(&slip, "x"), "missed");
    ask_again(&mut conn, &mut n, "y", noon() + 5 * DAY + 2 * MINUTE);
    n += 1;
    say(&mut conn, n, wrong("y"), noon() + 5 * DAY + 3 * MINUTE);
    let after = listed(&conn, None, noon() + 5 * DAY + 5 * MINUTE);
    assert_eq!(
        row_of(&after, "x")["pass_days"].as_array().map(Vec::len),
        Some(2),
        "{after}"
    );
    assert_eq!(
        row_of(&after, "y")["pass_days"].as_array().map(Vec::len),
        Some(0),
        "{after}"
    );
    assert_eq!(row_of(&after, "x")["last"]["error"], "slip", "{after}");
}

fn error_of(conn: &Connection, item: &str) -> Option<String> {
    conn.query_row(
        "SELECT m.error FROM marks m WHERE m.item = ?1 ORDER BY m.answer_no DESC LIMIT 1",
        [item],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn a_slip_on_an_item_with_no_pass_stays_a_slip_and_the_next_one_is_a_gap() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    ask_again(&mut conn, &mut n, "x", noon());
    n += 1;
    let first = say(&mut conn, n, slipped("x"), noon() + MINUTE);
    assert!(why(&first, "x").ends_with("a slip"));
    assert_eq!(outcome(&first, "x"), "missed");
    assert_eq!(error_of(&conn, "x").as_deref(), Some("slip"));
    let row = row_of(&listed(&conn, None, noon() + 2 * MINUTE), "x");
    assert_eq!(row["last"]["error"], "slip", "{row}");
    assert_eq!(row["pass_days"].as_array().map(Vec::len), Some(0), "{row}");

    ask_again(&mut conn, &mut n, "x", noon() + DAY);
    n += 1;
    let second = say(&mut conn, n, slipped("x"), noon() + DAY + MINUTE);
    assert!(
        why(&second, "x").ends_with("a gap, the second slip with no pass in between"),
        "{}",
        why(&second, "x")
    );
    assert_eq!(error_of(&conn, "x").as_deref(), Some("gap"));

    pass_on(&mut conn, &mut n, "x", noon() + 2 * DAY, "as_source");
    ask_again(&mut conn, &mut n, "x", noon() + 4 * DAY);
    n += 1;
    let after_pass = say(&mut conn, n, slipped("x"), noon() + 4 * DAY + MINUTE);
    assert!(why(&after_pass, "x").ends_with("a slip"));
    assert_eq!(error_of(&conn, "x").as_deref(), Some("slip"));
}

#[test]
fn a_second_slip_without_a_new_pass_is_recorded_as_a_gap_and_clears_passes() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "new_setting");
    ask_again(&mut conn, &mut n, "x", noon() + 3 * DAY);
    n += 1;
    let first_slip = say(&mut conn, n, slipped("x"), noon() + 3 * DAY + MINUTE);
    assert!(why(&first_slip, "x").ends_with("a slip"));
    assert_eq!(
        row_of(&listed(&conn, None, noon() + 3 * DAY + 2 * MINUTE), "x")["pass_days"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    ask_again(&mut conn, &mut n, "x", noon() + 4 * DAY);
    n += 1;
    let second_slip = say(&mut conn, n, slipped("x"), noon() + 4 * DAY + MINUTE);
    assert!(
        why(&second_slip, "x").ends_with("a gap, the second slip with no pass in between"),
        "{}",
        why(&second_slip, "x")
    );
    let after = row_of(&listed(&conn, None, noon() + 4 * DAY + 2 * MINUTE), "x");
    assert_eq!(
        after["pass_days"].as_array().map(Vec::len),
        Some(0),
        "{after}"
    );
    assert_eq!(after["last"]["error"], Value::Null, "{after}");
}

#[test]
fn an_item_settled_in_week_three_is_due_in_the_last_three_days_before_a_test_in_week_eleven() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for (day, posed) in [
        (14, "as_source"),
        (15, "new_setting"),
        (18, "as_source"),
        (25, "as_source"),
        (41, "as_source"),
        (60, "as_source"),
    ] {
        pass_on(&mut conn, &mut n, "x", noon() + day * DAY, posed);
    }
    let goal = || target(77, None, vec![]);
    let before = row_of(&listed(&conn, Some(goal()), noon() + 73 * DAY), "x");
    assert_eq!(
        before["due"],
        day_after(74),
        "the forecast alone would leave it past the test: {before}"
    );
    assert!(
        before["forecast"]["recall_at_horizon"].as_f64().unwrap() >= 0.9,
        "{before}"
    );
    assert_eq!(before["settled"], true, "{before}");
    assert_eq!(before["due_now"], false, "four days before: {before}");
    for day in 74..=76 {
        let row = row_of(&listed(&conn, Some(goal()), noon() + day * DAY), "x");
        assert_eq!(row["due_now"], true, "day {day}: {row}");
    }
    pass_on(&mut conn, &mut n, "x", noon() + 74 * DAY, "as_source");
    let after = row_of(
        &listed(&conn, Some(goal()), noon() + 75 * DAY + 5 * MINUTE),
        "x",
    );
    assert_eq!(after["due_now"], false, "it is due once: {after}");
}

#[test]
fn slips_are_counted_apart_from_gaps_and_said_to_the_tutor_at_the_first_turn() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon());
    pass_on(&mut conn, &mut n, "y", noon() - DAY, "as_source");
    ask_again(&mut conn, &mut n, "y", noon() + 10 * MINUTE);
    n += 1;
    let slip = say(&mut conn, n, slipped("y"), noon() + 11 * MINUTE);
    assert!(
        slip.answers[0].marks[0].2.why.contains("a slip"),
        "{}",
        slip.answers[0].marks[0].2.why
    );
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "answer", "answers": [{"items": [{"item": "z", "mark": "wrong", "error": "gap", "note": "used the wrong distribution"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon() + 12 * MINUTE,
    );
    let counted = super::evidence::errors(&conn, None);
    assert_eq!(counted["slips"], 1, "{counted}");
    assert_eq!(counted["gaps"], 1, "{counted}");
    assert_eq!(counted["unsaid"], 1, "{counted}");
    assert_eq!(
        counted["latest_slips"][0]["note"],
        "dropped a minus sign in the last line"
    );
    let now = noon() + DAY;
    let lines = super::schedule::sitting_lines(&conn, None, None, now, now, false);
    assert!(
        lines.iter().any(|l| l.contains("1 from a slip")
            && l.contains("1 from a gap")
            && l.contains("y (dropped a minus sign in the last line)")),
        "{lines:#?}"
    );
    let row = row_of(&listed(&conn, None, now), "y");
    assert_eq!(row["slips"], 1, "{row}");
}

#[test]
fn an_error_kind_on_a_right_mark_is_not_kept() {
    let mut conn = store::in_memory().unwrap();
    let said = say(
        &mut conn,
        1,
        json!({"message": "answer", "answers": [{"items": [{"item": "x", "mark": "right", "error": "slip"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon(),
    );
    assert_eq!(outcome(&said, "x"), "pass");
    let kept: Option<String> = conn
        .query_row("SELECT error FROM marks WHERE item = 'x'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, None);
}

#[test]
fn a_correction_can_say_a_miss_was_a_slip_and_the_passes_it_cleared_stand_again() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "new_setting");
    ask_again(&mut conn, &mut n, "x", noon() + 4 * DAY);
    n += 1;
    let missed = say(&mut conn, n, wrong("x"), noon() + 4 * DAY + MINUTE);
    let cleared = row_of(&listed(&conn, None, noon() + 4 * DAY + 2 * MINUTE), "x");
    assert_eq!(cleared["pass_days"].as_array().map(Vec::len), Some(0));
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "talk", "correct": [{"answer": missed.answers[0].id, "item": "x", "mark": "partly", "error": "slip", "note": "copied 34 as 43"}]}),
        noon() + 4 * DAY + 3 * MINUTE,
    );
    let after = row_of(&listed(&conn, None, noon() + 4 * DAY + 4 * MINUTE), "x");
    assert_eq!(
        after["pass_days"].as_array().map(Vec::len),
        Some(2),
        "{after}"
    );
    assert_eq!(after["settled"], true, "{after}");
}

#[test]
fn a_record_from_before_error_kinds_is_brought_up_to_date_and_keeps_every_row() {
    let conn = store::in_memory_as_made_before_error_kinds().unwrap();
    conn.execute_batch(
        "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_reported, record_json)
           VALUES('t1', 'claude:lesson', NULL, 1000, '2026-12-01', 'answer', 1, '{}');
         INSERT INTO answers(answer_id, turn_no, kind, posed, help, at_ms, day)
           VALUES('a1', 1, 'practice', 'as_source', 'none', 1000, '2026-12-01');
         INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES(1, 'x', 'wrong', 'missed', 'wrong');
         INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms)
           VALUES(1, 'x', 1, 'partly', 'missed', 'partly', NULL, 2000);",
    )
    .unwrap();
    let mut conn = store::brought_up_to_date(conn).unwrap();
    let version: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(version, "10");
    let (mark, error): (String, Option<String>) = conn
        .query_row("SELECT mark, error FROM marks WHERE item = 'x'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((mark.as_str(), error), ("partly", None));
    let rows: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM answer_items) + (SELECT count(*) FROM corrections)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 2);
    say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [{"item": "x", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon(),
    );
    say(
        &mut conn,
        3,
        json!({"message": "answer", "answers": [{"items": [{"item": "x", "mark": "partly", "error": "slip"}], "help": "none", "source": "closed", "posed": "as_source"}]}),
        noon() + DAY,
    );
    let kept: Option<String> = conn
        .query_row(
            "SELECT error FROM answer_items WHERE answer_no = 3",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept.as_deref(), Some("slip"));
    conn.execute(
        "INSERT INTO computes(receipt, at_ms) VALUES('cmp_migrated000001', 1000)",
        [],
    )
    .unwrap();
    assert!(conn.execute("DELETE FROM computes", []).is_err());
}

fn task_only(item: &str, task: &str) -> Value {
    json!({"message": "talk", "reply": {"explained": [], "task": {"ref": task, "items": [item], "posed": "as_source"}}})
}

fn tasks_in(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_task_sent_again_while_answering_a_question_is_the_same_task_and_no_earlier_showing() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    say(
        &mut conn,
        2,
        json!({"message": "question", "reply": {"explained": [], "task": {"ref": "d1", "items": ["a"], "posed": "as_source"}}}),
        noon() + 2 * MINUTE,
    );
    let answered = say(&mut conn, 3, right("a"), noon() + 5 * MINUTE);
    assert_eq!(
        outcome(&answered, "a"),
        "pass",
        "{}",
        answered.answers[0].marks[0].2.why
    );
    assert_eq!(tasks_in(&conn), 1, "the task sent again is the same task");
    say(&mut conn, 4, task_only("a", "d1"), noon() + 6 * MINUTE);
    assert_eq!(
        tasks_in(&conn),
        2,
        "set again after it was answered, it is a new task"
    );
    say(
        &mut conn,
        5,
        json!({"message": "question", "reply": {"explained": [], "task": {"ref": "d1", "items": ["a"], "posed": "step_supplied"}}}),
        noon() + 7 * MINUTE,
    );
    assert_eq!(tasks_in(&conn), 3, "posed another way, it is a new task");
}

#[test]
fn a_task_sent_again_with_one_more_item_keeps_its_row_and_gains_the_item() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    say(
        &mut conn,
        2,
        json!({"message": "question", "reply": {"explained": [], "task": {"ref": "d1", "items": ["a", "b"], "posed": "as_source"}}}),
        noon() + 2 * MINUTE,
    );
    assert_eq!(tasks_in(&conn), 1);
    let items: i64 = conn
        .query_row("SELECT count(*) FROM task_items", [], |r| r.get(0))
        .unwrap();
    assert_eq!(items, 2);
}

fn corrected_to(answer: &str, item: &str, mark: &str) -> Value {
    json!({"message": "talk", "correct": [{"answer": answer, "item": item, "mark": mark, "note": "looked at the working again"}]})
}

#[test]
fn how_sure_you_were_counts_a_mark_as_corrected() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    let answered = say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed", "confidence": "sure"}]}),
        noon() + MINUTE,
    );
    say(
        &mut conn,
        3,
        corrected_to(&answered.answers[0].id, "a", "wrong"),
        noon() + 2 * MINUTE,
    );
    let sure = super::evidence::sureness(&conn);
    assert_eq!(sure[0]["said"], "sure", "{sure}");
    assert_eq!(sure[0]["parts"], 1, "{sure}");
    assert_eq!(
        sure[0]["right"], 0,
        "the answer was corrected to wrong: {sure}"
    );
}

#[test]
fn the_closing_lines_count_a_pass_whose_first_mark_was_blank() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    let answered = say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "blank"}], "help": "none", "source": "closed"}]}),
        noon() + MINUTE,
    );
    say(
        &mut conn,
        3,
        corrected_to(&answered.answers[0].id, "a", "right"),
        noon() + 2 * MINUTE,
    );
    let closing = super::schedule::closing(&conn, None, None, noon() + 10 * MINUTE)
        .expect("an answer was marked today");
    assert_eq!(closing.earned, vec!["a".to_owned()]);
}

#[test]
fn the_closing_lines_leave_out_an_answer_corrected_to_blank() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    let answered = say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "wrong"}], "help": "none", "source": "closed"}]}),
        noon() + MINUTE,
    );
    say(
        &mut conn,
        3,
        corrected_to(&answered.answers[0].id, "a", "blank"),
        noon() + 2 * MINUTE,
    );
    assert!(super::schedule::closing(&conn, None, None, noon() + 10 * MINUTE).is_none());
}

fn two_tests() -> crate::course_map::RecordView {
    crate::course_map::RecordView {
        targets: vec![
            crate::course_map::RecordTarget {
                slug: "near".into(),
                label: "Quiz".into(),
                ..target(3, None, vec![])
            },
            target(40, None, vec![]),
        ],
        ..Default::default()
    }
}

#[test]
fn due_on_the_course_map_is_worked_out_for_the_target_being_viewed() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon(), "as_source");
    pass_on(&mut conn, &mut n, "x", noon() + DAY, "as_source");
    let now = noon() + 2 * DAY;
    let view = two_tests();
    let for_near = super::schedule::to_json(&conn, Some(&view), Some("near"), now);
    assert_eq!(
        row_of(&for_near, "x")["due_now"],
        true,
        "the schedule for the near test: {for_near}"
    );
    let viewed = super::evidence::read(&conn, Some(&view), Some("near"), now);
    assert!(
        viewed.items["x"].due,
        "the last turn was for the far test, and the near one is being viewed"
    );
    let far = super::evidence::read(&conn, Some(&view), Some("m"), now);
    assert!(!far.items["x"].due, "for the far test it is not due yet");
    let unnamed = super::evidence::read(&conn, Some(&view), None, now);
    assert!(
        !unnamed.items["x"].due,
        "with no target named, the last turn's target is used"
    );
}

fn say_as(conn: &mut Connection, n: u32, request: Value, said: turn::Said, at: i64) -> Committed {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let (id, event) = (
        crate::ids::TurnId::parse(&format!("t{n}")).unwrap(),
        format!("e{n}"),
    );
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
        said,
        at,
    )
    .unwrap()
}

fn stored_source(conn: &Connection, item: &str) -> (Option<String>, Option<String>) {
    conn.query_row(
        "SELECT a.source, m.source FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE m.item = ?1 ORDER BY m.answer_no DESC LIMIT 1",
        [item],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn source_said(item: &str, source: Option<&str>) -> Value {
    let mut answer = json!({"items": [{"item": item, "mark": "right"}], "help": "none"});
    if let Some(source) = source {
        answer["source"] = json!(source);
    }
    json!({"message": "answer", "answers": [answer]})
}

fn from_memory(answer: &str, item: &str, source: &str) -> Value {
    json!({"message": "talk", "correct": [{"answer": answer, "item": item, "mark": "right", "source": source}]})
}

#[test]
fn the_tutors_source_is_taken_but_a_look_the_window_saw_stays_and_nothing_said_is_kept_as_nothing()
{
    use turn::SourceState::{Closed, Open, Peeked};
    let mut conn = store::in_memory().unwrap();
    for (i, (window, tutor, kept, outcome_is)) in [
        (None, None, None, "practised"),
        (None, Some("closed"), Some("closed"), "pass"),
        (None, Some("peeked"), Some("peeked"), "practised"),
        (Some(Closed), None, Some("closed"), "pass"),
        (Some(Closed), Some("open"), Some("open"), "practised"),
        (Some(Open), Some("closed"), Some("closed"), "pass"),
        (Some(Peeked), None, Some("peeked"), "practised"),
        (Some(Peeked), Some("closed"), Some("peeked"), "practised"),
    ]
    .into_iter()
    .enumerate()
    {
        let i = u32::try_from(i).unwrap();
        let item = format!("i{i}");
        let at = noon() + i64::from(i) * 10 * MINUTE;
        say(&mut conn, 2 * i + 1, task_only(&item, &format!("d{i}")), at);
        let said = turn::Said {
            source: window,
            ..Default::default()
        };
        let answered = say_as(
            &mut conn,
            2 * i + 2,
            source_said(&item, tutor),
            said,
            at + MINUTE,
        );
        assert_eq!(
            outcome(&answered, &item),
            outcome_is,
            "{window:?} {tutor:?}"
        );
        assert!(answered.warnings.is_empty(), "{:?}", answered.warnings);
        assert_eq!(
            stored_source(&conn, &item),
            (kept.map(str::to_owned), kept.map(str::to_owned)),
            "{window:?} {tutor:?}"
        );
    }
}

#[test]
fn a_right_answer_on_a_later_day_becomes_a_pass_when_the_learner_says_it_was_from_memory() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    say(&mut conn, 2, task_only("x", "d2"), noon() + DAY);
    let answered = say(&mut conn, 3, source_said("x", None), noon() + DAY + MINUTE);
    assert_eq!(outcome(&answered, "x"), "practised");
    assert_eq!(
        why(&answered, "x"),
        "nobody said whether it was from memory"
    );
    let passes = |conn: &Connection, at: i64| {
        row_of(&listed(conn, None, at), "x")["pass_days"]
            .as_array()
            .map(Vec::len)
    };
    assert_eq!(passes(&conn, noon() + DAY + 2 * MINUTE), Some(0));

    let id = answered.answers[0].id.clone();
    let corrected = say(
        &mut conn,
        4,
        from_memory(&id, "x", "closed"),
        noon() + DAY + 3 * MINUTE,
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "pass");
    assert_eq!(passes(&conn, noon() + DAY + 4 * MINUTE), Some(1));
    assert_eq!(
        stored_source(&conn, "x"),
        (None, Some("closed".to_owned())),
        "the first recording stands and the correction lies over it"
    );

    let wrong_after_all = say(
        &mut conn,
        5,
        json!({"message": "talk", "correct": [{"answer": id, "item": "x", "mark": "wrong"}]}),
        noon() + DAY + 5 * MINUTE,
    );
    assert_eq!(wrong_after_all.corrected[0].outcome.outcome, "missed");
    assert_eq!(passes(&conn, noon() + DAY + 6 * MINUTE), Some(0));
    let right_again = say(
        &mut conn,
        6,
        json!({"message": "talk", "correct": [{"answer": id, "item": "x", "mark": "right"}]}),
        noon() + DAY + 7 * MINUTE,
    );
    assert_eq!(
        right_again.corrected[0].outcome.outcome, "pass",
        "a later correction that names no source keeps the corrected one"
    );
    assert_eq!(passes(&conn, noon() + DAY + 8 * MINUTE), Some(1));
    assert!(super::state::projections_current(&conn));
}

#[test]
fn an_answer_from_memory_on_the_day_it_was_taught_stays_practice_and_says_why() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), at_clock(10, 12, 0));
    let answered = say(&mut conn, 2, source_said("x", None), at_clock(10, 12, 5));
    let same_day =
        "shown or asked earlier the same day, at 12:00, so it can count from 04:00 tomorrow";
    assert_eq!(why(&answered, "x"), same_day);
    let corrected = say(
        &mut conn,
        3,
        from_memory(&answered.answers[0].id, "x", "closed"),
        at_clock(10, 12, 6),
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "practised");
    assert_eq!(corrected.corrected[0].outcome.why, same_day);
}

#[test]
fn a_look_the_window_saw_is_put_right_only_by_a_correction() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("x", "d1"), noon());
    let peeked = turn::Said {
        source: Some(turn::SourceState::Peeked),
        ..Default::default()
    };
    let answered = say_as(
        &mut conn,
        2,
        source_said("x", Some("closed")),
        peeked,
        noon() + MINUTE,
    );
    assert_eq!(outcome(&answered, "x"), "practised");
    assert_eq!(why(&answered, "x"), "the source was peeked");
    let corrected = say(
        &mut conn,
        3,
        from_memory(&answered.answers[0].id, "x", "closed"),
        noon() + 2 * MINUTE,
    );
    assert_eq!(corrected.corrected[0].outcome.outcome, "pass");
    assert_eq!(
        stored_source(&conn, "x"),
        (Some("peeked".to_owned()), Some("closed".to_owned()))
    );
}

#[test]
fn a_corrected_source_holds_for_every_item_of_the_answer() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d1", "items": ["x", "y", "z"], "posed": "as_source"}}}),
        noon(),
    );
    let answered = say(
        &mut conn,
        2,
        json!({"message": "answer", "answers": [{"items": [
            {"item": "x", "mark": "right"}, {"item": "y", "mark": "right"}, {"item": "z", "mark": "wrong", "error": "slip"}],
            "help": "none"}]}),
        noon() + MINUTE,
    );
    let id = answered.answers[0].id.clone();
    let corrected = say(
        &mut conn,
        3,
        from_memory(&id, "x", "closed"),
        noon() + 2 * MINUTE,
    );
    let outcomes: Vec<(&str, &str)> = corrected
        .corrected
        .iter()
        .map(|c| (c.item.as_str(), c.outcome.outcome))
        .collect();
    assert_eq!(outcomes, [("x", "pass"), ("y", "pass")]);
    let after = listed(&conn, None, noon() + 3 * MINUTE);
    for item in ["x", "y"] {
        assert_eq!(
            row_of(&after, item)["pass_days"].as_array().map(Vec::len),
            Some(1),
            "{item}: {after}"
        );
    }
    let kept = say(
        &mut conn,
        4,
        json!({"message": "talk", "correct": [{"answer": id, "item": "z", "mark": "wrong", "note": "lost a sign"}]}),
        noon() + 4 * MINUTE,
    );
    assert_eq!(kept.corrected[0].outcome.outcome, "missed");
    assert_eq!(
        error_of(&conn, "z").as_deref(),
        Some("slip"),
        "a correction that keeps the mark and names no kind keeps the kind"
    );
    assert!(super::state::projections_current(&conn));
}

#[test]
fn an_answer_with_no_source_said_is_not_a_look_at_the_notes() {
    let mut conn = store::in_memory().unwrap();
    for (n, (item, source)) in [("unsaid", None), ("open", Some("open"))]
        .into_iter()
        .enumerate()
    {
        let n = u32::try_from(n).unwrap();
        say(&mut conn, 2 * n + 1, task_only(item, item), noon());
        let mut missed = source_said(item, source);
        missed["answers"][0]["items"][0]["mark"] = json!("wrong");
        say(&mut conn, 2 * n + 2, missed, noon() + MINUTE);
    }
    let looked = |item: &str| {
        super::state::events(&conn, noon() + DAY)[item]
            .iter()
            .map(|event| event.looked)
            .collect::<Vec<_>>()
    };
    assert_eq!(looked("unsaid"), [false]);
    assert_eq!(looked("open"), [true]);
}

#[test]
fn a_record_one_version_back_gets_the_view_that_leaves_out_struck_answers() {
    let conn = store::in_memory().unwrap();
    let view = |conn: &Connection| -> String {
        conn.query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'noticed'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    let now = view(&conn);
    assert!(now.contains("answer_strikes"), "{now}");
    conn.execute_batch(
        "DROP VIEW noticed;
         CREATE VIEW noticed AS SELECT turn_no, item, kind AS saw, text AS words, at_ms FROM observations;
         UPDATE meta SET value = '8' WHERE key = 'version';",
    )
    .unwrap();
    assert_eq!(view(&store::brought_up_to_date(conn).unwrap()), now);
}

#[test]
fn a_record_made_before_a_source_could_be_corrected_is_brought_up_to_date_and_can_be_put_right() {
    let old = store::in_memory_as_made_before_a_source_could_be_corrected().unwrap();
    old.execute_batch(
        "INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES
           (1, 't1', 'claude:lesson', 1000, '2026-12-01', 'answer', '{}'),
           (2, 't2', 'claude:lesson', 2000, '2026-12-01', 'talk', '{}');
         INSERT INTO tasks(task_no, turn_no, thread, ref, posed) VALUES (1, 1, 'claude:lesson', 'd1', 'as_source');
         INSERT INTO answers(answer_no, answer_id, turn_no, kind, posed, help, source, at_ms, day) VALUES
           (1, 'a1', 1, 'practice', 'as_source', 'none', 'open', 1000, '2026-12-01');
         INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES
           (1, 'latched', 'right', 'practised', 'the window did not say the source was closed'),
           (1, 'fixed', 'wrong', 'missed', 'wrong');
         INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms) VALUES
           (1, 'fixed', 2, 'right', 'practised', 'the window did not say the source was closed', 'misread', 2000);
         INSERT INTO second_opinions(answer_no, verdict, reason, at_ms) VALUES (1, 'wrong', 'the sign', 1500);",
    )
    .unwrap();
    let mut conn = store::brought_up_to_date(old).unwrap();
    let (version, corrections, opinion): (String, i64, String) = conn
        .query_row(
            "SELECT (SELECT value FROM meta WHERE key = 'version'), (SELECT count(*) FROM corrections),
                    (SELECT reason FROM second_opinions)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (version.as_str(), corrections, opinion.as_str()),
        ("10", 1, "the sign")
    );
    for item in ["latched", "fixed"] {
        assert_eq!(
            marks_of(&conn, "a1", item),
            ("right".to_owned(), "practised".to_owned())
        );
        assert_eq!(
            stored_source(&conn, item),
            (Some("open".to_owned()), Some("open".to_owned()))
        );
    }
    let corrected = sent(&mut conn, 3, from_memory("a1", "latched", "closed"), 3000).unwrap();
    assert!(
        corrected
            .corrected
            .iter()
            .all(|c| c.outcome.outcome == "pass"),
        "both items of the answer are decided again"
    );
    for refused in [
        "UPDATE corrections SET source = 'open'",
        "DELETE FROM corrections",
        "DELETE FROM second_opinions",
        "INSERT INTO corrections(answer_no, item, turn_no, mark, outcome, why, source, at_ms) VALUES (1, 'fixed', 2, 'right', 'pass', 'x', 'glanced', 4000)",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
    let again = store::brought_up_to_date(conn).unwrap();
    assert_eq!(
        marks_of(&again, "a1", "latched"),
        ("right".to_owned(), "pass".to_owned())
    );
}

#[test]
fn the_result_carries_a_sentence_for_the_learner_only_when_the_source_alone_kept_a_right_answer_from_a_pass()
 {
    let mut conn = store::in_memory().unwrap();
    let told = |conn: &Connection, request: &Value, committed: &Committed, at: i64| {
        let request: TurnRequest = serde_json::from_value(request.clone()).unwrap();
        super::facts::result(conn, None, committed, &request, at)
            .get("tell_learner")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let mut n = 0;
    let mut ask = |conn: &mut Connection, request: Value, at: i64| {
        n += 1;
        let committed = say(conn, n, request.clone(), at);
        let sentence = told(conn, &request, &committed, at);
        (committed, sentence)
    };
    let start = at_clock(10, 12, 0);
    assert_eq!(ask(&mut conn, set("x", "d1"), start).1, None);
    assert_eq!(
        ask(&mut conn, source_said("x", None), start + MINUTE).1,
        None,
        "a right step on the day it was taught says nothing about passes"
    );
    ask(&mut conn, task_only("x", "d2"), start + DAY);
    let (unsaid, sentence) = ask(&mut conn, source_said("x", None), start + DAY + MINUTE);
    assert_eq!(
        sentence.as_deref(),
        Some("Right. It counts as a pass if you did it from memory.")
    );
    let id = unsaid.answers[0].id.clone();
    let (_, sentence) = ask(
        &mut conn,
        from_memory(&id, "x", "closed"),
        start + DAY + 2 * MINUTE,
    );
    assert_eq!(sentence, None, "a pass needs no explanation");
    for (request, words) in [
        (source_said("y", Some("open")), None),
        (source_said("met for the first time", None), None),
        (wrong("z"), None),
        (
            json!({"message": "answer", "answers": [{"items": [{"item": "w", "mark": "right"}], "help": "hint"}]}),
            None,
        ),
        (
            json!({"message": "answer", "answers": [
                {"ref": "Q1", "items": [{"item": "p", "mark": "right"}], "help": "none", "posed": "as_source"},
                {"ref": "Q2", "items": [{"item": "q", "mark": "right"}], "help": "none", "posed": "as_source"},
                {"ref": "Q3", "items": [{"item": "r", "mark": "wrong"}], "help": "none", "posed": "as_source"}]}),
            Some("Q1, Q2: Right. It counts as a pass if you did it from memory."),
        ),
    ] {
        ask(&mut conn, task_only("set", "d3"), start + 2 * DAY);
        let (_, sentence) = ask(&mut conn, request.clone(), start + 2 * DAY + MINUTE);
        assert_eq!(sentence.as_deref(), words, "{request}");
    }
    let id = {
        ask(&mut conn, task_only("u", "d4"), start + 3 * DAY);
        let (kept, _) = ask(&mut conn, wrong("u"), start + 3 * DAY + MINUTE);
        kept.answers[0].id.clone()
    };
    let both = json!({
        "message": "answer",
        "answers": [{"items": [{"item": "x", "mark": "right"}], "help": "none", "posed": "as_source"}],
        "correct": [{"answer": id, "item": "u", "mark": "wrong", "note": "the sign"}],
    });
    let (_, sentence) = ask(&mut conn, both, start + 4 * DAY + MINUTE);
    assert_eq!(
        sentence.as_deref(),
        Some("x: Right. It counts as a pass if you did it from memory."),
        "an answer that names no question is told by its idea"
    );
}

fn missed_with(item: &str, note: &str, error: Option<&str>) -> Value {
    let mut part = json!({"item": item, "mark": "wrong", "note": note});
    if let Some(error) = error {
        part["error"] = json!(error);
    }
    json!({"message": "answer", "answers": [{"items": [part], "help": "none", "source": "closed", "posed": "as_source"}]})
}

#[test]
fn a_sittings_first_turn_lists_the_latest_twenty_misses_newest_first_with_a_count_for_a_repeat() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let mut last = String::new();
    for step in 0..23i64 {
        n += 1;
        let kept = say(
            &mut conn,
            n,
            missed_with(&format!("i{step}"), &format!("broke at step {step}"), None),
            noon() + step * MINUTE,
        );
        last = kept.answers[0].id.clone();
    }
    n += 1;
    say(
        &mut conn,
        n,
        missed_with("i3", "took it for i4 again", Some("gap")),
        noon() + 30 * MINUTE,
    );
    pass_on(&mut conn, &mut n, "s1", noon() - DAY, "as_source");
    n += 1;
    say(
        &mut conn,
        n,
        missed_with("s1", "dropped a minus sign", Some("slip")),
        noon() + 31 * MINUTE,
    );
    n += 1;
    say(
        &mut conn,
        n,
        correct(&last, "i22", "right"),
        noon() + 32 * MINUTE,
    );
    let now = noon() + DAY;
    let lines = super::facts::state_lines(&conn, None, None, None, now, Some(false));
    let at = lines
        .iter()
        .position(|line| line.starts_with("Latest misses"))
        .unwrap_or_else(|| panic!("no misses listed in {lines:#?}"));
    let notes: Vec<&String> = lines[at + 1..]
        .iter()
        .take_while(|line| line.starts_with("- "))
        .collect();
    assert_eq!(notes.len(), 20, "{notes:#?}");
    assert!(
        notes[0].contains("i3")
            && notes[0].contains("took it for i4 again")
            && notes[0].contains("missed 2 times"),
        "{notes:#?}"
    );
    assert!(
        notes[1].contains("broke at step 21"),
        "a mark corrected to right is no miss: {notes:#?}"
    );
    assert!(
        !notes
            .iter()
            .any(|line| line.contains("dropped a minus sign")),
        "a slip is counted on its own line: {notes:#?}"
    );
    assert!(
        !notes.iter().any(|line| line.contains("missed 1 time")),
        "{notes:#?}"
    );
}

#[test]
fn an_open_task_line_cut_short_in_the_notice_says_so_and_a_short_one_does_not() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, task_only("a", "d1"), noon());
    let short = super::facts::turn_facts(&conn, None, "claude:lesson", noon() + MINUTE, false);
    let (_, line) = short
        .iter()
        .find(|(_, fact)| fact.contains("Open task:"))
        .unwrap();
    assert!(!line.contains("cut"), "{line}");
    let items: Vec<String> = (1..=30).map(|n| format!("lecture-08.item-{n}")).collect();
    say(
        &mut conn,
        2,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "big", "items": items, "posed": "as_source"}}}),
        noon() + 2 * MINUTE,
    );
    let long = super::facts::turn_facts(&conn, None, "claude:lesson", noon() + 3 * MINUTE, false);
    let (_, line) = long
        .iter()
        .find(|(_, fact)| fact.contains("Open task:"))
        .unwrap();
    assert!(
        line.contains("cut short") && line.contains("the turn's result gives it whole"),
        "{line}"
    );
}

#[test]
fn the_schedule_says_whether_the_next_message_begins_a_sitting() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "x", noon());
    let begins = |conn: &Connection, now: i64| {
        super::schedule::to_json(conn, None, None, now)["sitting"]["begins"].clone()
    };
    assert_eq!(
        begins(&conn, noon() + 10 * MINUTE),
        json!(false),
        "a turn ten minutes ago is the same sitting"
    );
    assert_eq!(
        begins(&conn, noon() + DAY),
        json!(true),
        "the gap that ends a sitting has passed"
    );
    n += 1;
    say(
        &mut conn,
        n,
        json!({"message": "talk", "end_sitting": true}),
        noon() + 5 * MINUTE,
    );
    assert_eq!(
        begins(&conn, noon() + 10 * MINUTE),
        json!(true),
        "he said he was stopping, so the next message begins a sitting"
    );
}

fn own_ids() -> turn::Said {
    turn::Said {
        own_ids: true,
        ..Default::default()
    }
}

fn explained_beside(explained: &str, item: &str, task: &str) -> Value {
    json!({"message": "explain", "reply": {"explained": [explained], "task": {"ref": task, "items": [item], "posed": "new_setting"}}})
}

fn why(committed: &Committed, item: &str) -> String {
    committed.answers[0]
        .marks
        .iter()
        .find(|(i, _, _, _)| i == item)
        .map(|(_, _, o, _)| o.why.clone())
        .unwrap()
}

#[test]
fn with_no_course_map_an_id_first_named_beside_another_ids_explanation_is_practice_that_day() {
    let mut conn = store::in_memory().unwrap();
    say_as(
        &mut conn,
        1,
        explained_beside("scaling", "a-x-plus-b", "d1"),
        own_ids(),
        noon(),
    );
    let answered = say_as(
        &mut conn,
        2,
        right("a-x-plus-b"),
        own_ids(),
        noon() + 5 * MINUTE,
    );
    assert_eq!(outcome(&answered, "a-x-plus-b"), "practised");
    let said = why(&answered, "a-x-plus-b");
    assert!(
        said.contains("scaling") && said.contains("no course map"),
        "{said}"
    );
}

#[test]
fn the_same_reply_on_a_course_map_or_on_a_later_day_or_for_an_id_named_before_still_earns_a_pass() {
    let mut mapped = store::in_memory().unwrap();
    say(
        &mut mapped,
        1,
        explained_beside("scaling", "a-x-plus-b", "d1"),
        noon(),
    );
    let answered = say(&mut mapped, 2, right("a-x-plus-b"), noon() + 5 * MINUTE);
    assert_eq!(outcome(&answered, "a-x-plus-b"), "pass");

    let mut later = store::in_memory().unwrap();
    say_as(
        &mut later,
        1,
        explained_beside("scaling", "a-x-plus-b", "d1"),
        own_ids(),
        noon(),
    );
    let answered = say_as(&mut later, 2, right("a-x-plus-b"), own_ids(), noon() + DAY);
    assert_eq!(outcome(&answered, "a-x-plus-b"), "pass");

    let mut known = store::in_memory().unwrap();
    say_as(&mut known, 1, task_only("b", "d0"), own_ids(), noon() - DAY);
    say_as(&mut known, 2, wrong("b"), own_ids(), noon() - DAY + MINUTE);
    say_as(
        &mut known,
        3,
        explained_beside("scaling", "b", "d1"),
        own_ids(),
        noon(),
    );
    let answered = say_as(&mut known, 4, right("b"), own_ids(), noon() + 5 * MINUTE);
    assert_eq!(outcome(&answered, "b"), "pass");
}

fn recorded(conn: &Connection, committed: &Committed, request: Value, at: i64) -> String {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let result = super::facts::result(conn, None, committed, &request, at);
    result["recorded"][0].as_str().unwrap().to_owned()
}

fn wrong_as(item: &str, error: Option<&str>) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "wrong", "error": error, "note": "took the sample for its mean"}], "help": "none", "source": "closed"}]})
}

#[test]
fn the_line_for_a_miss_says_whether_it_was_a_gap_or_a_slip() {
    let mut conn = store::in_memory().unwrap();
    let mut at = noon();
    let mut lines = Vec::new();
    let mut n = 0u32;
    for (i, error) in [Some("gap"), None, Some("slip"), Some("slip")]
        .into_iter()
        .enumerate()
    {
        if i == 2 {
            pass_on(&mut conn, &mut n, "a", at, "as_source");
            at += DAY;
        }
        n += 1;
        say(&mut conn, n, task_only("a", &format!("d{n}")), at);
        let request = wrong_as("a", error);
        n += 1;
        let missed = say(&mut conn, n, request.clone(), at + MINUTE);
        lines.push(recorded(&conn, &missed, request, at + MINUTE));
        at += DAY;
    }
    assert_eq!(
        lines,
        [
            "a wrong: a gap",
            "a wrong: no kind said, so it counts as a gap",
            "a wrong: a slip",
            "a wrong: a gap, the second slip with no pass in between",
        ]
    );

    n += 1;
    say(&mut conn, n, task_only("b", "d7"), at);
    n += 1;
    let answered = say(&mut conn, n, right("b"), at + MINUTE);
    let request = json!({"message": "talk", "correct": [{"answer": answered.answers[0].id, "item": "b", "mark": "wrong", "error": "gap", "note": "the key was misread"}]});
    n += 1;
    let corrected = say(&mut conn, n, request.clone(), at + 2 * MINUTE);
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let result = super::facts::result(&conn, None, &corrected, &request, at + 2 * MINUTE);
    let line = result["corrected"][0].as_str().unwrap();
    assert!(line.ends_with(" now wrong: a gap"), "{line}");
}

fn timed_checks(conn: &mut Connection, n: &mut u32, from: i64) {
    for i in 0..3 {
        let item = format!("t{i}");
        miss(conn, n, &item, from + i * 10 * MINUTE);
        let at = from + DAY + i * 20 * MINUTE;
        ask_again(conn, n, &item, at);
        *n += 1;
        say(conn, *n, right(&item), at + 3 * MINUTE);
    }
}

#[test]
fn the_sittings_lines_name_the_checks_and_say_nothing_about_minutes() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    timed_checks(&mut conn, &mut n, noon());
    miss(&mut conn, &mut n, "x", noon() + DAY + 2 * 60 * MINUTE);
    miss(&mut conn, &mut n, "y", noon() + DAY + 3 * 60 * MINUTE);
    let now = noon() + 4 * DAY;
    assert_eq!(super::schedule::pace(&conn, now), Some(3.0));
    let checks = super::schedule::checks_alone(&conn, None, None, now, now, false).len();
    assert_eq!(checks, 5);
    let notice = super::schedule::due_fact(&conn, None, None, now, now, false).unwrap();
    assert!(
        notice.contains("5 to ask on their own") && !notice.contains("min"),
        "{notice}"
    );
    for checks_only in [false, true] {
        let said =
            super::schedule::sitting_lines(&conn, None, None, now, now, checks_only).join("\n");
        assert!(!said.contains("minute"), "{said}");
    }
}

#[test]
fn the_tasks_that_carry_due_items_are_listed_in_the_plans_order_and_the_neediest_is_named() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "passed", noon());
    pass_on(&mut conn, &mut n, "passed", noon() + DAY, "as_source");
    miss(&mut conn, &mut n, "never", noon() + DAY + 10 * MINUTE);
    let now = noon() + 3 * DAY;
    let goal = target(
        30,
        Some(75),
        vec![
            ("task.first", vec!["task.first", "passed"]),
            ("task.second", vec!["task.second", "never"]),
        ],
    );
    let schedule = super::schedule::compute(&conn, Some(&goal), now, now);
    let sitting = schedule.sitting(Some(&goal), None, None, false);
    assert_eq!(sitting.tasks[0].0, "task.second");
    let view = crate::course_map::RecordView {
        targets: vec![goal],
        ..Default::default()
    };
    let lines = super::schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false);
    let line = lines
        .iter()
        .find(|l| l.starts_with("Due, but the plan's next tasks ask them"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    let (first, second) = (
        line.find("task.first carries").unwrap(),
        line.find("task.second carries").unwrap(),
    );
    assert!(first < second, "{line}");
    assert!(
        line.contains("In a short sitting set task.second first."),
        "{line}"
    );
}

#[test]
fn a_check_for_the_fit_is_an_unaided_answer_on_a_later_day_than_the_one_before() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, right("a"), noon() + 5 * MINUTE);
    let cold = |mark: &str, source: &str| json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": mark}], "help": "none", "posed": "as_source", "source": source}]});
    say(&mut conn, 3, cold("right", "closed"), noon() + 6 * MINUTE);
    say(&mut conn, 4, cold("right", "closed"), noon() + DAY);
    say(&mut conn, 5, cold("right", "open"), noon() + 2 * DAY);
    say(&mut conn, 6, cold("wrong", "closed"), noon() + 4 * DAY);
    let found = super::fit::checks(&conn, i64::MAX);
    let shape: Vec<Vec<(u32, f32)>> = found
        .iter()
        .map(|item| item.reviews.iter().map(|r| (r.rating, r.delta_t)).collect())
        .collect();
    assert_eq!(
        shape,
        vec![vec![(3, 0.0), (1, 3.0)]],
        "the two answers of the first day are practice and the one with the source open is no check"
    );
    assert!(!super::fit::due(&conn, noon() + 5 * DAY));
    let fit = super::fit::run(&mut conn, noon() + 5 * DAY).unwrap();
    assert_eq!(fit.checks, 1);
    assert!(!fit.personal);
    assert_eq!(super::fit::last(&conn), Some(fit));
    assert!(!super::state::Model::load(&conn).personal());
    assert!(super::state::projections_current(&conn));
    let shown = super::schedule::to_json(&conn, None, Some("m"), noon() + 5 * DAY);
    assert_eq!(shown["spacing"]["weights"], "standard");
    assert_eq!(shown["spacing"]["fit"]["checks"], 1);
    assert_eq!(shown["spacing"]["fit"]["checks_needed"], 500);
}

fn at_clock(day: u32, hour: u32, minute: u32) -> i64 {
    chrono::Local
        .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
        .unwrap()
        .timestamp_millis()
}

fn cold(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "right"}], "help": "none", "posed": "as_source", "source": "closed"}]})
}

#[test]
fn an_answer_just_after_midnight_to_what_was_shown_just_before_it_is_practice() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), at_clock(10, 23, 55));
    let answered = say(&mut conn, 2, cold("a"), at_clock(11, 0, 5));
    assert_eq!(outcome(&answered, "a"), "practised");
    assert_eq!(
        why(&answered, "a"),
        "shown or asked earlier the same day, at 23:55, so it can count from 06:05"
    );
    let early = say(&mut conn, 3, cold("a"), at_clock(11, 5, 0));
    assert_eq!(outcome(&early, "a"), "practised");
    assert_eq!(
        why(&early, "a"),
        "shown or asked at 00:05, under 6 hours before: a pass needs a night's sleep and 6 hours between, so it can count from 04:00 tomorrow"
    );
    let same_day = say(&mut conn, 4, cold("a"), at_clock(11, 12, 10));
    assert_eq!(outcome(&same_day, "a"), "practised");
    let next = say(&mut conn, 5, cold("a"), at_clock(12, 9, 0));
    assert_eq!(outcome(&next, "a"), "pass");
    let mut slept = store::in_memory().unwrap();
    say(&mut slept, 1, set("b", "d1"), at_clock(10, 23, 55));
    say(&mut slept, 2, cold("b"), at_clock(11, 0, 5));
    let morning = say(&mut slept, 3, cold("b"), at_clock(11, 6, 10));
    assert_eq!(outcome(&morning, "b"), "pass");
}

#[test]
fn an_answer_before_four_in_the_morning_belongs_to_the_night_it_follows() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), at_clock(11, 1, 30));
    let same_night = say(&mut conn, 2, cold("a"), at_clock(11, 3, 30));
    assert_eq!(outcome(&same_night, "a"), "practised");
    assert!(
        why(&same_night, "a").starts_with("shown or asked earlier the same day, at 01:30"),
        "{}",
        why(&same_night, "a")
    );
    let mut fresh = store::in_memory().unwrap();
    say(&mut fresh, 1, set("b", "d1"), at_clock(11, 1, 30));
    let new_day_too_soon = say(&mut fresh, 2, cold("b"), at_clock(11, 4, 30));
    assert_eq!(outcome(&new_day_too_soon, "b"), "practised");
    assert_eq!(
        why(&new_day_too_soon, "b"),
        "shown or asked at 01:30, under 6 hours before: a pass needs a night's sleep and 6 hours between, so it can count from 04:00 tomorrow"
    );
    let mut slept = store::in_memory().unwrap();
    say(&mut slept, 1, set("c", "d1"), at_clock(10, 23, 55));
    let morning = say(&mut slept, 2, cold("c"), at_clock(11, 8, 0));
    assert_eq!(outcome(&morning, "c"), "pass");
}

#[test]
fn a_turn_amended_to_another_kind_of_message_is_counted_as_the_kind_it_became() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "d1", "items": ["a"], "posed": "as_source"}}}),
        noon(),
    );
    let amended: TurnRequest =
        serde_json::from_value(json!({"message": "explain", "reply": {"explained": ["a"]}}))
            .unwrap();
    let unsent = turn::unsent_turn(&conn, "claude:lesson").unwrap().unwrap();
    turn::write(
        &mut conn,
        "claude:lesson",
        &turn::checked(&amended).unwrap(),
        Row::Unsent(unsent),
        turn::Said::default(),
        noon() + MINUTE,
    )
    .unwrap();
    let kinds: Vec<(String, String)> = conn
        .prepare("SELECT t.message, k.message FROM turns t JOIN turn_kinds k USING (turn_no)")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(kinds, [("talk".to_owned(), "explain".to_owned())]);
}

#[test]
fn a_record_on_disk_is_opened_in_wal_mode_with_foreign_keys_and_a_five_second_wait() {
    let folder = std::env::temp_dir().join(format!(
        "magnesium-record-{}",
        crate::workspace::os_random_hex(16).unwrap()
    ));
    std::fs::create_dir(&folder).unwrap();
    let conn =
        store::brought_up_to_date(Connection::open(folder.join("record.sqlite")).unwrap()).unwrap();
    let text = |pragma: &str| -> String {
        conn.query_row(&format!("PRAGMA {pragma}"), [], |r| {
            r.get::<_, rusqlite::types::Value>(0)
        })
        .map(|value| match value {
            rusqlite::types::Value::Integer(n) => n.to_string(),
            rusqlite::types::Value::Text(text) => text,
            other => format!("{other:?}"),
        })
        .unwrap()
    };
    assert_eq!(text("journal_mode"), "wal");
    assert_eq!(text("foreign_keys"), "1");
    assert_eq!(text("busy_timeout"), "5000");
    assert_eq!(text("temp_store"), "2");
    assert_eq!(
        text("synchronous"),
        if crate::workspace::syncs_to_disk() {
            "1"
        } else {
            "0"
        }
    );
    for table in ["item_state_proj", "calibration_proj"] {
        let strict: i64 = conn
            .query_row(
                "SELECT strict FROM pragma_table_list WHERE name = ?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(strict, 1, "{table}");
    }
    drop(conn);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_turn_that_names_an_item_across_two_lines_is_refused_before_it_is_written() {
    let request: TurnRequest = serde_json::from_value(json!({"message": "answer", "answers": [
        {"items": [{"item": "mean\nmedian", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]}))
    .unwrap();
    let refused = turn::checked(&request).err().expect("the id is refused");
    assert!(
        refused.contains("an item id is a short name on one line"),
        "{refused}"
    );
    let kept: TurnRequest = serde_json::from_value(json!({"message": "answer", "answers": [
        {"items": [{"item": "mean", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]}))
    .unwrap();
    assert!(turn::checked(&kept).is_ok());
}

fn photo_answer(item: &str, mark: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": mark, "note": "read the last line as 2.14", "error": "gap"}], "help": "none", "source": "closed", "confidence": "sure"}]})
}

#[test]
fn a_photo_the_tutor_misread_is_put_right_by_a_dispute_and_the_first_mark_stays_on_the_record() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, task_only("a", "d2"), noon() + DAY);
    let missed = say(
        &mut conn,
        3,
        photo_answer("a", "wrong"),
        noon() + DAY + MINUTE,
    );
    let answer = missed.answers[0].id.clone();
    assert_eq!(marks_of(&conn, &answer, "a").1, "missed");
    let before = super::evidence::errors(&conn, None);
    assert_eq!(before["gaps"], 1, "{before}");
    let from_window = turn::said_in(&format!(
        "I think this mark is wrong: a.\n\n(Study window)\nMark disputed: {answer}:a"
    ));
    let request: TurnRequest = serde_json::from_value(json!({"message": "talk", "correct": [{"answer": answer, "item": "a", "mark": "right", "note": "the last line is 2.41; 2.14 is crossed out"}]})).unwrap();
    let row = Row::New {
        id: &crate::ids::TurnId::parse("t4").unwrap(),
        target: Some("m".into()),
        learner_event: Some("e4"),
        reported: false,
    };
    let put_right = turn::write(
        &mut conn,
        "claude:lesson",
        &turn::checked(&request).unwrap(),
        row,
        from_window,
        noon() + DAY + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(put_right.disputed.len(), 1);
    assert_eq!(put_right.disputed[0].mark, "wrong");
    assert_eq!(put_right.corrected[0].outcome.outcome, "pass");
    assert_eq!(
        marks_of(&conn, &answer, "a"),
        ("right".to_owned(), "pass".to_owned())
    );
    let (first, disputes, corrections, first_note): (String, i64, i64, String) = conn
        .query_row(
            "SELECT (SELECT mark FROM answer_items WHERE item = 'a'),
                    (SELECT count(*) FROM disputes),
                    (SELECT count(*) FROM corrections),
                    (SELECT text FROM notes WHERE item = 'a')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(first, "wrong");
    assert_eq!((disputes, corrections), (1, 1));
    assert_eq!(first_note, "read the last line as 2.14");
    let after = super::evidence::errors(&conn, None);
    assert_eq!(after["gaps"], 0, "{after}");
    let sure = super::evidence::sureness(&conn);
    assert_eq!(sure[0]["right"], 1, "{sure}");
    let schedule = super::schedule::compute(&conn, None, noon() + DAY, noon() + DAY + 3 * MINUTE);
    assert_eq!(schedule.items["a"].passes.len(), 1);
}

fn sure_then_later(conn: &mut Connection, count: usize, held: usize) {
    let mut n = 0;
    let mut turn = |conn: &mut Connection, request: Value, at: i64| {
        n += 1;
        say(conn, n, request, at);
    };
    for at in 0..count {
        let item = format!("i{at}");
        let minute = 3 * at as i64 * MINUTE;
        turn(conn, task_only(&item, &format!("d{at}")), noon() + minute);
        turn(
            conn,
            right_with(&item, json!({"confidence": "sure"})),
            noon() + minute + MINUTE,
        );
        turn(
            conn,
            task_only(&item, &format!("l{at}")),
            noon() + DAY + minute,
        );
        let later = if at < held {
            right(&item)
        } else {
            json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": "wrong"}], "help": "none", "source": "closed"}]})
        };
        turn(conn, later, noon() + DAY + minute + MINUTE);
    }
}

#[test]
fn the_sure_sentence_waits_for_seven_sure_answers_asked_again_on_a_later_day() {
    let mut few = store::in_memory().unwrap();
    sure_then_later(&mut few, 6, 2);
    assert_eq!(super::evidence::sureness(&few)[0]["asked_later"], 6);
    assert!(super::evidence::sure_later(&super::evidence::sureness(&few)).is_none());
    let mut enough = store::in_memory().unwrap();
    sure_then_later(&mut enough, 7, 4);
    assert_eq!(
        super::evidence::sure_later(&super::evidence::sureness(&enough)),
        Some(json!({"asked": 7, "held": 4}))
    );
    let mut same_day = store::in_memory().unwrap();
    for at in 0..9 {
        let item = format!("i{at}");
        let minute = 3 * at * MINUTE;
        say(
            &mut same_day,
            (2 * at + 1) as u32,
            task_only(&item, &format!("d{at}")),
            noon() + minute,
        );
        say(
            &mut same_day,
            (2 * at + 2) as u32,
            right_with(&item, json!({"confidence": "sure"})),
            noon() + minute + MINUTE,
        );
    }
    assert!(
        super::evidence::sure_later(&super::evidence::sureness(&same_day)).is_none(),
        "nine sure answers, none asked again on a later day"
    );
}

fn half_or_fewer_hold(asked: u64, each_holds: f64) -> f64 {
    let choose = |n: u64, k: u64| (0..k).fold(1.0, |c, at| c * (n - at) as f64 / (at + 1) as f64);
    (0..=asked / 2)
        .map(|held| {
            choose(asked, held)
                * each_holds.powi(held as i32)
                * (1.0 - each_holds).powi((asked - held) as i32)
        })
        .sum()
}

#[test]
fn seven_is_the_first_count_from_which_chance_seldom_makes_a_sound_sure_look_like_a_coin() {
    let sure = super::metrics::STATED
        .iter()
        .find(|(said, _)| *said == "sure")
        .unwrap()
        .1;
    let rare = |asked: u64| half_or_fewer_hold(asked, sure) < 0.05;
    let first = (1..=60u64).find(|from| (*from..=60).all(rare)).unwrap();
    assert_eq!(first, super::evidence::LATER_CHECKS_FOR_A_SENTENCE);
    assert!(!rare(6), "{}", half_or_fewer_hold(6, sure));
}

#[test]
fn a_record_made_before_the_open_record_keeps_every_mark_and_gains_its_tables_once() {
    let old = store::in_memory_as_made_before_the_open_record().unwrap();
    old.execute_batch(
        "INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES
           (1, 't1', 'claude:lesson', 1000, '2026-12-01', 'answer', '{}');
         INSERT INTO answers(answer_no, answer_id, turn_no, kind, posed, help, source, at_ms, day) VALUES
           (1, 'a1', 1, 'practice', 'as_source', 'none', 'closed', 1000, '2026-12-01');
         INSERT INTO answer_items(answer_no, item, mark, outcome, why) VALUES
           (1, 'variance', 'right', 'pass', 'from memory');",
    )
    .unwrap();
    let conn = store::brought_up_to_date(old).unwrap();
    let conn = store::brought_up_to_date(conn).unwrap();
    assert_eq!(
        marks_of(&conn, "a1", "variance"),
        ("right".to_owned(), "pass".to_owned())
    );
    let (version, empty): (String, i64) = conn
        .query_row(
            "SELECT (SELECT value FROM meta WHERE key = 'version'),
                    (SELECT count(*) FROM standing) + (SELECT count(*) FROM standing_ends)
                    + (SELECT count(*) FROM observations) + (SELECT count(*) FROM observation_strikes)
                    + (SELECT count(*) FROM explained_as) + (SELECT count(*) FROM answer_strikes)
                    + (SELECT count(*) FROM explained_strikes)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((version.as_str(), empty), ("10", 0));
    conn.execute_batch(
        "INSERT INTO answer_strikes(answer_no, struck, at_ms) VALUES (1, 1, 2000);
         INSERT INTO observations(turn_no, item, kind, text, at_ms) VALUES (1, 'bias', 'gap', 'mixes it up with variance', 2000);",
    )
    .unwrap();
    for refused in [
        "DELETE FROM answer_strikes",
        "UPDATE answer_strikes SET struck = 0",
        "DELETE FROM observations",
        "UPDATE observations SET kind = 'used'",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
}

#[test]
fn a_record_made_before_tasks_named_their_checks_links_each_open_task_to_the_one_it_asks() {
    let old = store::in_memory_as_made_before_tasks_named_their_checks().unwrap();
    let at = noon();
    old.execute_batch(&format!(
        "INSERT INTO turns(turn_no, turn_id, thread, at_ms, day, message, record_json) VALUES
           (1, 't1', 'claude:one', {at}, '2026-12-01', 'talk', '{{}}'),
           (2, 't2', 'claude:two', {}, '2026-12-01', 'talk', '{{}}');
         INSERT INTO openings(opening_no, turn_no, ref, items_json, text, key, at_ms) VALUES
           (1, 1, 'Q1', '[\"halving\"]', 'Solve 2x = 6.', 'x = 3', {at}),
           (2, 2, 'Q1', '[\"halving\"]', 'Solve 2x = 10.', 'x = 5', {});
         INSERT INTO tasks(task_no, turn_no, thread, ref, posed) VALUES
           (1, 1, 'claude:one', 'Q1', 'as_source'),
           (2, 2, 'claude:two', 'Q1', 'as_source');
         INSERT INTO task_items(task_no, item) VALUES (1, 'halving'), (2, 'halving');",
        at + MINUTE,
        at + MINUTE
    ))
    .unwrap();
    let conn = store::brought_up_to_date(old).unwrap();
    let conn = store::brought_up_to_date(conn).unwrap();
    let links: Vec<(i64, i64)> = conn
        .prepare("SELECT task_no, opening_no FROM task_openings ORDER BY task_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(links, [(1, 1), (2, 2)]);
    let version: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(version, "10");
    for refused in [
        "DELETE FROM task_openings",
        "UPDATE task_openings SET opening_no = 2",
    ] {
        assert!(conn.execute(refused, []).is_err(), "{refused}");
    }
}

#[test]
fn a_record_written_by_a_later_version_is_refused_and_left_as_it_was() {
    let root = std::env::temp_dir().join(crate::ids::new_id("later-test").unwrap());
    std::fs::create_dir_all(root.join(".magnesium")).unwrap();
    let _folder = Folder(root.clone());
    let workspace = crate::workspace::Workspace::discover(&root)
        .unwrap()
        .unwrap();
    {
        let conn = store::open(&workspace).unwrap();
        conn.execute_batch(&format!(
            "UPDATE meta SET value = '{}' WHERE key = 'version'; DROP VIEW turn_kinds;",
            store::VERSION + 1
        ))
        .unwrap();
    }
    let path = store::path(&workspace);
    let before = std::fs::read(&path).unwrap();
    let refused = store::open(&workspace).err().unwrap();
    assert!(
        refused.contains(&format!(
            "record version {}; this one reads {} and older",
            store::VERSION + 1,
            store::VERSION
        )),
        "{refused}"
    );
    let unread = store::open_read(&workspace).err().unwrap();
    assert_eq!(unread, refused);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let raw = Connection::open(&path).unwrap();
    let still_gone: bool = raw
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'turn_kinds')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(still_gone);
    let later = store::in_memory_as_made_before_tasks_named_their_checks().unwrap();
    later
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'version'",
            [(store::VERSION + 1).to_string()],
        )
        .unwrap();
    assert!(store::brought_up_to_date(later).is_err());
}
