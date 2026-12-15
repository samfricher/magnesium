use rusqlite::Connection;
use serde_json::{Value, json};

use super::metrics;
use super::store;
use super::tests::{DAY, MINUTE, noon, say, set};
use super::turn;
use crate::course_map::RecordView;

fn answer(item: &str, mark: &str, more: Value) -> Value {
    let mut part = json!({"items": [{"item": item, "mark": mark}], "help": "none", "source": "closed", "posed": "as_source"});
    for (key, value) in more.as_object().into_iter().flatten() {
        if key == "error" {
            part["items"][0]["error"] = value.clone();
        } else {
            part[key] = value.clone();
        }
    }
    json!({"message": "answer", "answers": [part]})
}

fn sitting(conn: &mut Connection, n: &mut u32, at: i64, turns: Vec<Value>) {
    for (step, turn) in turns.into_iter().enumerate() {
        *n += 1;
        say(conn, *n, turn, at + step as i64 * MINUTE);
    }
}

fn typed(kinds: &[(&str, &str)]) -> RecordView {
    let mut view = RecordView::default();
    for (item, known) in kinds {
        view.kinds.insert((*item).to_owned(), (*known).to_owned());
    }
    view
}

fn close(found: &Value, expected: f64) {
    let found = found.as_f64().expect("a number");
    assert!((found - expected).abs() < 1e-9, "{found} is not {expected}");
}

#[test]
fn sureness_is_scored_against_marks_overall_and_by_knowledge_type() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let sure = json!({"confidence": "sure"});
    let unsure = json!({"confidence": "unsure"});
    let guess = json!({"confidence": "guess"});
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![
            answer("s1", "right", sure.clone()),
            answer("s2", "right", sure.clone()),
            answer("u1", "right", unsure.clone()),
            answer("g1", "wrong", guess.clone()),
            answer(
                "left-out-helped",
                "right",
                json!({"confidence": "sure", "help": "hint"}),
            ),
        ],
    );
    sitting(
        &mut conn,
        &mut n,
        noon() + 2 * DAY,
        vec![
            answer("s3", "right", sure.clone()),
            answer("s4", "partly", sure),
            answer("u2", "wrong", unsure),
            answer("g2", "blank", guess),
            answer(
                "left-out-open",
                "right",
                json!({"confidence": "sure", "source": "open"}),
            ),
            answer("left-out-unsaid", "right", json!({})),
        ],
    );
    let view = typed(&[
        ("s1", "fact"),
        ("s2", "fact"),
        ("s3", "fact"),
        ("s4", "fact"),
        ("u1", "skill"),
        ("u2", "skill"),
    ]);

    let found = metrics::read(&conn, Some(&view), noon() + 2 * DAY + 20 * MINUTE);
    let all = &found["calibration"];
    assert_eq!(all["answers"], 8);
    assert_eq!(
        all["levels"],
        json!([
            {"said": "sure", "stated": 0.8333, "answers": 4, "right": 3, "share_right": 0.75},
            {"said": "unsure", "stated": 0.5, "answers": 2, "right": 1, "share_right": 0.5},
            {"said": "guess", "stated": 0.1667, "answers": 2, "right": 0, "share_right": 0.0},
        ])
    );
    close(&all["brier"], 0.1667);
    close(&all["ece"], 0.0833);
    close(&all["overconfidence"], 0.0833);

    let fact = &all["by_knowledge_type"]["fact"];
    assert_eq!(fact["answers"], 4);
    close(&fact["brier"], 0.1944);
    close(&fact["ece"], 0.0833);
    close(&fact["overconfidence"], 0.0833);
    let skill = &all["by_knowledge_type"]["skill"];
    close(&skill["brier"], 0.25);
    close(&skill["ece"], 0.0);
    close(&skill["overconfidence"], 0.0);
    let untyped = &all["by_knowledge_type"]["no knowledge type"];
    assert_eq!(untyped["answers"], 2);
    close(&untyped["brier"], 0.0278);
    close(&untyped["ece"], 0.1667);
    close(&untyped["overconfidence"], 0.1667);

    let without_a_map = metrics::read(&conn, None, noon() + 2 * DAY + 20 * MINUTE);
    assert_eq!(without_a_map["calibration"]["by_knowledge_type"], json!({}));
    close(&without_a_map["calibration"]["brier"], 0.1667);
}

#[test]
fn a_learner_who_is_sure_and_wrong_scores_as_overconfident_and_one_who_guesses_right_as_under() {
    let mut over = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut over,
        &mut n,
        noon(),
        vec![
            answer("a", "wrong", json!({"confidence": "sure"})),
            answer("b", "wrong", json!({"confidence": "sure"})),
        ],
    );
    let found = metrics::read(&over, None, noon() + DAY);
    close(&found["calibration"]["overconfidence"], 0.8333);
    close(&found["calibration"]["brier"], 0.6944);

    let mut under = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut under,
        &mut n,
        noon(),
        vec![
            answer("a", "right", json!({"confidence": "guess"})),
            answer("b", "right", json!({"confidence": "guess"})),
        ],
    );
    let found = metrics::read(&under, None, noon() + DAY);
    close(&found["calibration"]["overconfidence"], -0.8333);
    close(&found["calibration"]["ece"], 0.8333);
}

#[test]
fn a_slip_recorded_as_a_gap_is_counted_against_the_slips_the_tutor_called() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let slip = json!({"error": "slip"});
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![answer("x", "right", json!({}))],
    );
    sitting(
        &mut conn,
        &mut n,
        noon() + DAY,
        vec![
            answer("x", "wrong", slip.clone()),
            answer("y", "wrong", slip.clone()),
            answer("z", "wrong", json!({"error": "slip", "help": "hint"})),
            answer("w", "wrong", json!({"error": "gap"})),
        ],
    );
    sitting(
        &mut conn,
        &mut n,
        noon() + 2 * DAY,
        vec![answer("x", "wrong", slip)],
    );

    let found = metrics::read(&conn, None, noon() + 3 * DAY);
    let slips = &found["slips"];
    assert_eq!(slips["called_a_slip"], 3);
    assert_eq!(slips["kept_as_a_slip"], 2);
    assert_eq!(slips["recorded_as_a_gap"], 1);
    close(&slips["rate"], 0.3333);
}

#[test]
fn a_slip_marked_in_a_second_call_for_the_same_message_is_counted() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, json!({"message": "talk"}), noon());
    let marks: turn::TurnRequest =
        serde_json::from_value(answer("y", "wrong", json!({"error": "slip"}))).unwrap();
    let unsent = turn::unsent_turn(&conn, "claude:lesson").unwrap().unwrap();
    turn::write(
        &mut conn,
        "claude:lesson",
        &turn::checked(&marks).unwrap(),
        turn::Row::Unsent(unsent),
        turn::Said::default(),
        noon() + MINUTE,
    )
    .unwrap();

    let slips = &metrics::read(&conn, None, noon() + DAY)["slips"];
    assert_eq!(slips["called_a_slip"], 1, "{slips}");
    assert_eq!(slips["kept_as_a_slip"], 1, "{slips}");
    assert_eq!(slips["recorded_as_a_gap"], 0, "{slips}");
}

#[test]
fn a_solution_worked_before_an_attempt_is_counted_only_when_the_learner_did_not_ask() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![
            set("p", "T1"),
            json!({"message": "talk", "reply": {"worked": ["p"]}}),
            set("q", "T2"),
            json!({"message": "explain", "reply": {"worked": ["q"]}}),
            set("r", "T3"),
            answer("r", "wrong", json!({})),
            json!({"message": "talk", "reply": {"worked": ["r"]}}),
            set("s", "T4"),
            answer("s", "right", json!({})),
        ],
    );

    let found = metrics::read(&conn, None, noon() + DAY);
    let solutions = &found["full_solutions"];
    assert_eq!(solutions["tasks"], 4);
    assert_eq!(solutions["worked_before_an_attempt"], 2);
    assert_eq!(solutions["learner_asked"], 1);
    assert_eq!(solutions["unasked"], 1);
    close(&solutions["rate"], 0.25);
}

#[test]
fn a_solution_given_with_answers_only_on_is_one_the_learner_asked_for() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![
            set("p", "T1"),
            json!({"message": "talk", "answers_only": true, "reply": {"worked": ["p"]}}),
        ],
    );
    let found = metrics::read(&conn, None, noon() + DAY);
    assert_eq!(found["full_solutions"]["worked_before_an_attempt"], 1);
    assert_eq!(found["full_solutions"]["unasked"], 0);
}

#[test]
fn the_days_studied_are_counted_with_the_gaps_between_them() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for day in [0, 1, 4, 5, 12] {
        sitting(
            &mut conn,
            &mut n,
            noon() + day * DAY,
            vec![answer("a", "right", json!({}))],
        );
    }
    let found = metrics::read(&conn, None, noon() + 14 * DAY);
    let cadence = &found["return_cadence"];
    assert_eq!(cadence["days"], 5);
    assert_eq!(cadence["first"], "2026-12-01");
    assert_eq!(cadence["last"], "2026-12-13");
    assert_eq!(cadence["days_since_last"], 2);
    assert_eq!(cadence["in_last_7"], 1);
    assert_eq!(cadence["in_last_28"], 5);
    close(&cadence["median_gap_days"], 2.0);
    assert_eq!(cadence["longest_gap_days"], 7);
}

#[test]
fn the_forecast_gives_no_number_until_there_are_enough_checks_and_then_scores_it_against_a_constant()
 {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![answer("a", "right", json!({}))],
    );
    let few = metrics::read(&conn, None, noon() + DAY);
    assert_eq!(few["forecast"]["log_loss_standard"], Value::Null);
    assert_eq!(few["forecast"]["checks_for_a_number"], 30);

    for item in 0..20 {
        let name = format!("i{item}");
        sitting(
            &mut conn,
            &mut n,
            noon(),
            vec![answer(&name, "right", json!({}))],
        );
        for round in 1..=3 {
            let mark = if (item + round) % 4 == 0 {
                "wrong"
            } else {
                "right"
            };
            sitting(
                &mut conn,
                &mut n,
                noon() + round * 3 * DAY,
                vec![answer(&name, mark, json!({}))],
            );
        }
    }
    let found = metrics::read(&conn, None, noon() + 30 * DAY);
    let forecast = &found["forecast"];
    let checks = forecast["checks"].as_u64().unwrap();
    assert!(checks >= 30, "{forecast}");
    let standard = forecast["log_loss_standard"].as_f64().unwrap();
    let constant = forecast["log_loss_constant"].as_f64().unwrap();
    let recalled = forecast["recalled"].as_f64().unwrap();
    assert!(standard > 0.0 && standard.is_finite(), "{forecast}");
    close(
        &json!(constant),
        ((-(recalled * recalled.ln() + (1.0 - recalled) * (1.0 - recalled).ln())) * 10_000.0)
            .round()
            / 10_000.0,
    );
}

#[test]
fn the_text_gives_every_part_in_plain_lines_and_an_empty_record_says_so() {
    let conn = store::in_memory().unwrap();
    let empty = metrics::text(&metrics::read(&conn, None, noon()));
    assert!(
        empty.contains("No unaided answer has a stated sureness yet."),
        "{empty}"
    );
    assert!(empty.contains("No study day yet."), "{empty}");
    assert_eq!(
        metrics::text(&json!({"record": "none"})),
        "No record of answers yet."
    );

    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    sitting(
        &mut conn,
        &mut n,
        noon(),
        vec![
            answer("a", "right", json!({"confidence": "sure"})),
            answer("b", "wrong", json!({"confidence": "sure"})),
        ],
    );
    let text = metrics::text(&metrics::read(&conn, None, noon() + DAY));
    assert!(
        text.contains(
            "All: 2 answers (sure 1 of 2 right). Brier 0.361, ECE 0.333, overconfidence +0.333."
        ),
        "{text}"
    );
    assert!(
        text.contains("1 study days from 2026-12-01 to 2026-12-01"),
        "{text}"
    );
}
