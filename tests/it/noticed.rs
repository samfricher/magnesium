use crate::support::TestEnvironment;
use crate::support::lessons::{THREAD, prompt, record, stop, study, turn};
use crate::support::run_hook_off;
use crate::support::v2;
use serde_json::{Value, json};
use std::path::Path;

fn by_hand(e: &TestEnvironment, folder: &Path, args: &[&str]) -> Result<Value, String> {
    let output = e
        .command_in(folder)
        .arg("_internal")
        .args(args)
        .output()
        .unwrap();
    if output.status.success() {
        Ok(serde_json::from_slice(&output.stdout).unwrap())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

fn on_the_map(e: &TestEnvironment, item: &str) -> Value {
    let output = e
        .command()
        .args(["map", "--target", "m", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    view["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == item)
        .unwrap()["evidence"]
        .clone()
}

fn due(e: &TestEnvironment, item: &str) -> Option<String> {
    let output = e
        .command()
        .args(["schedule", "--target", "m", "--json"])
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    value["items"]
        .as_array()?
        .iter()
        .find(|row| row["item"] == item)?["due"]
        .as_str()
        .map(str::to_owned)
}

#[test]
fn what_a_question_showed_is_on_the_map_with_its_message_and_a_strike_takes_it_back() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(
        &e,
        "p0",
        "/magnesium:learn (a, b) and (b, a) are two lists, right?",
    );
    turn(
        &e,
        json!({"message": "question",
               "noticed": [{"item": "ordered-lists", "saw": "used", "words": "(a, b) and (b, a) are two lists"}]}),
    );
    stop(&e, "p0", "Right.");
    let beside = |e: &TestEnvironment| {
        let output = e.command().args(["map", "--json"]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let unmapped = beside(&e);
    assert_eq!(unmapped["map"], "none");
    assert_eq!(unmapped["noticed_beside"][0]["id"], "ordered-lists");
    assert_eq!(unmapped["noticed_beside"][0]["title"], Value::Null);
    assert_eq!(unmapped["noticed_beside"][0]["noticed"][0]["saw"], "used");
    v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "add_files", "files": [{"path": "lesson.md"}]}),
    );
    let no_target = beside(&e);
    assert_eq!(no_target["targets"], json!([]));
    assert_eq!(no_target["noticed_beside"][0]["id"], "ordered-lists");
    v2::tool(
        &e,
        "claude",
        "map",
        "course_map",
        json!({"action": "write", "target": "m",
               "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Counting pairs", "ref": "pairs"}],
               "scope": [{"ref": "outline.pairs", "state": "in"}]}),
    );
    prompt(&e, "p1", "why divide by two?");
    turn(
        &e,
        json!({"message": "question",
               "noticed": [{"item": "outline.pairs", "saw": "gap", "words": "why divide by two?"}],
               "reply": {"explained": [{"item": "outline.pairs", "form": "two coins, order against count"}]}}),
    );
    stop(&e, "p1", "Because each pair is counted twice.");

    let shown = on_the_map(&e, "outline.pairs");
    let noticed = shown["noticed"].as_array().unwrap();
    assert_eq!(noticed.len(), 2, "{shown}");
    assert_eq!(noticed[0]["saw"], "explained");
    assert_eq!(noticed[0]["after"], "nothing");
    assert_eq!(noticed[0]["words"], "two coins, order against count");
    assert_eq!(noticed[1]["saw"], "gap");
    assert_eq!(noticed[1]["words"], "why divide by two?");
    assert_eq!(noticed[1]["struck"], false);
    let asked: String = record(&e)
        .query_row(
            "SELECT learner_event FROM turns ORDER BY turn_no DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(noticed[1]["event"], asked.as_str());
    assert!(due(&e, "outline.pairs").is_some());
    let message = by_hand(&e, &e.workspace, &["message", "--event", &asked]).unwrap();
    assert_eq!(message["speaker"], "learner");
    assert!(
        message["text"].as_str().unwrap().contains("divide by two"),
        "{message}"
    );
    assert!(by_hand(&e, &e.workspace, &["message", "--event", "e-none"]).is_err());

    let output = e
        .command()
        .args(["map", "--target", "m", "--json"])
        .output()
        .unwrap();
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    let beside = view["noticed_beside"].as_array().unwrap();
    assert_eq!(beside.len(), 1, "{beside:?}");
    assert_eq!(beside[0]["id"], "ordered-lists");
    assert_eq!(beside[0]["noticed"][0]["saw"], "used");

    let line = noticed[1]["line"].to_string();
    let turn_no = noticed[0]["turn"].to_string();
    let asked_for = json!({"action": "query", "sql": "SELECT saw, words FROM record.noticed WHERE item = 'outline.pairs' ORDER BY saw"});
    let before = v2::tool(&e, "claude", "q1", "record", asked_for.clone()).to_string();
    assert!(
        before.contains("why divide by two?") && before.contains("two coins, order against count"),
        "{before}"
    );
    by_hand(&e, &e.workspace, &["strike", "--line", &line]).unwrap();
    let after = v2::tool(&e, "claude", "q2", "record", asked_for).to_string();
    assert!(
        !after.contains("why divide by two?") && after.contains("two coins, order against count"),
        "{after}"
    );
    assert_eq!(
        on_the_map(&e, "outline.pairs")["noticed"][1]["struck"],
        true
    );
    assert_eq!(
        due(&e, "outline.pairs"),
        None,
        "the schedule follows at once"
    );
    by_hand(&e, &e.workspace, &["strike", "--line", &line, "--back"]).unwrap();
    assert_eq!(
        on_the_map(&e, "outline.pairs")["noticed"][1]["struck"],
        false
    );
    assert!(due(&e, "outline.pairs").is_some());
    let form = ["strike", "--explained", &turn_no, "--item", "outline.pairs"];
    by_hand(&e, &e.workspace, &form).unwrap();
    assert_eq!(
        on_the_map(&e, "outline.pairs")["noticed"][0]["struck"],
        true
    );
    assert!(by_hand(&e, &e.workspace, &["strike", "--line", "99"]).is_err());
    let kept: i64 = record(&e)
        .query_row("SELECT count(*) FROM observations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 2);
}

#[test]
fn a_step_in_an_answer_marked_late_opens_the_message_that_held_the_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    study(&e, 1, &[("pairs", "right")]);
    stop(&e, "p2", "Right.");
    prompt(&e, "p3", "there are six pairs because I divided by two");
    prompt(&e, "p4", "and what is next?");
    let sent = |words: &str| -> (String, i64) {
        rusqlite::Connection::open(e.workspace.join(".magnesium/state.sqlite"))
            .unwrap()
            .query_row(
                "SELECT event_id, coalesce(occurred_at_ms, captured_at_ms) FROM learning_events WHERE text = ?1",
                [words],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    let (answer, answered) = sent("there are six pairs because I divided by two");
    let (newest, asked) = sent("and what is next?");
    assert!(answered < asked);
    let marked = |item: &str, at: i64| {
        let conn = record(&e);
        conn.execute(
            "INSERT INTO turns(turn_id, thread, learner_event, at_ms, day, message, learner_reported, record_json)
             SELECT ?1, thread, ?2, ?3, day, 'answer', 0, '{}' FROM turns ORDER BY turn_no DESC LIMIT 1",
            rusqlite::params![format!("t-{item}"), newest, asked + 1],
        )
        .unwrap();
        let turn = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO answers(answer_id, turn_no, kind, posed, help, source, at_ms, day)
             SELECT ?1, turn_no, 'practice', 'as_source', 'none', 'closed', ?2, day FROM turns WHERE turn_no = ?3",
            rusqlite::params![format!("a-{item}"), at, turn],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO observations(turn_no, answer_no, item, kind, text, at_ms) VALUES(?1, ?2, ?3, 'used', 'halved it', ?4)",
            rusqlite::params![turn, conn.last_insert_rowid(), item, at],
        )
        .unwrap();
    };
    marked("late", answered);
    marked("on-time", asked + 1);
    marked("at-no-message", answered - 3_600_000);
    let output = e.command().args(["map", "--json"]).output().unwrap();
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    let opens = |item: &str| {
        let rows = found["noticed_beside"].as_array().unwrap();
        let row = rows.iter().find(|row| row["id"] == item).unwrap();
        row["noticed"][0]["event"].as_str().unwrap().to_owned()
    };
    assert_eq!(opens("on-time"), newest);
    assert_eq!(opens("at-no-message"), newest);
    assert_eq!(opens("late"), answer);
}

#[test]
fn a_standing_request_reaches_every_message_and_one_for_every_course_reaches_another_course() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    prompt(
        &e,
        "p1",
        "/magnesium:learn I program, use code examples. And here use the course's notation.",
    );
    let first = turn(
        &e,
        json!({"message": "talk", "standing": [
            {"words": "I program, use code examples", "every_course": true},
            {"words": "use the course's notation"},
            {"words": "never ask me questions"}]}),
    );
    assert_eq!(first["standing"].as_array().unwrap().len(), 2, "{first}");
    assert_eq!(first["warnings"].as_array().unwrap().len(), 1, "{first}");
    stop(&e, "p1", "Noted.");
    let notice = prompt(&e, "p2", "next");
    assert!(notice.contains("Standing requests"), "{notice}");
    assert!(
        notice.contains("e1 \"I program, use code examples.\"")
            && notice.contains("s1 \"And here use the course's notation.\""),
        "{notice}"
    );
    let planned = turn(
        &e,
        json!({"message": "talk", "plan": {"target": "m", "brief": "Plan the midterm."}}),
    );
    assert!(
        planned["planning"]["brief"]
            .as_str()
            .unwrap()
            .contains("use code examples"),
        "{planned}"
    );

    let file = e.data_dir().join("standing.jsonl");
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("code examples")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let other = e.workspace.parent().unwrap().join("another-course");
    std::fs::create_dir_all(&other).unwrap();
    assert!(
        e.command_in(&other)
            .arg("init")
            .output()
            .unwrap()
            .status
            .success()
    );
    let there = by_hand(&e, &other, &["standing"]).unwrap();
    let listed = there["standing"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{there}");
    assert_eq!(listed[0]["id"], "e1");

    let added = by_hand(&e, &other, &["standing", "--add", "-- short answers"]).unwrap();
    assert_eq!(added["standing"][0]["words"], "-- short answers", "{added}");
    let moved = by_hand(&e, &other, &["standing", "--move", "e1"]).unwrap();
    assert!(
        moved["standing"]
            .as_array()
            .unwrap()
            .iter()
            .all(|wish| wish["every_course"] == false),
        "{moved}"
    );
    let here = by_hand(&e, &e.workspace, &["standing"]).unwrap();
    assert_eq!(here["standing"].as_array().unwrap().len(), 1, "{here}");
    by_hand(&e, &e.workspace, &["standing", "--end", "s1"]).unwrap();
    let notice = prompt(&e, "p3", "next");
    assert!(!notice.contains("Standing requests"), "{notice}");
}

#[test]
fn a_long_list_of_requests_leaves_the_checks_due_in_every_message_and_in_the_first_notice() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let long = |n: usize| format!("request {n:02} {}", "word ".repeat(56));
    for n in 0..12 {
        let words = long(n);
        let mut added = vec!["standing", "--add", words.trim()];
        if n % 2 == 0 {
            added.push("--every-course");
        }
        by_hand(&e, &e.workspace, &added).unwrap();
    }
    study(&e, 1, &[("pairs", "wrong"), ("triples", "wrong")]);
    stop(&e, "p3", "Not quite.");
    turn_after(&e, "p4");
    let notice = prompt(&e, "p5", "next");
    for kept in [
        "request 11",
        "older, listed when the conversation began",
        "check is due",
        "Open task: pairs",
    ] {
        assert!(notice.contains(kept), "{kept:?} is not in {notice}");
    }
    assert!(!notice.contains("Left out"), "{notice}");
    assert!(notice.len() <= 1_536, "{}", notice.len());

    let input = json!({"session_id": THREAD, "cwd": e.workspace, "hook_event_name": "SessionStart", "source": "compact"});
    let output = run_hook_off(&e, "session-start", input);
    assert!(output.status.success(), "{output:?}");
    let first = v2::context(&output);
    for kept in [
        "request 11",
        "Worked on this sitting",
        "- pairs",
        "- triples",
        "Ask-again list: 2 items",
        "- s5 \"request 09",
        "- e5 \"request 08",
        "- s2 \"request 03",
    ] {
        assert!(first.contains(kept), "{kept:?} is not in {first}");
    }
    assert!(first.encode_utf16().count() <= 10_000);

    let told = by_hand(&e, &e.workspace, &["standing"]).unwrap();
    assert_eq!(told["standing"].as_array().unwrap().len(), 12);
}

fn turn_after(e: &TestEnvironment, id: &str) {
    prompt(e, id, "another one please");
    turn(
        e,
        json!({"message": "talk", "reply": {"explained": [], "task": {"ref": "pairs", "items": ["pairs"], "posed": "as_source"}}}),
    );
    stop(e, id, "Try this one.");
}
