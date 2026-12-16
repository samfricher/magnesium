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

const CORE_HEADING: &str = "## How to teach, and why";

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
fn the_verb_the_help_screen_offers_for_unreadable_lines_is_listed_in_skills() {
    let verb = "fix my plan files";
    for (name, text) in [
        (
            "help skill",
            include_str!("../../claude-plugin/skills/help/SKILL.md"),
        ),
        (
            "papers skill",
            include_str!("../../claude-plugin/skills/papers/SKILL.md"),
        ),
    ] {
        assert!(text.contains(verb), "{name} does not mention {verb:?}");
    }
    let loop_verbs = include_str!("../../claude-plugin/skills/papers/SKILL.md")
        .split_once("## Loop verbs")
        .unwrap()
        .1
        .split("\n## ")
        .next()
        .unwrap();
    assert!(
        loop_verbs.contains(verb),
        "papers skill loop verbs miss {verb:?}"
    );
}

#[test]
fn malformed_context_calls_name_the_complete_shape() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for request in [
        json!({"action":"instructions","host":"claude","stage":"start"}),
        json!({"action":"instructions","host":"claude"}),
        json!({"host":"claude"}),
    ] {
        let output = v2::tool_output(&e, "claude", "conv", "context", request.clone());
        assert!(!output.status.success(), "{request}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        for required in [
            "{\"action\":\"instructions\",\"host\":",
            "\"stage\":\"lesson\"|\"window\"|\"window_engine\"|\"planning\"",
        ] {
            assert!(stderr.contains(required), "{request}: {stderr}");
        }
    }
}

#[test]
fn context_without_an_action_loads_a_stage() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for request in [
        json!({"stage":"lesson"}),
        json!({"host":"claude","stage":"lesson"}),
        json!({"action":"instructions","stage":"lesson"}),
        json!({"stage":"orient_and_probe"}),
    ] {
        let loaded = v2::tool(&e, "claude", "conv", "context", request.clone());
        assert_eq!(loaded["status"], "served", "{request}: {loaded}");
        assert_eq!(loaded["files"], json!(["lesson.md"]), "{request}: {loaded}");
    }
}

fn served_core(e: &TestEnvironment) -> String {
    let text = v2::tool(
        e,
        "claude",
        "core-source",
        "context",
        json!({"action":"instructions","host":"claude","stage":"lesson"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let start = text.find(CORE_HEADING).unwrap();
    let section = &text[start..];
    let end = section[CORE_HEADING.len()..]
        .find("\n## ")
        .map_or(section.len(), |offset| offset + CORE_HEADING.len());
    section[..end].trim_end().to_owned()
}

#[test]
fn every_lesson_stage_serves_the_core_rules() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let core = served_core(&e);
    for rule in [
        "one small worked case",
        "One idea and one question a reply",
        "Repair the picture",
        "Move up, not sideways",
        "unaided retrieval",
        "knowledge_type",
        "empty praise",
    ] {
        assert!(core.contains(rule), "{rule}");
    }
    for stage in ["lesson", "window", "window_engine"] {
        let text = v2::tool(
            &e,
            "claude",
            "core-stages",
            "context",
            json!({"action":"instructions","host":"claude","stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains(&core), "{stage}");
    }
}

#[test]
fn plugin_skills_use_turn_without_legacy_learning_step_branches() {
    for (name, skill) in [
        (
            "learn",
            include_str!("../../claude-plugin/skills/learn/SKILL.md"),
        ),
        (
            "papers",
            include_str!("../../claude-plugin/skills/papers/SKILL.md"),
        ),
        (
            "checks",
            include_str!("../../claude-plugin/skills/checks/SKILL.md"),
        ),
    ] {
        assert!(skill.contains("`turn`"), "{name} must guide turn use");
        assert!(
            !skill.contains("learning_step"),
            "{name} should not carry retired learning_step branches"
        );
    }
}

#[test]
fn the_guidance_puts_a_prediction_before_the_explanation_that_would_answer_it() {
    let lesson = include_str!("../../src/workspace/learning/lesson.md");
    let causal = lesson
        .lines()
        .find(|line| line.contains("`causal`"))
        .expect("the line on causal knowledge type");
    assert!(
        causal.contains("a prediction")
            && causal.contains("before explaining")
            && causal.contains("their own account of the gap"),
        "{causal}"
    );
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    let predict = window
        .lines()
        .find(|line| line.contains("`predict`:"))
        .expect("the predict format");
    assert!(predict.contains("pre-explanation"), "{predict}");
}

#[test]
fn the_guidance_teaches_new_content_before_it_asks_for_a_whole_problem() {
    let lesson = include_str!("../../src/workspace/learning/lesson.md");
    for required in [
        "teach it before you test it",
        "Open on one small worked case, before any definition",
        "the whole problem alone while it is fresh",
        "Never repeat with new numbers what held",
        "set the next question, never a menu",
        "not its answer",
        "wrong-and-sure misses first",
        "give all of it in that reply",
        "no credit for unstated steps",
        "`compute`",
    ] {
        assert!(lesson.contains(required), "lesson.md missing: {required}");
    }
    for gone in [
        "When prerequisites are passed or unrecorded",
        "metacognitive calibration table",
        "minutes spent",
    ] {
        assert!(!lesson.contains(gone), "lesson.md still says: {gone}");
    }
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    assert!(
        !window.contains("You cannot run code here"),
        "window.md still claims code cannot run: {window}"
    );
    let engine = include_str!("../../src/workspace/learning/notes/window-engine.md");
    assert!(engine.contains("`compute`"), "{engine}");
}

#[test]
fn the_window_notes_say_what_the_line_means_and_when_the_tutor_sends_its_own_source() {
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    let signals = window
        .lines()
        .find(|line| line.contains("**Window signals.**"))
        .expect("the window signals");
    assert!(
        signals.contains("`Sent from: the line` (typed on the lesson's line while a task is open: the answer, a question or talk; judge by what it says)")
            && signals.contains("`Confidence:` (theirs for the answer; with `Sent from: the line`, only if the message is the answer)")
            && signals.contains("`Source:` (what the window saw; send your own `source` only if their words say otherwise)"),
        "{signals}"
    );
    assert!(
        !signals.contains("only when the window saw it"),
        "{signals}"
    );
}

#[test]
fn the_window_notes_ask_for_a_photo_answer_to_be_read_back_as_written() {
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    let photo = window
        .lines()
        .find(|line| line.starts_with("- **Photo answers.**"))
        .expect("the photo answers note");
    for required in [
        "> Read from your photo: $…$",
        "the final line as written",
        "> Marks come off at: $…$",
        "the line at fault as written",
        "never tidy, complete or repair a line",
        "A character you cannot make out is not a mistake",
        "read it as the working around it implies",
        "name that character",
        "mark on that reading",
    ] {
        assert!(
            photo.contains(required),
            "photo answers note missing: {required}"
        );
    }
}

#[test]
fn a_planning_run_the_runtime_starts_is_told_it_writes_the_order_and_holds_every_cut() {
    let planning = include_str!("../../src/workspace/learning/workflows/planning.md");
    let own = planning
        .lines()
        .find(|line| line.contains("If the runtime started the run"))
        .expect("the line on a run nobody asked for");
    assert!(
        own.contains("write your new order")
            && own.contains("every cut unconfirmed")
            && !own.contains("propose the new order"),
        "{own}"
    );
}
