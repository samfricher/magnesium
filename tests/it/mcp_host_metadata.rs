use crate::support::{
    TestEnvironment,
    mcp::{McpClient, write_message},
    test_binary, v2,
};
use serde_json::{Value, json};
use std::io::BufReader;
use std::process::Stdio;

fn client(e: &TestEnvironment, name: &str, variables: &[(&str, &str)]) -> McpClient {
    let mut command = e.command_with(test_binary(), &e.workspace);
    for (name, value) in variables {
        command.env(name, value);
    }
    let mut child = command
        .args([
            "_internal",
            "mcp-server",
            "--plugin-version",
            env!("CARGO_PKG_VERSION"),
            "--adapter-protocol-version",
            "2",
            "--host-kind",
            "claude",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut c = McpClient {
        child,
        stdin,
        stdout,
    };
    c.request(
        1,
        "initialize",
        json!({
            "protocolVersion":"2025-11-25", "capabilities":{},
            "clientInfo":{"name":name,"version":"test"}
        }),
    );
    write_message(
        &mut c.stdin,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    );
    c
}

fn call(c: &mut McpClient, id: u64, tool: &str, arguments: Value, meta: Option<Value>) -> Value {
    let mut params = json!({"name":tool,"arguments":arguments});
    if let Some(meta) = meta {
        params["_meta"] = meta;
    }
    c.request(id, "tools/call", params)
}

fn result(response: Value) -> Value {
    assert_ne!(response["result"]["isError"], true, "{response}");
    serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn talk(c: &mut McpClient, id: u64, said: &str, meta: Option<Value>) -> Value {
    result(call(
        c,
        id,
        "turn",
        json!({"message":"talk","learner_text":said}),
        meta,
    ))
}

#[test]
fn each_conversations_server_binds_native_tickets_to_its_own_session() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for (index, thread) in ["monday", "tuesday"].into_iter().enumerate() {
        let text = format!("Teach me the meaning of b on {thread}.");
        let notice = v2::context(&v2::prompt(&e, "claude", thread, Some("first-turn"), &text));
        let payload = json!({"message":"talk","ticket":v2::ticket(&notice),"learner_text":text});
        let elsewhere = ["tuesday", "monday"][index];
        let mut other = client(&e, "claude-code", &[("CLAUDE_CODE_SESSION_ID", elsewhere)]);
        let refused = call(&mut other, 5, "turn", payload.clone(), None);
        assert_eq!(refused["result"]["isError"], true, "{refused}");
        assert!(refused.to_string().contains("invalid_native_capture"));
        other.close_cleanly();
        let mut c = client(&e, "claude-code", &[("CLAUDE_CODE_SESSION_ID", thread)]);
        let id = 10 + index as u64 * 10;
        let receipt = result(call(&mut c, id, "turn", payload.clone(), None));
        let replay = result(call(&mut c, id + 1, "turn", payload, None));
        assert_eq!(receipt["turn"], replay["turn"]);
        c.close_cleanly();
    }
    let mut c = client(&e, "claude-code", &[]);
    talk(&mut c, 40, "From no conversation.", None);
    c.close_cleanly();
    let kept = v2::rows(
        &e,
        "SELECT m.host_kind, m.host_thread_id, m.origin, t.thread = m.host_kind || ':' || m.host_thread_id
           FROM messages m JOIN turns t ON t.learner_event = m.event_id ORDER BY m.message_no",
    );
    assert_eq!(
        kept[..2],
        [
            ["claude", "magnesium-h1:claude:monday", "host_observed", "1"],
            [
                "claude",
                "magnesium-h1:claude:tuesday",
                "host_observed",
                "1"
            ],
        ]
        .map(|row| row.map(str::to_owned).to_vec())
    );
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert_eq!(
        (kept[2][0].as_str(), kept[2][2].as_str()),
        ("tool_only", "model_reported")
    );
}

#[test]
fn call_metadata_and_tool_arguments_cannot_choose_the_host_identity() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let mut c = client(
        &e,
        "claude-code",
        &[("CLAUDE_CODE_SESSION_ID", "process-thread")],
    );
    for (index, thread) in [
        json!("other-thread"),
        json!(12),
        json!(""),
        json!("invalid:thread"),
    ]
    .into_iter()
    .enumerate()
    {
        let said = format!("message {index}");
        talk(
            &mut c,
            10 + index as u64,
            &said,
            Some(json!({"threadId":thread})),
        );
    }
    talk(&mut c, 21, "no metadata", None);
    let own = [["magnesium-h1:claude:process-thread".to_owned()].to_vec()];
    let threads = "SELECT DISTINCT host_thread_id FROM messages";
    assert_eq!(v2::rows(&e, threads), own);
    let before = v2::count(&e, "turns");
    let spoof = call(
        &mut c,
        22,
        "turn",
        json!({"message":"talk","threadId":"other-thread","learner_text":"Rejected spoof"}),
        Some(json!({"threadId":"process-thread"})),
    );
    assert_eq!(spoof["result"]["isError"], true, "{spoof}");
    assert!(spoof.to_string().contains("threadId"), "{spoof}");
    assert_eq!(v2::count(&e, "turns"), before);
    assert_eq!(v2::rows(&e, threads), own);
    c.close_cleanly();
}

#[test]
fn call_metadata_is_not_a_native_identity_without_the_session_environment() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let mut c = client(&e, "other-client", &[]);
    talk(&mut c, 2, "one", Some(json!({"threadId":"pretend-native"})));
    talk(
        &mut c,
        3,
        "two",
        Some(json!({"threadId":"different-native"})),
    );
    let kept = v2::rows(
        &e,
        "SELECT DISTINCT host_kind, host_thread_id FROM messages",
    );
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0][0], "tool_only");
    assert!(!kept[0][1].contains("native"), "{kept:?}");
    c.close_cleanly();
}

#[test]
fn incompatible_plugin_version_gives_a_recovery_that_names_the_refresh() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let mut child = e
        .command_with(test_binary(), &e.workspace)
        .args([
            "_internal",
            "mcp-server",
            "--plugin-version",
            "0.0.1",
            "--adapter-protocol-version",
            "2",
            "--host-kind",
            "claude",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let mut c = McpClient {
        child,
        stdin,
        stdout,
    };
    c.request(
        1,
        "initialize",
        json!({
            "protocolVersion":"2025-11-25", "capabilities":{},
            "clientInfo":{"name":"stale-plugin","version":"test"}
        }),
    );
    write_message(
        &mut c.stdin,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    );
    let response = call(
        &mut c,
        2,
        "context",
        json!({"action":"instructions","host":"claude","stage":"lesson"}),
        None,
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    let body: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["outcome"], "incompatible_adapter", "{body}");
    assert_eq!(body["observed"]["plugin_version"], "0.0.1", "{body}");
    let recovery = body["recovery"].as_str().unwrap();
    assert!(recovery.contains("magnesium init"), "{recovery}");
    c.close_cleanly();
}
