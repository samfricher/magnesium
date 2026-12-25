use crate::support::lesson::{Lesson, course, marked, task, with};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::PathBuf;

fn file(l: &Lesson) -> PathBuf {
    l.e.workspace.join(".magnesium/record.sqlite")
}

fn answer(item: &str, mark: &str) -> Value {
    json!({"message": "answer", "answers": [marked(item, mark)], "reply": task(&["b"])})
}

fn begun() -> Lesson {
    let l = Lesson::new();
    l.says("/magnesium:learn");
    l.asks(&["a"]);
    l.replies("Do it.");
    l
}

#[test]
fn a_turn_that_cannot_be_written_whole_leaves_nothing_and_can_be_sent_again() {
    let l = begun();
    l.says("it is 2");
    let kept = || {
        let count = |table: &str| l.rows(&format!("SELECT count(*) FROM {table}"))[0][0].clone();
        ["turns", "answers", "answer_items", "tasks"].map(count)
    };
    let before = kept();
    let disk = Connection::open(file(&l)).unwrap();
    disk.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON tasks BEGIN SELECT raise(ABORT, 'disk is full'); END",
    )
    .unwrap();
    let refused = l.refused(answer("a", "right"));
    assert!(refused.contains("disk is full"), "{refused}");
    assert_eq!(kept(), before);
    disk.execute_batch("DROP TRIGGER full").unwrap();
    l.turn(answer("a", "right"));
    assert_eq!(l.outcome("a"), "pass");
    assert_eq!(kept(), before.map(|n| json!(n.as_i64().unwrap() + 1)));
}

#[test]
fn what_is_on_the_record_cannot_be_rewritten_and_the_tutors_query_only_reads() {
    let l = begun();
    l.says("it is 2");
    l.turn(answer("a", "wrong"));
    for sql in [
        "DELETE FROM answer_items",
        "UPDATE answers SET help = 'hint'",
        "DELETE FROM messages",
    ] {
        let by_hand = Connection::open(file(&l)).unwrap().execute(sql, []);
        assert!(by_hand.is_err(), "{sql}");
    }
    for sql in [
        "DELETE FROM answers",
        "PRAGMA query_only = 0",
        "ATTACH DATABASE ':memory:' AS other",
    ] {
        let asked = l.try_tool("record", json!({"action": "query", "sql": sql}));
        assert!(asked.is_err(), "{sql}: {asked:?}");
    }
    assert_eq!(l.outcome("a"), "missed");
}

#[test]
fn a_record_of_another_version_is_refused_and_left_alone() {
    let l = begun();
    let path = file(&l);
    let set = |version: i64| {
        let record = Connection::open(&path).unwrap();
        record
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'version'",
                [version],
            )
            .unwrap();
        record
            .pragma_update(None, "wal_checkpoint", "TRUNCATE")
            .unwrap();
    };
    let version: i64 = l.rows("SELECT value FROM meta WHERE key = 'version'")[0][0]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    for (other, said) in [(version + 1, "a newer"), (version - 1, "an earlier")] {
        set(other);
        let before = std::fs::read(&path).unwrap();
        let told = l.e.command().arg("attempts").output().unwrap();
        let told = String::from_utf8(told.stderr).unwrap();
        assert!(told.contains(said), "{told}");
        l.moves_to("again");
        let refused = l.refused(answer("a", "right"));
        assert!(refused.contains(said), "{refused}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn the_commands_that_print_the_lesson_change_nothing() {
    let l = begun();
    l.says("why do we factorise?");
    l.turn(json!({"message": "question"}));
    l.replies("To read the roots off.");
    let open = l.read(&["lesson"])["lesson"]["open_task"].clone();
    assert_eq!(
        (&open["text"], &open["kind"]),
        (&json!("Do it."), &json!("task"))
    );
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2027-03-01 09:00"},
        "items": [{"kind": "task", "title": "sign of b", "ref": "d1"}]}),
    );
    let before = std::fs::read(file(&l)).unwrap();
    for command in ["lesson", "attempts", "schedule", "closing", "map", "info"] {
        l.read(&[command]);
        l.prints(&[command]);
    }
    l.prints(&["digest"]);
    assert_eq!(std::fs::read(file(&l)).unwrap(), before);
}

#[test]
fn a_new_sitting_is_told_the_latest_misses_what_kind_of_knowledge_each_needs_and_what_is_due() {
    let l = course(30, &[("idea", "ceiling"), ("idea", "midpoint")], json!({}));
    let kinds = json!([
        {"id": "outline.ceiling", "knowledge_type": "causal"},
        {"id": "outline.midpoint", "knowledge_type": "skill"}]);
    l.tool(
        "course_map",
        json!({"action": "write", "target": "m", "items": kinds}),
    );
    for (item, note) in [
        ("ceiling", "raised supply"),
        ("midpoint", "used the start"),
        ("ceiling", "mixed with a floor"),
    ] {
        let item = format!("outline.{item}");
        l.asks(&[&item]);
        l.wait(5);
        let missed = json!([{"item": item, "mark": "wrong", "error": "gap", "note": note}]);
        l.answers(with(marked(&item, "wrong"), json!({"items": missed})));
    }
    l.days(1);
    let told = l.asks(&["outline.midpoint"]);
    let state: Vec<&str> = told["state"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    let at = state
        .iter()
        .position(|line| line.starts_with("Latest misses"))
        .unwrap();
    assert!(
        state[at + 1].contains("mixed with a floor") && state[at + 1].contains("missed 2 times"),
        "{state:#?}"
    );
    assert!(state[at + 2].contains("used the start"), "{state:#?}");
    let due = state
        .iter()
        .find(|line| line.starts_with("Set these next"))
        .unwrap();
    assert!(
        due.contains("as it was first taught, causal model,"),
        "{due}"
    );
    assert!(
        told["items"]["outline.midpoint"]
            .as_str()
            .unwrap()
            .starts_with("skill; "),
        "{told}"
    );
}

#[test]
fn a_program_that_replies_before_it_records_is_given_the_sittings_facts_with_the_message() {
    let mut l = course(30, &[("idea", "a")], json!({}));
    l.opens_the_window();
    let told = l.says_to_the_windows_engine("/magnesium:learn");
    assert!(told.contains("Target: Midterm (m)"), "{told}");
    l.asks(&["outline.a"]);
    l.replies("Do it.");
    let told = l.says_to_the_windows_engine("x = 2");
    assert!(
        !told.contains("Target: Midterm"),
        "the short notice: {told}"
    );
    l.days(1);
    let told = l.says_to_the_windows_engine("hello again");
    assert!(
        told.contains("Target: Midterm (m)") && told.contains("Do it."),
        "a new sitting, with its open task: {told}"
    );
}
