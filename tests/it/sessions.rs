use serde_json::{Value, json};

use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, run_hook, v2};

const ON: &str = "A lesson is active: call turn once";
const KEPT: &str = "SELECT host_thread_id, speaker, origin, text FROM messages ORDER BY message_no";

fn start(session: &str, source: &str) -> Value {
    json!({"session_id": session, "source": source})
}

fn stop(session: &str, id: &str, said: &str) -> Value {
    json!({"session_id": session, "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said})
}

fn client(e: &TestEnvironment, session: &str) -> McpClient {
    let mut client = McpClient::spawn(e, &[("CLAUDE_CODE_SESSION_ID", session)]);
    client.initialize();
    client
}

fn refusal(client: &mut McpClient, tool: &str, arguments: Value) -> String {
    client.try_call(9, tool, arguments).unwrap_err()
}

#[test]
fn a_lesson_begins_and_goes_on_with_no_command_typed() {
    let e = TestEnvironment::study();
    let begins = v2::context(&run_hook(&e, "SessionStart", start("study", "startup")));
    assert!(begins.contains("no lesson has begun"), "{begins}");
    let first = v2::context(&v2::prompt(&e, "study", Some("p1"), "teach me slopes"));
    assert!(
        first.contains("If this message is about studying"),
        "{first}"
    );
    let mut own = client(&e, "study");
    let task = json!({"ref": "q", "items": ["slope"], "posed": "as_source"});
    let told = own.call_value(
        2,
        "turn",
        json!({"message": "talk", "reply": {"explained": [], "task": task}}),
    );
    assert!(
        told["guidance"].as_str().unwrap().starts_with("# Lesson"),
        "{told}"
    );
    run_hook(
        &e,
        "Stop",
        stop("study", "p1", "What is the slope of y = 3x?"),
    );
    let second = v2::context(&v2::prompt(&e, "study", Some("p2"), "3"));
    assert!(second.contains(ON), "{second}");
    let right = json!({"items": [{"item": "slope", "mark": "right"}], "help": "none"});
    let told = own.call_value(3, "turn", json!({"message": "answer", "answers": [right]}));
    assert!(told.get("guidance").is_none(), "{told}");
    own.close_cleanly();
    let again = v2::context(&run_hook(&e, "SessionStart", start("study", "resume")));
    assert!(again.contains(r#"stage:"lesson""#), "{again}");
    let kept = v2::rows(
        &e,
        "SELECT speaker, origin, text FROM messages ORDER BY message_no",
    );
    let learner = ["learner", "host_observed"];
    assert_eq!(kept[0], [learner[0], learner[1], "teach me slopes"]);
    assert_eq!(
        kept[1],
        ["tutor", "host_observed", "What is the slope of y = 3x?"]
    );
    assert_eq!(kept[2], [learner[0], learner[1], "3"]);
    assert_eq!(
        v2::rows(&e, "SELECT item, mark FROM marks"),
        [["slope", "right"]]
    );
}

#[test]
fn a_turn_is_kept_in_its_own_conversation_and_only_in_the_words_the_host_saw() {
    let e = TestEnvironment::study();
    v2::prompt(&e, "monday", Some("p1"), "Teach me the meaning of b.");
    let mut other = client(&e, "tuesday");
    let refused = refusal(&mut other, "turn", json!({"message": "talk"}));
    assert!(
        refused.contains("no learner message was captured"),
        "{refused}"
    );
    other.close_cleanly();
    let mut own = client(&e, "monday");
    let spoof = json!({"message": "talk", "learner_text": "x", "threadId": "tuesday", "origin": "host_observed", "speaker": "source"});
    assert!(refusal(&mut own, "turn", spoof).contains("unknown field"));
    own.call_value(2, "turn", json!({"message": "talk"}));
    own.call_value(
        3,
        "turn",
        json!({"message": "talk", "learner_text": "more"}),
    );
    own.close_cleanly();
    let mut nameless = McpClient::spawn(&e, &[]);
    nameless.initialize();
    nameless.call_value(
        2,
        "turn",
        json!({"message": "talk", "learner_text": "no session"}),
    );
    nameless.close_cleanly();
    let kept = v2::rows(&e, KEPT);
    let own = "magnesium-h1:claude:monday";
    assert_eq!(
        kept[0],
        [
            own,
            "learner",
            "host_observed",
            "Teach me the meaning of b."
        ]
    );
    assert_eq!(kept[1], [own, "learner", "model_reported", "more"]);
    assert!(!kept[2][0].contains("claude"), "{kept:?}");
    assert_eq!(kept.len(), 3, "{kept:?}");
}

#[test]
fn each_message_and_reply_is_kept_once_in_its_own_conversation() {
    let e = TestEnvironment::study();
    let send = |session: &str, id: Option<&str>, text: &str| {
        v2::context(&v2::prompt(&e, session, id, text))
    };
    for session in ["a", "b"] {
        send(session, Some("p1"), "/magnesium:learn coefficients");
        for _ in 0..2 {
            send(session, Some("p2"), "b is fixed");
            let reply = stop(session, "p2", "It labels a fixed quantity.");
            assert!(run_hook(&e, "Stop", reply).status.success());
        }
    }
    for _ in 0..2 {
        send("a", None, "again");
    }
    let row = |session: &str, speaker: &str, text: &str| {
        [
            &format!("magnesium-h1:claude:{session}"),
            speaker,
            "host_observed",
            text,
        ]
        .map(str::to_owned)
        .to_vec()
    };
    assert_eq!(
        v2::rows(&e, KEPT),
        [
            row("a", "learner", "coefficients"),
            row("a", "learner", "b is fixed"),
            row("a", "tutor", "It labels a fixed quantity."),
            row("b", "learner", "coefficients"),
            row("b", "learner", "b is fixed"),
            row("b", "tutor", "It labels a fixed quantity."),
            row("a", "learner", "again"),
            row("a", "learner", "again"),
        ]
    );
    assert_eq!(v2::count(&e, "turns"), 0);
}

#[test]
fn turns_follow_the_conversation_claude_code_clears_or_resumes_over_its_own_protocol() {
    let e = TestEnvironment::study();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.293"},
        "io.modelcontextprotocol/clientCapabilities": {"roots": {"listChanged": true}},
    });
    let mut mcp = McpClient::spawn(&e, &[("CLAUDE_CODE_SESSION_ID", "conv")]);
    let found = mcp.request(1, "server/discover", json!({"_meta": meta}));
    assert!(
        found["result"]["supportedVersions"]
            .as_array()
            .is_some_and(|versions| versions.contains(&json!("2026-07-28"))),
        "{found}"
    );
    let listed = mcp.request(2, "tools/list", json!({"_meta": meta}));
    assert_eq!(listed["result"]["ttlMs"], 0, "{listed}");
    assert_eq!(listed["result"]["cacheScope"], "private", "{listed}");
    let mut turn = |id: u64| {
        let arguments = json!({"message": "talk", "learner_text": format!("word {id}")});
        let params = json!({"_meta": meta, "name": "turn", "arguments": arguments});
        let answer = mcp.request(id, "tools/call", params)["result"].clone();
        assert_ne!(answer["isError"], true, "{answer}");
    };
    turn(3);
    run_hook(&e, "SessionStart", start("conv-2", "fork"));
    turn(4);
    run_hook(&e, "SessionStart", start("conv", "resume"));
    turn(5);
    let threads = v2::rows(&e, "SELECT thread FROM turns ORDER BY turn_no");
    let threads: Vec<&str> = threads.iter().map(|row| row[0].as_str()).collect();
    let kept = ["conv", "conv-2", "conv"].map(|id| format!("magnesium-h1:claude:{id}"));
    assert!(
        threads
            .iter()
            .zip(&kept)
            .all(|(thread, id)| thread.ends_with(&**id))
            && threads.len() == 3,
        "{threads:?}"
    );
    mcp.close_cleanly();
}

#[test]
fn what_claude_code_adds_or_a_helper_agent_is_told_is_not_kept_as_the_learners_words() {
    let e = TestEnvironment::study();
    let pasted = |id: &str, inner: &str| {
        format!("\n\n<pasted_content id=\"{id}\">\n{inner}\n</pasted_content id=\"{id}\">\n")
    };
    let code = "    if x:\n        return x";
    v2::prompt(&e, "whole", Some("p1"), &pasted("c0de", code));
    let echoed = json!({"message": "talk", "learner_text": pasted("c0de", code)});
    v2::tool(&e, "unseen", "turn", echoed);
    for text in [
        format!("Also{}\nwhy?", pasted("9bc0", "X = 1")),
        "My own <pasted_content id=\"1\"> stays".to_owned(),
    ] {
        v2::prompt(&e, "whole", None, &text);
    }
    let helper = json!({"session_id": "whole", "prompt": "Check the proof.", "agent_id": "a1"});
    run_hook(&e, "UserPromptSubmit", helper);
    let kept = v2::rows(&e, "SELECT text FROM messages ORDER BY message_no").concat();
    let own = "My own <pasted_content id=\"1\"> stays";
    assert_eq!(kept, [code, code, "Also\n\nX = 1\n\nwhy?", own]);
}
