use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use super::schedule::{self, Schedule};
use super::store;
use super::tests::{DAY, MINUTE, miss, noon, say, target};
use super::untried;
use crate::course_map::{BlockAhead, Place, RecordTarget, RecordView};

pub(super) type Row = (
    &'static str,
    &'static str,
    Option<&'static str>,
    u32,
    &'static str,
);

const WEEK: [Row; 9] = [
    ("w.1", "section", None, 1, "Intervals"),
    (
        "w.2",
        "section",
        Some("w.1"),
        2,
        "A t interval for one mean",
    ),
    ("w.3", "exercise", Some("w.1"), 3, "Exercise 6.12"),
    ("w.4", "section", Some("w.1"), 4, "Exercise 6.12 (cont.)"),
    ("w.5", "section", Some("w.1"), 5, "Exercise 6.14"),
    ("w.mean", "idea", None, 2, "Interval for a mean"),
    ("w.width", "idea", None, 6, "What sets the width"),
    (
        "w.e14",
        "exercise",
        None,
        5,
        "Exercise 6.14: a width from two limits",
    ),
    (
        "w.q3",
        "question",
        None,
        8,
        "2019 Q3: read an interval aloud",
    ),
];

pub(super) fn course(
    rows: &[Row],
    uses: &[(&str, &str)],
    blocks: &[(i64, &[&str], &[&str])],
) -> RecordView {
    let mut view = RecordView {
        targets: vec![target(20, Some(60))],
        ..RecordView::default()
    };
    for (id, kind, parent, start, title) in rows {
        view.items.insert((*id).into(), (*title).into());
        view.item_kinds.insert((*id).into(), (*kind).into());
        view.places.insert(
            (*id).into(),
            Place {
                title: (*title).into(),
                parent: parent.map(Into::into),
                file: (*kind != "task").then(|| "Study/week.pdf".into()),
                start: Some(*start),
                end: Some(if *id == "w.1" { 9 } else { *start }),
                ..Place::default()
            },
        );
    }
    for (item, used) in uses {
        view.uses
            .entry((*item).into())
            .or_default()
            .push((*used).into());
        view.used_by
            .entry((*used).into())
            .or_default()
            .push((*item).into());
    }
    view.course.insert(
        "m".into(),
        rows.iter()
            .filter(|row| row.1 != "task")
            .map(|row| row.0.to_owned())
            .collect(),
    );
    view.ahead.insert(
        "m".into(),
        blocks
            .iter()
            .map(|(n, tasks, sections)| BlockAhead {
                n: *n,
                title: format!("Block {n}"),
                tasks: tasks.iter().map(|task| (*task).to_owned()).collect(),
                sections: sections.iter().map(|item| (*item).to_owned()).collect(),
                minutes: None,
                paper: false,
            })
            .collect(),
    );
    view
}

fn names(conn: Option<&Connection>, view: &RecordView, now: i64) -> Vec<String> {
    schedule::untried_now(conn, view, &view.targets[0], now)
        .into_iter()
        .map(|untried| untried.item)
        .collect()
}

fn on(conn: &Connection, view: &RecordView, now: i64) -> Schedule {
    schedule::compute_in(conn, Some(view), Some(&view.targets[0]), now, now)
}

fn answer(reference: &str, item: &str, mark: &str) -> Value {
    json!({"message": "answer", "answers": [
        {"ref": reference, "items": [{"item": item, "mark": mark}], "help": "none", "posed": "as_source", "source": "closed"}]})
}

fn rows(view: &RecordView, conn: Option<&Connection>, now: i64) -> Value {
    let target: &RecordTarget = &view.targets[0];
    let found = schedule::untried_now(conn, view, target, now);
    untried::to_json(view, target, &found)
}

#[test]
fn before_any_answer_each_problem_is_untried_and_an_idea_stands_for_itself_only_with_no_problem() {
    let view = course(&WEEK, &[("w.e14", "w.mean"), ("w.q3", "w.mean")], &[]);
    assert_eq!(
        names(None, &view, noon()),
        ["w.3", "w.e14", "w.width", "w.q3"],
        "a heading is a place in a file and is never listed"
    );
    let value = rows(&view, None, noon());
    assert_eq!(value["count"], 4, "{value}");
    assert_eq!(value["planned"], false, "{value}");
    let first = &value["items"][0];
    assert_eq!(first["title"], "Exercise 6.12", "{first}");
    assert_eq!(first["section"]["title"], "Intervals", "{first}");
    assert_eq!(first["file"], "Study/week.pdf", "{first}");
    assert_eq!(first["page"], 3, "{first}");
    assert_eq!(first["coming_up"], Value::Null, "{first}");
    assert_eq!(
        value["items"][1]["section"]["title"], "Intervals",
        "an exercise with no parent sits in the section whose pages hold it: {value}"
    );
}

#[test]
fn the_forms_of_an_idea_stand_for_it_and_for_the_problems_that_ask_only_ideas_with_forms() {
    let mut forms = WEEK.to_vec();
    forms.extend([
        ("w.mean.a", "form", Some("w.mean"), 2, "from raw data"),
        (
            "w.mean.b",
            "form",
            Some("w.mean"),
            2,
            "from a summary table",
        ),
        (
            "w.join",
            "bridge",
            None,
            7,
            "An interval and its width together",
        ),
    ]);
    let uses = [
        ("w.e14", "w.mean"),
        ("w.q3", "w.mean"),
        ("w.q3", "w.width"),
        ("w.join", "w.mean"),
        ("w.join", "w.width"),
    ];
    let view = course(&forms, &uses, &[]);
    assert_eq!(
        names(None, &view, noon()),
        ["w.mean.a", "w.mean.b", "w.3", "w.join", "w.q3"],
        "the exercise on one idea with forms is stood for; the question that also asks an idea with none is not"
    );
    let value = rows(&view, None, noon());
    assert_eq!(value["items"][0]["idea"], "Interval for a mean", "{value}");
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        answer("w.mean.a", "w.mean.a", "wrong"),
        noon(),
    );
    assert_eq!(
        names(Some(&conn), &view, noon() + MINUTE),
        ["w.mean.b", "w.3", "w.join", "w.q3"],
        "a wrong answer is still an answer, and it tries only the form it was asked in"
    );
    say(
        &mut conn,
        2,
        answer("w.mean", "w.mean", "right"),
        noon() + 2 * MINUTE,
    );
    assert_eq!(
        names(Some(&conn), &view, noon() + 3 * MINUTE),
        ["w.mean.b", "w.3", "w.join", "w.q3"],
        "a mark on the idea alone does not say which form was asked"
    );
}

#[test]
fn an_answer_under_the_problems_own_name_or_by_something_that_uses_it_tries_it_and_a_blank_does_not()
 {
    let uses = [
        ("w.e14", "w.mean"),
        ("w.q3", "w.mean"),
        ("task.mix", "w.e14"),
    ];
    let mut with_task = WEEK.to_vec();
    with_task.push(("task.mix", "task", None, 1, "A mixed task"));
    let view = course(&with_task, &uses, &[]);
    let after = |asked: Value| {
        let mut conn = store::in_memory().unwrap();
        say(&mut conn, 1, asked, noon());
        names(Some(&conn), &view, noon() + MINUTE)
    };
    let all = ["w.3", "w.e14", "w.width", "w.q3"];
    assert_eq!(after(answer("w.q3", "w.mean", "blank")), all);
    assert_eq!(
        after(answer("w.q3.b", "w.mean", "partly")),
        ["w.3", "w.e14", "w.width"]
    );
    assert_eq!(
        after(answer("ex6.12a-redo", "w.mean", "right")),
        ["w.e14", "w.width", "w.q3"],
        "the tutor's short name for a numbered exercise is matched by its number"
    );
    assert_eq!(
        after(answer("task.mix", "task.mix", "right")),
        ["w.3", "w.width", "w.q3"]
    );
    assert_eq!(after(answer("w.q31", "w.mean", "right")), all);
    let mut guessed = answer("w.q3", "w.mean", "wrong");
    guessed["answers"][0]["guess"] = json!(true);
    assert_eq!(after(guessed), all);
}

#[test]
fn an_idea_another_rests_on_stays_untried_until_it_is_asked_itself() {
    let rows = [
        ("w.mean", "idea", None, 2, "Interval for a mean"),
        ("w.test", "idea", None, 3, "A test from an interval"),
        ("w.prod", "foundation", None, 4, "Products over a sample"),
        (
            "w.q3",
            "question",
            None,
            8,
            "2019 Q3: decide from an interval",
        ),
    ];
    let uses = [("w.test", "w.mean"), ("w.test", "w.prod")];
    let view = course(&rows, &uses, &[]);
    assert_eq!(
        names(None, &view, noon()),
        ["w.mean", "w.test", "w.prod", "w.q3"],
        "earlier content in scope that no problem asks is listed as an idea is"
    );
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, answer("w.test", "w.test", "wrong"), noon());
    assert_eq!(
        names(Some(&conn), &view, noon() + MINUTE),
        ["w.mean", "w.prod", "w.q3"],
        "a miss on the later idea says nothing was asked of the ones it rests on"
    );
    let asked_by_a_problem = course(&rows, &[uses[0], uses[1], ("w.q3", "w.mean")], &[]);
    say(
        &mut conn,
        2,
        answer("w.q3", "w.q3", "wrong"),
        noon() + 2 * MINUTE,
    );
    assert_eq!(
        names(Some(&conn), &asked_by_a_problem, noon() + 3 * MINUTE),
        ["w.prod"]
    );
}

#[test]
fn the_plans_next_block_comes_first_then_the_later_ones_then_the_rest_in_course_order() {
    let mut with_task = WEEK.to_vec();
    with_task.push(("task.paper", "task", None, 1, "Sit the 2021 paper"));
    let uses = [("w.e14", "w.mean"), ("w.q3", "w.width")];
    let view = course(
        &with_task,
        &uses,
        &[(4, &["w.q3"], &[]), (5, &["task.paper"], &["w.mean"])],
    );
    let conn = store::in_memory().unwrap();
    let found = on(&conn, &view, noon());
    let order: Vec<(&str, Option<i64>)> = found
        .untried
        .iter()
        .map(|untried| {
            (
                untried.item.as_str(),
                untried.block.as_ref().map(|(n, _)| *n),
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            ("w.q3", Some(4)),
            ("task.paper", Some(5)),
            ("w.e14", None),
            ("w.3", None),
        ],
        "an exercise on an idea the plan teaches comes with that block, though no block sets it"
    );
    let value = rows(&view, None, noon());
    let shown: Vec<&str> = value["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["item"].as_str())
        .collect();
    assert_eq!(
        shown,
        ["w.3", "w.e14", "w.q3", "task.paper"],
        "the page keeps the course's order"
    );
    assert_eq!(
        value["items"][2]["coming_up"],
        json!({"n": 4, "title": "Block 4"})
    );
}

#[test]
fn one_planned_task_that_asks_several_untried_problems_is_named_once() {
    let mut with_task = WEEK.to_vec();
    with_task.push(("task.mix", "task", None, 1, "Both exercises in one"));
    let uses = [
        ("w.e14", "w.mean"),
        ("w.q3", "w.width"),
        ("task.mix", "w.3"),
        ("task.mix", "w.e14"),
    ];
    let view = course(&with_task, &uses, &[(1, &["task.mix"], &[])]);
    let conn = store::in_memory().unwrap();
    let found = on(&conn, &view, noon());
    assert_eq!(found.untried.len(), 3);
    let sitting = found.sitting(Some(&view.targets[0]), false);
    assert_eq!(sitting.next, ["task.mix", "w.q3"]);
}

fn right_twice(conn: &mut Connection, n: &mut u32, item: &str) {
    for at in [noon(), noon() + DAY] {
        *n += 1;
        say(conn, *n, answer(item, item, "right"), at + 5 * MINUTE);
    }
}

#[test]
fn a_repeat_waits_while_something_is_untried_and_what_broke_does_not() {
    let view = course(&WEEK, &[("w.e14", "w.mean"), ("w.q3", "w.width")], &[]);
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    right_twice(&mut conn, &mut n, "w.mean");
    miss(&mut conn, &mut n, "w.2", noon() + DAY);
    let now = noon() + 30 * DAY;
    let found = schedule::compute_in(&conn, Some(&view), Some(&view.targets[0]), now, now);
    assert!(found.items["w.mean"].repeat, "{:?}", found.items["w.mean"]);
    assert!(!found.items["w.2"].repeat);
    let goal = &view.targets[0];
    let sitting = found.sitting(Some(goal), false);
    assert_eq!(sitting.checks, ["w.2"]);
    assert_eq!(sitting.repeats, ["w.mean"]);
    assert_eq!(sitting.next.len(), 3, "{:?}", sitting.next);
    let asked_for = found.sitting(Some(goal), true);
    assert_eq!(
        asked_for.checks,
        ["w.2", "w.mean"],
        "a learner who asks for just the checks gets all of them"
    );
    let lines = schedule::sitting_lines(&conn, Some(&view), Some("m"), now, now, false).join("\n");
    let at = |words: &str| {
        lines
            .find(words)
            .unwrap_or_else(|| panic!("{words}: {lines}"))
    };
    assert!(at("again: w.2") < at("Never tried: 3 problems in scope."));
    assert!(at("new: w.3 (Exercise 6.12)") < at("Never tried"));
    assert!(at("only inside a larger task while anything is untried") > at("Never tried"));
    assert!(!lines.contains("minute"), "{lines}");
    let value = schedule::to_json(&conn, Some(&view), Some("m"), now);
    assert_eq!(value["untried"]["count"], 3, "{value}");
    assert_eq!(value["sitting"]["repeats"], json!(["w.mean"]), "{value}");
    assert_eq!(
        value["sitting"]["next_untried"].as_array().map(Vec::len),
        Some(3)
    );
    let text = schedule::text(&value);
    assert!(
        text.contains("Next in line: ")
            && text.contains("again A t interval for one mean")
            && text.contains("new Exercise 6.12"),
        "{text}"
    );
}

#[test]
fn with_nothing_left_untried_a_repeat_is_asked_again_and_a_gap_ends_a_run_of_right_answers() {
    let view = course(
        &[("w.mean", "idea", None, 2, "Interval for a mean")],
        &[],
        &[],
    );
    let mut conn = store::in_memory().unwrap();
    let mut n = 0;
    right_twice(&mut conn, &mut n, "w.mean");
    let now = noon() + 30 * DAY;
    let found = on(&conn, &view, now);
    assert!(found.untried.is_empty());
    let sitting = found.sitting(Some(&view.targets[0]), false);
    assert_eq!(sitting.checks, ["w.mean"]);
    assert!(sitting.repeats.is_empty());
    miss(&mut conn, &mut n, "w.mean", now);
    assert!(!on(&conn, &view, now + DAY).items["w.mean"].repeat);
}

#[test]
fn before_any_answer_the_tutor_is_told_what_to_set_next() {
    let view = course(&WEEK, &[("w.e14", "w.mean"), ("w.q3", "w.width")], &[]);
    let conn = store::in_memory().unwrap();
    let lines = schedule::sitting_lines(&conn, Some(&view), Some("m"), noon(), noon(), false);
    assert_eq!(
        lines,
        [
            "Set these next, in this order, which gives every topic a first pass before any gets a second and then goes by the marks at stake on the test: (1) new: w.e14 (Exercise 6.14: a width from two limits), the first of its topic; (2) new: w.q3 (2019 Q3: read an interval aloud), the first of its topic; (3) new: w.3 (Exercise 6.12), the first of its topic.",
            "Never tried: 3 problems in scope. The notice with each later message names what is next in line."
        ]
    );
}

#[test]
fn the_end_of_a_sitting_counts_what_was_tried_for_the_first_time_and_names_what_is_next() {
    let view = course(&WEEK, &[("w.e14", "w.mean"), ("w.q3", "w.width")], &[]);
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, answer("w.3", "w.mean", "right"), noon());
    let first = schedule::closing(&conn, Some(&view), Some("m"), noon() + MINUTE).unwrap();
    assert_eq!(first.first_tried.problems, ["Exercise 6.12"]);
    let lines = first.lines();
    assert!(
        lines.contains(&"First tried today: 1 problem. 2 not tried yet.".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"Next: 2019 Q3: read an interval aloud.".to_owned()),
        "{lines:?}"
    );
    let tomorrow = noon() + DAY;
    say(&mut conn, 2, answer("w.3", "w.mean", "right"), tomorrow);
    let again = schedule::closing(&conn, Some(&view), Some("m"), tomorrow + MINUTE).unwrap();
    assert!(
        again
            .lines()
            .contains(&"Nothing tried for the first time today. 2 not tried yet.".to_owned()),
        "{:?}",
        again.lines()
    );
}

#[test]
fn a_cut_item_and_one_answered_before_this_record_are_not_listed() {
    let mut view = course(&WEEK, &[("w.e14", "w.mean"), ("w.q3", "w.width")], &[]);
    view.targets[0].cut.insert("w.q3".into());
    view.tried_before.insert("w.e14".into());
    assert_eq!(
        names(None, &view, noon()),
        ["w.3", "w.width"],
        "with its only question cut, the idea stands for itself"
    );
    let kinds: BTreeMap<&str, usize> = BTreeMap::from([("idea", 1), ("exercise", 1)]);
    let mut counted: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows(&view, None, noon())["items"].as_array().unwrap() {
        *counted
            .entry(row["kind"].as_str().unwrap().to_owned())
            .or_default() += 1;
    }
    for (kind, count) in kinds {
        assert_eq!(counted[kind], count);
    }
}

fn forms_of_the_mean() -> Vec<Row> {
    vec![
        ("w.mean", "idea", None, 2, "Interval for a mean"),
        ("w.mean.a", "form", Some("w.mean"), 2, "from raw data"),
        (
            "w.mean.b",
            "form",
            Some("w.mean"),
            2,
            "from a summary table",
        ),
        ("w.mean.c", "form", Some("w.mean"), 2, "from a printout"),
        ("task.c", "task", None, 1, "Read a printout"),
    ]
}

fn asked(conn: &Connection, view: &RecordView, now: i64) -> String {
    schedule::sitting_lines(conn, Some(view), Some("m"), now, now, false)
        .into_iter()
        .find(|line| line.starts_with("Set these next"))
        .unwrap_or_default()
}

fn on_both(form: &str, mark: &str) -> Value {
    json!({"message": "answer", "answers": [
        {"ref": form, "items": [{"item": "w.mean", "mark": mark}, {"item": form, "mark": mark}],
         "help": "none", "posed": "new_setting", "source": "closed"}]})
}

#[test]
fn an_idea_that_is_due_is_asked_in_the_first_of_its_forms_never_tried() {
    let rows = forms_of_the_mean();
    let in_order = course(&rows, &[], &[]);
    let planned = course(&rows, &[("task.c", "w.mean.c")], &[(1, &["task.c"], &[])]);
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, on_both("w.mean.a", "right"), noon());
    let now = noon() + 10 * DAY;
    let line = asked(&conn, &in_order, now);
    assert!(
        line.contains("new: w.mean.b (from a summary table; a form of Interval for a mean)")
            && line
                .contains("and inside it, also due, w.mean (Interval for a mean) (passes on 1 of"),
        "{line}"
    );
    assert!(
        line.contains(
            "Record an answer in a named form on both the idea and the form, posed new_setting."
        ),
        "{line}"
    );
    assert!(
        !line.contains("w.mean.a"),
        "the form he has done is not asked beside its idea: {line}"
    );
    assert!(
        asked(&conn, &planned, now).contains("new: task.c (Read a printout), trying w.mean.c"),
        "the plan's order comes before the map's"
    );
    let sitting = on(&conn, &in_order, now).sitting(Some(&in_order.targets[0]), false);
    assert!(sitting.checks.is_empty(), "{:?}", sitting.checks);
    assert_eq!(sitting.next, ["w.mean.b", "w.mean.c"]);
    for (n, form) in ["w.mean.b", "w.mean.c"].into_iter().enumerate() {
        say(
            &mut conn,
            2 + n as u32,
            on_both(form, "right"),
            now + n as i64 * MINUTE,
        );
    }
    let line = asked(&conn, &in_order, now + 300 * DAY);
    assert!(
        line.contains("due: w.mean (Interval for a mean), ")
            && line.contains("in a structure the learner has not met (posed new_setting) unless the entry says how"),
        "{line}"
    );
    assert!(
        !line.contains("never tried") && !line.contains("w.mean."),
        "with every form tried, no form is named: {line}"
    );
}

#[test]
fn an_idea_missed_last_time_is_checked_as_it_was_taught_and_then_in_the_next_form() {
    let view = course(&forms_of_the_mean(), &[], &[]);
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, on_both("w.mean.a", "wrong"), noon());
    let line = asked(&conn, &view, noon() + DAY);
    assert!(
        line.contains("w.mean (Interval for a mean), as it was first taught, then in the form never tried, w.mean.b (from a summary table), no pass yet"),
        "{line}"
    );
    assert!(!line.contains("w.mean.a"), "{line}");
    let mut passed = on_both("w.mean.a", "right");
    passed["answers"][0]["items"][1]["mark"] = json!("wrong");
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, passed, noon());
    assert!(
        asked(&conn, &view, noon() + 3 * DAY)
            .contains("w.mean.a (from raw data), as it was first taught"),
        "a form missed while its idea was right is still asked"
    );
}

#[test]
fn a_check_carries_what_broke_last_time() {
    let mut conn = store::in_memory().unwrap();
    let last = |conn: &Connection| {
        schedule::sitting_lines(conn, None, None, noon() + 2 * DAY, noon() + 2 * DAY, false)
            .into_iter()
            .find(|line| line.starts_with("Set these next"))
            .unwrap()
    };
    let mut missed = answer("x", "x", "wrong");
    missed["answers"][0]["items"][0]["note"] =
        json!("took the new state\n for the returned value.");
    let kept = say(&mut conn, 1, missed, noon());
    let day = crate::sittings::local_day(noon())
        .format("%b %-d")
        .to_string();
    assert!(
        last(&conn).contains(&format!(
            "last answer wrong {day}: took the new state for the returned value."
        )),
        "{}",
        last(&conn)
    );
    say(
        &mut conn,
        2,
        json!({"message": "talk", "correct": [{"answer": kept.answers[0].id, "item": "x", "mark": "partly", "note": format!("read the state {}", "before the update ".repeat(12))}]}),
        noon() + MINUTE,
    );
    let line = last(&conn);
    assert!(
        line.contains(&format!(
            "last answer partly {day}: read the state before the update"
        )),
        "{line}"
    );
    let told = line.split("read the state").nth(1).unwrap();
    assert!(
        told.split('…').next().unwrap().chars().count() <= 120,
        "{line}"
    );
    say(
        &mut conn,
        3,
        json!({"message": "talk", "correct": [{"answer": kept.answers[0].id, "item": "x", "mark": "partly", "note": "The first integral was set up and then worked out correctly to its end; the upper limit was written as y and not as the end of the support, so the rest could not follow."}]}),
        noon() + 2 * MINUTE,
    );
    let line = last(&conn);
    assert!(
        line.contains(": The first integral was set up and then worked out correctly to its end…"),
        "a long note ends at a phrase where it can: {line}"
    );
    say(&mut conn, 4, answer("x", "x", "right"), noon() + DAY);
    let after = schedule::to_json(&conn, None, None, noon() + 20 * DAY);
    assert!(after["items"][0]["last"]["note"].is_null(), "{after}");
}

#[test]
fn the_end_of_a_sitting_names_a_form_with_its_idea() {
    let view = course(&forms_of_the_mean(), &[], &[]);
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, on_both("w.mean.a", "right"), noon());
    let closing = schedule::closing(&conn, Some(&view), Some("m"), noon() + MINUTE).unwrap();
    assert_eq!(
        closing.first_tried.problems,
        ["Interval for a mean: from raw data"]
    );
    let lines = closing.lines();
    assert!(
        lines.contains(&"First tried today: 1 problem. 2 not tried yet.".to_owned())
            && lines.contains(&"Next: Interval for a mean: from a summary table.".to_owned()),
        "{lines:?}"
    );
}
