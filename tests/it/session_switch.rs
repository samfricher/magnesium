use crate::support::mcp::McpClient;
use crate::support::{TestEnvironment, old_store, run_hook, run_hook_in_window, run_hook_off, v2};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const OFF_LINE: &str = "Magnesium is off in this session, so nothing here is kept. Tell the user: to study with Magnesium, type /magnesium:learn or /magnesium:papers.";

fn files(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let entry = entry.unwrap();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                stack.push(entry.path());
            }
            found.push((entry.path(), if meta.is_dir() { 0 } else { meta.len() }));
        }
    }
    found.sort();
    found
}

fn control(e: &TestEnvironment) -> PathBuf {
    e.workspace.join(crate::support::CONTROL_DIR)
}

fn session_start(session: &str, source: &str, e: &TestEnvironment) -> Value {
    json!({"session_id":session,"cwd":e.workspace,"hook_event_name":"SessionStart","source":source})
}

fn prompt(session: &str, id: &str, text: &str, e: &TestEnvironment) -> Value {
    json!({"session_id":session,"cwd":e.workspace,"hook_event_name":"UserPromptSubmit","prompt_id":id,"prompt":text})
}

fn stop(session: &str, id: &str, e: &TestEnvironment) -> Value {
    json!({"session_id":session,"cwd":e.workspace,"hook_event_name":"Stop","prompt_id":id,"stop_hook_active":false,"last_assistant_message":"A reply."})
}

fn printed(output: &std::process::Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn off_client(e: &TestEnvironment, session: &str) -> McpClient {
    let mut client = McpClient::spawn_with_env(
        e,
        true,
        &[
            ("MAGNESIUM_SESSION", "off"),
            ("CLAUDE_CODE_SESSION_ID", session),
        ],
    );
    client.initialize();
    client
}

fn learner_events(e: &TestEnvironment) -> i64 {
    v2::count(e, "messages")
}

#[test]
fn an_off_session_prints_nothing_keeps_nothing_and_answers_tools_in_one_line() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let before = files(&control(&e));
    for (event, input) in [
        ("session-start", session_start("work", "startup", &e)),
        (
            "user-prompt-submit",
            prompt("work", "p-1", "teach me confidence intervals", &e),
        ),
        ("stop", stop("work", "p-1", &e)),
        ("session-start", session_start("work", "compact", &e)),
    ] {
        assert_eq!(printed(&run_hook_off(&e, event, input)), "", "{event}");
    }
    assert_eq!(
        files(&control(&e)),
        before,
        "an off session wrote in .magnesium"
    );
    let mut client = off_client(&e, "work");
    for (id, tool, arguments) in [
        (
            2,
            "context",
            json!({"action":"instructions","host":"claude","stage":"lesson"}),
        ),
        (3, "record", json!({"action":"query","sql":"SELECT 1"})),
        (4, "search_sources", json!({"query":"intervals"})),
        (
            5,
            "turn",
            json!({"message":"talk","learner_text":"hello","problem":"sources returned nothing for week4.pdf"}),
        ),
        (
            6,
            "course_map",
            json!({"action":"inventory","problem":"a scanned page could not be read"}),
        ),
    ] {
        let response = client.request(id, "tools/call", json!({"name":tool,"arguments":arguments}));
        assert_eq!(response["result"]["isError"], true, "{response}");
        assert_eq!(response["result"]["content"][0]["text"], OFF_LINE, "{tool}");
    }
    client.close_cleanly();
    assert_eq!(
        files(&control(&e)),
        before,
        "an off tool call wrote in .magnesium"
    );
    assert_eq!(learner_events(&e), 0);
    assert_eq!(v2::count(&e, "threads") + v2::count(&e, "turns"), 0);
}

#[test]
fn typing_a_study_command_turns_the_session_on_until_it_ends() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    assert_eq!(
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt("study", "p-1", "please run /magnesium:learn for me", &e)
        )),
        ""
    );
    assert_eq!(
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt("study", "p-2", "/magnesium:help", &e)
        )),
        ""
    );
    let on = printed(&run_hook_off(
        &e,
        "user-prompt-submit",
        prompt("study", "p-3", "/magnesium:learn teach me week 3", &e),
    ));
    assert!(on.contains("A lesson is active: call turn"), "{on}");
    assert!(!on.contains("with ticket"), "{on}");
    assert_eq!(learner_events(&e), 1);
    let kept = printed(&run_hook_off(
        &e,
        "user-prompt-submit",
        prompt("study", "p-4", "is it the sample mean?", &e),
    ));
    assert!(kept.contains("A lesson is active: call turn"), "{kept}");
    assert_eq!(learner_events(&e), 2);
    for source in ["compact", "resume"] {
        let notice = printed(&run_hook_off(
            &e,
            "session-start",
            session_start("study", source, &e),
        ));
        assert!(notice.contains("A lesson is active"), "{source}: {notice}");
        assert!(notice.contains(r#"stage:\"lesson\""#), "{source}: {notice}");
    }
    let again = printed(&run_hook_off(
        &e,
        "user-prompt-submit",
        prompt("study", "p-5", "and the variance?", &e),
    ));
    assert!(again.contains("A lesson is active: call turn"), "{again}");
    assert_eq!(learner_events(&e), 3);
    assert_eq!(
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt("new-session", "p-1", "and the variance?", &e)
        )),
        ""
    );
    assert_eq!(learner_events(&e), 3);
}

#[test]
fn the_other_study_commands_turn_a_session_on_too() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for (session, command, said) in [
        (
            "papers",
            "/magnesium:papers I have a midterm Monday",
            "A lesson is active: call turn",
        ),
        (
            "checks",
            "/magnesium:checks",
            "A lesson is active: call turn once for this learner message, before you reply, and read what it returns. The learner asks for just the checks that are due: send just_checks",
        ),
    ] {
        let on = printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt(session, "p-1", command, &e),
        ));
        assert!(on.contains(said), "{command}: {on}");
    }
}

#[test]
fn an_open_lesson_in_a_session_that_is_off_keeps_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "old-chat");
    assert!(
        printed(&run_hook(
            &e,
            "user-prompt-submit",
            prompt("old-chat", "p-1", "kept while on", &e)
        ))
        .contains("call turn once")
    );
    assert_eq!(learner_events(&e), 2);
    assert_eq!(
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt("old-chat", "p-2", "PRIVATE_OFF_PROMPT", &e)
        )),
        ""
    );
    let mut delivery = stop("old-chat", "p-2", &e);
    delivery["last_assistant_message"] = json!("PRIVATE_OFF_DELIVERY");
    assert_eq!(printed(&run_hook_off(&e, "stop", delivery)), "");
    let private: i64 = rusqlite::Connection::open(control(&e).join("record.sqlite"))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM messages WHERE text LIKE '%PRIVATE_OFF%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(private, 0);
    assert_eq!(learner_events(&e), 2);
}

fn in_the_record(e: &TestEnvironment, session: &str) -> bool {
    let path = control(e).join("record.sqlite");
    path.exists()
        && rusqlite::Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM threads WHERE thread = ?1)",
                [format!("claude:magnesium-h1:claude:{session}")],
                |r| r.get::<_, bool>(0),
            )
            .unwrap()
}

#[test]
fn a_lesson_begun_before_the_record_moves_to_turn_when_the_window_resumes_it() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    old_store::message(&e, "o1", "learner", "what is b?");
    old_store::open(&e)
        .execute_batch(
            "INSERT INTO host_bindings VALUES('claude', 'magnesium-h1:claude:before', 's-old', 1, 1);",
        )
        .unwrap();
    let before = files(&control(&e));
    for (event, input) in [
        (
            "user-prompt-submit",
            prompt("old", "p-1", "PRIVATE_OFF_PROMPT", &e),
        ),
        ("session-start", session_start("old", "resume", &e)),
        ("stop", stop("old", "p-1", &e)),
    ] {
        assert_eq!(printed(&run_hook_off(&e, event, input)), "", "{event}");
    }
    assert_eq!(
        files(&control(&e)),
        before,
        "an off session wrote in .magnesium"
    );
    assert!(!in_the_record(&e, "before"));

    let resumed = v2::context(&run_hook_in_window(
        &e,
        "session-start",
        session_start("before", "resume", &e),
    ));
    assert!(
        resumed.contains("A lesson is active: call turn once for each learner message"),
        "{resumed}"
    );
    assert!(resumed.contains(r#"stage:"lesson""#), "{resumed}");
    assert!(!resumed.contains("learning_step"), "{resumed}");
    assert!(!resumed.contains("INSTRUCTIONS.md"), "{resumed}");
    assert!(in_the_record(&e, "before"));

    let next = v2::context(&run_hook_in_window(
        &e,
        "user-prompt-submit",
        prompt("before", "p-1", "is it the sample mean?", &e),
    ));
    assert!(
        next.contains("A lesson is active: call turn once for this learner message"),
        "{next}"
    );
    assert!(!next.contains("learning_step"), "{next}");
    let turned = v2::tool(&e, "claude", "before", "turn", json!({"message": "talk"}));
    assert!(turned["turn"].is_string(), "{turned}");

    run_hook_in_window(
        &e,
        "user-prompt-submit",
        prompt("fresh", "p-1", "hello", &e),
    );
    assert!(
        in_the_record(&e, "fresh"),
        "a course is under way, so the window keeps a new conversation from its first message"
    );
}

fn turned_on_by_typing(e: &TestEnvironment, session: &str) -> PathBuf {
    let on = printed(&run_hook_off(
        e,
        "user-prompt-submit",
        prompt(session, "p-1", "/magnesium:learn teach me week 3", e),
    ));
    assert!(on.contains("A lesson is active: call turn"), "{on}");
    let markers: Vec<PathBuf> = std::fs::read_dir(control(e).join("on-sessions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(markers.len(), 1, "{markers:?}");
    markers[0].clone()
}

fn not_on(e: &TestEnvironment, session: &str) {
    for (event, input) in [
        (
            "user-prompt-submit",
            prompt(session, "p-2", "PRIVATE_LINKED_PROMPT", e),
        ),
        ("stop", stop(session, "p-2", e)),
        ("session-start", session_start(session, "resume", e)),
    ] {
        assert_eq!(printed(&run_hook_off(e, event, input)), "", "{event}");
    }
    let mut client = off_client(e, session);
    let response = client.request(
        2,
        "tools/call",
        json!({"name":"context","arguments":{"action":"instructions","host":"claude","stage":"lesson"}}),
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert_eq!(response["result"]["content"][0]["text"], OFF_LINE);
    let response = client.request(
        3,
        "tools/call",
        json!({"name":"turn","arguments":{"message":"PRIVATE_LINKED_TURN"}}),
    );
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert_eq!(response["result"]["content"][0]["text"], OFF_LINE);
    client.close_cleanly();
    let private: i64 = rusqlite::Connection::open(control(e).join("record.sqlite"))
        .unwrap()
        .query_row(
            "SELECT count(*) FROM messages WHERE text LIKE '%PRIVATE_LINKED%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(private, 0);
}

#[cfg(unix)]
#[test]
fn an_on_sessions_folder_linked_from_outside_the_study_folder_does_not_turn_a_session_on() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    turned_on_by_typing(&e, "linked");
    let outside = e.root.join("outside-on-sessions");
    std::fs::rename(control(&e).join("on-sessions"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, control(&e).join("on-sessions")).unwrap();
    let outside_before = files(&outside);
    let events = learner_events(&e);

    not_on(&e, "linked");

    assert_eq!(files(&outside), outside_before, "written through the link");
    assert_eq!(learner_events(&e), events);
}

#[cfg(unix)]
#[test]
fn an_on_marker_that_is_a_link_does_not_turn_a_session_on() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let marker = turned_on_by_typing(&e, "linked");
    let outside = e.root.join("outside-marker.on");
    std::fs::rename(&marker, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &marker).unwrap();
    let events = learner_events(&e);

    not_on(&e, "linked");

    assert_eq!(learner_events(&e), events);
    assert!(
        std::fs::symlink_metadata(&marker)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[cfg(unix)]
#[test]
fn a_study_command_typed_while_on_sessions_is_linked_outside_makes_no_marker_there() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let outside = e.root.join("outside-on-sessions");
    std::fs::create_dir(&outside).unwrap();
    std::fs::create_dir_all(control(&e)).unwrap();
    std::os::unix::fs::symlink(&outside, control(&e).join("on-sessions")).unwrap();

    assert_eq!(
        printed(&run_hook_off(
            &e,
            "user-prompt-submit",
            prompt(
                "linked",
                "p-1",
                "/magnesium:learn PRIVATE_LINKED_COMMAND",
                &e
            )
        )),
        ""
    );

    assert_eq!(files(&outside), vec![], "a marker was made outside");
    assert_eq!(learner_events(&e), 0);
}

#[cfg(unix)]
#[test]
fn the_on_marker_and_its_folder_are_private_to_the_owner() {
    use std::os::unix::fs::PermissionsExt;
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let marker = turned_on_by_typing(&e, "private");
    let mode = |path: &Path| {
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    };
    assert_eq!(mode(&control(&e).join("on-sessions")), 0o700);
    assert_eq!(mode(&marker) & 0o077, 0, "{:o}", mode(&marker));
}
