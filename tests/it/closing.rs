use crate::support::lessons::{self, stop, stop_in, study, turn};
use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, run_hook_with_host_flag, v2};
use serde_json::{Value, json};

const RIGHT: &str = "roots of a factored quadratic";
const WRONG: &str = "sign of b in the quadratic formula";

fn folder() -> TestEnvironment {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    lessons::map(&e, "m", "Midterm", &[("d1", RIGHT), ("d2", WRONG)]);
    e
}

fn end(e: &TestEnvironment, id: &str, text: &str) -> Value {
    lessons::prompt(e, id, text);
    turn(e, json!({"message": "talk", "end_sitting": true}))
}

fn closing_json(e: &TestEnvironment) -> Value {
    let output = e.command().args(["closing", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn two_lines() -> Value {
    json!([
        format!("Earned today: a pass on {RIGHT}."),
        "Can count from tomorrow: roots of a factored… and 1 more.",
    ])
}

#[test]
fn a_sitting_the_learner_ends_shows_its_two_lines_once_under_the_reply() {
    let e = folder();
    study(&e, 1, &[("task.d1", "right"), ("task.d2", "wrong")]);
    assert_eq!(stop(&e, "p3", "Not quite."), json!({}));
    let lines = two_lines();
    let read = closing_json(&e);
    assert_eq!(read["closing"]["lines"], lines, "{read}");
    assert_eq!(read["closing"]["earned"], json!([RIGHT]), "{read}");
    assert!(read["sitting"]["ended_ms"].is_null(), "{read}");

    let ended = end(&e, "p4", "that's enough for today");
    assert!(ended["sitting_ended"].is_string(), "{ended}");
    let note = ended["closing"].as_str().unwrap();
    assert!(note.contains("Set no task"), "{note}");
    assert!(!note.contains(RIGHT), "{note}");

    let shown = stop(&e, "p4", "Good place to stop.");
    assert_eq!(
        shown["systemMessage"],
        lines
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        "{shown}"
    );
    lessons::prompt(&e, "p5", "one more thing");
    assert_eq!(stop(&e, "p5", "Go on."), json!({}));
    assert!(closing_json(&e)["sitting"]["ended_ms"].is_null());
    let text = e.command().arg("closing").output().unwrap();
    assert_eq!(
        String::from_utf8(text.stdout).unwrap(),
        format!(
            "{}\n{}\n",
            lines[0].as_str().unwrap(),
            lines[1].as_str().unwrap()
        )
    );
}

#[test]
fn a_sitting_with_no_marked_answer_ends_with_nothing() {
    let e = folder();
    lessons::prompt(&e, "p1", "/magnesium:learn quiz me");
    turn(&e, json!({"message": "talk"}));
    stop(&e, "p1", "What shall we start with?");
    assert!(closing_json(&e)["closing"].is_null());
    let ended = end(&e, "p2", "bye for now");
    assert!(ended["sitting_ended"].is_string(), "{ended}");
    assert!(ended.get("closing").is_none(), "{ended}");
    assert_eq!(stop(&e, "p2", "See you."), json!({}));
}

#[test]
fn a_wrong_answer_alone_names_only_the_day_it_can_count() {
    let e = folder();
    study(&e, 1, &[("task.d2", "wrong")]);
    end(&e, "p3", "stop, I'm done for now");
    assert_eq!(
        stop(&e, "p3", "Fine.")["systemMessage"],
        format!("Can count from tomorrow: {WRONG}.")
    );
    lessons::prompt(&e, "p4", "one more thing about b");
    assert!(
        closing_json(&e)["sitting"]["ended_ms"].is_null(),
        "the next message goes on with the sitting"
    );
}

#[test]
fn an_end_no_stop_hook_showed_is_set_aside_by_the_next_message() {
    let e = folder();
    study(&e, 1, &[("task.d1", "right")]);
    stop(&e, "p2", "Right.");
    end(&e, "p3", "that's it for today");
    lessons::prompt(&e, "p4", "actually, one more question");
    assert_eq!(stop(&e, "p4", "Go on."), json!({}));
    assert!(closing_json(&e)["sitting"]["ended_ms"].is_null());
}

#[test]
fn a_sitting_ended_twice_shows_its_lines_each_time_and_only_where_it_ended() {
    let e = folder();
    study(&e, 1, &[("task.d1", "right")]);
    stop(&e, "p2", "Right.");
    end(&e, "p3", "done for today");
    assert_eq!(stop_in(&e, "another", "b-1", "Fine."), json!({}));
    assert!(stop(&e, "p3", "Fine.")["systemMessage"].is_string());
    study(&e, 4, &[("task.d2", "wrong")]);
    assert_eq!(stop(&e, "p5", "Not quite."), json!({}));
    end(&e, "p6", "now I'm really done");
    let again = stop(&e, "p6", "Fine.");
    assert_eq!(
        again["systemMessage"],
        format!(
            "Earned today: a pass on {RIGHT}.\nCan count from tomorrow: roots of a factored… and 1 more."
        ),
        "{again}"
    );
}

#[test]
fn an_end_sent_with_the_answer_shows_that_answer_under_the_same_reply() {
    let e = folder();
    lessons::prompt(&e, "p1", "/magnesium:learn the next one");
    turn(
        &e,
        json!({"message": "talk", "reply": {"task": {"ref": "task.d1", "items": ["task.d1"], "posed": "as_source"}}}),
    );
    stop(&e, "p1", "Solve it.");
    lessons::prompt(&e, "p2", "x is 2 or 5, and that's me done");
    let ended = turn(
        &e,
        json!({"message": "answer", "end_sitting": true,
               "answers": [{"items": [{"item": "task.d1", "mark": "right"}],
                            "help": "none", "confidence": "sure", "source": "closed"}]}),
    );
    assert!(ended["sitting_ended"].is_string(), "{ended}");
    let shown = stop(&e, "p2", "Right. Good place to stop.");
    let lines = shown["systemMessage"].as_str().unwrap();
    assert!(
        lines.starts_with(&format!("Earned today: a pass on {RIGHT}.")),
        "the answer marked in the turn that ended the sitting is in its lines: {shown}"
    );
}

#[test]
fn magnesium_closing_changes_nothing_in_a_store_from_before_the_end_table() {
    let e = folder();
    study(&e, 1, &[("task.d1", "right")]);
    let path = e.workspace.join(".magnesium/sittings.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE sitting_ends;")
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    let record = std::fs::read(e.workspace.join(".magnesium/record.sqlite")).unwrap();
    let read = closing_json(&e);
    assert!(read["sitting"]["ended_ms"].is_null(), "{read}");
    assert!(read["closing"]["lines"].is_array(), "{read}");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "the read changed the store"
    );
    assert_eq!(
        std::fs::read(e.workspace.join(".magnesium/record.sqlite")).unwrap(),
        record,
        "the read changed the record"
    );
}

fn older_prompt(e: &TestEnvironment, prompt_id: &str, text: &str) -> String {
    let input = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"UserPromptSubmit","prompt_id":prompt_id,"prompt":text});
    let notice = v2::context(&run_hook_with_host_flag(
        e,
        &e.workspace,
        "user-prompt-submit",
        input,
        "claude",
    ));
    notice
        .split_once("current event ")
        .map(|(_, rest)| rest.split(['.', ' ']).next().unwrap_or_default().to_owned())
        .unwrap_or_default()
}

fn older_stop(e: &TestEnvironment, prompt_id: &str) -> Value {
    let input = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"Stop","prompt_id":prompt_id,"stop_hook_active":false,"last_assistant_message":"Good place to stop."});
    let output = run_hook_with_host_flag(e, &e.workspace, "stop", input, "claude");
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_conversation_that_records_the_older_way_ends_its_sitting_and_is_shown_only_what_the_record_holds()
 {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    older_prompt(&e, "p-1", "teach me the quadratic formula");
    v2::start(&e, "claude", "conv");
    let event = older_prompt(&e, "p-2", "x is 2 or 5");
    let marked = v2::tool(
        &e,
        "claude",
        "conv",
        "learning_step",
        json!({"schema":"learner-model/v2","action":"update","request_id":"right",
            "observations":[{"client_ref":"work","kind":"learner_work","description":"An answer.",
                "events":[{"event_id":event,"role":"learner_response"}],
                "attempt":{"label":RIGHT,"question":"Solve x² − 7x + 10 = 0","first_try":"right","help":"none","cold":true}}],
            "event_dispositions":[{"event_id":event,"outcome":"processed"}]}),
    );
    assert_eq!(marked["update_status"], "committed", "{marked}");
    assert!(
        closing_json(&e)["closing"].is_null(),
        "an answer kept the older way is no pass"
    );
    older_prompt(&e, "p-3", "that's enough for today");
    let ended = v2::tool(
        &e,
        "claude",
        "conv",
        "learning_step",
        json!({"schema":"learner-model/v2","action":"end_sitting"}),
    );
    assert_eq!(ended["sitting_ended"], true, "{ended}");
    assert_eq!(ended["closing_shown"], false, "{ended}");
    let note = ended["note"].as_str().unwrap();
    assert!(note.contains("Magnesium shows nothing"), "{note}");
    assert!(note.contains("Set no task"), "{note}");
    assert_eq!(older_stop(&e, "p-3"), json!({}));
    assert!(closing_json(&e)["sitting"]["ended_ms"].is_number());
}

#[test]
fn a_cleared_conversation_cannot_end_the_sitting() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.293"},
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let mut mcp = McpClient::spawn_claude(&e, &[("CLAUDE_CODE_SESSION_ID", "conv")]);
    mcp.request(1, "server/discover", json!({"_meta": meta}));
    let input = json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"SessionEnd","reason":"clear"});
    assert!(
        run_hook_with_host_flag(&e, &e.workspace, "session-end", input, "claude")
            .status
            .success()
    );
    let refused = mcp.request(
        2,
        "tools/call",
        json!({"_meta": meta, "name": "learning_step", "arguments": {"schema":"learner-model/v2","action":"end_sitting"}}),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("conversation_changed"),
        "{refused}"
    );
}
