use super::store;
use super::tests::{DAY, MINUTE, noon};
use super::turn::{self, Committed, Row, TurnRequest};
use rusqlite::Connection;
use serde_json::{Value, json};

fn sent_in(
    conn: &mut Connection,
    thread: &str,
    n: u32,
    request: Value,
    at: i64,
) -> Result<Committed, String> {
    sent_with(conn, thread, n, request, turn::Said::default(), at)
}

fn sent_with(
    conn: &mut Connection,
    thread: &str,
    n: u32,
    request: Value,
    said: turn::Said,
    at: i64,
) -> Result<Committed, String> {
    let request: TurnRequest = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = Row::New {
        id: &id,
        target: Some("m".into()),
        learner_event: Some(&event),
        reported: false,
    };
    turn::write(conn, thread, &turn::checked(&request)?, row, said, at)
}

fn said_in(conn: &mut Connection, thread: &str, n: u32, request: Value, at: i64) -> Committed {
    sent_in(conn, thread, n, request, at).unwrap()
}

fn pose(task: &str, items: &[&str], posed: &str) -> Value {
    json!({"message": "talk", "reply": {"explained": [], "task": {"ref": task, "items": items, "posed": posed}}})
}

fn closed(item: &str, mark: &str) -> Value {
    json!({"item": item, "mark": mark})
}

fn task_no(conn: &Connection, reference: &str) -> i64 {
    conn.query_row(
        "SELECT task_no FROM tasks WHERE ref = ?1 ORDER BY task_no DESC LIMIT 1",
        [reference],
        |r| r.get(0),
    )
    .unwrap()
}

fn still_open(conn: &Connection, reference: &str) -> bool {
    conn.query_row(
        "SELECT closed_turn IS NULL FROM tasks WHERE ref = ?1 ORDER BY task_no DESC LIMIT 1",
        [reference],
        |r| r.get(0),
    )
    .unwrap()
}

fn stored(conn: &Connection, answer: &str) -> (Option<String>, String, Option<i64>) {
    conn.query_row(
        "SELECT ref, posed, task_no FROM answers WHERE answer_id = ?1",
        [answer],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn outcome_of(committed: &Committed, answer: usize, item: &str) -> &'static str {
    committed.answers[answer]
        .marks
        .iter()
        .find(|(i, _, _, _)| i == item)
        .map(|(_, _, o, _)| o.outcome)
        .unwrap()
}

#[test]
fn two_conversations_in_one_study_folder_each_keep_their_own_open_task() {
    let mut conn = store::in_memory().unwrap();
    said_in(
        &mut conn,
        "claude:a",
        1,
        pose("a1", &["x"], "as_source"),
        noon(),
    );
    said_in(
        &mut conn,
        "claude:b",
        2,
        pose("b1", &["y"], "new_setting"),
        noon() + MINUTE,
    );
    assert!(
        still_open(&conn, "a1"),
        "a task posed in one conversation leaves the other's open"
    );
    let in_a = said_in(
        &mut conn,
        "claude:a",
        3,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY,
    );
    assert_eq!(
        stored(&conn, &in_a.answers[0].id),
        (
            Some("a1".to_owned()),
            "as_source".to_owned(),
            Some(task_no(&conn, "a1"))
        )
    );
    assert!(
        still_open(&conn, "b1"),
        "answering in a leaves b's task open"
    );
    let in_b = said_in(
        &mut conn,
        "claude:b",
        4,
        json!({"message": "answer", "answers": [{"items": [closed("y", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY + MINUTE,
    );
    assert_eq!(
        stored(&conn, &in_b.answers[0].id),
        (
            Some("b1".to_owned()),
            "new_setting".to_owned(),
            Some(task_no(&conn, "b1"))
        )
    );
}

#[test]
fn a_new_conversation_that_has_set_no_task_picks_up_the_one_left_open() {
    let mut conn = store::in_memory().unwrap();
    said_in(
        &mut conn,
        "claude:old",
        1,
        pose("a1", &["x"], "new_setting"),
        noon(),
    );
    let picked = said_in(
        &mut conn,
        "claude:new",
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY,
    );
    assert_eq!(
        stored(&conn, &picked.answers[0].id),
        (
            Some("a1".to_owned()),
            "new_setting".to_owned(),
            Some(task_no(&conn, "a1"))
        )
    );
    assert!(!still_open(&conn, "a1"));
}

#[test]
fn a_paper_handed_in_while_an_unrelated_lesson_task_is_open_says_how_it_was_posed() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "step_supplied"),
        noon(),
    );
    let paper = |posed: Option<&str>| {
        let mut answers = json!([
            {"ref": "q1", "items": [closed("mean", "right")], "help": "none", "source": "closed"},
            {"ref": "q2", "items": [closed("median", "right")], "help": "none", "source": "closed"}
        ]);
        if let Some(posed) = posed {
            for answer in answers.as_array_mut().unwrap() {
                answer["posed"] = json!(posed);
            }
        }
        json!({"message": "answer", "answers": answers})
    };
    let refused = sent_in(&mut conn, lesson, 2, paper(None), noon() + DAY)
        .err()
        .expect("answers to another paper do not take the open task's framing");
    assert!(
        refused.contains("d1") && refused.contains("q1") && refused.contains("posed"),
        "{refused}"
    );
    let answers: i64 = conn
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(answers, 0);

    let marked = said_in(
        &mut conn,
        lesson,
        3,
        paper(Some("as_source")),
        noon() + DAY + MINUTE,
    );
    assert_eq!(outcome_of(&marked, 0, "mean"), "pass");
    assert_eq!(outcome_of(&marked, 1, "median"), "pass");
    assert_eq!(
        stored(&conn, &marked.answers[0].id),
        (Some("q1".to_owned()), "as_source".to_owned(), None)
    );
    assert!(
        still_open(&conn, "d1"),
        "the lesson's task is still the open one"
    );

    let lone = said_in(
        &mut conn,
        lesson,
        4,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY + 2 * MINUTE,
    );
    assert_eq!(outcome_of(&lone, 0, "x"), "practised");
    assert_eq!(
        stored(&conn, &lone.answers[0].id),
        (
            Some("d1".to_owned()),
            "step_supplied".to_owned(),
            Some(task_no(&conn, "d1"))
        )
    );
}

#[test]
fn a_papers_own_parts_take_its_framing_and_its_task() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("MockA", &["mean", "median"], "new_setting"),
        noon(),
    );
    let marked = said_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [
            {"ref": "MockA.1", "items": [closed("mean", "right")], "help": "none", "source": "closed"},
            {"ref": "mocka q2", "items": [closed("median", "wrong")], "help": "none", "source": "closed"}]}),
        noon() + DAY,
    );
    let mock = task_no(&conn, "MockA");
    for (at, reference) in [(0, "MockA.1"), (1, "mocka q2")] {
        assert_eq!(
            stored(&conn, &marked.answers[at].id),
            (
                Some(reference.to_owned()),
                "new_setting".to_owned(),
                Some(mock)
            )
        );
    }
    assert_eq!(outcome_of(&marked, 0, "mean"), "pass");
    assert!(!still_open(&conn, "MockA"));

    said_in(
        &mut conn,
        lesson,
        3,
        json!({"message": "talk", "opening": [
            {"ref": "m1", "items": ["mean"], "text": "Find the mean of 1 and 0.", "key": "1/2"},
            {"ref": "m2", "items": ["median"], "text": "Find the median of 1, 2 and 9.", "key": "2"}],
            "reply": {"explained": [], "task": {"ref": "mock", "items": ["mean", "median"], "posed": "new_setting"}}}),
        noon() + 2 * DAY,
    );
    let sat = said_in(
        &mut conn,
        lesson,
        4,
        json!({"message": "answer", "answers": [
            {"ref": "m1", "items": [closed("mean", "right")], "help": "none", "source": "closed"},
            {"ref": "m2", "items": [closed("median", "right")], "help": "none", "source": "closed"}]}),
        noon() + 3 * DAY,
    );
    let mock = task_no(&conn, "mock");
    for (at, reference) in [(0, "m1"), (1, "m2")] {
        assert_eq!(
            stored(&conn, &sat.answers[at].id),
            (
                Some(reference.to_owned()),
                "new_setting".to_owned(),
                Some(mock)
            ),
            "a question written as an opening with the paper is a part of it"
        );
    }
}

#[test]
fn due_checks_written_together_are_not_parts_of_the_first_one_posed() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        json!({"message": "talk", "opening": [
            {"ref": "c1", "items": ["mean"], "text": "Find the mean of 1 and 0.", "key": "1/2"},
            {"ref": "c2", "items": ["median"], "text": "Find the median of 1, 2 and 9.", "key": "2"}],
            "reply": {"explained": [], "task": {"ref": "c1", "items": ["mean"], "posed": "step_supplied"}}}),
        noon(),
    );
    let refused = sent_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [
            {"ref": "c1", "items": [closed("mean", "right")], "help": "none", "source": "closed"},
            {"ref": "c2", "items": [closed("median", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY,
    )
    .err()
    .expect("c2 is its own check");
    assert!(refused.contains("c2"), "{refused}");
}

fn looking_again(answer: &str, item: &str, nothing_else: bool) -> turn::Said {
    let mark = turn::Dispute {
        item: item.into(),
        answer: Some(answer.into()),
    };
    turn::Said {
        looked_again: turn::LookedAgain {
            marks: vec![mark],
            nothing_else,
        },
        ..Default::default()
    }
}

#[test]
fn a_look_at_a_mark_again_corrects_it_and_records_no_answer() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    let first = said_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "wrong")], "help": "none", "source": "closed"}]}),
        noon() + DAY,
    );
    let id = first.answers[0].id.clone();
    for (n, item) in [(3, "x"), (4, "y")] {
        let refused = sent_with(
            &mut conn,
            lesson,
            n,
            json!({"message": "answer", "answers": [{"items": [closed(item, "right")], "help": "none", "source": "closed"}]}),
            looking_again(&id, "x", true),
            noon() + DAY + MINUTE,
        )
        .err()
        .expect("a look at a mark is no new answer");
        assert_eq!(refused, turn::LOOK_AGAIN);
    }
    let kept = sent_with(
        &mut conn,
        lesson,
        5,
        json!({"message": "talk", "correct": [{"answer": id, "item": "x", "mark": "partly"}]}),
        looking_again(&id, "x", true),
        noon() + DAY + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(kept.corrected.len(), 1);
    let answers: i64 = conn
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(answers, 1);
}

#[test]
fn a_look_at_a_mark_beside_a_new_answer_refuses_only_the_same_work() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    let first = said_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "wrong")], "help": "none", "source": "closed"}],
               "reply": {"explained": [], "task": {"ref": "d2", "items": ["x"], "posed": "new_setting"}}}),
        noon() + DAY,
    );
    let id = first.answers[0].id.clone();
    let again = |reference: Option<&str>| json!({"message": "answer", "answers": [{"ref": reference, "items": [closed("x", "right")], "help": "none", "source": "closed"}]});
    let refused = sent_with(
        &mut conn,
        lesson,
        3,
        again(Some("d1")),
        looking_again(&id, "x", false),
        noon() + DAY + MINUTE,
    )
    .err()
    .expect("d1 has its mark");
    assert_eq!(refused, turn::LOOK_AGAIN);
    let marked = sent_with(
        &mut conn,
        lesson,
        4,
        again(Some("d2")),
        looking_again(&id, "x", false),
        noon() + DAY + 2 * MINUTE,
    )
    .unwrap();
    assert_eq!(marked.answers[0].question.as_deref(), Some("d2"));
}

#[test]
fn outside_the_window_an_answer_that_does_not_say_its_source_is_practice() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    let unsaid = said_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none"}]}),
        noon() + DAY,
    );
    assert_eq!(outcome_of(&unsaid, 0, "x"), "practised");
    assert!(
        unsaid.answers[0].marks[0]
            .2
            .why
            .contains("nobody said whether it was from memory"),
        "{}",
        unsaid.answers[0].marks[0].2.why
    );
    assert!(unsaid.warnings.is_empty(), "{:?}", unsaid.warnings);

    said_in(
        &mut conn,
        lesson,
        3,
        pose("d2", &["y"], "as_source"),
        noon(),
    );
    let said = said_in(
        &mut conn,
        lesson,
        4,
        json!({"message": "answer", "answers": [{"items": [closed("y", "right")], "help": "none", "source": "closed"}]}),
        noon() + DAY + MINUTE,
    );
    assert_eq!(outcome_of(&said, 0, "y"), "pass");
    assert!(said.warnings.is_empty(), "{:?}", said.warnings);

    said_in(
        &mut conn,
        lesson,
        5,
        pose("d3", &["z"], "as_source"),
        noon(),
    );
    let missed = said_in(
        &mut conn,
        lesson,
        6,
        json!({"message": "answer", "answers": [{"items": [closed("z", "wrong")], "help": "none"}]}),
        noon() + DAY + 2 * MINUTE,
    );
    assert_eq!(outcome_of(&missed, 0, "z"), "missed");
    let test = said_in(
        &mut conn,
        lesson,
        7,
        json!({"message": "answer", "answers": [{"items": [closed("w", "right")], "help": "none", "kind": "test", "test": "Quiz 1", "sat_on": "2026-12-02"}]}),
        noon() + DAY + 3 * MINUTE,
    );
    assert_eq!(outcome_of(&test, 0, "w"), "test");
}

fn right_closed(item: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [closed(item, "right")], "help": "none", "source": "closed"}]})
}

#[test]
fn a_reply_that_sets_a_task_says_what_it_explained() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    let refused = sent_in(
        &mut conn,
        lesson,
        1,
        json!({"message": "talk", "reply": {"task": {"ref": "d1", "items": ["x"], "posed": "as_source"}}}),
        noon(),
    )
    .err()
    .expect("a task with no word on what the reply explained");
    assert_eq!(refused, turn::EXPLAINED_FIRST);
    let tasks: i64 = conn
        .query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tasks, 0);
    assert!(
        sent_in(
            &mut conn,
            lesson,
            2,
            json!({"message": "explain", "reply": {"explained": ["x"]}}),
            noon()
        )
        .is_ok(),
        "a reply that sets no task need not say"
    );
}

#[test]
fn a_task_asked_cold_still_passes_and_one_taught_in_the_same_reply_is_practice() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["a"], "as_source"),
        noon(),
    );
    let later = said_in(&mut conn, lesson, 2, right_closed("a"), noon() + DAY);
    assert_eq!(outcome_of(&later, 0, "a"), "pass");

    said_in(
        &mut conn,
        lesson,
        3,
        pose("d2", &["b"], "as_source"),
        noon(),
    );
    let same_day = said_in(&mut conn, lesson, 4, right_closed("b"), noon() + MINUTE);
    assert_eq!(outcome_of(&same_day, 0, "b"), "pass");
    assert_eq!(
        same_day.answers[0].marks[0].2.why,
        "from a blank page, never shown or asked before"
    );

    said_in(
        &mut conn,
        lesson,
        5,
        json!({"message": "talk", "reply": {"explained": ["c"], "task": {"ref": "d3", "items": ["c"], "posed": "as_source"}}}),
        noon() + 2 * MINUTE,
    );
    let taught = said_in(&mut conn, lesson, 6, right_closed("c"), noon() + 3 * MINUTE);
    assert_eq!(outcome_of(&taught, 0, "c"), "practised");
}

fn standing(conn: &Connection, item: &str, now: i64) -> (Value, Vec<(String, i64, i64)>, Value) {
    let state: String = conn
        .query_row(
            "SELECT state FROM item_state_proj WHERE item = ?1",
            [item],
            |r| r.get(0),
        )
        .unwrap();
    let mut statement = conn
        .prepare("SELECT confidence, answers, right FROM calibration_proj WHERE item = ?1 ORDER BY confidence")
        .unwrap();
    let calibration = statement
        .query_map([item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let metrics = super::metrics::read(conn, None, now);
    let read = json!({
        "calibration": metrics["calibration"],
        "forecast": metrics["forecast"],
        "sureness": super::evidence::sureness(conn),
        "errors": super::evidence::errors(conn, None),
    });
    (serde_json::from_str(&state).unwrap(), calibration, read)
}

#[test]
fn a_wrong_sure_guess_on_an_item_with_two_standing_passes_changes_nothing_the_record_counts() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    let first = said_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed", "confidence": "sure"}]}),
        noon() + DAY,
    );
    assert_eq!(outcome_of(&first, 0, "x"), "pass");
    said_in(
        &mut conn,
        lesson,
        3,
        pose("d2", &["x"], "new_setting"),
        noon() + DAY + MINUTE,
    );
    let second = said_in(
        &mut conn,
        lesson,
        4,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed", "confidence": "sure"}]}),
        noon() + 3 * DAY,
    );
    assert_eq!(outcome_of(&second, 0, "x"), "pass");
    let now = noon() + 6 * DAY;
    let before = standing(&conn, "x", now);
    assert_eq!(before.0["passes"].as_array().unwrap().len(), 2);

    let guessed = sent_in(
        &mut conn,
        lesson,
        5,
        json!({"message": "answer", "answers": [{"items": [{"item": "x", "mark": "wrong", "error": "gap"}], "help": "none", "source": "closed", "confidence": "sure", "posed": "new_setting", "guess": true}]}),
        noon() + 5 * DAY,
    )
    .expect("a guess asked for before teaching is recorded");
    assert_eq!(outcome_of(&guessed, 0, "x"), "practised");
    assert_eq!(guessed.answers[0].marks[0].3, None, "a guess is no gap");
    let kept: i64 = conn
        .query_row(
            "SELECT guess FROM answers WHERE answer_id = ?1",
            [&guessed.answers[0].id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 1);
    assert_eq!(standing(&conn, "x", now), before);

    let rebuilt = {
        super::state::rebuild_projections(&mut conn).unwrap();
        standing(&conn, "x", now)
    };
    assert_eq!(rebuilt, before);

    let right_guess = sent_in(
        &mut conn,
        lesson,
        6,
        json!({"message": "answer", "answers": [{"items": [closed("y", "right")], "help": "none", "source": "closed", "posed": "new_setting", "guess": true}]}),
        noon() + 6 * DAY,
    )
    .unwrap();
    assert_eq!(outcome_of(&right_guess, 0, "y"), "practised");
}

#[test]
fn a_guess_is_never_a_real_test_mark() {
    let mut conn = store::in_memory().unwrap();
    let refused = sent_in(
        &mut conn,
        "claude:lesson",
        1,
        json!({"message": "answer", "answers": [{"items": [closed("x", "wrong")], "help": "none", "kind": "test", "test": "Quiz 1", "guess": true}]}),
        noon(),
    )
    .err()
    .expect("a guess on a real test is refused");
    assert_eq!(refused, turn::GUESS_NOT_TEST);
    let answers: i64 = conn
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(answers, 0);
}

#[test]
fn a_record_from_before_guesses_gains_the_column_and_keeps_every_answer() {
    let mut conn = store::in_memory().unwrap();
    said_in(
        &mut conn,
        "claude:lesson",
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    said_in(
        &mut conn,
        "claude:lesson",
        2,
        right_closed("x"),
        noon() + DAY,
    );
    conn.execute_batch(
        "ALTER TABLE answers DROP COLUMN guess; UPDATE meta SET value = '5' WHERE key = 'version';",
    )
    .unwrap();
    let conn = store::brought_up_to_date(conn).unwrap();
    let (answers, guesses, version): (i64, i64, String) = conn
        .query_row(
            "SELECT count(*), count(guess), (SELECT value FROM meta WHERE key = 'version') FROM answers",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((answers, guesses, version.as_str()), (1, 0, "10"));
}

fn day_of(at: i64) -> String {
    crate::sittings::local_day(at).to_string()
}

fn sat(item: &str, mark: &str, test: &str, extra: Value) -> Value {
    let mut answer = json!({"items": [{"item": item, "mark": mark, "error": "gap"}], "help": "none", "kind": "test", "test": test});
    if let (Some(answer), Value::Object(extra)) = (answer.as_object_mut(), extra) {
        answer.extend(extra);
    }
    json!({"message": "answer", "answers": [answer]})
}

fn item_state(conn: &Connection, item: &str) -> Value {
    let state: String = conn
        .query_row(
            "SELECT state FROM item_state_proj WHERE item = ?1",
            [item],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&state).unwrap()
}

#[test]
fn a_test_logged_days_after_it_was_sat_is_dated_and_folded_on_the_day_it_was_sat() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    said_in(
        &mut conn,
        lesson,
        1,
        pose("d1", &["x"], "as_source"),
        noon(),
    );
    said_in(&mut conn, lesson, 2, right_closed("x"), noon() + DAY);
    said_in(
        &mut conn,
        lesson,
        3,
        pose("d2", &["x"], "as_source"),
        noon() + 3 * DAY,
    );
    let after = said_in(&mut conn, lesson, 4, right_closed("x"), noon() + 4 * DAY);
    assert_eq!(outcome_of(&after, 0, "x"), "pass");

    let logged = said_in(
        &mut conn,
        lesson,
        5,
        sat(
            "x",
            "wrong",
            "Quiz 1",
            json!({"sat_on": day_of(noon() + 2 * DAY)}),
        ),
        noon() + 6 * DAY,
    );
    let day: String = conn
        .query_row(
            "SELECT day FROM answers WHERE answer_id = ?1",
            [&logged.answers[0].id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(day, day_of(noon() + 2 * DAY));
    let state = item_state(&conn, "x");
    assert_eq!(
        state["passes"],
        json!([[day_of(noon() + 4 * DAY), false]]),
        "the pass two days after the test still stands: {state}"
    );
    assert_eq!(state["last"]["day"], json!(day_of(noon() + 4 * DAY)));
    assert_eq!(state["memory"]["lapses"], json!(1));

    let rebuilt = {
        super::state::rebuild_projections(&mut conn).unwrap();
        item_state(&conn, "x")
    };
    assert_eq!(rebuilt, state);
}

#[test]
fn a_test_with_no_day_takes_the_course_maps_date_or_is_refused() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    let refused = sent_in(
        &mut conn,
        lesson,
        1,
        sat("x", "wrong", "Quiz 1", json!({})),
        noon() + 6 * DAY,
    )
    .err()
    .expect("a test with no day it was sat, and none on the map");
    assert!(refused.contains("sat_on"), "{refused}");

    let mapped = turn::Said {
        tests: vec![turn::MapTest {
            slug: "midterm-1".into(),
            label: "Midterm 1".into(),
            at: format!("{} 18:00", day_of(noon() + 2 * DAY)),
        }],
        ..turn::Said::default()
    };
    let logged = sent_with(
        &mut conn,
        lesson,
        2,
        sat("x", "wrong", "Midterm 1", json!({})),
        mapped,
        noon() + 6 * DAY,
    )
    .unwrap();
    let day: String = conn
        .query_row(
            "SELECT day FROM answers WHERE answer_id = ?1",
            [&logged.answers[0].id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(day, day_of(noon() + 2 * DAY));

    let ahead = turn::Said {
        tests: vec![turn::MapTest {
            slug: "final".into(),
            label: "Final".into(),
            at: day_of(noon() + 20 * DAY),
        }],
        ..turn::Said::default()
    };
    let not_yet = sent_with(
        &mut conn,
        lesson,
        3,
        sat("x", "wrong", "final", json!({})),
        ahead,
        noon() + 6 * DAY,
    )
    .err()
    .expect("the map dates the final after today");
    assert!(not_yet.contains("sat_on"), "{not_yet}");
}

#[test]
fn a_test_cannot_be_sat_after_today_and_only_a_test_has_a_day_it_was_sat() {
    let mut conn = store::in_memory().unwrap();
    let lesson = "claude:lesson";
    let future = sent_in(
        &mut conn,
        lesson,
        1,
        sat(
            "x",
            "wrong",
            "Quiz 1",
            json!({"sat_on": day_of(noon() + 7 * DAY)}),
        ),
        noon() + 6 * DAY,
    )
    .err()
    .expect("a test sat tomorrow");
    assert!(future.contains("after today"), "{future}");
    let practice = sent_in(
        &mut conn,
        lesson,
        2,
        json!({"message": "answer", "answers": [{"items": [closed("x", "right")], "help": "none", "source": "closed", "posed": "as_source", "sat_on": day_of(noon())}]}),
        noon() + 6 * DAY,
    )
    .err()
    .expect("sat_on on practice");
    assert_eq!(practice, turn::SAT_ON_TEST_ONLY);
    let today = sent_in(
        &mut conn,
        lesson,
        3,
        sat(
            "x",
            "right",
            "Quiz 1",
            json!({"sat_on": day_of(noon() + 6 * DAY)}),
        ),
        noon() + 6 * DAY,
    )
    .unwrap();
    let at: i64 = conn
        .query_row(
            "SELECT at_ms FROM answers WHERE answer_id = ?1",
            [&today.answers[0].id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        at,
        noon() + 6 * DAY,
        "a test sat today keeps the time it was logged"
    );
    let answers: i64 = conn
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(answers, 1);
}
