use serde_json::json;

use crate::support::TestEnvironment;
use crate::support::mcp::McpClient;

fn client(e: &TestEnvironment) -> McpClient {
    let mut client = McpClient::spawn(e, &[]);
    client.initialize();
    client
}

#[test]
fn the_server_offers_its_seven_tools_and_each_stage_of_guidance_and_nothing_else() {
    let e = TestEnvironment::study();
    let mut c = client(&e);
    let listed = c.request(2, "tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let seven = "context search_sources sources course_map turn record compute";
    assert_eq!(names.join(" "), seven);
    assert!(listed.to_string().len() < 27_000, "the tools cost too much");
    for tool in tools {
        let writes = ["course_map", "turn", "compute"].contains(&tool["name"].as_str().unwrap());
        assert_eq!(tool["annotations"]["readOnlyHint"], !writes, "{tool}");
        let shown = ["turn", "compute"].contains(&tool["name"].as_str().unwrap());
        assert_eq!(tool.get("outputSchema").is_some(), shown, "{tool}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
    for stage in ["lesson", "window", "planning"] {
        let served = c.call_value(3, "context", json!({"host": "claude", "stage": stage}));
        assert_eq!(served["status"], "served", "{stage}: {served}");
        assert!(served["text"].as_str().is_some_and(|text| text.len() > 500));
    }
    if cfg!(unix) {
        let sum = c.call_value(3, "compute", json!({"code": "print(equiv('1/2', '0.5'))"}));
        assert_eq!(sum["stdout"], "True\n", "{sum}");
    }
    c.close_cleanly();
}
