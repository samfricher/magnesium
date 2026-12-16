use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, v2::*};
use serde_json::json;

#[test]
fn the_context_tool_serves_each_stage_it_advertises_and_the_old_tools_are_gone() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    let mut client = McpClient::spawn_with_env(
        &e,
        true,
        &[
            ("CLAUDE_CODE_SESSION_ID", "read-surface"),
            ("MAGNESIUM_SURFACE", "window"),
        ],
    );
    client.initialize();
    let listed = client.request(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let context_schema =
        tools.iter().find(|t| t["name"] == "context").unwrap()["inputSchema"].to_string();
    for (at, stage) in ["lesson", "window", "window_engine", "planning"]
        .into_iter()
        .enumerate()
    {
        assert!(context_schema.contains(stage), "missing {stage}");
        let served = client.call_value(
            10 + at as u64,
            "context",
            json!({"action":"instructions","host":"claude","stage":stage}),
        );
        assert_eq!(served["status"], "served", "{served}");
        assert!(
            served["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty()),
            "{served}"
        );
    }
    for (at, gone) in ["learning_step", "memory"].into_iter().enumerate() {
        assert!(!tools.iter().any(|t| t["name"] == gone), "{gone}");
        let refused = client.request(
            30 + at as u64,
            "tools/call",
            json!({"name": gone, "arguments": {}}),
        );
        assert!(
            refused.get("error").is_some() || refused["result"]["isError"] == true,
            "{refused}"
        );
    }
    client.close_cleanly();
    assert_eq!(count(&e, "messages"), 0);
}

#[test]
fn typed_source_prefix_and_original_anchor_contract_match_the_live_schema() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    init(&e);
    for dir in ["inside", "outside"] {
        std::fs::create_dir(e.workspace.join(dir)).unwrap();
        std::fs::write(
            e.workspace.join(dir).join("equation.md"),
            "orbitconstant: b ≠ x; a fixed coefficient is not the unknown.\n",
        )
        .unwrap();
    }
    let mut client = McpClient::spawn(&e, true);
    client.initialize();
    let listed = client.request(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let schema = &tools
        .iter()
        .find(|t| t["name"] == "search_sources")
        .unwrap()["inputSchema"];
    assert!(schema["properties"].get("path_prefix").is_some());
    assert_eq!(schema["additionalProperties"], false);
    crate::support::sources::prepare_text_fixture(
        &e,
        &mut client,
        1000,
        "inside/equation.md",
        "orbitconstant: b ≠ x; a fixed coefficient is not the unknown.\n",
    );
    crate::support::sources::prepare_text_fixture(
        &e,
        &mut client,
        2000,
        "outside/equation.md",
        "orbitconstant: b ≠ x; a fixed coefficient is not the unknown.\n",
    );
    let found = client.call_value(
        3,
        "search_sources",
        json!({"query":"orbitconstant","path_prefix":"inside","limit":8}),
    );
    let hits = found["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(
        hits.iter()
            .all(|h| h["path"].as_str().unwrap().starts_with("inside/"))
    );
    let h = &hits[0];
    let original=client.call_value(4,"sources",json!({"action":"inspect","path":h["path"],"content_sha256":h["content_sha256"],"anchor_kind":h["anchor_kind"],"anchor_start":h["anchor_start"],"anchor_end":h["anchor_end"]}));
    assert!(
        original["original"]["text"]
            .as_str()
            .unwrap()
            .contains("b ≠ x")
    );
    client.close_cleanly();
    assert_eq!(count(&e, "messages"), 0);
}
