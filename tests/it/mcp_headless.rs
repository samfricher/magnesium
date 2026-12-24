use serde_json::{Value, json};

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
    assert_eq!(
        names,
        [
            "context",
            "search_sources",
            "sources",
            "course_map",
            "turn",
            "record",
            "compute"
        ]
    );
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn compute_does_the_sums_and_cannot_read_the_study_folder() {
    let e = TestEnvironment::study();
    let mut c = client(&e);
    let sum = "import math\nprint(math.factorial(6), equiv('1/2 + 1/3', '5/6'))\n";
    let done = c.call_value(2, "compute", json!({"code": sum}));
    assert_eq!(done["stdout"], "720 True\n", "{done}");
    let read = format!("print(open({:?}).read())", e.control("config.toml"));
    let blocked = c.call_value(3, "compute", json!({"code": read}));
    assert_eq!(blocked["ok"], false, "{blocked}");
    assert!(
        blocked["stderr"].to_string().contains("PermissionError"),
        "{blocked}"
    );
    c.close_cleanly();
}

#[test]
fn a_problem_the_tutor_or_the_planner_reports_goes_to_its_own_file_and_not_to_the_record() {
    let e = TestEnvironment::study();
    let mut c = client(&e);
    let talk = json!({"message": "talk", "learner_text": "the slides?", "problem": "no text in week4.pdf"});
    c.call_value(2, "turn", talk);
    let wrong =
        json!({"message": "talk", "dispute": [{"item": " "}], "problem": "turn refused a dispute"});
    let refused = c.request(3, "tools/call", json!({"name": "turn", "arguments": wrong}));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    c.call_value(
        4,
        "course_map",
        json!({"action": "inventory", "problem": "a page is a scan"}),
    );
    c.close_cleanly();
    let kept: Vec<String> = std::fs::read_to_string(e.control("problems.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            let line: Value = serde_json::from_str(line).unwrap();
            format!("{}: {}", line["from"], line["problem"]).replace('"', "")
        })
        .collect();
    assert_eq!(
        kept,
        [
            "tutor: no text in week4.pdf",
            "tutor: turn refused a dispute",
            "planner: a page is a scan",
        ]
    );
    let recorded = v2::rows(&e, "SELECT record_json FROM turns").concat();
    assert!(!recorded.concat().contains("week4"), "{recorded:?}");
    assert_eq!(e.json(&["digest"])["problems"]["count"], 3);
}

#[test]
fn nothing_that_only_reads_changes_the_record() {
    let e = TestEnvironment::study();
    lessons::map(&e, "m", "Midterm", &[("d1", "sign of b")]);
    lessons::study(&e, 1, &[("task.d1", "right")]);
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
