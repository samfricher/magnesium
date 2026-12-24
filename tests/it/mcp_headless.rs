use serde_json::json;

use crate::support::lesson::{marked, with};
use crate::support::mcp::{McpClient, read_message, write_message};
use crate::support::snapshot::{DatabaseSnapshot, RECORD_TABLES};
use crate::support::{TestEnvironment, lessons, v2};

fn client(e: &TestEnvironment) -> McpClient {
    let mut client = McpClient::spawn(e, true);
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
    for (method, params) in [
        ("resources/read", json!({"uri": "file:///lesson.md"})),
        (
            "tools/call",
            json!({"name": "learning_step", "arguments": {}}),
        ),
    ] {
        write_message(
            &mut c.stdin,
            &json!({"jsonrpc": "2.0", "id": 4, "method": method, "params": params}),
        );
        let answer = read_message(&mut c.stdout);
        assert!(
            answer["error"].is_object() || answer["result"]["isError"] == true,
            "{answer}"
        );
    }
    c.close_cleanly();
}

#[test]
fn nothing_that_only_reads_changes_the_record() {
    let e = TestEnvironment::study();
    lessons::map(&e, "m", "Midterm", &[("d1", "sign of b")]);
    lessons::prompt(&e, "p1", "/magnesium:learn is b 7?");
    let posed = json!({"posed": "as_source"});
    let answers = [with(marked("task.d1", "right"), posed)];
    lessons::turn(&e, json!({"message": "answer", "answers": answers}));
    let state = || DatabaseSnapshot::capture(&e.control("record.sqlite"), RECORD_TABLES).unwrap();
    let before = state();
    for arguments in [
        &["info", "--json"][..],
        &["digest"],
        &["lesson", "--json"],
        &["closing", "--json"],
    ] {
        e.json(arguments);
        assert_eq!(state(), before, "{arguments:?}");
    }
    let count = json!({"action": "query", "sql": "SELECT count(*) AS messages FROM messages"});
    let asked = v2::tool(&e, "claude", "thread", "record", count.clone());
    let mut c = client(&e);
    assert_eq!(c.call_value(2, "record", count), asked);
    c.close_cleanly();
    for sql in [
        "DELETE FROM messages",
        "UPDATE messages SET text = 'x'",
        "INSERT INTO threads(thread, opened_ms) VALUES('claude:y', 1)",
    ] {
        let asked = json!({"action": "query", "sql": sql});
        let refused = v2::tool_output(&e, "claude", "thread", "record", asked);
        assert!(!refused.status.success(), "{sql}: {refused:?}");
    }
    assert_eq!(state(), before);
}
