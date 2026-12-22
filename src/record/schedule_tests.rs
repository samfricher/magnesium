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
    let base = target(test_in_days.unwrap_or(10), None);
    RecordTarget {
        slug: slug.into(),
        label: slug.to_uppercase(),
        at: test_in_days.and(base.at.clone()),
        ..base
    }
}

#[test]
fn a_new_conversation_is_about_the_test_to_come_once_the_last_one_is_over() {
    let mut conn = store::in_memory().unwrap();
    let view = RecordView {
        targets: vec![goal("m", Some(1)), goal("final", Some(30))],
        ..RecordView::default()
    };
    let current = |conn: &Connection, thread: Option<&str>, now: i64| {
        super::schedule::current_target(conn, Some(&view), thread, now)
    };
    assert_eq!(
        current(&conn, None, noon()),
        None,
        "two tests to come and nothing said: neither is picked"
    );
    assert_eq!(
        current(&conn, None, noon() + 2 * DAY).as_deref(),
        Some("final"),
        "with one test left, it is that one before any turn is made"
    );
    super::tests::say(&mut conn, 1, json!({"message": "talk"}), noon());
    assert_eq!(current(&conn, None, noon()).as_deref(), Some("m"));
    let after = noon() + 2 * DAY;
    assert_eq!(current(&conn, None, after).as_deref(), Some("final"));
    assert_eq!(
        current(&conn, Some("claude:lesson"), after).as_deref(),
        Some("m"),
        "the conversation about the test that is over stays about it"
    );
    let three = RecordView {
        targets: vec![
            goal("m", Some(1)),
            goal("final", Some(30)),
            goal("quiz", Some(9)),
        ],
        ..RecordView::default()
    };
    assert_eq!(
        super::schedule::current_target(&conn, Some(&three), None, after).as_deref(),
        Some("quiz"),
        "with two left, it is the nearer one and not the one that is over"
    );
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

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn study_folder() -> (Folder, crate::workspace::Workspace) {
    let root = std::env::temp_dir().join(crate::ids::new_id("moves-test").unwrap());
    std::fs::create_dir_all(root.join(".magnesium")).unwrap();
    let workspace = crate::workspace::Workspace::discover(&root)
        .unwrap()
        .unwrap();
    (Folder(root), workspace)
}

fn map(workspace: &crate::workspace::Workspace, value: Value) -> Result<Value, String> {
    crate::course_map::handle(workspace.root(), serde_json::from_value(value).unwrap())
}

fn plan_at(
    conn: &Connection,
    workspace: &crate::workspace::Workspace,
    now: i64,
) -> super::schedule::Schedule {
    let view = crate::course_map::record_view(workspace);
    super::schedule::compute_in(conn, view.as_ref(), None, now, now)
}

fn ledger(conn: &Connection) -> String {
    let mut out = String::new();
    for table in [
        "turns",
        "answers",
        "answer_items",
        "tasks",
        "task_items",
        "choices",
    ] {
        let mut statement = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .unwrap();
        let columns = statement.column_count();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            out.push_str(table);
            for at in 0..columns {
                let value: rusqlite::types::Value = row.get(at).unwrap();
                out.push_str(&format!("\t{value:?}"));
            }
            out.push('\n');
        }
    }
    out
}

fn miss_on(conn: &mut Connection, n: &mut u32, item: &str, at: i64) {
    *n += 1;
    say(conn, *n, set(item, &format!("m{n}")), at);
    *n += 1;
    say(conn, *n, wrong(item), at + MINUTE);
}

#[test]
fn an_item_removed_with_no_replacement_leaves_the_schedule_and_the_report_names_its_answers() {
    let (_folder, workspace) = study_folder();
    map(
        &workspace,
        json!({"action": "write", "items": [
            {"kind": "task", "title": "Parent", "ref": "p"},
            {"kind": "task", "title": "Kept", "ref": "q"}]}),
    )
    .unwrap();
    map(
        &workspace,
        json!({"action": "write", "items": [
            {"kind": "idea", "title": "Child a", "ref": "a", "parent": "task.p"},
            {"kind": "idea", "title": "Child b", "ref": "b", "parent": "task.p"}]}),
    )
    .unwrap();
    let mut conn = store::open(&workspace).unwrap();
    let mut n = 0;
    miss_on(&mut conn, &mut n, "task.p", noon());
    pass_on(&mut conn, &mut n, "task.p", noon() + DAY, "as_source");
    miss_on(&mut conn, &mut n, "task.p", noon() + 2 * DAY);
    miss_on(&mut conn, &mut n, "task.p", noon() + 3 * DAY);
    let now = noon() + 4 * DAY;
    let before = plan_at(&conn, &workspace, now);
    assert!(before.items["task.p"].due_on(before.today));
    let kept = ledger(&conn);

    let report = map(
        &workspace,
        json!({"action": "write", "remove_items": ["task.p"]}),
    )
    .unwrap();
    assert_eq!(report["items_removed"], 3, "{report}");
    assert_eq!(
        report["removed_with_answers"],
        json!([{"id": "task.p", "title": "Parent", "answers": 4, "left_the_schedule": true}]),
        "{report}"
    );
    let after = plan_at(&conn, &workspace, now);
    assert!(
        after
            .items
            .get("task.p")
            .is_none_or(|plan| !plan.due_on(after.today)),
        "{:?}",
        after.items.get("task.p")
    );
    assert!(after.due().is_empty());
    assert_eq!(ledger(&conn), kept, "no answer, mark or choice was changed");
}

fn two_tasks(workspace: &crate::workspace::Workspace, refs: &[&str]) {
    let items: Vec<Value> = refs
        .iter()
        .map(|r| json!({"kind": "task", "title": format!("Task {r}"), "ref": r}))
        .collect();
    map(workspace, json!({"action": "write", "items": items})).unwrap();
}

#[test]
fn answers_on_a_moved_item_count_for_the_item_it_became() {
    let (_folder, workspace) = study_folder();
    two_tasks(&workspace, &["a", "b", "c", "d"]);
    let mut conn = store::open(&workspace).unwrap();
    let mut n = 0;
    miss_on(&mut conn, &mut n, "task.a", noon());
    miss_on(&mut conn, &mut n, "task.c", noon());
    pass_on(&mut conn, &mut n, "task.c", noon() + DAY, "as_source");
    let kept = ledger(&conn);
    let report = map(
        &workspace,
        json!({"action": "write", "remove_items": ["task.a", "task.c"],
               "move_items": {"task.a": "task.b", "task.c": "task.d"}}),
    )
    .unwrap();
    assert_eq!(
        report["removed_with_answers"],
        json!([
            {"id": "task.a", "title": "Task a", "answers": 1, "moved_to": "task.b"},
            {"id": "task.c", "title": "Task c", "answers": 2, "moved_to": "task.d"}
        ]),
        "{report}"
    );
    let now = noon() + DAY + 8 * 60 * MINUTE;
    let plan = plan_at(&conn, &workspace, now);
    assert!(!plan.items.contains_key("task.a") && !plan.items.contains_key("task.c"));
    let b = &plan.items["task.b"];
    assert!(
        b.due_on(plan.today),
        "a miss on task.a makes task.b due: {b:?}"
    );
    assert_eq!(b.last.as_ref().map(|l| l.mark.as_str()), Some("wrong"));
    let d = &plan.items["task.d"];
    assert_eq!(
        d.passes,
        [(super::state::events(&conn, now)["task.d"][1].day, false)],
        "the pass on task.c is a pass day for task.d: {d:?}"
    );
    assert!(!d.due_on(plan.today), "{d:?}");
    assert_eq!(ledger(&conn), kept, "no answer, mark or choice was changed");
    let state = super::state::states(&conn, now);
    assert_eq!(state["task.d"].answers, 2);
    assert!(!state.contains_key("task.c"));
    miss_on(&mut conn, &mut n, "task.d", now);
    assert!(super::state::projections_current(&conn));
    let state = super::state::states(&conn, now + DAY);
    assert_eq!(
        state["task.d"].answers, 3,
        "a later answer folds in with the moved ones"
    );
    assert_eq!(
        super::state::projected(&conn).unwrap()["task.d"],
        state["task.d"]
    );
}

#[test]
fn a_chain_of_moves_carries_answers_to_the_last_item() {
    let (_folder, workspace) = study_folder();
    two_tasks(&workspace, &["a", "b", "c"]);
    let mut conn = store::open(&workspace).unwrap();
    let mut n = 0;
    miss_on(&mut conn, &mut n, "task.a", noon());
    map(
        &workspace,
        json!({"action": "write", "remove_items": ["task.a"], "move_items": {"task.a": "task.b"}}),
    )
    .unwrap();
    let report = map(
        &workspace,
        json!({"action": "write", "remove_items": ["task.b"], "move_items": {"task.b": "task.c"}}),
    )
    .unwrap();
    assert_eq!(
        report["removed_with_answers"],
        json!([{"id": "task.b", "title": "Task b", "answers": 1, "moved_to": "task.c"}]),
        "{report}"
    );
    let now = noon() + DAY;
    let plan = plan_at(&conn, &workspace, now);
    assert_eq!(
        plan.items.keys().collect::<Vec<_>>(),
        ["task.c"],
        "{:?}",
        plan.items
    );
    assert!(plan.items["task.c"].due_on(plan.today));
    let view = crate::course_map::record_view(&workspace).unwrap();
    let kept = turn::Kept::read(&conn, Some(&view));
    let request = turn::moved_ids(
        serde_json::from_value(super::tests::right("task.a")).unwrap(),
        &kept,
        Some(&view.items),
    );
    assert_eq!(request.answers[0].items[0].item, "task.c");
}

#[test]
fn a_move_that_would_make_a_cycle_or_leave_the_map_is_refused() {
    let conn = store::in_memory().unwrap();
    let to = |id: &str| Some(id.to_owned());
    super::state::write_moves(&conn, &[("x".into(), to("y"))], noon()).unwrap();
    let cycle = super::state::write_moves(&conn, &[("y".into(), to("x"))], noon()).unwrap_err();
    assert!(cycle.contains("cycle"), "{cycle}");
    let itself = super::state::write_moves(&conn, &[("z".into(), to("z"))], noon()).unwrap_err();
    assert!(itself.contains("itself"), "{itself}");
    let moves: i64 = conn
        .query_row("SELECT count(*) FROM item_moves", [], |r| r.get(0))
        .unwrap();
    assert_eq!(moves, 1);
    for sql in [
        "UPDATE item_moves SET moved_to = 'z'",
        "DELETE FROM item_moves",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql} was allowed");
    }

    let (_folder, workspace) = study_folder();
    two_tasks(&workspace, &["a", "b"]);
    for (request, why) in [
        (
            json!({"action": "write", "move_items": {"task.a": "task.b"}}),
            "still on the map",
        ),
        (
            json!({"action": "write", "remove_items": ["task.a", "task.b"], "move_items": {"task.a": "task.b"}}),
            "not on the map after this write",
        ),
        (
            json!({"action": "write", "remove_items": ["task.a"], "move_items": {"task.zz": "task.b"}}),
            "never on the map",
        ),
    ] {
        let error = map(&workspace, request).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
    assert_eq!(
        crate::course_map::record_view(&workspace)
            .unwrap()
            .items
            .len(),
        2,
        "a refused write changes nothing"
    );
}

#[test]
fn an_item_named_before_the_map_can_still_be_answered_and_cut_and_a_removed_one_is_refused() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("variance-definition", "d1"), noon());
    say(&mut conn, 2, wrong("variance-definition"), noon() + MINUTE);
    super::state::write_moves(
        &conn,
        &[("l4.1".into(), None), ("l4.2".into(), Some("l4.3".into()))],
        noon() + 2 * MINUTE,
    )
    .unwrap();
    let mut view = RecordView::default();
    view.items.insert("l4.3".into(), "Variance".into());
    view.retired
        .extend(["l4.1".to_owned(), "l4.2".to_owned(), "l4.9".to_owned()]);
    let kept = turn::Kept::read(&conn, Some(&view));
    let check = |value: Value| {
        let request: TurnRequest = serde_json::from_value(value).unwrap();
        turn::check_items(
            &request,
            &turn::Validation {
                items: Some(&view.items),
                targets: &[],
                kept: Some(&kept),
            },
        )
    };
    assert_eq!(check(super::tests::right("variance-definition")), Ok(()));
    assert_eq!(
        check(
            json!({"message": "talk", "leave": [{"item": "variance-definition", "choice": "cut"}]})
        ),
        Ok(())
    );
    assert_eq!(check(super::tests::right("l4.2")), Ok(()));
    let made_up = check(super::tests::right("made-up")).unwrap_err();
    assert!(
        made_up.contains("not on the course map: made-up"),
        "{made_up}"
    );
    for removed in ["l4.1", "l4.9"] {
        let refused = check(super::tests::right(removed)).unwrap_err();
        assert!(
            refused.contains(&format!("removed from the course map: {removed}")),
            "{refused}"
        );
    }
    let renamed = turn::moved_ids(
        serde_json::from_value(
            json!({"message": "talk", "leave": [{"item": "l4.2", "choice": "set_aside"}]}),
        )
        .unwrap(),
        &kept,
        Some(&view.items),
    );
    assert_eq!(renamed.leave[0].item, "l4.3");

    left(
        &mut conn,
        3,
        "variance-definition",
        "cut",
        None,
        None,
        noon() + 3 * MINUTE,
    );
    let now = noon() + DAY;
    let plan = super::schedule::compute_in(&conn, Some(&view), None, now, now);
    assert!(plan.items["variance-definition"].cut);
}

#[test]
fn a_record_from_version_five_gains_the_moves_table() {
    let mut conn = store::in_memory().unwrap();
    say(&mut conn, 1, set("x", "d1"), noon());
    conn.execute_batch("DROP TABLE item_moves; UPDATE meta SET value = '5' WHERE key = 'version';")
        .unwrap();
    let conn = store::brought_up_to_date(conn).unwrap();
    let (version, triggers): (String, i64) = conn
        .query_row(
            "SELECT (SELECT value FROM meta WHERE key = 'version'),
                    (SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'item_moves')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((version.as_str(), triggers), ("10", 2));
}

fn missed_before(item: &str, mark: &str, help: &str) -> RecordView {
    let mut view = RecordView::default();
    view.items
        .insert(item.into(), "Prove the doubling bound".into());
    view.missed_before.insert(
        item.into(),
        crate::course_map::MissedBefore {
            at_ms: noon() - 40 * DAY,
            mark: mark.into(),
            help: help.into(),
            sure: Some("sure".into()),
            question: "Show that doubling a string adds at most a constant.".into(),
        },
    );
    view
}

#[test]
fn a_miss_from_before_this_record_is_due_until_it_is_answered_here() {
    use super::schedule::compute_in;
    let mut conn = store::in_memory().unwrap();
    let view = missed_before("x", "wrong", "none");
    let first = compute_in(&conn, Some(&view), None, noon(), noon());
    let x = &first.items["x"];
    assert!(x.due_on(first.today) && x.passes.is_empty(), "{x:?}");
    assert!(x.sure_wrong, "{x:?}");
    assert_eq!(
        x.broke.as_deref(),
        Some("it was asked “Show that doubling a string adds at most a constant”")
    );
    let mut n = 0;
    pass_on(&mut conn, &mut n, "x", noon() + MINUTE, "new_setting");
    let after = compute_in(&conn, Some(&view), None, noon(), noon() + 10 * MINUTE);
    let x = &after.items["x"];
    assert_eq!(x.passes.len(), 1, "{x:?}");
    assert!(!x.sure_wrong && !x.due_on(after.today), "{x:?}");
}

#[test]
fn an_item_off_the_map_or_cut_does_not_come_back_from_before() {
    use super::schedule::compute_in;
    let conn = store::in_memory().unwrap();
    let mut view = missed_before("x", "partly", "hint");
    view.retired.insert("x".into());
    view.items.clear();
    assert!(
        compute_in(&conn, Some(&view), None, noon(), noon())
            .items
            .is_empty()
    );
    let view = missed_before("x", "partly", "hint");
    let mut goal = target(5, None);
    goal.cut.insert("x".into());
    let plan = compute_in(&conn, Some(&view), Some(&goal), noon(), noon());
    assert!(!plan.items["x"].due_on(plan.today));
}
