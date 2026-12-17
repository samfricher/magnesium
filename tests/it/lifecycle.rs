use crate::support::mcp::McpClient;
use crate::support::v2::*;
use crate::support::{TestEnvironment, old_store, run_hook};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[test]
fn inactive_hooks_leave_no_workspace_trace() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    for (command, event, extra) in [
        ("session-start", "SessionStart", json!({"source":"startup"})),
        ("session-start", "SessionStart", json!({"source":"compact"})),
        ("session-end", "SessionEnd", json!({"reason":"other"})),
    ] {
        let mut input = json!({"session_id":"thread","cwd":e.workspace,"hook_event_name":event});
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let out = run_hook(&e, command, input);
        assert!(out.status.success());
        assert!(out.stdout.is_empty());
    }
    assert!(!e.workspace.join(crate::support::CONTROL_DIR).exists());
}
#[test]
fn startup_never_scans_subject_sources_and_reports_bounded_refresh_notice() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    for n in 0..128 {
        std::fs::write(
            e.workspace.join(format!("source-{n}.md")),
            "PRIVATE_SOURCE_SENTINEL".repeat(100),
        )
        .unwrap();
    }
    let index = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("index/source-search.sqlite");
    let before = std::fs::read(&index).ok();
    let out = run_hook(
        &e,
        "session-start",
        json!({"session_id":"thread","cwd":e.workspace,"hook_event_name":"SessionStart","source":"startup"}),
    );
    let notice = context(&out);
    assert!(notice.len() < 2048, "{notice}");
    assert!(!notice.contains("PRIVATE_SOURCE_SENTINEL"));
    assert_eq!(std::fs::read(index).ok(), before);
    assert_eq!(count(&e, "messages"), 0);
}
#[test]
fn compact_and_session_end_preserve_kept_messages_and_record_no_turn() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    start(&e, "claude", "thread");
    prompt(
        &e,
        "claude",
        "thread",
        Some("turn"),
        "I distinguish fixed coefficients from x.",
    );
    for (command, event, extra) in [
        ("session-start", "SessionStart", json!({"source":"compact"})),
        ("session-end", "SessionEnd", json!({"reason":"other"})),
    ] {
        let mut input = json!({"session_id":"thread","cwd":e.workspace,"hook_event_name":event});
        input
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(run_hook(&e, command, input).status.success());
    }
    assert_eq!(count(&e, "messages"), 2);
    assert_eq!(count(&e, "turns"), 0);
    let notice = context(&prompt(
        &e,
        "claude",
        "thread",
        Some("next"),
        "What is the next step?",
    ));
    assert!(notice.contains("call turn once"), "{notice}");
    assert_eq!(count(&e, "messages"), 3);
}
#[test]
fn malformed_hook_fails_open_and_reports_content_free_diagnostic() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    let out = run_hook(
        &e,
        "user-prompt-submit",
        json!({"malformed":"PRIVATE_INVALID_PROMPT"}),
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty());
    let info = e.command().args(["info", "--json"]).output().unwrap();
    let text = String::from_utf8_lossy(&info.stdout);
    assert!(!text.contains("PRIVATE_INVALID_PROMPT"));
    assert!(text.contains("InputReadDecode"));
}
#[test]
fn mcp_discards_oversized_frame_then_handles_queued_requests_and_shutdown() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    let mut client = McpClient::spawn(&e, true);
    client
        .stdin
        .write_all(&vec![b'x'; 4 * 1024 * 1024 + 1])
        .unwrap();
    client.stdin.write_all(b"\n").unwrap();
    client.stdin.flush().unwrap();
    let mut line = String::new();
    client.stdout.read_line(&mut line).unwrap();
    let refused: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(refused["error"]["code"], -32600, "{refused}");
    let init = client.initialize();
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    let listed = client.request(2, "tools/list", json!({}));
    let names: BTreeSet<_> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "context",
            "search_sources",
            "sources",
            "course_map",
            "turn",
            "record",
            "compute"
        ])
    );
    for id in 100..164 {
        serde_json::to_writer(&mut client.stdin,&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"context","arguments":{"action":"instructions","host":"claude","stage":"lesson"}}})).unwrap();
        client.stdin.write_all(b"\n").unwrap();
    }
    client.stdin.flush().unwrap();
    let mut remaining: BTreeSet<u64> = (100..164).collect();
    while !remaining.is_empty() {
        let mut line = String::new();
        client.stdout.read_line(&mut line).unwrap();
        let value: Value = serde_json::from_str(&line).unwrap();
        assert!(remaining.remove(&value["id"].as_u64().unwrap()));
        assert_ne!(value["result"]["isError"], true);
    }
    client.close_cleanly();
}

fn the_hooks_of_one_turn(e: &TestEnvironment, turn: &str) -> Vec<(&'static str, Duration)> {
    let told: Value =
        serde_json::from_str(include_str!("../../claude-plugin/hooks/hooks.json")).unwrap();
    [
        ("session-start", "SessionStart", json!({"source": "resume"})),
        (
            "user-prompt-submit",
            "UserPromptSubmit",
            json!({"prompt_id": turn, "prompt": format!("my answer to {turn}")}),
        ),
        (
            "stop",
            "Stop",
            json!({"prompt_id": turn, "stop_hook_active": false, "last_assistant_message": format!("reply to {turn}")}),
        ),
        ("session-end", "SessionEnd", json!({"reason": "other"})),
    ]
    .into_iter()
    .map(|(command, event, fields)| {
        let mut input =
            json!({"session_id": "lesson", "cwd": e.workspace, "hook_event_name": event});
        input
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        let started = Instant::now();
        assert!(run_hook(e, command, input).status.success());
        let took = started.elapsed();
        let limit = told["hooks"][event][0]["hooks"][0]["timeout"]
            .as_u64()
            .unwrap();
        assert!(took < Duration::from_secs(limit), "{event} took {took:?}");
        (event, took)
    })
    .collect()
}

fn locked(path: PathBuf) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
    conn
}

fn a_lesson_with_a_map() -> TestEnvironment {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    start(&e, "claude", "lesson");
    tool(
        &e,
        "claude",
        "lesson",
        "course_map",
        json!({"action": "write", "target": "m", "facts": {"label": "Midterm", "at": "2999-01-02 09:00"},
               "items": [{"kind": "idea", "title": "Standard error of a mean", "ref": "se"}],
               "scope": [{"ref": "outline.se", "state": "in"}]}),
    );
    e
}

#[test]
fn an_older_store_that_stays_locked_holds_no_hook_up_and_loses_no_message() {
    let e = a_lesson_with_a_map();
    old_store::message(&e, "old-1", "learner", "said before");
    let writing = locked(old_store::path(&e));
    for (event, took) in the_hooks_of_one_turn(&e, "one") {
        assert!(took < Duration::from_secs(4), "{event} took {took:?}");
    }
    assert!(old_store::path(&e).exists());
    assert_eq!(count(&e, "messages"), 3);
    drop(writing);
    the_hooks_of_one_turn(&e, "two");
    assert!(!old_store::path(&e).exists());
    assert_eq!(count(&e, "messages"), 6);
}

#[test]
fn every_hook_ends_within_its_limit_while_every_store_of_the_folder_is_locked() {
    let e = a_lesson_with_a_map();
    old_store::message(&e, "old-1", "learner", "said before");
    let control = e.workspace.join(crate::support::CONTROL_DIR);
    let locks: Vec<_> = [
        "state.sqlite",
        "record.sqlite",
        "sittings.sqlite",
        "map.sqlite",
    ]
    .into_iter()
    .map(|name| {
        assert!(control.join(name).exists(), "{name}");
        locked(control.join(name))
    })
    .collect();
    let took = the_hooks_of_one_turn(&e, "one");
    drop(locks);
    assert_eq!(count(&e, "messages"), 1, "{took:?}");
    the_hooks_of_one_turn(&e, "two");
    assert_eq!(count(&e, "messages"), 4);
}
