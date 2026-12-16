use std::collections::BTreeSet;

use chrono::Duration;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::noticed::{self, After};
use super::schedule::{Schedule, Unsure, compute_in};
use super::state::{self, Moves};
use super::store;
use super::tests::{DAY, MINUTE, noon, pass_on, right, say, set, wrong};
use super::turn::{self, Row, TurnRequest};
use crate::course_map::RecordView;

fn asked(item: &str, saw: &str) -> Value {
    json!({"message": "question", "noticed": [{"item": item, "saw": saw, "words": format!("on {item}")}]})
}

fn larger(carrier: &str, step: &str, saw: &str, help: &str) -> Value {
    json!({"message": "answer", "answers": [{"items": [{"item": carrier, "mark": "right"}], "help": help, "source": "closed", "posed": "as_source"}],
           "noticed": [{"item": step, "saw": saw, "words": "the step inside it", "in_answer": carrier}]})
}

fn inside(step: &str, answers: &[(&str, &str, Value)]) -> Value {
    let named = answers.last().map(|(item, _, _)| *item);
    let answers: Vec<Value> = answers
        .iter()
        .map(|(item, help, source)| json!({"ref": item, "items": [{"item": item, "mark": "right"}], "help": help, "source": source, "posed": "as_source"}))
        .collect();
    json!({"message": "answer", "answers": answers, "noticed": [{"item": step, "saw": "used", "words": "the step inside it", "in_answer": named}]})
}

fn same_when_rebuilt(conn: &Connection) {
    assert!(state::projections_current(conn));
    let kept = state::projection_text(conn).unwrap();
    conn.execute_batch("SAVEPOINT rebuilt").unwrap();
    state::rebuild_in(conn).unwrap();
    let rebuilt = state::projection_text(conn).unwrap();
    conn.execute_batch("ROLLBACK TO rebuilt; RELEASE rebuilt")
        .unwrap();
    assert_eq!(kept, rebuilt);
}

fn map(uses: &[(&str, &str)], items: &[&str]) -> RecordView {
    let mut view = RecordView::default();
    for item in items {
        view.items.insert((*item).to_owned(), (*item).to_owned());
    }
    for (item, used) in uses {
        view.uses
            .entry((*item).to_owned())
            .or_default()
            .push((*used).to_owned());
        view.used_by
            .entry((*used).to_owned())
            .or_default()
            .push((*item).to_owned());
    }
    view
}

fn on(conn: &Connection, view: &RecordView, at: i64) -> Schedule {
    compute_in(conn, Some(view), None, at, at)
}

fn lines(conn: &Connection) -> Vec<(String, String, String)> {
    conn.prepare(&format!(
        "SELECT o.item, o.kind, o.text FROM observations o WHERE NOT {} ORDER BY o.observation_no",
        super::noticed::MARKED_BESIDE
    ))
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .unwrap()
    .flatten()
    .collect()
}

fn said(conn: &mut Connection, n: u32, request: Value, text: &str, at: i64) -> turn::Committed {
    let request: TurnRequest = serde_json::from_value(request).unwrap();
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    let row = Row::New {
        id: &id,
        target: None,
        learner_event: Some(&event),
        reported: false,
    };
    let said = turn::Said {
        assent: turn::only_assent(text),
        message: Some(text.to_owned()),
        ..turn::Said::default()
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

#[test]
fn one_line_is_kept_per_item_per_message_and_a_gap_wins() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "question", "noticed": [
            {"item": "a", "saw": "used", "words": "said the rule"},
            {"item": "a", "saw": "gap", "words": "thinks order matters"},
            {"item": "b", "saw": "used", "words": "restated it"}]}),
        noon(),
    );
    assert_eq!(
        lines(&conn),
        [
            ("a".into(), "gap".into(), "thinks order matters".to_owned()),
            ("b".into(), "used".into(), "restated it".to_owned()),
        ]
    );
}

#[test]
fn a_mark_is_the_evidence_for_the_item_it_marks_and_takes_the_words_as_its_note() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}],
               "noticed": [{"item": "a", "saw": "used", "words": "chose the method unprompted"}]}),
        noon(),
    );
    assert!(lines(&conn).is_empty());
    let note: String = conn
        .query_row("SELECT text FROM notes WHERE item = 'a'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(note, "chose the method unprompted");
}

#[test]
fn noticed_words_become_a_marks_note_only_when_they_agree_with_the_mark() {
    let note_of = |mark: &str, saw: &str| {
        let mut conn = store::in_memory().unwrap();
        say(
            &mut conn,
            1,
            json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": mark}], "help": "none", "source": "closed", "posed": "as_source"}],
                   "noticed": [{"item": "a", "saw": saw, "words": "set up the integral correctly"}]}),
            noon(),
        );
        conn.query_row("SELECT text FROM notes WHERE item = 'a'", [], |r| {
            r.get::<_, String>(0)
        })
        .ok()
    };
    let words = Some("set up the integral correctly".to_owned());
    assert_eq!(note_of("right", "used"), words);
    assert_eq!(note_of("partly", "gap"), words);
    assert_eq!(note_of("wrong", "gap"), words);
    assert_eq!(note_of("partly", "used"), None);
    assert_eq!(note_of("wrong", "used"), None);
    assert_eq!(note_of("right", "gap"), None);
}

#[test]
fn a_note_is_kept_whatever_the_outcome_and_only_a_miss_says_what_broke() {
    let mut conn = store::in_memory().unwrap();
    let marked = |mark: &str, note: &str| json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": mark, "note": note}], "help": "none", "source": "closed", "posed": "as_source"}]});
    say(&mut conn, 1, set("a", "d1"), noon());
    say(
        &mut conn,
        2,
        marked("right", "drew the table first"),
        noon() + MINUTE,
    );
    say(
        &mut conn,
        3,
        marked("wrong", "counted each pair twice"),
        noon() + DAY,
    );
    say(
        &mut conn,
        4,
        marked("right", "divided by the repeats"),
        noon() + 2 * DAY,
    );
    let kept: i64 = conn
        .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 3);
    let evidence = super::evidence::read(&conn, None, None, noon() + 2 * DAY + MINUTE);
    assert_eq!(
        evidence.items["a"].note.as_deref(),
        Some("counted each pair twice")
    );
    let phrase = super::facts::phrase(&conn, "a", noon() + 2 * DAY + MINUTE);
    assert!(
        phrase.contains("last note, on a right answer: divided by the repeats"),
        "{phrase}"
    );
}

#[test]
fn a_bare_ok_records_nothing_used_and_a_gap_still_counts() {
    let mut conn = store::in_memory().unwrap();
    for (n, text) in [(1, "ok"), (2, "Yeah, makes sense!"), (3, "got it, thanks")] {
        said(&mut conn, n, asked("a", "used"), text, noon());
    }
    assert!(lines(&conn).is_empty());
    said(
        &mut conn,
        4,
        asked("a", "used"),
        "so it's the same as dividing by the repeats",
        noon(),
    );
    said(&mut conn, 5, asked("b", "gap"), "ok", noon());
    assert_eq!(lines(&conn).len(), 2);
    assert!(!turn::only_assent("ok?"));
    assert!(!turn::only_assent("42"));
    assert!(!turn::only_assent(""));
}

#[test]
fn every_step_line_says_what_it_counted_for() {
    let mut conn = store::in_memory().unwrap();
    let credits = |conn: &Connection, item: &str, now: i64| {
        let evidence = super::evidence::read(conn, None, None, now);
        let found = &evidence.items[item];
        let lines: Vec<Value> = found.noticed.as_ref().unwrap().as_array().unwrap().clone();
        let told: Vec<String> = lines
            .iter()
            .rev()
            .map(|line| line["credit"].as_str().unwrap_or("none").to_owned())
            .collect();
        (found.steps, told)
    };
    say(
        &mut conn,
        1,
        json!({"message": "talk", "reply": {"explained": ["a", "b"]}}),
        noon(),
    );
    say(&mut conn, 2, asked("a", "used"), noon());
    say(&mut conn, 3, asked("a", "gap"), noon());
    say(
        &mut conn,
        4,
        inside("a", &[("p", "none", json!("closed"))]),
        noon() + 5 * MINUTE,
    );
    say(
        &mut conn,
        5,
        inside("a", &[("q", "none", json!("closed"))]),
        noon() + DAY,
    );
    say(
        &mut conn,
        6,
        inside("a", &[("r", "none", json!("closed"))]),
        noon() + DAY + 60 * MINUTE,
    );
    say(
        &mut conn,
        7,
        inside("a", &[("s", "hint", json!("closed"))]),
        noon() + 2 * DAY,
    );
    say(
        &mut conn,
        8,
        inside("a", &[("t", "none", json!("open"))]),
        noon() + 3 * DAY,
    );
    say(
        &mut conn,
        9,
        inside("a", &[("u", "none", Value::Null)]),
        noon() + 4 * DAY,
    );
    let now = noon() + 5 * DAY;
    assert_eq!(
        credits(&conn, "a", now),
        (
            1,
            [
                "none", "none", "soon", "pass", "once", "helped", "open", "unsaid"
            ]
            .map(str::to_owned)
            .to_vec()
        )
    );
    noticed::strike(&mut conn, 4, true, now).unwrap();
    let (steps, told) = credits(&conn, "a", now);
    assert_eq!(
        steps, 1,
        "the other step of that day takes the place of the struck one"
    );
    assert_eq!((told[3].as_str(), told[4].as_str()), ("none", "pass"));
}

#[test]
fn an_expression_is_never_taken_for_a_bare_ok_and_a_thumbs_up_always_is() {
    for work in [
        "y = k",
        "y + k = i",
        "k_i",
        "y=k",
        "y/k",
        "y^k",
        "y'",
        "y·k",
        "i",
        "y - k",
        "i, k",
        "y k",
        "(y, k)",
        "ok, y = k",
        "k → y",
        "k ≤ i",
        "right = good",
        "y2",
        "ok 3",
        "i k",
        "so y",
        "k * i",
        "{y}",
        "|y|",
        "y k i",
    ] {
        assert!(!turn::only_assent(work), "{work:?} was read as a bare ok");
    }
    for assent in [
        "👍",
        "👍🏽",
        "❤️",
        "ok 👍",
        "👍 thanks!",
        "ok :)",
        "k",
        "K.",
        "y",
        "k thanks",
        "I see",
        "i see, thanks",
        "ok i got it",
        "Yeah, makes sense!",
        "great...",
        "ok — next",
        "okay (thanks)",
        "\"got it\"",
        "yes yes",
        "alright; go on",
    ] {
        assert!(
            turn::only_assent(assent),
            "{assent:?} was not read as a bare ok"
        );
    }
    assert!(turn::only_assent("> The mean does not move.\n\nok"));
    assert!(!turn::only_assent("> The mean does not move."));
    for other in ["👍?", "...", "?", "!", "ok but why", "the ok", "👎 no"] {
        assert!(!turn::only_assent(other), "{other:?}");
    }
}

#[test]
fn a_gap_shown_in_talk_brings_a_held_item_back_the_next_day_and_never_later() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[], &["a"]);
    let mut n = 0;
    pass_on(&mut conn, &mut n, "a", noon(), "as_source");
    pass_on(&mut conn, &mut n, "a", noon() + 3 * DAY, "new_setting");
    let now = noon() + 5 * DAY;
    let before = on(&conn, &view, now);
    assert!(before.items["a"].due.unwrap() > before.today + Duration::days(2));
    say(&mut conn, 90, asked("a", "gap"), now);
    let after = on(&conn, &view, now + MINUTE);
    let plan = &after.items["a"];
    assert_eq!(plan.due, Some(after.today + Duration::days(1)));
    assert_eq!(
        plan.passes, before.items["a"].passes,
        "no day is taken back"
    );
    assert_eq!(plan.why(), "a gap shown since the last pass");
    say(&mut conn, 91, asked("a", "used"), now + 2 * MINUTE);
    let talked = on(&conn, &view, now + 3 * MINUTE);
    assert_eq!(
        talked.items["a"].due, plan.due,
        "saying it back after the explanation does not put the check off"
    );
    let mut m = 91;
    pass_on(&mut conn, &mut m, "a", now + DAY, "as_source");
    let passed = on(&conn, &view, now + DAY + 5 * MINUTE);
    assert_eq!(passed.items["a"].gap, None);
    assert!(passed.items["a"].due.unwrap() > passed.today + Duration::days(1));
}

#[test]
fn a_gap_on_an_item_already_due_does_not_put_it_off() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[], &["a"]);
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, wrong("a"), noon() + MINUTE);
    let now = noon() + 3 * DAY;
    let before = on(&conn, &view, now);
    assert!(before.items["a"].due_on(before.today));
    say(&mut conn, 3, asked("a", "gap"), now);
    let after = on(&conn, &view, now + MINUTE);
    assert!(after.items["a"].due_on(after.today));
    assert_eq!(after.items["a"].due, before.items["a"].due);
}

#[test]
fn an_item_only_talked_about_joins_the_list_on_a_gap_and_not_on_being_used() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[], &["a", "b"]);
    say(&mut conn, 1, asked("a", "gap"), noon());
    say(&mut conn, 2, asked("b", "used"), noon() + MINUTE);
    say(
        &mut conn,
        3,
        asked("off-the-map", "gap"),
        noon() + 2 * MINUTE,
    );
    let today = on(&conn, &view, noon() + 3 * MINUTE);
    assert_eq!(today.items.keys().collect::<Vec<_>>(), ["a"]);
    assert!(!today.items["a"].due_on(today.today));
    let next = on(&conn, &view, noon() + DAY);
    assert!(next.items["a"].due_on(next.today));
    assert!(next.items["a"].passes.is_empty());
}

#[test]
fn nothing_said_in_talk_grants_a_pass() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[], &["a"]);
    say(&mut conn, 1, set("a", "d1"), noon());
    say(&mut conn, 2, wrong("a"), noon() + MINUTE);
    let before = on(&conn, &view, noon() + 2 * DAY);
    say(&mut conn, 3, asked("a", "used"), noon() + 2 * DAY);
    let after = on(&conn, &view, noon() + 2 * DAY + MINUTE);
    assert!(after.items["a"].passes.is_empty());
    assert_eq!(after.items["a"].due, before.items["a"].due);
}

#[test]
fn a_step_done_right_in_a_larger_answer_clears_the_warning_and_counts_one_day() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    say(&mut conn, 3, set("big", "d2"), noon() + 2 * MINUTE);
    say(&mut conn, 4, right("big"), noon() + 3 * MINUTE);
    let missed = on(&conn, &view, noon() + DAY);
    assert_eq!(
        missed.items["big"].foundation_risk,
        [Unsure {
            item: "step".into(),
            missed: true
        }]
    );
    say(
        &mut conn,
        5,
        larger("big", "step", "used", "none"),
        noon() + DAY,
    );
    let held = on(&conn, &view, noon() + DAY + MINUTE);
    assert!(held.items["big"].foundation_risk.is_empty());
    let step = &held.items["step"];
    assert_eq!(step.passes.len(), 1);
    assert!(!step.passes[0].1, "a step is never the new setting");
    assert!(step.due.unwrap() > held.today);
    assert_eq!(step.last.as_ref().unwrap().mark, "wrong");
    assert_eq!(state::states(&conn, i64::MAX)["step"].answers, 1);
    say(
        &mut conn,
        6,
        larger("big", "step", "used", "none"),
        noon() + DAY + 10 * MINUTE,
    );
    assert_eq!(
        on(&conn, &view, noon() + DAY + 11 * MINUTE).items["step"]
            .passes
            .len(),
        1,
        "one day is one pass however often the step came up"
    );
}

#[test]
fn an_answer_to_a_task_on_an_unsure_step_comes_with_that_step_named() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    let watched = |conn: &Connection, at: i64| {
        super::facts::turn_facts(conn, Some(&view), "claude:lesson", at, false)
            .into_iter()
            .find(|(name, _)| *name == "the steps to watch")
            .map(|(_, line)| line)
    };
    say(&mut conn, 1, set("big", "d1"), noon());
    assert_eq!(watched(&conn, noon() + MINUTE), None, "nothing is unsure");
    say(&mut conn, 2, wrong("step"), noon() + 2 * MINUTE);
    say(&mut conn, 3, set("big", "d2"), noon() + 3 * MINUTE);
    let line = watched(&conn, noon() + 4 * MINUTE).unwrap();
    assert!(
        line.starts_with(" It rests on step, still unsure"),
        "{line}"
    );
    say(
        &mut conn,
        4,
        larger("big", "step", "used", "none"),
        noon() + DAY,
    );
    say(&mut conn, 5, set("big", "d3"), noon() + DAY + MINUTE);
    assert_eq!(watched(&conn, noon() + DAY + 2 * MINUTE), None);
}

#[test]
fn steps_alone_never_settle_an_item() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, right("step"), noon() + MINUTE);
    for day in 1..=5 {
        say(
            &mut conn,
            10 + day as u32,
            larger("big", "step", "used", "none"),
            noon() + day * DAY,
        );
    }
    let plan = &on(&conn, &view, noon() + 5 * DAY + MINUTE).items["step"];
    assert_eq!(plan.passes.len(), 5);
    assert!(!plan.settled && plan.new_setting_needed);
}

#[test]
fn a_step_counts_no_day_when_helped_with_notes_open_or_shown_that_day() {
    for (why, first, sent) in [
        ("helped", None, larger("big", "step", "used", "hint")),
        (
            "notes open",
            None,
            json!({"message": "answer", "answers": [{"items": [{"item": "big", "mark": "right"}], "help": "none", "source": "open", "posed": "as_source"}],
                   "noticed": [{"item": "step", "saw": "used", "words": "the step"}]}),
        ),
        (
            "shown that day",
            Some(set("step", "d9")),
            larger("big", "step", "used", "none"),
        ),
    ] {
        let mut conn = store::in_memory().unwrap();
        let view = map(&[("big", "step")], &["big", "step"]);
        say(&mut conn, 1, set("step", "d1"), noon());
        say(&mut conn, 2, wrong("step"), noon() + MINUTE);
        if let Some(first) = first {
            say(&mut conn, 3, first, noon() + DAY);
        }
        say(&mut conn, 4, sent, noon() + DAY + MINUTE);
        let plan = &on(&conn, &view, noon() + DAY + 2 * MINUTE).items["step"];
        assert!(plan.passes.is_empty(), "{why}: {:?}", plan.passes);
    }
}

#[test]
fn a_slipped_step_raises_the_warning_and_brings_the_item_back() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    let mut n = 0;
    pass_on(&mut conn, &mut n, "step", noon(), "as_source");
    pass_on(&mut conn, &mut n, "step", noon() + 3 * DAY, "new_setting");
    pass_on(&mut conn, &mut n, "big", noon() + 3 * DAY, "as_source");
    let now = noon() + 5 * DAY;
    assert!(
        on(&conn, &view, now).items["big"]
            .foundation_risk
            .is_empty()
    );
    say(&mut conn, 50, larger("big", "step", "gap", "none"), now);
    let slipped = on(&conn, &view, now + MINUTE);
    assert_eq!(
        slipped.items["big"].foundation_risk,
        [Unsure {
            item: "step".into(),
            missed: false
        }]
    );
    assert_eq!(
        slipped.items["step"].due,
        Some(slipped.today + Duration::days(1))
    );
    let words = super::schedule::rests_on_words(Some(&view), &slipped.items["big"].foundation_risk);
    assert_eq!(
        words,
        "rests on step (step), a gap shown there with nothing right since: check that first, or open this with a worked example"
    );
    say(
        &mut conn,
        51,
        larger("big", "step", "used", "none"),
        now + DAY,
    );
    let mended = on(&conn, &view, now + DAY + MINUTE);
    assert!(mended.items["big"].foundation_risk.is_empty());
    assert_eq!(mended.items["step"].gap, None);
}

#[test]
fn a_strike_takes_the_line_out_of_the_state_and_putting_it_back_restores_it() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    say(&mut conn, 3, set("big", "d2"), noon() + 2 * MINUTE);
    say(&mut conn, 4, right("big"), noon() + 3 * MINUTE);
    say(
        &mut conn,
        5,
        larger("big", "step", "used", "none"),
        noon() + DAY,
    );
    let now = noon() + DAY + MINUTE;
    let passes = |conn: &Connection| on(conn, &view, now).items["step"].passes.len();
    let warned = |conn: &Connection| !on(conn, &view, now).items["big"].foundation_risk.is_empty();
    assert_eq!((passes(&conn), warned(&conn)), (1, false));
    assert_eq!(noticed::strike(&mut conn, 1, true, now).unwrap(), "step");
    assert!(state::projections_current(&conn));
    assert_eq!((passes(&conn), warned(&conn)), (0, true));
    noticed::strike(&mut conn, 1, true, now).unwrap();
    noticed::strike(&mut conn, 1, false, now).unwrap();
    assert_eq!((passes(&conn), warned(&conn)), (1, false));
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM observation_strikes", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 2, "a repeated click writes nothing");
    assert_eq!(lines(&conn).len(), 1, "the line itself is never changed");
    assert!(noticed::strike(&mut conn, 7, true, now).is_err());
    for refused in [
        "DELETE FROM observation_strikes",
        "UPDATE observation_strikes SET struck = 0",
        "DELETE FROM explained_strikes",
        "UPDATE observations SET text = ''",
    ] {
        let held = conn.execute(refused, []);
        assert!(
            held.is_err() || refused.contains("explained"),
            "{refused} was allowed"
        );
    }
}

#[test]
fn a_struck_answer_takes_the_steps_seen_in_it_with_it() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    let sent = say(
        &mut conn,
        3,
        larger("big", "step", "used", "none"),
        noon() + DAY,
    );
    let answer: i64 = conn
        .query_row(
            "SELECT answer_no FROM answers WHERE answer_id = ?1",
            [&sent.answers[0].id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(noticed::items_on(&conn, answer).unwrap(), ["step"]);
    let passes = |conn: &Connection| {
        state::states(conn, noon() + DAY + MINUTE)
            .get("step")
            .map_or(0, |state| state.passes.len())
    };
    assert_eq!(passes(&conn), 1);
    let id = &sent.answers[0].id;
    super::strikes::strike(&mut conn, id, true, true, noon() + DAY + MINUTE).unwrap();
    assert_eq!(passes(&conn), 0);
    super::strikes::strike(&mut conn, id, false, true, noon() + DAY + 2 * MINUTE).unwrap();
    assert_eq!(passes(&conn), 1);
}

#[test]
fn a_correction_of_where_an_answer_came_from_moves_the_steps_seen_in_it() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    let sent = say(
        &mut conn,
        3,
        larger("big", "step", "used", "none"),
        noon() + DAY,
    );
    let passes = |conn: &Connection| state::projected(conn).unwrap()["step"].passes.len();
    assert_eq!(passes(&conn), 1);
    say(
        &mut conn,
        4,
        json!({"message": "talk", "correct": [{"answer": sent.answers[0].id, "item": "big", "mark": "right", "source": "open", "note": "had the notes open"}]}),
        noon() + DAY + MINUTE,
    );
    assert!(state::projections_current(&conn));
    assert_eq!(passes(&conn), 0);
}

#[test]
fn an_explanation_keeps_its_form_and_what_followed_is_worked_out() {
    let mut conn = store::in_memory().unwrap();
    let explain = |form: &str| json!({"message": "explain", "reply": {"explained": [{"item": "a", "form": form}]}});
    say(&mut conn, 1, explain("three coins"), noon());
    say(&mut conn, 2, asked("a", "gap"), noon() + MINUTE);
    say(&mut conn, 3, explain("a seating plan"), noon() + 2 * MINUTE);
    say(&mut conn, 4, explain("a tree"), noon() + 3 * MINUTE);
    say(
        &mut conn,
        5,
        json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "posed": "as_source"}]}),
        noon() + 4 * MINUTE,
    );
    say(&mut conn, 6, explain("a table"), noon() + 5 * MINUTE);
    let after = |conn: &Connection| {
        let moves = Moves::load(conn);
        let rows = noticed::rows(conn, &moves, i64::MAX);
        noticed::forms(conn, &moves, &rows, i64::MAX)["a"]
            .iter()
            .map(|form| (form.form.clone(), form.after))
            .collect::<Vec<_>>()
    };
    let words = |list: &[(&str, After)]| {
        list.iter()
            .map(|(form, after)| ((*form).to_owned(), *after))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        after(&conn),
        words(&[
            ("three coins", After::Broke),
            ("a seating plan", After::Again),
            ("a tree", After::Right),
            ("a table", After::Nothing),
        ])
    );
    noticed::strike(&mut conn, 1, true, noon()).unwrap();
    assert_eq!(after(&conn)[0], ("three coins".to_owned(), After::Again));
    noticed::strike_form(&mut conn, 4, "a", true, noon()).unwrap();
    assert_eq!(after(&conn)[1], ("a seating plan".to_owned(), After::Right));
    noticed::strike_form(&mut conn, 4, "a", false, noon()).unwrap();
    assert_eq!(after(&conn)[1], ("a seating plan".to_owned(), After::Again));
    assert!(noticed::strike_form(&mut conn, 2, "a", true, noon()).is_err());
    assert!(
        conn.execute("UPDATE explained_strikes SET struck = 1", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM explained_strikes", []).is_err());
}

#[test]
fn an_explanation_named_by_its_item_alone_is_still_taken() {
    let request: TurnRequest = serde_json::from_value(
        json!({"message": "explain", "reply": {"explained": ["a", {"item": "b", "form": "a tree"}, {"item": "c"}]}}),
    )
    .unwrap();
    assert_eq!(request.reply.unwrap().explained_items(), ["a", "b", "c"]);
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("a", "d1"), noon());
    let kept: (i64, i64) = conn
        .query_row(
            "SELECT (SELECT count(*) FROM touches), (SELECT count(*) FROM explained_as)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, (1, 0));
}

#[test]
fn a_renamed_item_keeps_what_was_noticed_under_its_old_name() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, asked("old", "gap"), noon());
    state::write_moves(&conn, &[("old".into(), Some("new".into()))], noon()).unwrap();
    let moves = Moves::load(&conn);
    let found = noticed::rows(&conn, &moves, i64::MAX);
    assert_eq!(
        found.keys().collect::<BTreeSet<_>>(),
        BTreeSet::from([&"new".to_owned()])
    );
}

#[test]
fn a_remark_beside_an_answer_is_discussion_and_earns_no_pass_day() {
    for named in [false, true] {
        let mut conn = store::in_memory().unwrap();
        say(&mut conn, 1, set("chain", "d1"), noon());
        say(&mut conn, 2, wrong("chain"), noon() + MINUTE);
        say(&mut conn, 3, set("a", "d2"), noon() + 2 * MINUTE);
        let mut sent = json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed"}],
            "noticed": [{"item": "chain", "saw": "used", "words": "so the chain rule just means multiply by the inner derivative?"}]});
        if named {
            sent["noticed"][0]["in_answer"] = json!("A");
        }
        say(&mut conn, 4, sent, noon() + DAY);
        let rows = noticed::rows(&conn, &Moves::load(&conn), i64::MAX);
        let row = &rows["chain"][0];
        assert_eq!(row.saw, noticed::Saw::Used);
        assert_eq!(row.in_an_answer, named);
        let passes = state::states(&conn, i64::MAX)["chain"].passes.len();
        assert_eq!(passes, usize::from(named), "named in the answer: {named}");
        same_when_rebuilt(&conn);
    }
}

#[test]
fn a_step_is_read_in_the_answer_it_names_and_barred_by_that_answers_help() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    let mut sent = inside(
        "step",
        &[
            ("p1", "hint", json!("closed")),
            ("p2", "none", json!("closed")),
        ],
    );
    sent["noticed"][0]["in_answer"] = json!("p1");
    say(&mut conn, 3, sent, noon() + DAY);
    let tied: String = conn
        .query_row(
            "SELECT i.item FROM observations o JOIN answer_items i ON i.answer_no = o.answer_no",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tied, "p1");
    let rows = noticed::rows(&conn, &Moves::load(&conn), i64::MAX);
    assert_eq!(rows["step"][0].barred.as_deref(), Some("helped"));
    assert!(state::states(&conn, i64::MAX)["step"].passes.is_empty());
}

#[test]
fn a_step_naming_no_answer_of_the_call_is_kept_as_discussion_and_the_tutor_is_told() {
    let several = json!([
        {"ref": "q1", "items": [{"item": "a", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"},
        {"ref": "q2", "items": [{"item": "b", "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}]);
    for (answers, named, told) in [
        (several.clone(), "q3", Some("q1, q2")),
        (json!([]), "q1", Some("no answers")),
        (several, " q2 ", None),
    ] {
        let mut conn = store::in_memory().unwrap();
        say(&mut conn, 1, set("s", "d1"), noon());
        say(&mut conn, 2, wrong("s"), noon() + MINUTE);
        let message = if answers == json!([]) {
            "talk"
        } else {
            "answer"
        };
        let sent = say(
            &mut conn,
            3,
            json!({"message": message, "answers": answers,
                   "noticed": [{"item": "s", "saw": "used", "words": "did it", "in_answer": named}]}),
            noon() + DAY,
        );
        let rows = noticed::rows(&conn, &Moves::load(&conn), i64::MAX);
        assert_eq!(rows["s"][0].in_an_answer, told.is_none(), "{named}");
        match told {
            Some(listed) => assert!(
                sent.warnings.iter().any(|w| w.contains(listed)),
                "{:?}",
                sent.warnings
            ),
            None => assert!(sent.warnings.is_empty(), "{:?}", sent.warnings),
        }
    }
    let one = json!({"message": "answer", "answers": [{"items": [{"item": "a", "mark": "right"}], "help": "none", "posed": "as_source"}],
        "noticed": [{"item": "s", "saw": "used", "words": "did it", "in_answer": "the answer"}]});
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, one, noon());
    assert!(noticed::rows(&conn, &Moves::load(&conn), i64::MAX)["s"][0].in_an_answer);
}

#[test]
fn striking_one_answer_of_a_paper_takes_exactly_the_lines_seen_in_it() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("s1", "d1"), noon());
    say(&mut conn, 2, set("s2", "d2"), noon() + MINUTE);
    let answers: Vec<Value> = ["q1", "q2", "q3"]
        .iter()
        .map(|q| json!({"ref": q, "items": [{"item": format!("{q}-item"), "mark": "right"}], "help": "none", "source": "closed", "posed": "as_source"}))
        .collect();
    let sent = say(
        &mut conn,
        3,
        json!({"message": "answer", "answers": answers, "noticed": [
            {"item": "s1", "saw": "used", "words": "used s1", "in_answer": "q1"},
            {"item": "s2", "saw": "gap", "words": "slipped on s2", "in_answer": "q2"}]}),
        noon() + DAY,
    );
    let answer_no = |id: &str| -> i64 {
        conn.query_row(
            "SELECT answer_no FROM answers WHERE answer_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let numbers: Vec<i64> = sent.answers.iter().map(|a| answer_no(&a.id)).collect();
    let on = |n: usize| noticed::items_on(&conn, numbers[n]).unwrap();
    assert_eq!(
        (on(0), on(1), on(2)),
        (vec!["s1".to_owned()], vec!["s2".to_owned()], vec![])
    );
    assert_eq!(state::states(&conn, i64::MAX)["s1"].passes.len(), 1);
    conn.execute(
        "INSERT INTO answer_strikes(answer_no, struck, at_ms) VALUES(?1, 1, ?2)",
        [numbers[0], noon() + DAY + MINUTE],
    )
    .unwrap();
    let rows = noticed::rows(&conn, &Moves::load(&conn), i64::MAX);
    assert!(!rows.contains_key("s1"), "{rows:?}");
    assert!(rows["s2"][0].in_an_answer);
    let states = state::states(&conn, i64::MAX);
    assert!(states.get("s1").is_none_or(|s1| s1.passes.is_empty()));
}

#[test]
fn steps_count_once_a_day_and_not_at_all_beside_a_pass_of_the_item_itself() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    say(&mut conn, 1, set("step", "d1"), noon());
    say(&mut conn, 2, wrong("step"), noon() + MINUTE);
    let of = |conn: &Connection| {
        same_when_rebuilt(conn);
        let state = state::states(conn, i64::MAX)["step"].clone();
        (
            state.passes.len(),
            state.rights,
            state.memory.unwrap().reviews,
        )
    };
    assert_eq!(of(&conn), (0, 0, 1));
    for (n, minutes) in [(3, 0), (4, 20), (5, 45)] {
        say(
            &mut conn,
            n,
            larger("big", "step", "used", "none"),
            noon() + DAY + minutes * MINUTE,
        );
        assert_eq!(of(&conn), (1, 0, 2), "answer {n} of the day");
    }
    assert!(!on(&conn, &view, noon() + DAY + 50 * MINUTE).items["step"].repeat);
    let carried = state::states(&conn, i64::MAX)["step"]
        .memory
        .unwrap()
        .stability;
    say(
        &mut conn,
        6,
        larger("big", "step", "used", "none"),
        noon() + 2 * DAY,
    );
    assert_eq!(of(&conn), (2, 0, 3));
    let mut n = 6;
    pass_on(
        &mut conn,
        &mut n,
        "step",
        noon() + 2 * DAY + MINUTE,
        "as_source",
    );
    assert_eq!(
        of(&conn),
        (2, 1, 3),
        "the pass of the item itself takes the place of the step"
    );
    let direct = state::states(&conn, i64::MAX)["step"].memory.unwrap();
    assert!(direct.stability > carried);
    say(
        &mut conn,
        20,
        larger("big", "step", "used", "none"),
        noon() + 2 * DAY + 30 * MINUTE,
    );
    assert_eq!(of(&conn), (2, 1, 3));
    assert_eq!(
        state::states(&conn, i64::MAX)["step"].memory.unwrap(),
        direct
    );
}

#[test]
fn steps_never_hold_an_item_back_as_asked_often_enough() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    let mut n = 0;
    pass_on(&mut conn, &mut n, "step", noon(), "as_source");
    for day in 1..=3 {
        n += 1;
        say(
            &mut conn,
            n,
            larger("big", "step", "used", "none"),
            noon() + day * DAY,
        );
        let plan = &on(&conn, &view, noon() + day * DAY + MINUTE).items["step"];
        assert!(!plan.repeat, "day {day}");
        assert_eq!(state::states(&conn, i64::MAX)["step"].rights, 1);
    }
}

#[test]
fn no_number_of_steps_settles_an_item_before_or_after_a_miss() {
    for missed in [false, true] {
        let mut conn = store::in_memory().unwrap();
        let view = map(&[("big", "step")], &["big", "step"]);
        say(&mut conn, 1, set("step", "d1"), noon());
        let first = if missed { wrong("step") } else { right("step") };
        say(&mut conn, 2, first, noon() + MINUTE);
        let mut n = 2;
        for day in 1..=12 {
            for minutes in [0, 30] {
                n += 1;
                let mut sent = larger("big", "step", "used", "none");
                sent["answers"][0]["posed"] = json!("new_setting");
                say(&mut conn, n, sent, noon() + day * DAY + minutes * MINUTE);
                same_when_rebuilt(&conn);
            }
            let plan = &on(&conn, &view, noon() + day * DAY + 40 * MINUTE).items["step"];
            assert_eq!(plan.passes.len(), day as usize);
            assert!(!plan.settled, "missed {missed}, day {day}");
        }
    }
}

#[test]
fn a_step_in_an_answer_that_was_helped_or_looked_up_clears_nothing() {
    let with = |help: &str, source: Value, posed: &str, guess: bool| {
        let mut sent = larger("big", "step", "used", help);
        sent["answers"][0]["source"] = source;
        sent["answers"][0]["posed"] = json!(posed);
        if guess {
            sent["answers"][0]["guess"] = json!(true);
        }
        sent
    };
    let closed = json!("closed");
    for (why, sent, clears_a_gap, clears_a_miss) in [
        (
            "a hint",
            with("hint", closed.clone(), "as_source", false),
            false,
            false,
        ),
        (
            "the solution",
            with("solution", closed.clone(), "as_source", false),
            false,
            false,
        ),
        (
            "a guess",
            with("none", closed.clone(), "as_source", true),
            false,
            false,
        ),
        (
            "a step supplied",
            with("none", closed.clone(), "step_supplied", false),
            false,
            false,
        ),
        (
            "notes open",
            with("none", json!("open"), "as_source", false),
            false,
            false,
        ),
        (
            "a look at the notes",
            with("none", json!("peeked"), "as_source", false),
            false,
            false,
        ),
        (
            "nobody said",
            with("none", json!(null), "as_source", false),
            true,
            false,
        ),
        (
            "from memory",
            with("none", closed, "as_source", false),
            true,
            true,
        ),
    ] {
        let view = map(&[("big", "step")], &["big", "step"]);
        let warned = |conn: &Connection| {
            !on(conn, &view, noon() + 3 * DAY).items["big"]
                .foundation_risk
                .is_empty()
        };
        let mut held = store::in_memory().unwrap();
        let mut n = 0;
        pass_on(&mut held, &mut n, "step", noon() - 4 * DAY, "as_source");
        pass_on(&mut held, &mut n, "big", noon() - 4 * DAY, "as_source");
        say(&mut held, 20, asked("step", "gap"), noon());
        assert!(warned(&held));
        say(&mut held, 21, sent.clone(), noon() + DAY);
        assert_eq!(warned(&held), !clears_a_gap, "a gap, then {why}");
        let plan = &on(&held, &view, noon() + DAY + MINUTE).items["step"];
        assert_eq!(
            plan.gap.is_none(),
            clears_a_miss,
            "a gap to ask, then {why}"
        );

        let mut missed = store::in_memory().unwrap();
        let mut n = 0;
        pass_on(&mut missed, &mut n, "big", noon() - DAY, "as_source");
        say(&mut missed, 20, set("step", "d1"), noon());
        say(&mut missed, 21, wrong("step"), noon() + MINUTE);
        assert!(warned(&missed));
        say(&mut missed, 22, sent, noon() + DAY);
        assert_eq!(warned(&missed), !clears_a_miss, "a miss, then {why}");
    }
}

#[test]
fn a_corrected_source_is_the_one_a_step_is_judged_by() {
    for (first, then, warned_before, warned_after) in [
        ("closed", "open", false, true),
        ("open", "closed", true, false),
    ] {
        let mut conn = store::in_memory().unwrap();
        let view = map(&[("big", "step")], &["big", "step"]);
        say(&mut conn, 1, set("step", "d1"), noon());
        say(&mut conn, 2, wrong("step"), noon() + MINUTE);
        let sent = say(
            &mut conn,
            3,
            inside("step", &[("big", "none", json!(first))]),
            noon() + DAY,
        );
        let warned = |conn: &Connection| {
            !on(conn, &view, noon() + DAY + 5 * MINUTE).items["big"]
                .foundation_risk
                .is_empty()
        };
        assert_eq!(warned(&conn), warned_before, "{first}");
        say(
            &mut conn,
            4,
            json!({"message": "talk", "correct": [{"answer": sent.answers[0].id, "item": "big", "mark": "right", "source": then, "note": "said so"}]}),
            noon() + DAY + MINUTE,
        );
        assert_eq!(warned(&conn), warned_after, "{first}, then {then}");
        same_when_rebuilt(&conn);
    }
}

#[test]
fn a_right_answer_with_the_notes_open_does_not_clear_a_gap_shown_since() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("big", "step")], &["big", "step"]);
    let mut n = 0;
    pass_on(&mut conn, &mut n, "step", noon() - 4 * DAY, "as_source");
    pass_on(&mut conn, &mut n, "big", noon() - 4 * DAY, "as_source");
    say(&mut conn, 20, asked("step", "gap"), noon());
    let answered = |source: &str| json!({"message": "answer", "answers": [{"items": [{"item": "step", "mark": "right"}], "help": "none", "source": source, "posed": "as_source"}]});
    say(&mut conn, 21, answered("open"), noon() + DAY);
    let risk = |conn: &Connection, at: i64| on(conn, &view, at).items["big"].foundation_risk.len();
    assert_eq!(risk(&conn, noon() + DAY + MINUTE), 1);
    say(&mut conn, 22, answered("closed"), noon() + 2 * DAY);
    assert_eq!(risk(&conn, noon() + 2 * DAY + MINUTE), 0);
}

#[test]
fn a_gap_that_has_closed_stays_closed_whatever_is_answered_later() {
    for later in ["open", "slip"] {
        let mut conn = store::in_memory().unwrap();
        let view = map(&[("big", "step")], &["big", "step"]);
        let mut n = 0;
        pass_on(&mut conn, &mut n, "big", noon() - 4 * DAY, "as_source");
        say(&mut conn, 20, asked("step", "gap"), noon());
        say(
            &mut conn,
            21,
            json!({"message": "answer", "answers": [{"items": [{"item": "step", "mark": "right"}], "help": "none", "posed": "as_source"}]}),
            noon() + DAY,
        );
        let shown = |conn: &Connection, at: i64| {
            let plan = on(conn, &view, at);
            (
                plan.items["step"].gap,
                plan.items["big"].foundation_risk.len(),
            )
        };
        assert_eq!(shown(&conn, noon() + DAY + MINUTE), (None, 0));
        let ninth = match later {
            "open" => {
                json!({"message": "answer", "answers": [{"items": [{"item": "step", "mark": "right"}], "help": "none", "source": "open", "posed": "as_source"}]})
            }
            _ => {
                json!({"message": "answer", "answers": [{"items": [{"item": "step", "mark": "wrong", "error": "slip"}], "help": "none", "source": "closed", "posed": "as_source"}]})
            }
        };
        say(&mut conn, 22, ninth, noon() + 8 * DAY);
        assert_eq!(
            shown(&conn, noon() + 8 * DAY + MINUTE),
            (None, 0),
            "a later {later} answer"
        );
        same_when_rebuilt(&conn);
        say(&mut conn, 23, asked("step", "gap"), noon() + 9 * DAY);
        assert_eq!(
            shown(&conn, noon() + 9 * DAY + MINUTE).0,
            Some(crate::sittings::local_day(noon() + 9 * DAY))
        );
    }
}

#[test]
fn a_step_moves_no_check_of_what_its_item_rests_on() {
    let mut conn = store::in_memory().unwrap();
    let view = map(&[("b", "c")], &["a", "b", "c"]);
    let mut n = 0;
    pass_on(&mut conn, &mut n, "c", noon() - 10 * DAY, "as_source");
    let due = |conn: &Connection| on(conn, &view, noon() + DAY).items["c"].due;
    let before = due(&conn);
    say(&mut conn, 20, larger("a", "b", "used", "none"), noon());
    let b = &state::states(&conn, i64::MAX)["b"];
    assert_eq!(b.passes.len(), 1, "the step counts for b");
    assert_eq!(on(&conn, &view, noon() + DAY).items["c"].credit, None);
    assert_eq!(due(&conn), before);
}

#[test]
fn a_mark_and_a_step_that_become_one_item_are_one_answer_however_the_state_is_built() {
    for (marked, stepped) in [("new", "old"), ("old", "new")] {
        for apart in [false, true] {
            let mut conn = store::in_memory().unwrap();
            let mut answers = vec![(marked, "none", json!("closed"))];
            if apart {
                answers.insert(0, ("big", "none", json!("closed")));
            }
            say(&mut conn, 1, inside(stepped, &answers), noon());
            let before = state::states(&conn, i64::MAX);
            assert_eq!(
                (before["new"].passes.len(), before["old"].passes.len()),
                (1, 1)
            );
            state::write_moves(&conn, &[("old".into(), Some("new".into()))], noon()).unwrap();
            same_when_rebuilt(&conn);
            let shown = |conn: &Connection| {
                noticed::rows(conn, &Moves::load(conn), i64::MAX)
                    .values()
                    .map(Vec::len)
                    .sum::<usize>()
            };
            let lines = shown(&conn);
            say(&mut conn, 2, asked("new", "used"), noon() + MINUTE);
            same_when_rebuilt(&conn);
            let now = &state::states(&conn, i64::MAX)["new"];
            assert_eq!((now.answers, now.rights, now.passes.len()), (1, 1, 1));
            assert_eq!(now.memory.unwrap().reviews, 1);
            assert_eq!(lines, 0, "the mark is the evidence");
        }
    }
}

#[test]
fn a_step_met_for_the_first_time_counts_on_a_course_map_and_waits_a_day_without_one() {
    for own_ids in [false, true] {
        let mut conn = store::in_memory().unwrap();
        let beside = json!({"message": "explain", "reply": {"explained": ["other"], "task": {"ref": "d1", "items": ["big"], "posed": "as_source"}}});
        for (n, request, at) in [
            (1, beside, noon()),
            (
                2,
                json!({"message": "answer", "answers": [{"items": [{"item": "big", "mark": "right"}], "help": "none", "source": "closed"}],
                       "noticed": [{"item": "step", "saw": "used", "words": "the step", "in_answer": "d1"}]}),
                noon() + 5 * MINUTE,
            ),
        ] {
            let request: TurnRequest = serde_json::from_value(request).unwrap();
            let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
            let event = format!("e{n}");
            turn::write(
                &mut conn,
                "claude:lesson",
                &turn::checked(&request).unwrap(),
                Row::New {
                    id: &id,
                    target: None,
                    learner_event: Some(&event),
                    reported: false,
                },
                turn::Said {
                    own_ids,
                    ..turn::Said::default()
                },
                at,
            )
            .unwrap();
        }
        same_when_rebuilt(&conn);
        let passes = state::states(&conn, i64::MAX)
            .get("step")
            .map_or(0, |state| state.passes.len());
        assert_eq!(passes, usize::from(!own_ids), "own ids {own_ids}");
    }
}

#[derive(Clone, Debug)]
enum Did {
    Answered {
        marks: Vec<(usize, &'static str)>,
        help: &'static str,
        source: Option<&'static str>,
        noticed: Vec<(usize, &'static str)>,
    },
    Talked(usize, &'static str),
    Renamed(usize, usize),
    Corrected(&'static str),
    Struck(i64, bool),
    Slept,
}

fn did() -> impl proptest::strategy::Strategy<Value = Did> {
    use proptest::prelude::*;
    let item = 0..4_usize;
    let noticed = (
        item.clone(),
        prop_oneof![4 => Just("used"), 1 => Just("gap")],
    );
    prop_oneof![
        8 => (
            proptest::collection::vec((item.clone(), prop_oneof![4 => Just("right"), 1 => Just("wrong")]), 1..3),
            prop_oneof![4 => Just("none"), 1 => Just("hint")],
            prop_oneof![4 => Just(Some("closed")), 1 => Just(Some("open")), 1 => Just(None)],
            proptest::collection::vec(noticed.clone(), 1..3),
        )
            .prop_map(|(marks, help, source, noticed)| Did::Answered { marks, help, source, noticed }),
        2 => noticed.prop_map(|(item, saw)| Did::Talked(item, saw)),
        2 => (item.clone(), item).prop_map(|(from, to)| Did::Renamed(from, to)),
        1 => prop_oneof![Just("open"), Just("closed")].prop_map(Did::Corrected),
        1 => (1..8_i64, any::<bool>()).prop_map(|(line, struck)| Did::Struck(line, struck)),
        3 => Just(Did::Slept),
    ]
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig {
        cases: 96,
        failure_persistence: None,
        ..Default::default()
    })]

    #[test]
    fn what_was_noticed_folds_the_same_turn_by_turn_and_rebuilt_whatever_items_became_one(
        all in proptest::collection::vec(did(), 1..24)
    ) {
        let mut conn = store::in_memory().unwrap();
        let mut at = noon();
        let mut last: Option<(String, String)> = None;
        say(&mut conn, 1, json!({"message": "talk"}), at);
        for (n, one) in (2..).zip(all) {
            at += 7 * MINUTE;
            let moves = Moves::load(&conn);
            let name = |item: usize| moves.home(&format!("i{item}"));
            let lines = |noticed: &[(usize, &str)]| noticed
                .iter()
                .map(|(item, saw)| json!({"item": name(*item), "saw": saw, "words": "seen"}))
                .collect::<Vec<_>>();
            match one {
                Did::Answered { marks, help, source, noticed } => {
                    let answers: Vec<Value> = marks
                        .iter()
                        .enumerate()
                        .map(|(q, (item, mark))| json!({"ref": format!("q{q}"), "items": [{"item": name(*item), "mark": mark}],
                            "help": if q == 0 { help } else { "none" }, "source": source, "posed": "as_source"}))
                        .collect();
                    let mut seen = lines(&noticed);
                    for (place, line) in seen.iter_mut().enumerate() {
                        let named = place % (answers.len() + 1);
                        if named < answers.len() {
                            line["in_answer"] = json!(format!("q{named}"));
                        }
                    }
                    let sent = say(&mut conn, n, json!({"message": "answer", "answers": answers, "noticed": seen}), at);
                    last = Some((sent.answers[0].id.clone(), name(marks[0].0)));
                }
                Did::Talked(item, saw) => {
                    say(&mut conn, n, json!({"message": "talk", "noticed": lines(&[(item, saw)])}), at);
                }
                Did::Renamed(from, to) => {
                    let (from, to) = (name(from), name(to));
                    if from != to {
                        state::write_moves(&conn, &[(from, Some(to))], at).unwrap();
                        last = None;
                    }
                }
                Did::Corrected(source) => {
                    if let Some((answer, item)) = &last {
                        say(&mut conn, n, json!({"message": "talk", "correct": [{"answer": answer, "item": item, "mark": "right", "source": source, "note": "again"}]}), at);
                    }
                }
                Did::Struck(line, struck) => {
                    let _ = noticed::strike(&mut conn, line, struck, at);
                }
                Did::Slept => at += DAY,
            }
            same_when_rebuilt(&conn);
        }
        for (item, list) in state::events(&conn, i64::MAX) {
            let mut passed = BTreeSet::new();
            for event in list.iter().filter(|event| event.kind == state::Kind::Pass) {
                proptest::prop_assert!(
                    passed.insert(event.day) || !event.step,
                    "{item} has a step beside another pass on {}", event.day
                );
            }
        }
    }
}
