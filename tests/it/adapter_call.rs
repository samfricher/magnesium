use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, v2::*};
use serde_json::json;

#[test]
fn adapter_call_protocol_mismatch_fails_closed() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let output = e
        .command()
        .args([
            "adapter",
            "call",
            "context",
            "--protocol-version",
            "999",
            "--json-input",
            "{}",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!e.workspace.join(crate::support::CONTROL_DIR).exists());
}
#[test]
fn guidance_is_served_before_init_without_making_the_folder_a_study_folder() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let request = json!({"action":"instructions","host":"claude","stage":"lesson"});
    for tool in ["learning_step", "memory"] {
        let output = tool_output(&e, "claude", "thread", tool, json!({}));
        assert!(!output.status.success(), "{tool}: {output:?}");
    }
    let _ = tool_output(&e, "claude", "thread", "context", request.clone());
    assert!(!e.workspace.join(crate::support::CONTROL_DIR).exists());
    init(&e);
    let served = tool(&e, "claude", "thread", "context", request);
    assert_eq!(served["status"], "served", "{served}");
}
#[test]
fn a_refused_call_that_exits_before_its_input_is_written_still_reports_its_failure() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let mut child = spawn_call(&e, "claude", "thread", "learning_step", &[]);
    let stdin = child.stdin.take();
    assert!(!child.wait().unwrap().success());
    child.stdin = stdin;
    let output = feed(child, &json!({}));
    assert!(!output.status.success(), "{output:?}");
    assert!(!output.stderr.is_empty(), "{output:?}");
}
#[test]
fn cli_and_mcp_read_the_same_record_and_reading_writes_no_message() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    let request = json!({"action":"query","sql":"SELECT count(*) AS messages FROM messages"});
    let cli = tool(&e, "claude", "thread", "record", request.clone());
    let mut client = McpClient::spawn_with_env(&e, true, &[("CLAUDE_CODE_SESSION_ID", "thread")]);
    client.initialize();
    let mcp = client.call_value(2, "record", request);
    assert_eq!(cli, mcp);
    assert_eq!(count(&e, "messages"), 0);
    client.close_cleanly();
}
#[test]
fn source_search_remains_separate_and_reads_plain_sources() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    std::fs::write(
        e.workspace.join("algebra.md"),
        "A fixed coefficient is different from an unknown.",
    )
    .unwrap();
    crate::support::sources::prepare_text_fixture_separately(
        &e,
        "algebra.md",
        "A fixed coefficient is different from an unknown.",
    );
    let result = tool(
        &e,
        "claude",
        "thread",
        "search_sources",
        json!({"query":"coefficient","limit":4}),
    );
    assert!(
        result["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["path"] == "algebra.md")
    );
    assert_eq!(count(&e, "messages"), 0);
}
