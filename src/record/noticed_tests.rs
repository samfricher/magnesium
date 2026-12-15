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
           "noticed": [{"item": step, "saw": saw, "words": "the step inside it"}]})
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
    conn.prepare("SELECT item, kind, text FROM observations ORDER BY observation_no")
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
