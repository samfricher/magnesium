use crate::support::{
    TestEnvironment, clock, magnesium_version, run_hook_with_host_flag, test_binary, v2,
};
use serde_json::{Value, json};
use std::io::Write;
use std::process::Stdio;

const THREAD: &str = "conv";

fn answer(e: &TestEnvironment, id: &str, text: &str, attempt: Value) -> Value {
    let input = json!({"session_id":THREAD,"cwd":e.workspace,"hook_event_name":"UserPromptSubmit","prompt_id":id,"prompt":text});
    let notice = v2::context(&run_hook_with_host_flag(
        e,
        &e.workspace,
        "user-prompt-submit",
        input,
        "claude",
    ));
    let event = notice
        .split_once("current event ")
        .unwrap()
        .1
        .split(['.', ' '])
        .next()
        .unwrap()
        .to_owned();
    let value = v2::tool(
        e,
        "claude",
        THREAD,
        "learning_step",
        json!({"schema":"learner-model/v2","action":"update","request_id":id,
            "observations":[{"client_ref":"work","kind":"learner_work","description":"The learner's turn.",
                "events":[{"event_id":event,"role":"learner_response"}],"attempt":attempt}]}),
    );
    assert_eq!(value["update_status"], "committed", "{value}");
    value
}

fn progress(e: &TestEnvironment) -> Value {
    let output = e.command().args(["progress", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn post_tool_use(e: &TestEnvironment, tool: &str, result: &Value, surface: Option<&str>) -> String {
    let input = json!({"session_id":THREAD,"cwd":e.workspace,"hook_event_name":"PostToolUse",
        "tool_name":tool,"tool_input":{},"tool_response":[{"type":"text","text":result.to_string()}]});
    let mut command = e.command_with(test_binary(), &e.workspace);
    command.args([
        "_internal",
        "hook",
        "post-tool-use",
        "--plugin-version",
        magnesium_version(),
        "--adapter-protocol-version",
        "2",
        "--host-kind",
        "claude",
    ]);
    if let Some(surface) = surface {
        command.env("MAGNESIUM_SURFACE", surface);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

const LEARNING_STEP: &str = "mcp__plugin_magnesium_magnesium__learning_step";

#[test]
fn a_pass_after_a_miss_the_older_way_carries_its_receipt_to_the_terminal_and_not_to_the_record() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", THREAD);
    answer(
        &e,
        "a-1",
        "b is 7",
        json!({"label":"sign of b","question":"In x² − 7x + 10 = 0, what is b?","first_try":"wrong","help":"none","cold":false}),
    );
    answer(
        &e,
        "a-2",
        "e^x",
        json!({"label":"integral of e^{-x}","question":"Integrate e^{-x}.","first_try":"wrong","help":"none","cold":false}),
    );
    clock::days_pass(&e.workspace, 3);
    let right = answer(
        &e,
        "a-3",
        "b is −5",
        json!({"label":"sign of b","question":"In x² − 5x + 6 = 0, what is b?","first_try":"right","help":"none","cold":true}),
    );
    let symbol = answer(
        &e,
        "a-4",
        "e^x + C",
        json!({"label":"integral of e^{x}","question":"Integrate e^{x}.","first_try":"right","help":"none","cold":true}),
    );
    let said: Value =
        serde_json::from_str(&post_tool_use(&e, LEARNING_STEP, &right, None)).unwrap();
    let text = said["systemMessage"].as_str().unwrap();
    assert!(
        text.starts_with("First of three days. Not right on "),
        "{text}"
    );
    assert!(
        text.ends_with(": sign of b. It held through the 3 days since you last answered it."),
        "{text}"
    );
    let printed = progress(&e);
    assert_eq!(
        printed["pass_receipts"],
        json!({}),
        "an answer kept the older way is no pass on the record: {printed}"
    );
    assert_eq!(printed["earlier"]["answers"], 4, "{printed}");
    assert_eq!(post_tool_use(&e, LEARNING_STEP, &symbol, None), "");
    assert_eq!(post_tool_use(&e, LEARNING_STEP, &right, Some("window")), "");
}

#[test]
fn no_magnesium_tool_ends_the_turn() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", THREAD);
    for surface in [None, Some("window")] {
        assert_eq!(
            post_tool_use(
                &e,
                "mcp__plugin_magnesium_magnesium__reply",
                &json!({}),
                surface
            ),
            ""
        );
    }
}
