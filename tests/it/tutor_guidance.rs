use crate::support::{TestEnvironment, run_hook_with_host_flag, v2};
use serde_json::json;

fn claude_prompt(e: &TestEnvironment, thread: &str, prompt_id: &str, text: &str) -> String {
    let input = json!({"session_id":thread,"cwd":e.workspace,"hook_event_name":"UserPromptSubmit","prompt_id":prompt_id,"prompt":text});
    v2::context(&run_hook_with_host_flag(
        e,
        &e.workspace,
        "user-prompt-submit",
        input,
        "claude",
    ))
}

#[test]
fn claude_notices_say_when_to_start_and_continue_a_lesson() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);

    let inactive = claude_prompt(&e, "conv", "p-1", "can we practise confidence intervals?");
    assert_eq!(v2::ticket(&inactive).len(), 32, "{inactive}");
    assert!(
        inactive.contains("If it is about studying, call turn before you reply"),
        "{inactive}"
    );
    assert!(
        inactive.len() <= 512,
        "{} bytes: {inactive}",
        inactive.len()
    );

    v2::start(&e, "claude", "conv");
    let active = claude_prompt(&e, "conv", "p-2", "is it 950?");
    assert!(active.contains("call turn once"), "{active}");
    for (source, limit) in [("resume", 4096), ("compact", 4096)] {
        let resumed = v2::context(&session_start(&e, "conv", source));
        assert!(resumed.contains("turn"), "{source}: {resumed}");
        assert!(resumed.len() <= limit, "{} bytes", resumed.len());
        for gone in ["learning_step", "context.prepare", "load the learn skill"] {
            assert!(!resumed.contains(gone), "{source}: {gone}: {resumed}");
        }
    }
}

fn session_start(e: &TestEnvironment, thread: &str, source: &str) -> std::process::Output {
    let input = json!({"session_id":thread,"cwd":e.workspace,"hook_event_name":"SessionStart","source":source});
    let output = run_hook_with_host_flag(e, &e.workspace, "session-start", input, "claude");
    assert!(output.status.success(), "{output:?}");
    output
}

#[test]
fn claude_session_start_points_a_new_learner_at_help_once_per_machine() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let session_start = |folder: &std::path::Path, thread: &str| {
        let input = json!({"session_id":thread,"cwd":folder,"hook_event_name":"SessionStart","source":"startup"});
        v2::context(&run_hook_with_host_flag(
            &e,
            folder,
            "session-start",
            input,
            "claude",
        ))
    };

    let fresh = session_start(&e.workspace, "first");
    assert!(
        fresh.contains("\"New here? Type /magnesium:help.\""),
        "{fresh}"
    );
    let again = session_start(&e.workspace, "second");
    assert!(!again.contains("/magnesium:help"), "{again}");

    let other = e.root.join("second-study-folder");
    std::fs::create_dir_all(&other).unwrap();
    let init = e.command_in(&other).arg("init").output().unwrap();
    assert!(init.status.success(), "{init:?}");
    let other_folder = session_start(&other, "third");
    assert!(!other_folder.contains("/magnesium:help"), "{other_folder}");
}

#[test]
fn context_without_an_action_loads_a_stage() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for request in [
        json!({"stage":"lesson"}),
        json!({"host":"claude","stage":"lesson"}),
        json!({"action":"instructions","stage":"lesson"}),
    ] {
        let loaded = v2::tool(&e, "claude", "conv", "context", request.clone());
        assert_eq!(loaded["status"], "served", "{request}: {loaded}");
    }
}
