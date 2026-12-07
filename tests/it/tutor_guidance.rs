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

const CORE_HEADING: &str = "## Core rules";
const REMINDER: &str = "Teaching reply: one idea, under 200 words, end with one task.";
const WHEN_CONFUSED: &str =
    "If the learner is confused, ask one question to find out why before explaining.";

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
fn served_instructions_ask_for_plain_learner_facing_save_failures() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = v2::tool(
        &e,
        host,
        "plain-words",
        "context",
        json!({"action":"instructions","host":host,"stage":"teach_and_practice","operation":"tool_recipes"}),
    );
    let text = served["text"].as_str().unwrap();
    assert!(text.contains("never expose tool names, fields, error codes, or IDs."));
    assert!(
        served["files"]
            .to_string()
            .contains("contracts/tool-recipes.md")
    );
}

#[test]
fn served_instructions_say_how_to_close_a_turn_that_records_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = v2::tool(
        &e,
        host,
        "close-once",
        "context",
        json!({"action":"instructions","host":host,"stage":"teach_and_practice"}),
    );
    let text = served["text"].as_str().unwrap();
    assert!(
        text.contains("Close each message once via `event_dispositions` (`processed` with observation, `no_change` without; omit on later calls in the same turn)."),
        "{text}"
    );
}

#[test]
fn served_instructions_skip_the_task_only_on_the_learners_terms() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = v2::tool(
        &e,
        host,
        "task-exits",
        "context",
        json!({"action":"instructions","host":host,"stage":"teach_and_practice"}),
    );
    let text = served["text"].as_str().unwrap();
    assert!(
        text.contains(
            "End with one chat task—skip only for explanation-only, plain fact, answers-only/no-quiz, or session end."
        ),
        "{host}"
    );
    for exit in ["already observed", "not yet usable"] {
        assert!(
            !text.contains(exit),
            "{host} still skips the task when {exit}"
        );
    }
}

#[test]
fn served_instructions_teach_a_new_kind_of_problem_with_a_similar_worked_problem() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let rules = [
        "then give a changed version to solve alone.",
        "give a faded example with missing steps to fill in, then a full problem.",
        "Failure on the solo problem, a cold redo, or a delayed check steps help back one level.",
        "A learner who can start gets no example.",
        "Never write help levels into memories—Magnesium tracks them.",
        "record an attempt with `no_start: true` (and `kind` + course-map item ID if mapped) before replying, then follow the runtime's `help_levels`",
        "Requested full solutions and fails-twice rewrites are not `no_start`.",
        "rewrite with smaller steps or a worked example without lowering the pass bar.",
        "Never work the exact target or upcoming paper problem unless asked for its full solution.",
    ];
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "worked-example",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for stage in ["teach_and_practice", "papers_loop"] {
        let text = served(stage);
        for rule in rules {
            assert!(text.contains(rule), "{host}/{stage}: {rule}");
        }
        assert!(!text.contains("example step ("), "{host}/{stage}");
        assert!(!text.contains("record \"example step"), "{host}/{stage}");
    }
    let teach = served("teach_and_practice");
    for required in [
        "| Knows how to start | Let them try first (no anchor question) |",
        "| No start on new problem of a `kind`: `help_levels` = `full` | Work a similar problem",
        "| No start on new problem of a `kind`: `help_levels` = `partly worked` | Give a faded example",
        "| No start on new problem of a `kind`: `help_levels` = `problem only` | Give the problem directly |",
        "| No start on same problem / changed version | Take a smaller step from the existing example |",
        "Priority when conditions conflict:",
        "record an attempt (`first_try: \"declined\"`, `kind`, course-map item ID if mapped, `no_start: true`) and follow the returned `help_levels`.",
        "Send the same `kind` on the changed/full problem (`help: \"none\"` unless helped on that problem itself).",
        "Never write help levels in memories or checkpoints.",
    ] {
        assert!(teach.contains(required), "{host}: {required}");
    }
    let papers = served("papers_loop");
    for required in [
        "`readings` help level via `no_start` if stuck or Rule 4 worked case",
        "Magnesium computes readings (`untested`, `open`, `conditional`, `sound`) and kind help levels from the record and returns them in `readings`—never write readings or help levels into memories.",
    ] {
        assert!(papers.contains(required), "{host}: {required}");
    }
    let contract = v2::tool(
        &e,
        host,
        "worked-example",
        "context",
        json!({"action":"instructions","host":host,"stage":"teach_and_practice","operation":"state_and_evidence"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        contract.contains(
            "Never store help levels or tag readings in memories—Magnesium computes both."
        ) && !contract.contains("example step (KIND)"),
        "{host}"
    );
}

#[test]
fn the_spaced_redo_rules_are_served_with_the_tool_recipes() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "spaced-redos",
            "context",
            json!({"action":"instructions","host":host,"stage":stage,"operation":"tool_recipes"}),
        )
    };
    let papers = served("papers_loop");
    assert_eq!(papers["deferred_modules"], json!([]), "{host}: {papers}");
    let text = papers["text"].as_str().unwrap();
    for rule in [
        "A row closes after 3 cold unaided passes on 3 different days (≥ 1 day after repair, then ≥ 3 and ≥ 7 days, compressed before test date; in-time for `Type S`).",
        "Early attempts don't count; failed due redos reset the row",
        "Magnesium owns the `Gaps` table and schedules redos—never edit it or write dates/statuses.",
        "completed repairs send `practice: {item: \"<plan>#<n>\", repaired, next: {question, answer_key}}`",
        "redos name rows in `counts_for`",
        "lost marks carry `gap: {type, what_went_wrong}`",
    ] {
        assert!(text.contains(rule), "{host}/papers_loop: {rule}");
    }
    let review = served("review_and_transfer");
    let rule =
        "a gap-log row's `Next redo` is its only schedule (never create a review suggestion)";
    assert!(
        review["text"].as_str().unwrap().contains(rule),
        "{host}/review_and_transfer: {rule}"
    );
}

#[test]
fn the_runtime_brings_in_an_old_gap_log_and_the_papers_skill_adds_only_the_template_steps() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let papers = v2::tool(
        &e,
        host,
        "gap-log-upgrade",
        "context",
        json!({"action":"instructions","host":host,"stage":"papers_loop","operation":"tool_recipes"}),
    );
    let text = papers["text"].as_str().unwrap();
    for step in [
        "**An older gap log:**",
        "Magnesium imports older gap logs on paper-stage load, keeps a backup, and reports failures under `gap_logs.not_imported`",
        "also follow the `papers` skill's template steps",
    ] {
        assert!(text.contains(step), "{host}: {step}");
    }
    for retired in [
        "Rename `Cold-redo date`",
        "## Upgrade an old gap log",
        "tomorrow's date",
    ] {
        assert!(!text.contains(retired), "{host}: {retired}");
    }
    let skill = include_str!("../../claude-plugin/skills/papers/SKILL.md");
    let (_, section) = skill.split_once("## Upgrade an old gap log").unwrap();
    let section = section.split("\n## ").next().unwrap();
    assert!(
        section.contains("papers_loop") && section.contains("`## Gaps`"),
        "{section}"
    );
    for served_step in [
        "Cold-redo date",
        "Passes",
        "Dismiss",
        "tomorrow",
        "today",
        "exactly",
        "after `Type`",
        "empty in every row",
    ] {
        assert!(
            !section.contains(served_step),
            "the papers skill repeats a served step of the upgrade ({served_step}): {section}"
        );
    }
}

#[test]
fn the_verb_the_help_screen_offers_for_unreadable_lines_is_served_and_listed() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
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
        "the papers skill's loop verbs, which the learner types after /magnesium:papers, do not list {verb:?}"
    );
    let host = "claude";
    let served = v2::tool(
        &e,
        host,
        "fix-plan-files",
        "context",
        json!({"action":"instructions","host":host,"stage":"papers_loop","operation":"tool_recipes"}),
    );
    let text = served["text"].as_str().unwrap();
    for part in [
        verb,
        "fix every `unreadable` entry from `magnesium digest` at its `file`/`line`",
        "`unreadable`",
        "rerunning until clean",
    ] {
        assert!(text.contains(part), "{host}: {part}");
    }
}

#[test]
fn served_instructions_ask_a_confused_learner_one_question_before_explaining() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let rule = "A confused learner gets one diagnostic question first, with no explanation yet.";
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "confused",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for stage in [
        "orient_and_probe",
        "plan_and_route",
        "teach_and_practice",
        "interpret_and_repair",
        "review_and_transfer",
        "consolidate_and_resume",
        "papers",
        "papers_loop",
    ] {
        assert!(served(stage).contains(rule), "{host}/{stage}: {rule}");
    }
    assert!(
        served("teach_and_practice")
            .contains("| Confused or lost | One plain-word, symbol-free concrete case (< 1 min), no explanation yet |"),
        "{host}"
    );
    assert!(
        served("interpret_and_repair").contains("If confusion persists after explaining"),
        "{host}"
    );
    assert!(
        served("orient_and_probe").contains("unless the learner says they are confused"),
        "{host}"
    );
}

#[test]
fn served_instructions_build_each_explanation_from_an_anchor() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let rules = [
        "then forward from an **anchor** (a skill shown by the learner's own unaided work, not a learning style); name the anchor if one fits.",
        "keep `anchor:` lines in `state_text`; let Magnesium track help levels and tag readings",
    ];
    let question = "\"What do you already know that looks like this?\"";
    let skip_cases = [
        ("teach_and_practice", "and no higher-priority move applies"),
        (
            "interpret_and_repair",
            "skip `\"What do you already know that looks like this?\"` right after any question, explicit request, or fails-twice rewrite",
        ),
    ];
    let procedure = [
        "all_of: [\"anchor\"]",
        "lowercase `anchor:` line",
        "`state_text`",
    ];
    let host = "claude";
    let served = |stage: &str, operation: Option<&str>| {
        let mut request = json!({"action":"instructions","host":host,"stage":stage});
        if let Some(operation) = operation {
            request["operation"] = json!(operation);
        }
        v2::tool(&e, host, "anchors", "context", request)["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for stage in [
        "orient_and_probe",
        "plan_and_route",
        "teach_and_practice",
        "interpret_and_repair",
        "review_and_transfer",
        "consolidate_and_resume",
        "papers",
        "papers_loop",
    ] {
        let text = served(stage, None);
        for rule in rules {
            assert!(text.contains(rule), "{host}/{stage}: {rule}");
        }
        assert!(
            !text.contains("literal_terms [\"anchor:\"]"),
            "{host}/{stage} looks anchors up without the topic, and a search returns at most 24"
        );
        assert!(
            !text.contains("the memory wins"),
            "{host}/{stage} repeats the rule that belongs to the state_and_evidence contract"
        );
        let skip = skip_cases.iter().find(|(name, _)| *name == stage);
        assert_eq!(
            text.contains(question),
            skip.is_some(),
            "{host}/{stage} serves the anchor question only with its skip cases"
        );
        if let Some((_, skip)) = skip {
            assert!(text.contains(skip), "{host}/{stage}: {skip}");
            for step in procedure {
                assert!(text.contains(step), "{host}/{stage}: {step}");
            }
        }
    }
    for (stage, operation, required) in [
        (
            "orient_and_probe",
            None,
            "`all_of: [\"anchor\"]` + topic in `any_of`",
        ),
        (
            "plan_and_route",
            None,
            "search memories (`all_of: [\"anchor\"]`, `any_of`: goal + needed skills)",
        ),
        (
            "teach_and_practice",
            None,
            "never use a tutor explanation, source, or self-report as an anchor",
        ),
        (
            "papers_loop",
            None,
            "add a lowercase `anchor:` line to `state_text`",
        ),
    ] {
        assert!(
            served(stage, operation).contains(required),
            "{host}/{stage}: {required}"
        );
    }
    let rule = "Store one line in that skill's `state_text` starting with lowercase `anchor:` citing their work";
    for stage in [
        "teach_and_practice",
        "interpret_and_repair",
        "papers",
        "papers_loop",
    ] {
        let text = v2::tool(
            &e,
            host,
            "anchors",
            "context",
            json!({"action":"instructions","host":host,"stage":stage,"operation":"state_and_evidence"}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains(rule), "{host}/{stage}: {rule}");
    }
}

#[test]
fn served_instructions_give_a_stuck_learner_the_worked_example_before_any_anchor_question() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let policy = "work a similar problem (on an anchor if one fits; never delay for one)";
    let by_stage: [(&str, &[&str]); 2] = [
        (
            "teach_and_practice",
            &[
                "(5) no-starting-move worked-example row -> (6) anchor question",
                "Let them try first (no anchor question)",
                "Work a similar problem (on an anchor if one fits, never delayed for one)",
            ],
        ),
        (
            "interpret_and_repair",
            &[
                "no-starting-move learners get the policy worked example first, never an anchor question",
                "build explanations from them",
            ],
        ),
    ];
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "example-first",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (stage, required) in by_stage {
        let text = served(stage);
        assert!(text.contains(policy), "{host}/{stage}: {policy}");
        for rule in required {
            assert!(text.contains(rule), "{host}/{stage}: {rule}");
        }
    }
}

#[test]
fn served_instructions_make_an_anchor_only_from_an_unaided_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "unaided",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(
        served("teach_and_practice")
            .contains("After an **unaided** correct check (no hint/step/solution given, and not copying a just-shown worked example), append a lowercase `anchor:` line"),
        "{host}/teach_and_practice"
    );
    assert!(
        served("interpret_and_repair")
            .contains("only after an unaided correct check (never copied work)"),
        "{host}/interpret_and_repair"
    );
    assert!(
        served("papers_loop").contains("for a skill shown by an unaided full-mark part"),
        "{host}: a marked part can be helped"
    );
}

#[test]
fn served_papers_build_asks_when_and_where_the_learner_will_practise() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "sessions",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let papers = served("papers");
    for required in [
        "when/where they will practise and a miss backup (suggesting a realistic fit they can accept or skip)",
        "never invent hours—omit if unstated",
        "`course_map write` `facts.sessions`",
        "\"If it is <days> at <HH:MM>, then I <what> <where>.\"",
        "\"If I miss...\"",
    ] {
        assert!(papers.contains(required), "{host}/papers: {required}");
    }
    let loop_text = served("papers_loop");
    for required in [
        "update `facts.sessions`",
        "\"If it is <days> at <HH:MM>, then I <what> <where>.\"",
        "\"If I miss...\"",
    ] {
        assert!(
            loop_text.contains(required),
            "{host}/papers_loop: {required}"
        );
    }
}

#[test]
fn served_instructions_ask_how_sure_the_learner_is_of_each_answer() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "confidence",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let papers_loop = served("papers_loop");
    for required in [
        "Ask for `S` (sure), `U` (unsure), or `G` (guess) after each answer in papers and cold redos (or before marking an unlettered paper); note a decline in memory and stop asking.",
        "One letter on a question covers its parts; record as `confidence` (omit for lone `?`).",
        "show an `S`/`U`/`G` vs right (full marks)/wrong table per part (excluding stretch) and save counts in Scores Notes.",
        "`Conf` is never evidence and never passes/closes rows or changes readings.",
        "failed due redos reset the row and update `Conf` if present.",
    ] {
        assert!(
            papers_loop.contains(required),
            "{host}/papers_loop: {required}"
        );
    }
    assert!(
        served("papers").contains("and `S`/`U`/`G` after each answer."),
        "{host}/papers"
    );
    assert!(
        served("review_and_transfer").contains("load `papers_loop` before running a redo."),
        "{host}/review_and_transfer"
    );
    for stage in [
        "orient_and_probe",
        "plan_and_route",
        "teach_and_practice",
        "interpret_and_repair",
        "review_and_transfer",
        "consolidate_and_resume",
        "papers",
        "papers_loop",
    ] {
        let text = served(stage);
        for (at, _) in text.match_indices("S row") {
            let before = &text[..at];
            assert!(
                before.ends_with("Type ") || before.ends_with("Conf "),
                "{host}/{stage}: the bare S row at byte {at} could mean slow or sure"
            );
        }
    }
}

#[test]
fn served_instructions_repair_sure_mistakes_first() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "sure-first",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(
        served("papers_loop")
            .contains("Repair `Conf S` rows first (Rule 4 still orders steps after two fails)."),
        "{host}/papers_loop"
    );
    let repair = served("interpret_and_repair");
    for required in [
        "fix wrong-and-sure mistakes (`Conf S`) first",
        "Confidence is never evidence of ability",
        "see `papers-loop` for combined ordering",
    ] {
        assert!(
            repair.contains(required),
            "{host}/interpret_and_repair: {required}"
        );
    }
}

#[test]
fn served_orientation_opens_a_new_topic_with_three_graded_questions() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let text = v2::tool(
        &e,
        host,
        "start-high",
        "context",
        json!({"action":"instructions","host":host,"stage":"orient_and_probe"}),
    )["text"]
        .as_str()
        .unwrap()
        .to_owned();
    for rule in [
        "Pose up to **three graded concrete cases**, one per turn: easy -> middle of route -> hardest step needed",
        "never asking for definitions; introduce names/symbols after they try",
        "Explain nothing between them; record each answer as a first-try attempt.",
        "Stop at the first miss, state in one line what they got right, and teach from there without re-teaching what passed.",
        "After three right answers, aim sharply higher.",
        "skip if `earlier_answers`/memories exist, for plain factual questions, or if the learner named a starting point",
        "ask at most one discriminating diagnostic question",
    ] {
        assert!(text.contains(rule), "{host}/orient_and_probe: {rule}");
    }
}

#[test]
fn served_instructions_ask_for_a_guess_before_each_new_step() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "guess-first",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let teach = served("teach_and_practice");
    for rule in [
        "Before explaining an unseen step, ask what they think comes next and why",
        "a rough guess is enough",
        "open with what the guess got right/wrong, explain, and end with its check task.",
        "never record a wrong guess as a gap",
        "a right guess with sound reasoning counts as unaided",
        "(6) anchor question -> (7) other rows -> (8) pre-step guess.",
    ] {
        assert!(teach.contains(rule), "{host}/teach_and_practice: {rule}");
    }
    assert!(
        served("interpret_and_repair").contains(
            "never log a question, quote, or requested pre-step guess as an error or gap."
        ),
        "{host}/interpret_and_repair"
    );
}

#[test]
fn served_instructions_look_at_every_figure_before_the_learner_sees_it() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    for (stage, required) in [
        (
            "teach_and_practice",
            &[
                "render it to an image and inspect it for overlap, clipping, or missing labels before showing it",
                "headless browser if available",
                "fall back to text/Mermaid if rendering fails",
            ][..],
        ),
        (
            "papers",
            &[
                "Render figures/pages to images and inspect them before delivery",
                "run scripts headless if available",
                "fall back to text/Mermaid if unrenderable",
            ][..],
        ),
    ] {
        let text = v2::tool(
            &e,
            host,
            "figures",
            "context",
            json!({"action":"instructions","host":host,"stage":stage}),
        )["text"]
            .as_str()
            .unwrap()
            .to_owned();
        for rule in required {
            assert!(text.contains(rule), "{host}/{stage}: {rule}");
        }
    }
}

#[test]
fn served_instructions_use_three_question_shapes_that_resist_pattern_matching() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let host = "claude";
    let served = |stage: &str| {
        v2::tool(
            &e,
            host,
            "shapes",
            "context",
            json!({"action":"instructions","host":host,"stage":stage,"operation":"tool_recipes"}),
        )
    };
    let by_stage: [(&str, &[&str]); 3] = [
        (
            "papers",
            &[
                "anti-pattern-matching shapes",
                "**give result, ask why** (marks only for valid reason)",
                "**two look-alikes, one difference**",
                "**break one assumption**",
            ],
        ),
        (
            "papers_loop",
            &[
                "For `Type K` rows, prefer give-result/ask-why (first part must produce the result from a blank page; both parts required to pass), two look-alikes, or break-an-assumption.",
            ],
        ),
        (
            "teach_and_practice",
            &[
                "Prefer tasks that resist pattern-matching for conceptual gaps:",
                "**give result, ask why** (full marks require a valid reason)",
                "**two look-alikes, one difference**",
                "**break one assumption**",
            ],
        ),
    ];
    for (stage, rules) in by_stage {
        let loaded = served(stage);
        assert_eq!(loaded["deferred_modules"], json!([]), "{host}/{stage}");
        let text = loaded["text"].as_str().unwrap();
        for rule in rules {
            assert!(text.contains(rule), "{host}/{stage}: {rule}");
        }
    }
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
            "\"stage\":\"orient_and_probe\"|",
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
        json!({"stage":"orient_and_probe"}),
        json!({"host":"claude","stage":"orient_and_probe"}),
        json!({"action":"instructions","stage":"orient_and_probe"}),
    ] {
        let loaded = v2::tool(&e, "claude", "conv", "context", request.clone());
        assert_eq!(loaded["status"], "served", "{request}: {loaded}");
        assert_eq!(
            loaded["files"],
            json!([
                "MAGNESIUM.md",
                "teaching-policy.md",
                "adapters/claude.md",
                "workflows/orient-and-probe.md"
            ]),
            "{request}: {loaded}"
        );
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
        json!({"action":"instructions","host":"claude","stage":"plan_and_route"}),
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
fn every_stage_serves_the_core_rules() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let core = served_core(&e);
    for rule in [
        "teaches one idea in under 200 words, and ends with one chat task.",
        "Before explaining a new step, ask for a guess and why.",
        "Open a new topic with `orient-and-probe`'s graded cases; answer a lost learner with one plain-word, symbol-free concrete case (< 1 min) and no explanation.",
        "Names, symbols, and definitions come after they attempt a step.",
        "Plain factual questions on introduced terms get a one-line answer and no task.",
        "**A task stands alone.** Restate every number, name, condition, and quoted learner snippet",
        "these words are saved as the task.",
        "If a wrong model yields the same answer, ask one discriminating follow-up.",
        "Tick a plan item only after a later-day unaided pass.",
        "Give requested model answers as help, then re-test cold the next day.",
        "**A plan request ends with a task** answerable in chat (~2 min).",
        "Never send the learner away to read plans, logs, or source files (timed papers excepted).",
    ] {
        assert!(core.contains(rule), "{rule}");
    }
    for stage in [
        "orient_and_probe",
        "plan_and_route",
        "teach_and_practice",
        "interpret_and_repair",
        "review_and_transfer",
        "consolidate_and_resume",
        "papers",
        "papers_loop",
    ] {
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
    assert!(served_core(&e).contains("**Start from one concrete case.**"));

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
fn a_skill_names_the_older_tool_only_in_lines_that_say_they_are_for_where_turn_is_not_offered() {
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
        let with_turn = skill
            .split("\n\n")
            .find(|paragraph| paragraph.starts_with("When the turn tool is offered"))
            .unwrap_or_else(|| panic!("{name} says nothing for where turn is offered"));
        assert!(
            !with_turn.contains("learning_step") || with_turn.contains("learning_step is refused"),
            "{name}: {with_turn}"
        );
        for paragraph in skill
            .split("\n\n")
            .filter(|paragraph| paragraph.contains("learning_step") && *paragraph != with_turn)
        {
            assert!(
                paragraph.starts_with("Where turn is not offered"),
                "{name} names the older tool in a line a lesson that records with turn can take as its own: {paragraph}"
            );
        }
    }
    for skill in [
        include_str!("../../claude-plugin/skills/learn/SKILL.md"),
        include_str!("../../claude-plugin/skills/papers/SKILL.md"),
    ] {
        assert!(
            skill.contains("learning_step is refused"),
            "the skill does not say what the runtime does with the older tool where turn is offered"
        );
    }
}

#[test]
fn the_guidance_puts_a_prediction_before_the_explanation_that_would_answer_it() {
    let lesson = include_str!("../../src/workspace/learning/lesson.md");
    let causal = lesson
        .lines()
        .find(|line| line.contains("`causal` model"))
        .expect("the line on a causal model");
    assert!(
        causal.contains("predict before you explain") && causal.contains("explain it back"),
        "{causal}"
    );
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    let predict = window
        .lines()
        .find(|line| line.contains("`predict`:"))
        .expect("the predict format");
    assert!(predict.contains("*before* you explain it"), "{predict}");
}

#[test]
fn lesson_and_window_guidance_include_deterministic_compute_and_socratic_craft() {
    let lesson = include_str!("../../src/workspace/learning/lesson.md");
    for required in [
        "`compute`",
        "key: \"computed\"",
        "devil's advocate",
        "expose contradictions",
        "find the flaw",
        "Cut empty praise",
        "Never credit the learner with rigor",
    ] {
        assert!(lesson.contains(required), "lesson.md missing: {required}");
    }
    let window = include_str!("../../src/workspace/learning/notes/window.md");
    assert!(
        window.contains("`compute`") && window.contains("key: \"computed\""),
        "{window}"
    );
    assert!(
        !window.contains("You cannot run code here"),
        "window.md still claims code cannot run: {window}"
    );
    let engine = include_str!("../../src/workspace/learning/notes/window-engine.md");
    assert!(engine.contains("`compute`"), "{engine}");
}

#[test]
fn a_planning_run_the_runtime_starts_is_told_it_writes_the_order_and_holds_every_cut() {
    let planning = include_str!("../../src/workspace/learning/workflows/planning.md");
    let own = planning
        .lines()
        .find(|line| line.contains("the runtime starts you by itself"))
        .expect("the line on a run nobody asked for");
    assert!(
        own.contains("the new order is yours to write")
            && own.contains("every cut is written as not yet agreed")
            && !own.contains("propose the new order"),
        "{own}"
    );
}
