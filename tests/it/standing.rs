use crate::support::lesson::Lesson;
use crate::support::spawn_hook;
use serde_json::{Value, json};

fn wishes(l: &Lesson, change: &[&str]) -> Vec<Value> {
    let printed = l.e.json(&[&["_internal", "standing"][..], change].concat());
    printed["standing"].as_array().unwrap().clone()
}

#[test]
fn a_request_is_kept_in_the_learners_own_words_and_told_with_every_message_until_it_ends() {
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
        "e1 \"use code examples\"",
        "s1 \"use the course's notation\"",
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
}

#[test]
fn a_request_put_back_by_hand_still_keeps_review_checks_out() {
    let l = Lesson::new();
    let kept = wishes(&l, &["--add", "no review checks", "--no-checks"]);
    assert_eq!(kept[0]["no_checks"], true, "{kept:?}");
}

#[test]
fn a_record_from_before_no_checks_was_stored_opens_with_its_requests() {
    let l = Lesson::new();
    l.says("/magnesium:learn limits");
    l.turn(json!({"message": "talk"}));
    wishes(&l, &["--add", "use the course's notation"]);
    let record = rusqlite::Connection::open(l.e.control("record.sqlite")).unwrap();
    let dropped = "ALTER TABLE standing DROP COLUMN no_checks";
    record.execute_batch(dropped).unwrap();
    let told = l.says("next");
    assert!(told.contains("s1 \"use the course's notation\""), "{told}");
    let kept = wishes(&l, &["--add", "no review checks", "--no-checks"]);
    assert_eq!(
        (&kept[0]["no_checks"], &kept[1]["no_checks"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn a_record_from_before_no_checks_was_stored_keeps_every_message_of_sessions_that_open_it_at_once()
{
    for _ in 0..8 {
        let l = Lesson::new();
        l.says("/magnesium:learn limits");
        let record = rusqlite::Connection::open(l.e.control("record.sqlite")).unwrap();
        let dropped = "ALTER TABLE standing DROP COLUMN no_checks";
        record.execute_batch(dropped).unwrap();
        let e = &*l.e;
        let said = |n: usize| {
            let input = json!({"session_id": format!("s{n}"), "prompt_id": "p", "prompt": format!("words {n}")});
            spawn_hook(e, "UserPromptSubmit", input, &[])
        };
        std::thread::scope(|scope| {
            for n in 0..4 {
                scope.spawn(move || said(n));
            }
        });
        let kept = "SELECT count(DISTINCT text) FROM messages WHERE text LIKE 'words %'";
        let kept: i64 = record.query_row(kept, [], |row| row.get(0)).unwrap();
        assert_eq!(kept, 4);
    }
}
