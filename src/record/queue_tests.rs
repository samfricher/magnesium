use rusqlite::Connection;
use serde_json::json;

use super::queue::Why;
use super::schedule::{self, Schedule};
use super::standing;
use super::store;
use super::tests::{DAY, MINUTE, miss, noon, pass_on, right, say, wrong};
use super::untried_tests::{Row, course};
use crate::course_map::{RecordView, Slot};

const WEEK: [Row; 7] = [
    ("big.1", "question", None, 1, "Large topic, first question"),
    ("big.2", "question", None, 2, "Large topic, second question"),
    ("big.3", "question", None, 3, "Large topic, third question"),
    ("mid.1", "question", None, 4, "Middle topic, first question"),
    (
        "mid.2",
        "question",
        None,
        5,
        "Middle topic, second question",
    ),
    ("low.1", "question", None, 6, "Small topic, first question"),
    ("low.2", "question", None, 7, "Small topic, second question"),
];

const SHARES: [(&str, f64); 3] = [("big", 50.0), ("mid", 30.0), ("low", 5.0)];

fn weighed(mut view: RecordView, items: &[&str]) -> RecordView {
    let target = &mut view.targets[0];
    for (topic, share) in SHARES {
        target.shares.insert(topic.into(), share);
        for item in items.iter().filter(|item| item.starts_with(topic)) {
            target.shares.insert((*item).into(), share);
            target.topics.insert((*item).into(), topic.into());
        }
    }
    view
}

fn week(uses: &[(&str, &str)], blocks: &[(i64, &[&str], &[&str])]) -> RecordView {
    weighed(
        course(&WEEK, uses, blocks),
        &WEEK.iter().map(|row| row.0).collect::<Vec<_>>(),
    )
}

fn on(conn: &Connection, view: &RecordView, now: i64) -> Schedule {
    schedule::compute_in(conn, Some(view), Some(&view.targets[0]), now, now)
}

fn line(schedule: &Schedule) -> Vec<(&str, &str)> {
    schedule
        .queue
        .iter()
        .map(|entry| (entry.why.as_str(), entry.item.as_str()))
        .collect()
}

#[test]
fn every_topic_is_asked_once_before_any_is_asked_twice_and_the_larger_share_goes_first() {
    let conn = store::in_memory().unwrap();
    let plan: [(i64, &[&str], &[&str]); 2] = [
        (1, &["low.1", "low.2", "mid.1"], &[]),
        (2, &["big.1", "big.2"], &[]),
    ];
    let view = week(&[], &plan);
    let schedule = on(&conn, &view, noon());
    let order: Vec<&str> = schedule.queue.iter().map(|e| e.item.as_str()).collect();
    assert_eq!(order[..3], ["big.1", "mid.1", "low.1"]);
    assert_eq!(order[3..5], ["big.2", "big.3"]);
    assert_eq!(order.last(), Some(&"low.2"));
    let first: Vec<bool> = schedule.queue.iter().map(|e| e.first_pass).collect();
    assert_eq!(first, [true, true, true, false, false, false, false]);
}

fn expecting(mut view: RecordView, slots: &[(&str, f64, &[&str])]) -> RecordView {
    view.targets[0].slots = slots
        .iter()
        .map(|(title, share, asks)| Slot {
            title: (*title).into(),
            share: *share,
            asks: asks
                .iter()
                .enumerate()
                .map(|(at, item)| {
                    let listed = asks.len() as f64;
                    ((*item).into(), 2.0 * (listed - at as f64) / (listed + 1.0))
                })
                .collect(),
        })
        .collect();
    view
}

#[test]
fn what_the_test_is_expected_to_ask_is_set_once_before_anything_is_set_twice() {
    let mut conn = store::in_memory().unwrap();
    let view = expecting(
        week(&[], &[]),
        &[("Slot A", 20.0, &["big.3"]), ("Slot B", 30.0, &["low.2"])],
    );
    let schedule = on(&conn, &view, noon());
    let order: Vec<&str> = schedule.queue.iter().map(|e| e.item.as_str()).collect();
    assert_eq!(order[..3], ["big.3", "low.2", "mid.1"], "{order:?}");
    assert_eq!(schedule.queue[1].likely, ["Slot B"]);
    assert!(schedule.queue[2].likely.is_empty());
    pass_on(&mut conn, &mut 0, "low.1", noon(), "as_source");
    let schedule = on(&conn, &view, noon() + DAY);
    let at = |item: &str| {
        schedule
            .queue
            .iter()
            .position(|entry| entry.item == item)
            .unwrap()
    };
    assert!(
        at("low.2") < at("big.1"),
        "its topic is open, the expected question is not: {:?}",
        line(&schedule)
    );
}

#[test]
fn of_what_one_expected_question_may_ask_the_likeliest_is_set_first() {
    let conn = store::in_memory().unwrap();
    let places = |asks: &[&str]| {
        let view = expecting(week(&[], &[]), &[("Slot A", 60.0, asks)]);
        let schedule = on(&conn, &view, noon());
        let at = |item: &str| {
            schedule
                .queue
                .iter()
                .position(|entry| entry.item == item)
                .unwrap()
        };
        (at("low.2"), at("mid.2"))
    };
    let (low, mid) = places(&["low.2", "low.1", "mid.1", "mid.2"]);
    assert!(low < mid, "{low} {mid}");
    let (low, mid) = places(&["mid.2", "mid.1", "low.1", "low.2"]);
    assert!(mid < low, "{low} {mid}");
}

#[test]
fn an_expected_question_waits_for_what_it_rests_on_in_its_topic() {
    let conn = store::in_memory().unwrap();
    let view = expecting(
        week(&[("big.3", "big.2")], &[]),
        &[("Slot A", 20.0, &["big.3"])],
    );
    let schedule = on(&conn, &view, noon());
    let order: Vec<&str> = schedule
        .queue
        .iter()
        .map(|e| e.item.as_str())
        .filter(|item| item.starts_with("big"))
        .collect();
    assert_eq!(order, ["big.2", "big.3", "big.1"]);
}

#[test]
fn an_expected_question_is_set_early_from_behind_a_miss_in_its_topic() {
    let mut conn = store::in_memory().unwrap();
    miss(&mut conn, &mut 0, "big.1", noon());
    let view = expecting(week(&[], &[]), &[("Slot A", 20.0, &["big.3"])]);
    let schedule = on(&conn, &view, noon() + DAY);
    let line = line(&schedule);
    let at = |item: &str| line.iter().position(|(_, one)| *one == item).unwrap();
    assert!(at("big.3") < at("big.1"), "{line:?}");
    let resting = expecting(
        week(&[("big.3", "big.1")], &[]),
        &[("Slot A", 20.0, &["big.3"])],
    );
    let schedule = on(&conn, &resting, noon() + DAY);
    let asked = schedule
        .queue
        .iter()
        .find(|entry| entry.asks("big.3"))
        .unwrap();
    assert!(asked.asks("big.1"), "{:?}", schedule.queue);
}

#[test]
fn a_miss_comes_back_ahead_of_more_new_work_in_its_topic_and_behind_a_topic_never_opened() {
    let mut conn = store::in_memory().unwrap();
    miss(&mut conn, &mut 0, "mid.1", noon());
    let view = week(&[], &[]);
    let schedule = on(&conn, &view, noon() + DAY);
    let line = line(&schedule);
    let at = |item: &str| line.iter().position(|(_, one)| *one == item).unwrap();
    assert_eq!(line[at("mid.1")].0, "again");
    assert!(at("mid.1") < at("mid.2"), "{line:?}");
    assert!(
        at("big.1") < at("mid.1") && at("low.1") < at("mid.1"),
        "{line:?}"
    );
}

#[test]
fn a_question_missed_on_day_after_day_waits_for_what_its_topic_has_never_asked() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    let view = week(&[], &[]);
    let places = |conn: &Connection, now: i64| {
        let schedule = on(conn, &view, now);
        let at = |item: &str| {
            schedule
                .queue
                .iter()
                .position(|entry| entry.asks(item))
                .unwrap()
        };
        (at("mid.1"), at("mid.2"))
    };
    miss(&mut conn, &mut n, "mid.1", noon());
    let (missed, untried) = places(&conn, noon() + DAY);
    assert!(missed < untried, "{missed} {untried}");
    miss(&mut conn, &mut n, "mid.1", noon() + DAY);
    let (missed, untried) = places(&conn, noon() + 2 * DAY);
    assert!(untried < missed, "{missed} {untried}");
    pass_on(&mut conn, &mut n, "mid.1", noon() + 2 * DAY, "as_source");
    miss(&mut conn, &mut n, "mid.1", noon() + 3 * DAY);
    let (missed, untried) = places(&conn, noon() + 4 * DAY);
    assert!(
        missed < untried,
        "a pass clears the count: {missed} {untried}"
    );
}

#[test]
fn what_was_right_last_time_goes_by_how_likely_it_is_to_be_gone_by_the_test() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "low.1", noon());
    pass_on(&mut conn, &mut n, "low.1", noon() + DAY, "as_source");
    miss(&mut conn, &mut n, "low.2", noon() + DAY + 10 * MINUTE);
    let view = week(&[], &[]);
    let schedule = on(&conn, &view, noon() + 8 * DAY);
    let line = line(&schedule);
    assert_eq!(line.last(), Some(&("due", "low.1")), "{line:?}");
    assert!(line.contains(&("again", "low.2")), "{line:?}");
}

#[test]
fn a_form_never_tried_of_an_idea_that_was_right_is_new_so_no_wish_about_checks_drops_it() {
    const IDEA: [Row; 3] = [
        ("big.idea", "idea", None, 1, "An idea"),
        ("big.one", "form", Some("big.idea"), 1, "Asked one way"),
        (
            "big.two",
            "form",
            Some("big.idea"),
            1,
            "Asked the other way",
        ),
    ];
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "big.idea", noon());
    pass_on(&mut conn, &mut n, "big.idea", noon() + DAY, "as_source");
    let view = weighed(course(&IDEA, &[], &[]), &["big.idea", "big.one", "big.two"]);
    let schedule = on(&conn, &view, noon() + 8 * DAY);
    assert_eq!(line(&schedule), [("new", "big.one"), ("new", "big.two")]);
    assert_eq!(schedule.queue[0].carries, ["big.idea"]);
    let missed = {
        let mut conn = store::in_memory().unwrap();
        miss(&mut conn, &mut 0, "big.idea", noon());
        on(&conn, &view, noon() + DAY)
    };
    assert_eq!(line(&missed), [("again", "big.idea"), ("new", "big.two")]);
    assert_eq!(missed.queue[0].form.as_deref(), Some("big.one"));
}

#[test]
fn a_topic_waits_for_the_one_its_ideas_rest_on() {
    const IDEAS: [Row; 2] = [
        ("big.idea", "idea", None, 1, "Built on the small one"),
        ("low.idea", "idea", None, 2, "What it rests on"),
    ];
    let conn = store::in_memory().unwrap();
    let free = weighed(course(&IDEAS, &[], &[]), &["big.idea", "low.idea"]);
    assert_eq!(line(&on(&conn, &free, noon()))[0].1, "big.idea");
    let resting = weighed(
        course(&IDEAS, &[("big.idea", "low.idea")], &[]),
        &["big.idea", "low.idea"],
    );
    assert_eq!(line(&on(&conn, &resting, noon()))[0].1, "low.idea");
}

#[test]
fn a_topic_waits_for_what_lies_under_one_already_opened() {
    const IDEAS: [Row; 3] = [
        ("big.idea", "idea", None, 1, "Built on the middle one"),
        ("mid.idea", "idea", None, 2, "Built on the small one"),
        ("low.idea", "idea", None, 3, "What both rest on"),
    ];
    let mut conn = store::in_memory().unwrap();
    pass_on(&mut conn, &mut 0, "mid.idea", noon(), "as_source");
    let view = weighed(
        course(
            &IDEAS,
            &[("big.idea", "mid.idea"), ("mid.idea", "low.idea")],
            &[],
        ),
        &["big.idea", "mid.idea", "low.idea"],
    );
    let schedule = on(&conn, &view, noon() + MINUTE);
    assert_eq!(
        line(&schedule),
        [("new", "low.idea"), ("new", "big.idea")],
        "the middle topic is open, and the one under it is not"
    );
}

#[test]
fn a_task_that_tries_several_forms_brings_the_missed_idea_back_itself() {
    const ROWS: [Row; 4] = [
        ("big.idea", "idea", None, 1, "An idea"),
        ("big.one", "form", Some("big.idea"), 1, "Asked one way"),
        ("big.two", "form", Some("big.idea"), 1, "Asked another way"),
        ("task.mix", "task", None, 1, "A drill"),
    ];
    let mut conn = store::in_memory().unwrap();
    miss(&mut conn, &mut 0, "big.idea", noon());
    let drill = |uses: &[(&str, &str)]| {
        let view = weighed(
            course(&ROWS, uses, &[(1, &["task.mix"], &[])]),
            &["big.idea", "big.one", "big.two"],
        );
        (on(&conn, &view, noon() + DAY), view)
    };
    let (both, _) = drill(&[("task.mix", "big.one"), ("task.mix", "big.two")]);
    assert_eq!(line(&both), [("new", "task.mix")]);
    assert_eq!(both.queue[0].carries, ["big.idea"]);
    let (one, view) = drill(&[("task.mix", "big.one")]);
    assert_eq!(line(&one)[0], ("again", "big.idea"));
    assert!(one.queue[0].asks("task.mix"));
    let next = |open: &[String]| {
        let now = noon() + DAY;
        schedule::next_fact(&conn, Some(&view), Some("m"), now, now, false, open).unwrap()
    };
    assert_eq!(
        next(&[]),
        " Next in line: again big.idea as big.one in task.mix, then new big.two."
    );
    assert_eq!(
        next(&["task.mix".to_owned()]),
        " Next in line: new big.two."
    );
}

#[test]
fn a_wish_for_no_review_checks_takes_what_was_right_out_of_the_line_and_nothing_else() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    pass_on(&mut conn, &mut n, "low.1", noon(), "as_source");
    miss(&mut conn, &mut n, "low.2", noon() + 10 * MINUTE);
    let view = week(&[], &[]);
    let now = noon() + 9 * DAY;
    let before = on(&conn, &view, now);
    assert!(line(&before).contains(&("due", "low.1")));
    let wish = standing::add(&conn, None, "no more review checks", false, true, noon()).unwrap();
    let after = on(&conn, &view, now);
    let kept: Vec<(&str, &str)> = line(&before)
        .into_iter()
        .filter(|(why, _)| *why != "due")
        .collect();
    assert_eq!(line(&after), kept);
    assert!(kept.contains(&("again", "low.2")), "{kept:?}");
    assert!(
        after.checks_queue.iter().any(|entry| entry.asks("low.1")),
        "a learner who asks for just the checks still gets them"
    );
    let value = schedule::to_json(&conn, Some(&view), Some("m"), now);
    let row = value["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["item"] == "low.1")
        .unwrap();
    assert_eq!(row["due_now"], false, "{row}");
    assert_eq!(row["due"], serde_json::Value::Null, "{row}");
    let said = schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false).join("\n");
    assert!(
        said.contains("so 1 item right last time and due now is left out of the line"),
        "{said}"
    );
    let _ = standing::end(&conn, &wish.id, now).unwrap();
    assert_eq!(line(&on(&conn, &view, now)), line(&before));
}

#[test]
fn a_question_costs_the_minutes_its_plan_gives_it() {
    let conn = store::in_memory().unwrap();
    let mut view = week(&[], &[]);
    let usual = on(&conn, &view, noon()).queue[0].minutes;
    let first = on(&conn, &view, noon()).queue[0].item.clone();
    view.takes.insert(first.clone(), usual * 50.0);
    let schedule = on(&conn, &view, noon());
    let long = schedule.queue.iter().find(|e| e.item == first).unwrap();
    assert!((long.minutes - usual * 50.0).abs() < f64::EPSILON);
    assert_ne!(schedule.queue[0].item, first);
}

#[test]
fn a_whole_paper_is_one_entry_that_waits_until_every_topic_has_been_opened() {
    let conn = store::in_memory().unwrap();
    let plan: [(i64, &[&str], &[&str]); 1] = [(1, &["big.3", "low.2"], &[])];
    let mut view = week(&[], &plan);
    let loose = on(&conn, &view, noon());
    assert!(loose.queue.iter().all(|entry| entry.paper.is_empty()));
    let block = &mut view.ahead.get_mut("m").unwrap()[0];
    block.paper = true;
    block.minutes = Some(120);
    let schedule = on(&conn, &view, noon());
    let order: Vec<&str> = schedule.queue.iter().map(|e| e.item.as_str()).collect();
    assert_eq!(order[..4], ["big.1", "mid.1", "low.1", "big.3"]);
    assert_eq!(schedule.queue[3].paper, ["big.3", "low.2"]);
    assert!((schedule.queue[3].minutes - 120.0).abs() < f64::EPSILON);
    assert_eq!(order.iter().filter(|item| **item == "low.2").count(), 0);
}

#[test]
fn a_whole_paper_still_waits_when_a_pair_easily_confused_is_brought_together() {
    let mut conn = store::in_memory().unwrap();
    miss(&mut conn, &mut 0, "low.1", noon());
    let plan: [(i64, &[&str], &[&str]); 1] = [(1, &["low.2"], &[])];
    let mut view = week(&[], &plan);
    view.ahead.get_mut("m").unwrap()[0].paper = true;
    view.missed_before.insert(
        "big.1".into(),
        crate::course_map::MissedBefore {
            at_ms: noon() - 40 * DAY,
            mark: "wrong".into(),
            help: "none".into(),
            sure: None,
            question: "Asked before".into(),
        },
    );
    view.confusable.insert("big.1".into(), vec!["low.1".into()]);
    let schedule = on(&conn, &view, noon() + DAY);
    let line = line(&schedule);
    assert_eq!(
        line[..4],
        [
            ("again", "big.1"),
            ("again", "low.1"),
            ("new", "mid.1"),
            ("new", "low.2")
        ],
        "{line:?}"
    );
    assert_eq!(schedule.queue[3].paper, ["low.2"]);
}

#[test]
fn a_question_that_asks_a_missed_idea_brings_it_back_and_is_not_asked_beside_it() {
    const ROWS: [Row; 2] = [
        ("big.idea", "idea", None, 1, "The idea"),
        ("big.q", "question", None, 2, "A question that asks it"),
    ];
    let mut conn = store::in_memory().unwrap();
    miss(&mut conn, &mut 0, "big.idea", noon());
    let view = weighed(
        course(&ROWS, &[("big.q", "big.idea")], &[]),
        &["big.idea", "big.q"],
    );
    let schedule = on(&conn, &view, noon() + DAY);
    assert_eq!(line(&schedule), [("new", "big.q")]);
    assert_eq!(schedule.queue[0].carries, ["big.idea"]);
    let said = schedule::sitting_lines(
        &conn,
        Some(&view),
        Some("m"),
        noon() + DAY,
        noon() + DAY,
        false,
    )
    .join("\n");
    assert!(
        said.contains("and inside it, again, big.idea (The idea)"),
        "{said}"
    );
}

#[test]
fn the_tutor_is_told_that_a_miss_comes_back_with_no_review_checks_and_a_right_one_does_not() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    miss(&mut conn, &mut n, "big.1", noon());
    let view = week(&[], &[]);
    let now = noon() + DAY;
    let said = schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false).join("\n");
    assert!(said.contains("Set these next, in this order"), "{said}");
    assert!(
        said.contains("comes back even when the learner wants no review checks"),
        "{said}"
    );
    assert!(
        !said.contains("leave it out if they want no review checks"),
        "{said}"
    );
    pass_on(&mut conn, &mut n, "big.1", now, "as_source");
    for (at, item) in ["big.2", "big.3", "mid.1", "mid.2", "low.1", "low.2"]
        .into_iter()
        .enumerate()
    {
        let at = now + (at as i64 + 1) * 5 * MINUTE;
        pass_on(&mut conn, &mut n, item, at, "as_source");
    }
    let now = noon() + 9 * DAY;
    let schedule = on(&conn, &view, now);
    assert!(schedule.queue.iter().all(|entry| entry.why == Why::Held));
    let said = schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false).join("\n");
    assert!(
        said.contains("leave it out if they want no review checks"),
        "{said}"
    );
}

#[test]
fn after_each_turn_the_next_in_line_skips_what_the_open_task_already_asks() {
    let conn = store::in_memory().unwrap();
    let view = week(&[], &[]);
    let next = |open: &[String]| {
        schedule::next_fact(&conn, Some(&view), Some("m"), noon(), noon(), false, open).unwrap()
    };
    assert_eq!(next(&[]), " Next in line: new big.1, then new mid.1.");
    assert_eq!(
        next(&["big.1".to_owned()]),
        " Next in line: new mid.1, then new low.1."
    );
}

#[test]
fn a_checks_cost_counts_the_follow_ups_it_leads_to() {
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    for i in 0..3 {
        miss(
            &mut conn,
            &mut n,
            &format!("i{i}"),
            noon() + i * 10 * MINUTE,
        );
    }
    let now = noon() + DAY;
    let ask = |conn: &mut Connection, n: &mut u32, item: &str, at: i64| {
        *n += 1;
        say(
            conn,
            *n,
            json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("a{n}"), "items": [item], "posed": "new_setting"}}}),
            at,
        );
    };
    for i in 0..3 {
        let item = format!("i{i}");
        let at = now + i * 30 * MINUTE;
        ask(&mut conn, &mut n, &item, at);
        n += 1;
        say(&mut conn, n, wrong(&item), at + 4 * MINUTE);
        ask(&mut conn, &mut n, &item, at + 6 * MINUTE);
        n += 1;
        say(&mut conn, n, right(&item), at + 16 * MINUTE);
        n += 1;
        say(
            &mut conn,
            n,
            json!({"message": "talk", "reply": {"explained": []}, "end_sitting": true}),
            at + 17 * MINUTE,
        );
    }
    let later = now + 3 * 30 * MINUTE;
    assert_eq!(schedule::pace(&conn, later), Some(7.0));
    let sitting = schedule::compute(&conn, None, later, later).sitting(None, true);
    assert!(
        (sitting.per_check - 17.0).abs() < 0.2,
        "{}",
        sitting.per_check
    );
}
