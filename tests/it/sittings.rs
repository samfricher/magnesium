use crate::support::{TestEnvironment, lessons, run_hook_with_host_flag, v2};
use rusqlite::Connection;
use serde_json::json;

const HOUR_MS: i64 = 60 * 60 * 1000;

fn sittings(e: &TestEnvironment) -> Connection {
    Connection::open(e.workspace.join(".magnesium/sittings.sqlite")).unwrap()
}

#[test]
fn a_message_after_three_hours_begins_a_sitting_even_when_the_stop_hook_carries_no_reply_text() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "conv");
    v2::prompt(&e, "claude", "conv", Some("p-2"), "b is 7");
    let count = || -> i64 {
        sittings(&e)
            .query_row("SELECT count(*) FROM sittings", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(), 1);
    sittings(&e)
        .execute(
            "UPDATE meta SET last_learner_ms=last_learner_ms-?1",
            [4 * HOUR_MS],
        )
        .unwrap();
    v2::prompt(&e, "claude", "conv", Some("p-3"), "hello again");
    let no_reply = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"Stop","prompt_id":"p-3","stop_hook_active":false});
    let output = run_hook_with_host_flag(&e, &e.workspace, "stop", no_reply, "claude");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(count(), 2);
    assert!(!e.workspace.join(".magnesium/sittings.log").exists());
}

#[test]
fn served_instructions_open_each_sitting_with_what_is_due_and_let_the_learner_stop() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let lesson = v2::tool(
        &e,
        "claude",
        "served",
        "context",
        json!({"action":"instructions","host":"claude","stage":"lesson"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_owned();
    for text in [
        "Honest marking.",
        "The first turn gives one line, in order",
        "a wish to stop review checks never drops it",
        "The learner's word wins at once",
        "end_sitting",
        "just_checks",
    ] {
        assert!(lesson.contains(text), "{text}");
    }
    assert!(!lesson.contains("An overdue item is a suggestion, not an obligation."));
}

#[test]
fn what_an_earlier_version_had_due_is_posed_by_nothing_now() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    crate::support::old_store::answer(
        &e,
        "o1",
        "sign of b",
        "Solve x² − 7x + 10 = 0",
        "wrong",
        false,
    );
    let notice = lessons::prompt(&e, "p-1", "/magnesium:learn carry on");
    assert!(notice.contains("call turn"), "{notice}");
    let turned = lessons::turn(&e, json!({"message": "talk"}));
    assert!(!turned.to_string().contains("sign of b"), "{turned}");
    assert_eq!(v2::count(&e, "earlier_answers"), 1);
}
