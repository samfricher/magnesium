use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{Value, json};

use super::lots;
use super::store;
use super::tests::{DAY, MINUTE, noon, say};
use super::untried_tests::{Row, course};
use crate::course_map::RecordView;

const VECTOR: f64 = 0.518_363_708_503_283_6;
const LEAVES: [Row; 5] = [
    ("a.one", "idea", None, 1, "First idea"),
    ("a.two", "idea", None, 2, "Second idea"),
    ("b.one", "idea", None, 3, "Third idea"),
    ("b.two", "idea", None, 4, "Fourth idea"),
    ("b.rare", "idea", None, 5, "Fifth idea"),
];

fn shared() -> RecordView {
    let mut view = course(&LEAVES, &[], &[]);
    let target = &mut view.targets[0];
    for (item, topic, share) in [
        ("a.one", "a", 0.8),
        ("a.two", "a", 0.8),
        ("b.one", "b", 0.2),
        ("b.two", "b", 0.2),
        ("b.rare", "b", 0.2),
    ] {
        target.topics.insert(item.into(), topic.into());
        target.shares.insert(item.into(), share);
    }
    view
}

fn right(item: &str) -> Value {
    json!({"message": "answer", "answers": [
        {"ref": item, "items": [{"item": item, "mark": "right"}], "help": "none", "posed": "as_source", "source": "closed"}]})
}

fn pose(item: &str) -> Value {
    json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "lot", "items": [item], "posed": "new_setting"}}})
}

fn explain(item: &str) -> Value {
    json!({"message": "explain", "reply": {"explained": [{"item": item, "form": "a case"}]}})
}

fn drawn(conn: &Connection) -> Vec<(String, String, f64, Value)> {
    conn.prepare("SELECT day, item, chance, frame FROM lots ORDER BY lot_no")
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                serde_json::from_str(&r.get::<_, String>(3)?).unwrap(),
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn begin(conn: &Connection, view: &RecordView, at: i64) {
    lots::begin_day(conn, Some(view), Some("m"), at).unwrap();
}

fn fact(conn: &Connection, view: &RecordView, at: i64) -> Option<String> {
    lots::fact(conn, Some(view), Some("m"), at).map(|(drawn, how)| drawn + &how)
}

#[test]
fn two_met_items_are_drawn_once_a_study_day_and_the_rest_stay_in_the_frame_undrawn() {
    let mut conn = store::in_memory().unwrap();
    let mut view = shared();
    begin(&conn, &view, noon());
    assert!(drawn(&conn).is_empty(), "nothing has been met yet");
    for (n, item) in ["a.one", "a.two", "b.one"].into_iter().enumerate() {
        say(&mut conn, n as u32 + 1, right(item), noon());
    }
    view.targets[0].cut.insert("a.two".into());
    view.course
        .get_mut("m")
        .unwrap()
        .retain(|item| item != "a.two");
    begin(&conn, &view, noon() + MINUTE);
    assert!(drawn(&conn).is_empty(), "what was worked on today is warm");
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    begin(&conn, &view, tomorrow + MINUTE);
    let lots = drawn(&conn);
    let items: Vec<&str> = lots.iter().map(|lot| lot.1.as_str()).collect();
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(
        items.contains(&"a.one") && items.contains(&"b.one"),
        "a cut item is never asked: {items:?}"
    );
    let leaves = lots[0].3["leaves"].as_array().unwrap();
    let weight = |of: &str| {
        let leaf = leaves.iter().find(|leaf| leaf["item"] == of).unwrap();
        (
            leaf["weight"].as_f64().unwrap(),
            leaf["state"].as_str().unwrap(),
        )
    };
    let total: f64 = leaves
        .iter()
        .map(|leaf| leaf["weight"].as_f64().unwrap())
        .sum();
    assert!((total - 1.0).abs() < 1e-9, "{leaves:?}");
    assert!(
        (weight("a.two").0 - 0.4).abs() < 1e-9,
        "a cut keeps its share"
    );
    assert_eq!(weight("a.two").1, "cut");
    assert_eq!(weight("b.rare").1, "never");
    assert_eq!(weight("a.one").1, "met");
    let first = lots[0].2;
    let of = weight(&lots[0].1).0 / (weight("a.one").0 + weight("b.one").0);
    assert!((first - of).abs() < 1e-9, "{first} {of}");
    assert!((lots[1].2 - 1.0).abs() < 1e-9, "only one was left to draw");
}

#[test]
fn most_draws_go_to_what_several_real_papers_asked() {
    let mut conn = store::in_memory().unwrap();
    let rows: [Row; 9] = [
        ("a", "idea", None, 1, "The idea"),
        ("a.often", "form", Some("a"), 2, "Asked every year"),
        ("a.once", "form", Some("a"), 3, "Asked in one year"),
        ("a.never", "form", Some("a"), 4, "Never asked"),
        ("p.q1", "question", None, 6, "2023 Q1"),
        ("p.q2", "question", None, 7, "2024 Q1"),
        ("p.q3", "question", None, 8, "2024 Q2"),
        ("h.q1", "question", None, 9, "Homework 1"),
        ("h.q2", "question", None, 10, "Homework 2"),
    ];
    let mut view = course(
        &rows,
        &[
            ("p.q1", "a.often"),
            ("p.q2", "a.often"),
            ("p.q3", "a.once"),
            ("h.q1", "a.never"),
            ("h.q2", "a.never"),
        ],
        &[],
    );
    for form in ["a.often", "a.once", "a.never"] {
        view.targets[0].topics.insert(form.into(), "all".into());
    }
    for (question, file) in [("p.q1", "2023"), ("p.q2", "2024"), ("p.q3", "2024")] {
        let place = view.places.entry(question.into()).or_default();
        place.file = Some(file.into());
        place.sha = Some(format!("0123456789abcdef and more of {file}"));
    }
    for question in ["p.q1", "p.q2"] {
        view.marked.insert(question.into());
    }
    say(&mut conn, 1, right("a.often"), noon());
    begin(&conn, &view, noon() + DAY);
    let frame = drawn(&conn).remove(0).3;
    let weight = |of: &str| {
        let leaves = frame["leaves"].as_array().unwrap();
        let leaf = leaves.iter().find(|leaf| leaf["item"] == of).unwrap();
        assert!(!leaf["questions"].to_string().contains("h.q"), "{leaf}");
        leaf["weight"].as_f64().unwrap()
    };
    let plan = 0.25 / 3.0;
    for (item, share) in [
        ("a.often", plan + 0.75 * 2.0 / 2.25),
        ("a.once", plan + 0.75 * 0.25 / 2.25),
        ("a.never", plan),
    ] {
        assert!((weight(item) - share).abs() < 1e-9, "{item}: {frame}");
    }
    assert_eq!(frame["noted"]["p.q2"]["file"], "2024", "{frame}");
    assert_eq!(frame["noted"]["p.q2"]["title"], "2024 Q1", "{frame}");
    assert_eq!(frame["noted"]["p.q2"]["sha"], "0123456789abcdef", "{frame}");
    assert!(frame["noted"].get("h.q").is_none(), "{frame}");
    assert_eq!(frame["names"].as_object().unwrap().len(), 2, "{frame}");
    let leaves = frame["leaves"].as_array().unwrap();
    let often = leaves.iter().find(|leaf| leaf["item"] == "a.often");
    assert_eq!(often.unwrap()["under"], "a.often", "{frame}");
}

#[test]
fn a_day_never_draws_two_forms_of_one_idea_and_draws_the_real_question_to_test_it_by() {
    let mut conn = store::in_memory().unwrap();
    let rows: [Row; 6] = [
        ("a", "idea", None, 1, "The idea"),
        ("a.one", "form", Some("a"), 2, "One form"),
        ("a.two", "form", Some("a"), 3, "Another form"),
        ("p.q1", "question", None, 5, "2023 Q1: which side is short"),
        ("p.q2", "question", None, 6, "2024 Q4: who gains"),
        ("p.q3", "question", None, 7, "2024 Q5: the other form"),
    ];
    let mut view = course(
        &rows,
        &[("p.q1", "a.one"), ("p.q2", "a.one"), ("p.q3", "a.two")],
        &[],
    );
    view.items = rows
        .iter()
        .map(|row| (row.0.to_owned(), row.4.to_owned()))
        .collect();
    for (n, form) in ["a.one", "a.two"].into_iter().enumerate() {
        say(&mut conn, n as u32 + 1, right(form), noon());
    }
    conn.execute(
        "UPDATE meta SET value = 'one seed' WHERE key = 'lot_seed'",
        [],
    )
    .unwrap();
    let mut asked = std::collections::BTreeSet::new();
    for day in 1..12 {
        begin(&conn, &view, noon() + day * DAY);
        let said = fact(&conn, &view, noon() + day * DAY).unwrap();
        let (item, question): (String, String) = conn
            .query_row(
                "SELECT item, question FROM lots ORDER BY lot_no DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(item == "a.two", question == "p.q3", "{item} {question}");
        assert!(said.contains(&question), "{said}");
        asked.insert(question);
    }
    assert_eq!(drawn(&conn).len(), 11, "one a day, never both forms");
    assert_eq!(asked.len(), 3, "{asked:?}");
    let titles: (String, String) = conn
        .query_row(
            "SELECT title, question_title FROM lots WHERE item = 'a.two' LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        titles,
        (
            "The idea: Another form".to_owned(),
            "2024 Q5: the other form".to_owned()
        )
    );
}

#[test]
fn a_drawn_item_cannot_be_added_to_a_question_that_is_already_open() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    say(&mut conn, 2, pose("b.rare"), tomorrow + MINUTE);
    say(&mut conn, 3, pose("b.two"), tomorrow + 2 * MINUTE);
    say(&mut conn, 4, pose("a.one"), tomorrow + 3 * MINUTE);
    let tasks: Vec<String> = conn
        .prepare("SELECT group_concat(item, ' ') FROM (SELECT * FROM task_items ORDER BY item) GROUP BY task_no ORDER BY task_no")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(tasks, ["b.rare b.two", "a.one"]);
}

#[test]
fn a_topic_cut_whole_stays_in_the_frame_at_an_average_share() {
    let mut conn = store::in_memory().unwrap();
    let mut view = shared();
    let target = &mut view.targets[0];
    for item in ["b.one", "b.two", "b.rare"] {
        target.topics.remove(item);
        target.shares.remove(item);
        target.cut.insert(item.into());
    }
    view.course
        .get_mut("m")
        .unwrap()
        .retain(|item| !item.starts_with("b."));
    say(&mut conn, 1, right("a.one"), noon());
    begin(&conn, &view, noon() + DAY);
    let frame = drawn(&conn).remove(0).3;
    let cut: Vec<f64> = frame["leaves"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|leaf| leaf["state"] == "cut")
        .map(|leaf| leaf["weight"].as_f64().unwrap())
        .collect();
    assert_eq!(cut, [0.25, 0.25, 0.25]);
}

#[test]
fn a_real_question_drawn_because_its_ideas_have_no_forms_is_tested_by_itself() {
    let mut conn = store::in_memory().unwrap();
    let rows: [Row; 4] = [
        ("var", "idea", None, 1, "Variance of a linear combination"),
        ("cov", "idea", None, 2, "Covariance"),
        ("p23.q1", "question", None, 6, "2023 Q1"),
        ("p24.q1", "question", None, 7, "2024 Q1"),
    ];
    let links = [
        ("p23.q1", "var"),
        ("p23.q1", "cov"),
        ("p24.q1", "var"),
        ("p24.q1", "cov"),
    ];
    let view = course(&rows, &links, &[]);
    say(&mut conn, 1, right("var"), noon());
    say(&mut conn, 2, right("cov"), noon() + MINUTE);
    begin(&conn, &view, noon() + DAY);
    let lots = drawn(&conn);
    assert!(!lots.is_empty());
    for (_, item, _, frame) in lots {
        let leaf = frame["leaves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|leaf| leaf["item"] == json!(item))
            .unwrap()
            .clone();
        assert_eq!(leaf["questions"], json!([item]), "{leaf}");
    }
}

#[test]
fn a_conversation_left_open_past_its_test_draws_for_the_next_one() {
    let mut conn = store::in_memory().unwrap();
    let mut view = shared();
    let mut next = shared().targets.remove(0);
    next.slug = "final".into();
    next.at = Some(
        chrono::DateTime::from_timestamp_millis(noon() + 60 * DAY)
            .unwrap()
            .date_naive()
            .to_string(),
    );
    view.targets.push(next);
    let course = view.course["m"].clone();
    view.course.insert("final".into(), course);
    say(&mut conn, 1, right("a.one"), noon());
    let after = noon() + 30 * DAY;
    begin(&conn, &view, after);
    let of: String = conn
        .query_row("SELECT DISTINCT target FROM lots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(of, "final");
    assert!(fact(&conn, &view, after).is_some());
}

#[test]
fn over_many_days_each_item_is_drawn_as_often_as_its_share_of_the_test() {
    let mut count: BTreeMap<bool, usize> = BTreeMap::new();
    for day in 0..4000_i64 {
        let hat = lots::Hat {
            seed: "a seed",
            target: "m",
            day: &format!("day {day}"),
            opened_ms: day,
            frame: "{}",
        };
        let unit = hat.unit("1");
        assert!((0.0..1.0).contains(&unit));
        *count.entry(unit < 0.8).or_insert(0) += 1;
    }
    assert!((3100..3300).contains(&count[&true]), "{count:?}");
}

#[test]
fn the_lot_leads_the_line_until_it_is_set_and_is_spoiled_by_teaching_it_first() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    for (n, item) in ["a.one", "b.one"].into_iter().enumerate() {
        say(&mut conn, n as u32 + 1, right(item), noon());
    }
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    let items: Vec<String> = drawn(&conn).into_iter().map(|lot| lot.1).collect();
    let said = fact(&conn, &view, tomorrow).unwrap();
    assert!(said.contains(&items[0]), "{said}");
    say(&mut conn, 10, pose(&items[0]), tomorrow + MINUTE);
    let said = fact(&conn, &view, tomorrow + 2 * MINUTE).unwrap();
    assert!(said.contains(&items[1]), "{said}");
    say(&mut conn, 11, explain(&items[1]), tomorrow + 3 * MINUTE);
    assert_eq!(fact(&conn, &view, tomorrow + 4 * MINUTE), None);
}

#[test]
fn working_on_another_form_of_the_same_idea_first_spoils_the_drawn_one() {
    let mut conn = store::in_memory().unwrap();
    let view = course(
        &[
            ("a", "idea", None, 1, "The idea"),
            ("a.one", "form", Some("a"), 1, "One form"),
            ("a.two", "form", Some("a"), 2, "Another form"),
        ],
        &[],
        &[],
    );
    say(&mut conn, 1, right("a.one"), noon());
    say(&mut conn, 2, right("a.two"), noon());
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    let item = drawn(&conn).remove(0).1;
    let other = if item == "a.one" { "a.two" } else { "a.one" };
    assert!(fact(&conn, &view, tomorrow).unwrap().contains(&item));
    say(&mut conn, 3, explain(other), tomorrow + MINUTE);
    assert_eq!(fact(&conn, &view, tomorrow + 2 * MINUTE), None);
}

#[test]
fn what_a_new_plan_says_they_did_this_morning_is_not_drawn_the_same_day() {
    let mut conn = store::in_memory().unwrap();
    say(
        &mut conn,
        1,
        json!({"message": "answer", "answers": [
            {"ref": "old.q1", "items": [{"item": "notes.4", "mark": "right"}], "help": "none", "posed": "as_source", "source": "closed"}]}),
        noon(),
    );
    let view = course(
        &[
            ("a", "idea", None, 1, "The idea"),
            ("a.one", "form", Some("a"), 1, "One form"),
            ("old.q1", "question", None, 1, "Question 1"),
        ],
        &[("old.q1", "a.one")],
        &[],
    );
    begin(&conn, &view, noon() + 20 * MINUTE);
    assert!(drawn(&conn).is_empty());
    begin(&conn, &view, noon() + DAY);
    assert_eq!(drawn(&conn).remove(0).1, "a.one");
}

#[test]
fn working_on_a_real_question_that_needs_the_drawn_item_spoils_it() {
    let mut conn = store::in_memory().unwrap();
    let view = course(
        &[
            ("a", "idea", None, 1, "The idea"),
            ("a.one", "form", Some("a"), 1, "One form"),
            ("old.q1", "question", None, 1, "Question 1"),
        ],
        &[("old.q1", "a.one")],
        &[],
    );
    say(&mut conn, 1, right("a.one"), noon());
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    assert!(fact(&conn, &view, tomorrow).unwrap().contains("a.one"));
    say(&mut conn, 2, right("old.q1"), tomorrow + MINUTE);
    assert_eq!(fact(&conn, &view, tomorrow + 2 * MINUTE), None);
}

#[test]
fn a_drawn_item_is_not_pressed_on_them_after_they_put_it_off_cut_it_or_ask_for_answers_only() {
    let ways = [
        json!({"message": "talk", "leave": [{"item": "a.one", "choice": "set_aside"}]}),
        json!({"message": "talk", "target": "m", "leave": [{"item": "a.one", "choice": "cut"}]}),
        json!({"message": "talk", "answers_only": true}),
    ];
    for way in ways {
        let mut conn = store::in_memory().unwrap();
        let view = shared();
        say(&mut conn, 1, right("a.one"), noon());
        let tomorrow = noon() + DAY;
        begin(&conn, &view, tomorrow);
        assert!(fact(&conn, &view, tomorrow).unwrap().contains("a.one"));
        say(&mut conn, 2, way.clone(), tomorrow + MINUTE);
        assert_eq!(fact(&conn, &view, tomorrow + 2 * MINUTE), None, "{way}");
        if way["leave"][0]["choice"] == "set_aside" {
            let that_evening = tomorrow + 8 * 60 * MINUTE;
            assert_eq!(fact(&conn, &view, that_evening), None, "{way}");
        }
    }
}

#[test]
fn a_question_left_open_does_not_keep_its_idea_out_of_the_draw() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    say(&mut conn, 2, right("b.one"), noon() + MINUTE);
    say(&mut conn, 3, pose("a.one"), noon() + 9 * 60 * MINUTE);
    begin(&conn, &view, noon() + DAY);
    let (_, item, _, frame) = drawn(&conn).remove(0);
    let state = |id: &str| {
        let leaves = frame["leaves"].as_array().unwrap();
        leaves.iter().find(|leaf| leaf["item"] == id).unwrap()["state"].clone()
    };
    assert_eq!(
        (state("a.one"), state("b.one")),
        (json!("met"), json!("met")),
        "{item}"
    );
}

#[test]
fn a_drawn_item_set_among_many_others_is_warned_about_and_still_asked_for() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    let many = json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "all", "items": ["a.one", "a.two", "b.one", "b.two"], "posed": "new_setting"}}});
    let set = say(&mut conn, 2, many, tomorrow + MINUTE);
    let warned = lots::crowded(&conn, set.turn_no).unwrap();
    assert!(warned.contains("a.one was drawn by lot"), "{warned}");
    assert!(fact(&conn, &view, tomorrow + 2 * MINUTE).is_some());
    let alone = say(&mut conn, 3, pose("a.one"), tomorrow + 3 * MINUTE);
    assert_eq!(lots::crowded(&conn, alone.turn_no), None);
}

#[test]
fn a_drawn_item_renamed_the_same_day_is_still_asked_for_under_its_new_name() {
    let mut conn = store::in_memory().unwrap();
    let mut view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    let tomorrow = noon() + DAY;
    begin(&conn, &view, tomorrow);
    conn.execute(
        "INSERT INTO item_moves(item, moved_to, at_ms) VALUES('a.one', 'a.two', ?1)",
        [tomorrow + MINUTE],
    )
    .unwrap();
    view.targets[0].topics.remove("a.one");
    view.items.remove("a.one");
    view.course
        .get_mut("m")
        .unwrap()
        .retain(|item| item != "a.one");
    let said = fact(&conn, &view, tomorrow + 2 * MINUTE).unwrap();
    assert!(said.contains("stayed: a.two"), "{said}");
    say(&mut conn, 2, pose("b.rare"), tomorrow + 3 * MINUTE);
    say(&mut conn, 3, pose("a.two"), tomorrow + 4 * MINUTE);
    let tasks: i64 = conn
        .query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tasks, 2, "it is a task of its own");
    assert_eq!(fact(&conn, &view, tomorrow + 5 * MINUTE), None);
}

#[test]
fn what_was_worked_on_just_before_the_day_turned_is_not_drawn_until_it_has_cooled() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    let turns = crate::study_day::StudyDay::at(noon())
        .next()
        .begins_ms(crate::study_day::Rollover::current())
        .unwrap();
    say(&mut conn, 1, right("a.one"), turns - 10 * MINUTE);
    begin(&conn, &view, turns + 10 * MINUTE);
    assert!(drawn(&conn).is_empty());
    begin(&conn, &view, turns + 6 * 60 * MINUTE);
    assert_eq!(drawn(&conn).len(), 1);
}

#[test]
fn nothing_is_drawn_on_the_day_of_the_test_after_it_or_when_they_want_no_checks() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    begin(&conn, &view, noon() + 20 * DAY - 6 * 60 * MINUTE);
    begin(&conn, &view, noon() + 25 * DAY);
    assert!(drawn(&conn).is_empty());
    begin(&conn, &view, noon() + 2 * DAY);
    assert_eq!(
        drawn(&conn).len(),
        1,
        "an ordinary day before it has a draw"
    );
    super::standing::add(&conn, None, "No more review checks.", false, true, noon()).unwrap();
    begin(&conn, &view, noon() + 3 * DAY);
    assert_eq!(drawn(&conn).len(), 1);
    assert_eq!(fact(&conn, &view, noon() + 2 * DAY), None);
}

#[test]
fn a_real_test_mark_is_asked_for_once_and_kept_when_it_comes() {
    let mut conn = store::in_memory().unwrap();
    let view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    let after = noon() + 21 * DAY;
    begin(&conn, &view, noon() + 20 * DAY);
    assert_eq!(lots::mark_fact(&conn, Some(&view), noon() + 20 * DAY), None);
    begin(&conn, &view, after);
    let said = lots::mark_fact(&conn, Some(&view), after).unwrap();
    assert!(said.contains("Midterm (m)"), "{said}");
    begin(&conn, &view, after + MINUTE);
    assert_eq!(lots::mark_fact(&conn, Some(&view), after + MINUTE), None);
    say(
        &mut conn,
        2,
        json!({"message": "talk", "test_mark": "m 31/40"}),
        after + 2 * MINUTE,
    );
    let kept: (String, f64, f64) = conn
        .query_row("SELECT target, got, out_of FROM test_marks", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(kept, ("m".to_owned(), 31.0, 40.0));
}

#[test]
fn every_test_that_passed_while_they_were_away_is_asked_about_at_once() {
    let mut conn = store::in_memory().unwrap();
    let mut view = shared();
    say(&mut conn, 1, right("a.one"), noon());
    let mut second = shared().targets.remove(0);
    second.slug = "m2".into();
    second.label = "Second midterm".into();
    view.targets.push(second);
    conn.execute(
        "INSERT INTO turns(turn_no, turn_id, thread, target, at_ms, day, message, record_json)
         SELECT 90, 'other', thread, 'm2', at_ms, day, message, record_json FROM turns WHERE turn_no = 1",
        [],
    )
    .unwrap();
    let back = noon() + 21 * DAY;
    begin(&conn, &view, back);
    let said = lots::mark_fact(&conn, Some(&view), back).unwrap();
    assert!(said.contains("Midterm (m), Second midterm (m2)"), "{said}");
}

#[test]
fn a_record_already_on_this_version_gains_what_was_added_to_it_since() {
    let conn = store::in_memory().unwrap();
    conn.execute_batch(
        "DROP TABLE lots; DROP TABLE test_marks; DELETE FROM meta WHERE key = 'lot_seed';
         ALTER TABLE standing DROP COLUMN no_checks;",
    )
    .unwrap();
    let mut conn = store::brought_up_to_date(conn).unwrap();
    say(&mut conn, 1, right("a.one"), noon());
    begin(&conn, &shared(), noon() + DAY);
    assert_eq!(drawn(&conn).len(), 1);
    super::standing::add(&conn, None, "No more checks.", false, true, noon()).unwrap();
    assert!(super::standing::no_checks(&conn));
}

#[test]
fn the_draw_is_the_one_the_yardstick_works_out_on_its_own() {
    let hat = lots::Hat {
        seed: "a seed",
        target: "m",
        day: "2026-01-02",
        opened_ms: 1000,
        frame: "{}",
    };
    let unit = hat.unit("1");
    assert!((unit - VECTOR).abs() < 1e-15, "{unit}");
}

#[test]
fn a_mark_is_read_from_a_slug_and_a_fraction_or_a_share_and_nothing_else() {
    let read = |said: &str| {
        lots::Mark::read(said)
            .ok()
            .map(|mark| (mark.target, mark.got / mark.out_of))
    };
    assert_eq!(read("m 31/40"), Some((Some("m".into()), 0.775)));
    assert_eq!(read("62.5%"), Some((None, 0.625)));
    for said in [
        "m", "m 31", "31/0", "m -3/40", "m 90/40", "m NaN/40", "m 1/inf", "",
    ] {
        assert_eq!(read(said), None, "{said}");
    }
}
