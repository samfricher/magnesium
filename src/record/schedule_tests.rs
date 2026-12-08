use rusqlite::Connection;
use serde_json::{Value, json};

use super::schedule::compute;
use super::store;
use super::tests::{DAY, MINUTE, noon, pass_on, say, set, target, wrong};
use super::turn::{self, Row, TurnRequest};
use crate::course_map::{RecordTarget, RecordView};

fn set_aside(item: &str) -> Value {
    json!({"message": "talk", "leave": [{"item": item, "choice": "set_aside"}]})
}

fn missed_then_set_aside(conn: &mut Connection) -> u32 {
    say(conn, 1, set("x", "d1"), noon());
    say(conn, 2, wrong("x"), noon() + MINUTE);
    say(conn, 3, set_aside("x"), noon() + 3 * MINUTE);
    3
}

#[test]
fn a_set_aside_is_spent_once_the_item_is_answered_again() {
    let mut conn = store::in_memory().unwrap();
    let mut n = missed_then_set_aside(&mut conn);
    let first = compute(&conn, None, noon(), noon() + 4 * MINUTE);
    assert!(
        !first.items["x"].due_on(first.today),
        "put off in the sitting where it was set aside: {:?}",
        first.items["x"]
    );
    let second_sitting = noon() + DAY;
    let second = compute(&conn, None, second_sitting, second_sitting);
    let x = &second.items["x"];
    assert!(x.aside && x.ready && x.due_on(second.today), "{x:?}");
    assert!(aside_line(&conn, second_sitting).is_some());
    pass_on(
        &mut conn,
        &mut n,
        "x",
        second_sitting + 5 * MINUTE,
        "as_source",
    );
    let third_sitting = noon() + DAY + 8 * 60 * MINUTE;
    let third = compute(&conn, None, third_sitting, third_sitting);
    let x = &third.items["x"];
    assert_eq!(x.passes.len(), 1, "{x:?}");
    assert!(!x.aside, "the set-aside was spent by the pass: {x:?}");
    assert!(
        x.due.is_some_and(|due| due > third.today),
        "the forecast puts its next check after today: {x:?}"
    );
    assert!(!x.due_on(third.today), "{x:?}");
    assert_eq!(aside_line(&conn, third_sitting), None);
}

fn left(
    conn: &mut Connection,
    n: u32,
    item: &str,
    choice: &str,
    target: Option<&str>,
    only: Option<&str>,
    at: i64,
) -> turn::Committed {
    let request: TurnRequest = serde_json::from_value(
        json!({"message": "talk", "leave": [{"item": item, "choice": choice, "holds": "the idea, not the proof"}]}),
    )
    .unwrap();
    let id = crate::ids::TurnId::parse(&format!("t{n}")).unwrap();
    let event = format!("e{n}");
    turn::write(
        conn,
        "claude:lesson",
        &turn::checked(&request).unwrap(),
        Row::New {
            id: &id,
            target: target.map(str::to_owned),
            learner_event: Some(&event),
            reported: false,
        },
        turn::Said {
            only_test_to_come: only.map(str::to_owned),
            ..turn::Said::default()
        },
        at,
    )
    .unwrap()
}

fn goal(slug: &str, test_in_days: Option<i64>) -> RecordTarget {
    let base = target(test_in_days.unwrap_or(10), None, vec![]);
    RecordTarget {
        slug: slug.into(),
        label: slug.to_uppercase(),
        at: test_in_days.and(base.at.clone()),
        ..base
    }
}

fn missed(conn: &mut Connection) {
    say(conn, 1, set("x", "d1"), noon());
    say(conn, 2, wrong("x"), noon() + MINUTE);
}

#[test]
fn a_cut_in_a_lesson_with_no_test_named_leaves_the_item_on_a_named_tests_list_and_asks_the_tutor() {
    let mut conn = store::in_memory().unwrap();
    missed(&mut conn);
    left(&mut conn, 3, "x", "cut", None, None, noon() + 3 * MINUTE);
    let at: Option<String> = conn
        .query_row("SELECT target FROM choices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(at, None);
    let now = noon() + DAY;
    let untargeted = compute(&conn, None, now, now);
    assert!(untargeted.items["x"].cut, "{:?}", untargeted.items["x"]);
    let m = goal("m", Some(10));
    let named = compute(&conn, Some(&m), now, now);
    assert!(
        !named.items["x"].cut && named.items["x"].due_on(named.today),
        "{:?}",
        named.items["x"]
    );
    let view = RecordView {
        targets: vec![m],
        ..RecordView::default()
    };
    let lines = super::facts::state_lines(&conn, Some(&view), None, Some("m"), now, None);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("- x:") && line.contains("no test named")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("holds for this test")),
        "{lines:?}"
    );
    let unnamed = super::facts::state_lines(&conn, Some(&view), None, None, now, None);
    assert!(
        !unnamed.iter().any(|line| line.contains("no test named")),
        "{unnamed:?}"
    );
}

#[test]
fn a_cut_for_one_test_leaves_another_test_alone() {
    let mut conn = store::in_memory().unwrap();
    missed(&mut conn);
    left(
        &mut conn,
        3,
        "x",
        "cut",
        Some("a"),
        None,
        noon() + 3 * MINUTE,
    );
    let now = noon() + DAY;
    let a = compute(&conn, Some(&goal("a", Some(10))), now, now);
    assert!(a.items["x"].cut);
    let b = compute(&conn, Some(&goal("b", Some(10))), now, now);
    assert!(!b.items["x"].cut && b.items["x"].due_on(b.today));
}

#[test]
fn with_one_test_to_come_a_cut_in_a_lesson_with_no_test_named_is_recorded_against_it() {
    let now = noon();
    let only = super::schedule::only_test_to_come;
    assert_eq!(
        only(&[goal("quiz", Some(-3)), goal("final", Some(10))], now),
        Some("final".into())
    );
    assert_eq!(
        only(&[goal("quiz", Some(4)), goal("final", Some(10))], now),
        None
    );
    assert_eq!(
        only(&[goal("quiz", Some(4)), goal("final", None)], now),
        None
    );
    assert_eq!(only(&[goal("final", None)], now), Some("final".into()));
    assert_eq!(only(&[], now), None);

    let mut conn = store::in_memory().unwrap();
    missed(&mut conn);
    let cut = left(
        &mut conn,
        3,
        "x",
        "cut",
        None,
        Some("final"),
        now + 3 * MINUTE,
    );
    assert_eq!(
        cut.cuts,
        [(
            "x".to_owned(),
            Some("final".to_owned()),
            Some("the idea, not the proof".to_owned())
        )]
    );
    left(
        &mut conn,
        4,
        "x",
        "set_aside",
        None,
        Some("final"),
        now + 4 * MINUTE,
    );
    let stored: Vec<(String, Option<String>)> = conn
        .prepare("SELECT choice, target FROM choices ORDER BY choice_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        stored,
        [
            ("cut".to_owned(), Some("final".to_owned())),
            ("set_aside".to_owned(), None)
        ]
    );
}

fn aside_line(conn: &Connection, now: i64) -> Option<String> {
    super::facts::state_lines(conn, None, None, None, now, None)
        .into_iter()
        .find(|line| line.starts_with("Set aside"))
}

#[test]
fn a_set_aside_never_answered_returns_at_every_later_sitting() {
    let mut conn = store::in_memory().unwrap();
    missed_then_set_aside(&mut conn);
    for day in [1, 3, 9] {
        let sitting = noon() + day * DAY;
        let schedule = compute(&conn, None, sitting, sitting);
        let x = &schedule.items["x"];
        assert!(
            x.aside && x.ready && x.due_on(schedule.today),
            "day {day}: {x:?}"
        );
    }
}
