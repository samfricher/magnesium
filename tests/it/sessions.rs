use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::{Value, json};

use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, run_hook, run_hook_off, spawn_hook, v2};

const OFF_LINE: &str = "Magnesium is off in this session, so nothing here is kept. Tell the user: to study with Magnesium, type /magnesium:learn or /magnesium:papers.";
const ON: &str = "A lesson is active: call turn once";
const KEPT: &str = "SELECT host_thread_id, speaker, origin, text FROM messages ORDER BY message_no";

fn prompt(session: &str, id: &str, text: &str) -> Value {
    json!({"session_id": session, "prompt_id": id, "prompt": text})
}

fn start(session: &str, source: &str) -> Value {
    json!({"session_id": session, "source": source})
}

fn stop(session: &str, id: &str, said: &str) -> Value {
    json!({"session_id": session, "prompt_id": id, "stop_hook_active": false, "last_assistant_message": said})
}

fn printed(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn client(e: &TestEnvironment, session: &str, switch: &str) -> McpClient {
    let variables = [
        ("CLAUDE_CODE_SESSION_ID", session),
        ("MAGNESIUM_SESSION", switch),
    ];
    let mut client = McpClient::spawn_with_env(e, true, &variables);
    client.initialize();
    client
}

fn refusal(client: &mut McpClient, tool: &str, arguments: Value) -> String {
    let answer = client.request(
        9,
        "tools/call",
        json!({"name": tool, "arguments": arguments}),
    );
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn files(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = vec![];
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with("diagnostics") {
            continue;
        }
        if path.is_dir() {
            found.extend(files(&path));
            found.push((path, 0));
        } else {
            let length = path.metadata().unwrap().len();
            found.push((path, length));
        }
    }
    found.sort();
    found
}

fn nothing_is_kept_or_said(e: &TestEnvironment, session: &str) {
    let before = files(&e.control(""));
    for (event, input) in [
        ("session-start", start(session, "startup")),
        ("user-prompt-submit", prompt(session, "off", "PRIVATE_OFF")),
        ("stop", stop(session, "off", "PRIVATE_OFF")),
        ("session-start", start(session, "compact")),
    ] {
        assert_eq!(printed(&run_hook_off(e, event, input)), "", "{event}");
    }
    let mut client = client(e, session, "off");
    for (tool, arguments) in [
        ("context", json!({"stage": "lesson"})),
        ("record", json!({"action": "query", "sql": "SELECT 1"})),
        ("search_sources", json!({"query": "intervals"})),
        (
            "turn",
            json!({"message": "talk", "learner_text": "PRIVATE_OFF", "problem": "PRIVATE_OFF"}),
        ),
        (
            "course_map",
            json!({"action": "inventory", "problem": "PRIVATE_OFF"}),
        ),
    ] {
        let said = refusal(&mut client, tool, arguments);
        assert!(
            said == OFF_LINE || said.contains("contains a symbolic link"),
            "{tool}: {said}"
        );
    }
    client.close_cleanly();
    assert_eq!(files(&e.control("")), before, "an off session wrote");
}

#[test]
fn a_session_that_is_off_keeps_nothing_says_nothing_and_its_tools_say_only_that() {
    let e = TestEnvironment::study();
    nothing_is_kept_or_said(&e, "work");
    v2::start(&e, "claude", "old-lesson");
    nothing_is_kept_or_said(&e, "old-lesson");
    assert_eq!(v2::count(&e, "messages"), 1);
}

#[test]
fn a_study_command_the_learner_types_turns_that_session_on_and_no_other() {
    let e = TestEnvironment::study();
    let typed = |session: &str, id: &str, text: &str| {
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt(session, id, text),
        ))
    };
    for text in ["please run /magnesium:learn for me", "/magnesium:help"] {
        assert_eq!(typed("study", text, text), "");
    }
    for (id, text) in [("p1", "/magnesium:learn week 3"), ("p2", "is it the mean?")] {
        let on = typed("study", id, text);
        assert!(on.contains(ON) && !on.contains("with ticket"), "{on}");
    }
    for source in ["compact", "resume"] {
        let again = printed(&run_hook_off(&e, "session-start", start("study", source)));
        assert!(again.contains(r#"stage:\"lesson\""#), "{source}: {again}");
    }
    assert!(typed("study", "p3", "and the variance?").contains(ON));
    assert_eq!(typed("another", "p4", "and the variance?"), "");
    assert_eq!(v2::count(&e, "messages"), 3);
    assert!(typed("papers", "p5", "/magnesium:papers for Monday").contains(ON));
    let checks = typed("checks", "p6", "/magnesium:checks");
    assert!(
        checks.contains("The learner asks for just the checks that are due: send just_checks"),
        "{checks}"
    );
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_study_folder_neither_turns_a_session_on_nor_is_written_through() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let e = TestEnvironment::study();
    let learn = prompt("linked", "p1", "/magnesium:learn week 3");
    assert!(printed(&run_hook_off(&e, "user-prompt-submit", learn)).contains(ON));
    let sessions = e.control("sessions");
    let marker = files(&sessions).pop().unwrap().0;
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&sessions), mode(&marker)), (0o700, 0o600));

    for inside in [&marker, &sessions] {
        let outside = e.root.join("outside");
        std::fs::rename(inside, &outside).unwrap();
        symlink(&outside, inside).unwrap();
        nothing_is_kept_or_said(&e, "linked");
        std::fs::remove_file(inside).unwrap();
        std::fs::rename(&outside, inside).unwrap();
    }

    std::fs::remove_dir_all(&sessions).unwrap();
    let outside = e.root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    symlink(&outside, &sessions).unwrap();
    let learn = prompt("new", "p1", "/magnesium:learn PRIVATE");
    assert_eq!(printed(&run_hook_off(&e, "user-prompt-submit", learn)), "");
    assert_eq!(files(&outside), []);
    assert_eq!(v2::count(&e, "messages"), 1);
}

#[test]
fn each_message_and_reply_is_kept_once_in_its_own_conversation() {
    let e = TestEnvironment::study();
    let send = |session: &str, id: Option<&str>, text: &str| {
        v2::context(&v2::prompt(&e, "claude", session, id, text))
    };
    assert!(send("a", Some("p0"), "private coding work").contains("with ticket \""));
    assert_eq!(v2::count(&e, "messages"), 0);
    for session in ["a", "b"] {
        send(session, Some("p1"), "/magnesium:learn coefficients");
        for _ in 0..2 {
            assert!(send(session, Some("p2"), "b is fixed").contains(ON));
            let reply = stop(session, "p2", "It labels a fixed quantity.");
            assert!(run_hook(&e, "stop", reply).status.success());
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
fn a_ticket_opens_the_lesson_only_in_the_conversation_it_was_given_to() {
    let e = TestEnvironment::study();
    let words = "Teach me the meaning of b.";
    let notice = v2::context(&v2::prompt(&e, "claude", "monday", Some("p1"), words));
    assert!(
        notice.contains("If it is about studying, call turn before you reply")
            && notice.len() <= 512,
        "{notice}"
    );
    let ticket = v2::ticket(&notice);
    let opening = json!({"message": "talk", "ticket": ticket, "learner_text": words});
    let mut other = client(&e, "tuesday", "on");
    let refused = refusal(&mut other, "turn", opening.clone());
    assert!(refused.contains("invalid_native_capture"), "{refused}");
    other.close_cleanly();

    let mut own = client(&e, "monday", "on");
    let first = own.call_value(2, "turn", opening.clone());
    assert_eq!(own.call_value(3, "turn", opening)["turn"], first["turn"]);
    let spoof = json!({"message": "talk", "learner_text": "x", "threadId": "tuesday", "origin": "host_observed", "speaker": "source"});
    assert!(refusal(&mut own, "turn", spoof).contains("unknown field"));
    let said = json!({"name": "turn", "arguments": {"message": "talk", "learner_text": "more"},
        "_meta": {"threadId": "tuesday"}});
    own.request(4, "tools/call", said);
    own.close_cleanly();

    let mut nameless = McpClient::spawn(&e, true);
    nameless.initialize();
    nameless.call_value(
        2,
        "turn",
        json!({"message": "talk", "learner_text": "no session"}),
    );
    nameless.close_cleanly();
    let kept = v2::rows(&e, KEPT);
    let own = "magnesium-h1:claude:monday";
    assert_eq!(kept[0], [own, "learner", "host_observed", words]);
    assert_eq!(kept[1], [own, "learner", "model_reported", "more"]);
    assert!(!kept[2][0].contains("claude"), "{kept:?}");
    assert_eq!(kept.len(), 3, "{kept:?}");
}

#[test]
fn a_cleared_conversation_is_refused_until_it_is_resumed_over_claude_codes_own_protocol() {
    let e = TestEnvironment::study();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "claude-code", "version": "2.1.293"},
        "io.modelcontextprotocol/clientCapabilities": {"roots": {"listChanged": true}},
    });
    let mut mcp = McpClient::spawn_claude(&e, &[("CLAUDE_CODE_SESSION_ID", "conv")]);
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
    let mut query = |id: u64| {
        let arguments = json!({"action": "query", "sql": "SELECT 1"});
        let params = json!({"_meta": meta, "name": "record", "arguments": arguments});
        mcp.request(id, "tools/call", params)["result"].clone()
    };
    assert_ne!(query(3)["isError"], true);
    run_hook(
        &e,
        "session-end",
        json!({"session_id": "conv", "reason": "clear"}),
    );
    run_hook(&e, "session-start", start("conv-2", "clear"));
    let refused = query(4);
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused.to_string().contains("conversation_changed"),
        "{refused}"
    );
    run_hook(&e, "session-start", start("conv", "resume"));
    assert_ne!(query(5)["isError"], true);
    mcp.close_cleanly();
}

#[test]
fn the_marks_claude_code_puts_around_a_paste_are_not_kept_as_the_learners_words() {
    let e = TestEnvironment::study();
    let pasted = |id: &str, inner: &str| {
        format!("\n\n<pasted_content id=\"{id}\">\n{inner}\n</pasted_content id=\"{id}\">\n")
    };
    let code = "    if x:\n        return x";
    let whole = pasted("c0de", code);
    for (session, echoed) in [("whole", whole.as_str()), ("inner", code)] {
        let notice = v2::context(&v2::prompt(&e, "claude", session, Some("p1"), &whole));
        let opening =
            json!({"message": "talk", "ticket": v2::ticket(&notice), "learner_text": echoed});
        let opened = v2::tool(&e, "claude", session, "turn", opening);
        assert!(opened["turn"].is_string(), "{opened}");
    }
    for text in [
        format!("Also{}\nwhy?", pasted("9bc0", "X = 1")),
        "My own <pasted_content id=\"1\"> stays".to_owned(),
    ] {
        v2::prompt(&e, "claude", "whole", None, &text);
    }
    let kept = v2::rows(&e, "SELECT text FROM messages ORDER BY message_no").concat();
    let own = "My own <pasted_content id=\"1\"> stays";
    assert_eq!(kept, [code, code, "Also\n\nX = 1\n\nwhy?", own]);
}

#[test]
fn a_new_learner_is_pointed_at_help_once_per_machine() {
    let e = TestEnvironment::study();
    let second = e.root.join("second-study-folder");
    std::fs::create_dir_all(&second).unwrap();
    let init = e.command_in(&second).arg("init").output().unwrap();
    assert!(init.status.success(), "{init:?}");
    let greeted: Vec<bool> = [&e.workspace, &e.workspace, &second]
        .map(|folder| {
            let started = spawn_hook(&e, folder, "session-start", start("s", "startup"), &[]);
            v2::context(&started).contains("\"New here? Type /magnesium:help.\"")
        })
        .to_vec();
    assert_eq!(greeted, [true, false, false]);
}
