use crate::support::{TestEnvironment, run_hook_with_host_flag, v2};
use serde_json::{Value, json};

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
    let ticket = inactive
        .split_once("native_capture.ticket=")
        .unwrap()
        .1
        .split(';')
        .next()
        .unwrap();
    assert_eq!(ticket.len(), 32, "{inactive}");
    assert!(
        inactive.contains(
            "no lesson is open here: when the learner wants to study, start or resume one"
        ),
        "{inactive}"
    );
    assert!(
        inactive.contains("For practice papers for an exam, the learner types /magnesium:papers."),
        "{inactive}"
    );
    assert!(!inactive.contains("load the learn skill"), "{inactive}");
    assert!(
        inactive.len() <= 512,
        "{} bytes: {inactive}",
        inactive.len()
    );

    v2::start(&e, "claude", "conv");
    let active = claude_prompt(&e, "conv", "p-2", "is it 950?");
    assert!(active.contains("current event e-"), "{active}");
    assert!(
        active.contains("interpret this learner turn with learning_step"),
        "{active}"
    );
    let resumed = v2::context(&run_hook_with_host_flag(
        &e,
        &e.workspace,
        "session-start",
        json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"SessionStart","source":"resume"}),
        "claude",
    ));
    assert!(resumed.contains(CORE_HEADING), "{resumed}");
    assert!(!resumed.contains("load the learn skill"), "{resumed}");
}

fn claude_stop(e: &TestEnvironment, thread: &str, prompt_id: &str, reply: &str) {
    let input = json!({"session_id":thread,"cwd":e.workspace,"hook_event_name":"Stop","prompt_id":prompt_id,"stop_hook_active":false,"last_assistant_message":reply});
    let output = run_hook_with_host_flag(e, &e.workspace, "stop", input, "claude");
    assert!(output.status.success(), "{output:?}");
}

const CORE_HEADING: &str = "## How to teach, and why";
const REMINDER: &str = "Teaching reply: one idea, under 200 words, end with one task.";
const WHEN_CONFUSED: &str =
    "If the learner is confused, step back to what they had right and go smaller.";

#[test]
fn claude_lesson_turns_carry_the_teaching_reminder_and_name_what_the_last_reply_missed() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let inactive = claude_prompt(&e, "conv", "p-1", "can we practise confidence intervals?");
    assert!(!inactive.contains("Teaching reply"), "{inactive}");
    assert!(!inactive.contains(WHEN_CONFUSED), "{inactive}");

    v2::start(&e, "claude", "conv");
    let first = claude_prompt(&e, "conv", "p-2", "is it 950?");
    assert!(first.contains(REMINDER), "{first}");
    assert!(first.contains(WHEN_CONFUSED), "{first}");
    assert!(!first.contains("Previous reply"), "{first}");
    assert!(first.len() <= 512, "{} bytes: {first}", first.len());

    claude_stop(&e, "conv", "p-2", &"Here is why. ".repeat(283));
    let second = claude_prompt(&e, "conv", "p-3", "so the margin halves?");
    assert!(second.contains(" Previous reply: 849 words."), "{second}");
    assert!(second.contains(REMINDER), "{second}");
    assert!(second.contains(WHEN_CONFUSED), "{second}");
    assert!(second.len() <= 512, "{} bytes: {second}", second.len());

    claude_stop(
        &e,
        "conv",
        "p-3",
        "Yes. Now try n = 400: what is the margin?",
    );
    let third = claude_prompt(&e, "conv", "p-4", "about 4.9?");
    assert!(!third.contains("Previous reply"), "{third}");

    let session_start = v2::context(&run_hook_with_host_flag(
        &e,
        &e.workspace,
        "session-start",
        json!({"session_id":"conv","cwd":e.workspace,"hook_event_name":"SessionStart","source":"compact"}),
        "claude",
    ));
    assert!(session_start.contains(CORE_HEADING), "{session_start}");
    assert!(!session_start.contains("Teaching reply"), "{session_start}");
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
    assert!(again.contains("context.prepare"), "{again}");
    assert!(!again.contains("/magnesium:help"), "{again}");

    let other = e.root.join("second-study-folder");
    std::fs::create_dir_all(&other).unwrap();
    let init = e.command_in(&other).arg("init").output().unwrap();
    assert!(init.status.success(), "{init:?}");
    let other_folder = session_start(&other, "third");
    assert!(other_folder.contains("context.prepare"), "{other_folder}");
    assert!(!other_folder.contains("/magnesium:help"), "{other_folder}");
}

#[test]
fn reused_request_ids_name_the_fix_for_updates() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let started = v2::start(&e, "claude", "conv");
    let session = started["references"]["session"].as_str().unwrap();
    let reuse = |request: Value| {
        let output = v2::tool_output(&e, "claude", "conv", "learning_step", request);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let update = reuse(
        json!({"schema":"learner-model/v2","action":"update","request_id":"start-claude-conv","session":{"operation":"use","session_id":session,"expected_revision":1}}),
    );
    assert_eq!(update["error"]["code"], "request_key_conflict", "{update}");
    let instruction = update["error"]["recovery"]["instruction"].as_str().unwrap();
    assert!(instruction.contains("new request_id"), "{instruction}");
    assert!(
        instruction.contains("shared by every conversation"),
        "{instruction}"
    );
}

fn current_event(notice: &str) -> String {
    notice
        .split_once("current event ")
        .unwrap()
        .1
        .split('.')
        .next()
        .unwrap()
        .to_owned()
}

#[test]
fn refused_dispositions_say_what_to_send_instead() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "conv");
    let call = |request: Value| {
        let output = v2::tool_output(&e, "claude", "conv", "learning_step", request);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let event = current_event(&claude_prompt(&e, "conv", "p-1", "ok, next one please"));
    let close = |request_id: &str, outcome: &str| json!({"schema":"learner-model/v2","action":"update","request_id":request_id,"event_dispositions":[{"event_id":event,"outcome":outcome}]});

    let unsupported = call(close("pose-task", "processed"));
    let error = &unsupported["error"];
    assert_eq!(error["code"], "invalid_variant", "{unsupported}");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.starts_with("event_dispositions[0].outcome: "),
        "{message}"
    );
    assert!(message.contains(&event), "{message}");
    assert!(
        message.contains("A turn that records nothing takes no_change."),
        "{message}"
    );
    assert_eq!(
        error["recovery"]["field_path"], "event_dispositions[0].outcome",
        "{unsupported}"
    );
    let instruction = error["recovery"]["instruction"].as_str().unwrap();
    assert!(instruction.contains("as no_change"), "{instruction}");
    assert!(instruction.contains("stays pending"), "{instruction}");

    let closed = call(close("pose-task", "no_change"));
    assert_eq!(closed["update_status"], "committed", "{closed}");

    let again = call(close("pose-task-checkpoint", "no_change"));
    let error = &again["error"];
    assert_eq!(error["code"], "events_already_processed", "{again}");
    assert_eq!(
        error["message"],
        format!(
            "event_dispositions[0]: {event} was already closed by request pose-task. Leave this disposition out."
        ),
        "{again}"
    );
    assert_eq!(
        error["recovery"]["field_path"], "event_dispositions[0]",
        "{again}"
    );
    assert!(
        error["recovery"]["instruction"]
            .as_str()
            .unwrap()
            .contains("without this disposition"),
        "{again}"
    );

    let next = claude_prompt(&e, "conv", "p-2", "is it 950?");
    assert!(next.contains("; pending 1;"), "{next}");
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
fn malformed_context_calls_name_both_complete_shapes() {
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
            "{\"schema\":\"learner-model/v2\",\"action\":\"status\"|\"prepare\"",
        ] {
            assert!(stderr.contains(required), "{request}: {stderr}");
        }
    }
}

#[test]
fn context_without_an_action_loads_a_stage_or_prepares_a_goal() {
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
    for request in [
        json!({"goal":"confidence intervals"}),
        json!({"schema":"learner-model/v2","goal":"confidence intervals","original_query":"can we do intervals?"}),
    ] {
        let prepared = v2::tool(&e, "claude", "conv", "context", request.clone());
        assert_eq!(prepared["memory_generation"], 0, "{request}: {prepared}");
        assert!(prepared["memories"].is_array(), "{request}: {prepared}");
    }
}

#[test]
fn malformed_memory_calls_name_the_search_read_and_browse_shapes() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    for request in [
        json!({"schema":"learner-model/v2","action":"search","query":"intervals"}),
        json!({"schema":"learner-model/v2","action":"read","kind":"event","id":"e-1"}),
    ] {
        let output = v2::tool_output(&e, "claude", "conv", "memory", request.clone());
        assert!(!output.status.success(), "{request}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        for required in [
            "\"action\":\"search\",\"goal\"",
            "\"refs\":[{\"kind\":\"current_memory\"|\"observation\"|\"event\",\"id\"",
            "\"action\":\"browse\"",
        ] {
            assert!(stderr.contains(required), "{request}: {stderr}");
        }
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

fn compaction(e: &TestEnvironment, thread: &str) -> std::process::Output {
    let input = json!({"session_id":thread,"cwd":e.workspace,"hook_event_name":"SessionStart","source":"compact"});
    let output = run_hook_with_host_flag(e, &e.workspace, "session-start", input, "claude");
    assert!(output.status.success(), "{output:?}");
    output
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
fn the_runtime_restates_the_core_rules_after_a_compaction() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let core = served_core(&e);

    let idle = v2::context(&compaction(&e, "claude-idle"));
    assert!(!idle.contains(CORE_HEADING), "{idle}");

    v2::start(&e, "claude", "claude-lesson");
    let claude = v2::context(&compaction(&e, "claude-lesson"));
    assert!(claude.contains(&core), "{claude}");
    assert!(
        claude.contains("interpret this learner turn with learning_step"),
        "{claude}"
    );
    assert!(!claude.contains("load the learn skill"), "{claude}");
    assert!(claude.len() <= 4096, "{} bytes", claude.len());
}

#[test]
fn one_command_turns_the_core_rules_off_for_a_study_folder() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let core = served_core(&e);
    let switch = |state: &str| {
        let output = e
            .command_in(&e.workspace)
            .args(["core-rules", state])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    v2::start(&e, "claude", "claude-lesson");

    assert!(switch("off").starts_with("Core rules off"));
    let claude = v2::context(&compaction(&e, "claude-lesson"));
    assert!(!claude.contains(CORE_HEADING), "{claude}");
    assert!(
        claude.contains("After a new conversation or compaction, Read .magnesium/INSTRUCTIONS.md"),
        "{claude}"
    );
    assert!(served_core(&e).contains("unaided retrieval"));

    assert!(switch("on").starts_with("Core rules on"));
    let claude = v2::context(&compaction(&e, "claude-lesson"));
    assert!(claude.contains(&core), "{claude}");

    let elsewhere = e.root.join("not-a-study-folder");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let refused = e
        .command_in(&elsewhere)
        .args(["core-rules", "off"])
        .output()
        .unwrap();
    assert!(!refused.status.success(), "{refused:?}");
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
            && signals.contains("`Confidence:` (from the line, theirs for the answer if the message is one; otherwise it means nothing)")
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
