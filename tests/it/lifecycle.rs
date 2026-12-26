use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::support::mcp::{McpClient, read_message, write_message};
use crate::support::{TestEnvironment, lessons, repo_root, run_hook, v2};

fn hooks_of_one_turn(turn: &str) -> [(&'static str, Value); 4] {
    let said = format!("reply to {turn}");
    [
        ("SessionStart", json!({"source": "resume"})),
        (
            "UserPromptSubmit",
            json!({"prompt_id": turn, "prompt": "my answer"}),
        ),
        (
            "Stop",
            json!({"prompt_id": turn, "stop_hook_active": false, "last_assistant_message": said}),
        ),
        ("SessionEnd", json!({"reason": "clear"})),
    ]
}

#[test]
fn hooks_leave_no_trace_outside_a_study_folder_and_never_fail_in_one() {
    let e = TestEnvironment::new();
    for (event, mut input) in hooks_of_one_turn("p1") {
        input["session_id"] = json!("lesson");
        let output = run_hook(&e, event, input);
        assert!(
            output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
    }
    assert!(!e.control("").exists());
    v2::init(&e);
    let broken = run_hook(
        &e,
        "UserPromptSubmit",
        json!({"malformed": "PRIVATE_PROMPT"}),
    );
    assert!(
        broken.status.success() && broken.stdout.is_empty(),
        "{broken:?}"
    );
    let info = e.json(&["info", "--json"]).to_string();
    assert!(info.contains("InputReadDecode"), "{info}");
    assert!(!info.contains("PRIVATE_PROMPT"), "{info}");
}

#[test]
fn every_hook_ends_within_its_limit_while_every_store_of_the_folder_is_locked() {
    let e = TestEnvironment::study();
    v2::start(&e, "lesson");
    lessons::map(&e);
    let plugin: Value = serde_json::from_slice(
        &std::fs::read(repo_root().join("claude-plugin/hooks/hooks.json")).unwrap(),
    )
    .unwrap();
    let send = |event: &str, mut input: Value| {
        input["session_id"] = json!("lesson");
        let started = Instant::now();
        assert!(run_hook(&e, event, input).status.success());
        let limit = plugin["hooks"][event][0]["hooks"][0]["timeout"]
            .as_u64()
            .unwrap();
        let took = started.elapsed();
        assert!(took < Duration::from_secs(limit), "{event} took {took:?}");
    };
    let locks = ["record.sqlite", "sittings.sqlite", "map.sqlite"].map(|name| {
        assert!(e.control(name).exists(), "{name}");
        let conn = rusqlite::Connection::open(e.control(name)).unwrap();
        conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
        conn
    });
    let [start, prompt, stop, end] = hooks_of_one_turn("one");
    std::thread::scope(|scope| {
        for (event, input) in [start, prompt, stop] {
            scope.spawn(|| send(event, input));
        }
    });
    send(end.0, end.1);
    drop(locks);
    assert_eq!(v2::count(&e, "messages"), 1);
    for (event, input) in hooks_of_one_turn("two") {
        send(event, input);
    }
    assert_eq!(v2::count(&e, "messages"), 3);
}

#[test]
fn the_server_outlives_a_line_it_cannot_read_and_answers_every_request_sent_at_once() {
    let e = TestEnvironment::study();
    let mut client = McpClient::spawn(&e, &[]);
    client.stdin.write_all(b"{not a message\n").unwrap();
    client.initialize();
    for id in 100..164 {
        let call = json!({"name": "context", "arguments": {"stage": "lesson"}});
        write_message(
            &mut client.stdin,
            &json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": call}),
        );
    }
    let mut answered: Vec<u64> = (100..164)
        .map(|_| {
            let answer = read_message(&mut client.stdout);
            assert_ne!(answer["result"]["isError"], true, "{answer}");
            answer["id"].as_u64().unwrap()
        })
        .collect();
    answered.sort_unstable();
    assert_eq!(answered, Vec::from_iter(100..164));
    client.close_cleanly();
}
