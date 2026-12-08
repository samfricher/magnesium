use rusqlite::Connection;
use serde_json::{Value, json};

use super::schedule::compute;
use super::store;
use super::tests::{DAY, MINUTE, noon, pass_on, say, set, wrong};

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
