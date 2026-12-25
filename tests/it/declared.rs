use crate::support::lesson::Lesson;
use crate::support::mcp::{McpClient, fits_output_schema};
use serde_json::{Value, json};

#[test]
fn what_turn_and_compute_answer_fits_the_shape_they_declare() {
    let l = Lesson::new();
    l.says("/magnesium:learn means");
    let mut client = McpClient::spawn_claude(&l.e, &[("CLAUDE_CODE_SESSION_ID", "lesson")]);
    client.initialize();
    let listed = client.request(2, "tools/list", json!({}))["result"]["tools"].take();
    let tools = listed.as_array().unwrap();
    let declares: Vec<&Value> = tools
        .iter()
        .filter(|tool| !tool["outputSchema"].is_null())
        .collect();
    assert_eq!(declares.len(), 2, "turn and compute");
    let task = json!({"ref": "q", "items": ["mean"], "posed": "as_source"});
    let turn = json!({"message": "talk", "reply": {"explained": [{"item": "mode", "form": ""}], "task": task}});
    for (tool, arguments) in declares
        .into_iter()
        .zip([turn, json!({"code": "print(6 * 7)"})])
    {
        let called = client.request(
            3,
            "tools/call",
            json!({"name": tool["name"], "arguments": arguments}),
        );
        let text = called["result"]["content"][0]["text"].as_str().unwrap();
        let told: Value = serde_json::from_str(text).unwrap();
        assert_eq!(called["result"]["structuredContent"], told);
        fits_output_schema(&tool["outputSchema"], &told).unwrap();
    }
}
