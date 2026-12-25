use crate::support::lesson::Lesson;
use serde_json::{Value, json};

fn wishes(l: &Lesson, change: &[&str]) -> Vec<Value> {
    let arguments: Vec<&str> = ["_internal", "standing"]
        .iter()
        .chain(change)
        .copied()
        .collect();
    let printed: Value = serde_json::from_str(&l.prints(&arguments)).unwrap();
    printed["standing"].as_array().unwrap().clone()
}

#[test]
fn a_request_is_kept_in_the_learners_own_sentence_and_told_with_every_message_until_it_ends() {
    let l = Lesson::new();
    l.says("/magnesium:learn I program, use code examples. And here use the course's notation.");
    let told = l.turn(json!({"message": "talk", "standing": [
        {"words": "use code examples", "every_course": true},
        {"words": "use the course's notation"},
        {"words": "never ask me questions"}]}));
    assert_eq!(told["standing"].as_array().unwrap().len(), 2, "{told}");
    let warned = told["warnings"].to_string();
    assert!(warned.contains("the learner's own words"), "{warned}");
    l.replies("Noted.");
    let told = l.says("next");
    for kept in [
        "e1 \"I program, use code examples.\"",
        "s1 \"And here use the course's notation.\"",
    ] {
        assert!(told.contains(kept), "{told}");
    }
    let planned = l.turn(json!({"message": "talk", "plan": {"target": "m", "brief": "Plan it."}}));
    assert!(
        planned["planning"]["brief"]
            .as_str()
            .unwrap()
            .contains("use code examples")
    );
    l.replies("Planning.");
    l.says("stop using code examples");
    l.turn(json!({"message": "talk", "standing": [{"ends": "e1"}]}));
    l.replies("Done.");
    let told = l.says("next");
    assert!(
        told.contains("notation") && !told.contains("code examples"),
        "{told}"
    );
    wishes(&l, &["--end", "s1"]);
    l.replies("Done.");
    let told = l.says("next");
    assert!(!told.contains("Standing requests"), "{told}");
}

#[test]
fn a_request_for_every_course_is_read_in_another_course_and_moving_it_leaves_it_in_one_place() {
    let l = Lesson::new();
    wishes(&l, &["--add", "short answers", "--every-course"]);
    let other = l.e.root.join("another-course");
    std::fs::create_dir_all(&other).unwrap();
    let there = |arguments: &[&str]| -> Value {
        let output = l.e.command_in(&other).args(arguments).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap_or_default()
    };
    there(&["init"]);
    let listed = there(&["_internal", "standing"]);
    assert_eq!(listed["standing"][0]["words"], "short answers", "{listed}");
    there(&["_internal", "standing", "--move", "e1"]);
    assert_eq!(wishes(&l, &[]), Vec::<Value>::new());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = l.e.data_dir().join("standing.jsonl");
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn a_long_list_of_requests_still_leaves_what_is_due_in_every_message() {
    let l = Lesson::new();
    l.answers_alone("a", "wrong");
    for n in 0..12 {
        wishes(
            &l,
            &["--add", &format!("request {n}: {}", "please ".repeat(25))],
        );
    }
    l.days(1);
    let told = l.says("/magnesium:learn next");
    assert!(told.contains("again a"), "{told}");
    assert!(
        told.contains("request 11") && !told.contains("request 0:"),
        "{told}"
    );
    let state = l.turn(json!({"message": "talk"}))["state"].to_string();
    assert!(
        state.contains("request 0:") && state.contains("again: a"),
        "{state}"
    );
    l.asks(&["a"]);
    let told = l.says("one moment");
    assert!(told.contains("Open task: "), "{told}");
    assert!(told.contains("request 11"), "{told}");
    assert!(!told.contains("Left out for room"), "{told}");
}

#[test]
fn a_request_put_back_by_hand_still_keeps_review_checks_out() {
    let l = Lesson::new();
    let kept = wishes(&l, &["--add", "no review checks", "--no-checks"]);
    assert_eq!(kept[0]["no_checks"], true, "{kept:?}");
}

#[test]
fn requests_kept_before_no_checks_was_stored_are_told_again_and_only_a_new_one_adds_the_column() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    wishes(&l, &["--add", "use the course's notation"]);
    let path = l.e.control("record.sqlite");
    let record = rusqlite::Connection::open(path).unwrap();
    record
        .execute_batch("ALTER TABLE standing DROP COLUMN no_checks")
        .unwrap();
    let columns = || -> i64 {
        let count = "SELECT count(*) FROM pragma_table_info('standing')";
        record.query_row(count, [], |row| row.get(0)).unwrap()
    };
    let told = l.says("next");
    assert!(told.contains("s1 \"use the course's notation\""), "{told}");
    assert_eq!(wishes(&l, &[])[0]["no_checks"], false);
    assert_eq!(columns(), 4);
    let adding = ["no review checks", "short answers"].map(|words| {
        let mut command = l.e.command();
        command.args(["_internal", "standing", "--add", words, "--no-checks"]);
        command.stdout(std::process::Stdio::null()).spawn().unwrap()
    });
    for mut one in adding {
        assert!(one.wait().unwrap().success());
    }
    assert_eq!(columns(), 5);
    let kept = wishes(&l, &[]);
    assert_eq!(kept.len(), 3, "{kept:?}");
    let first = kept.iter().find(|wish| wish["id"] == "s1").unwrap();
    assert_eq!(first["no_checks"], false, "{kept:?}");
}
