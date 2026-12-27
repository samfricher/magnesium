#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use common::{executable, until};
use mg_core::agent::{AgentEvent, Decision, NoticeKind, Payment, Signals};
use mg_core::claude::ClaudeCode;
use mg_core::{Manager, Store, runtime};
use serde_json::Value;

const RUNTIME: &str = r#"#!/bin/sh
case "$1" in
--version) echo "magnesium $(cat "$0-version" 2>/dev/null || echo 1)" && exit ;;
init) pwd >> "$0-prepared" && exit ;;
adapter) [ ! -e slow ] || sleep 2; echo '{"text":"Teach by asking."}' && exit ;;
attempts) cat marks.json 2>/dev/null && exit ;;
esac
exit 2
"#;

static SURROUNDINGS: LazyLock<()> = LazyLock::new(|| {
    let name = format!("magnesium-{}", std::process::id());
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    executable(&program, RUNTIME);
    for left in ["prepared", "version"] {
        let _ = fs::remove_file(format!("{}-{left}", program.display()));
    }
    unsafe {
        std::env::set_var(runtime::PROGRAM_ENV, program);
        std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-not-a-real-key");
    }
});

struct Bench {
    dir: tempfile::TempDir,
    folder: PathBuf,
    manager: Manager,
    events: Receiver<AgentEvent>,
    seen: Vec<AgentEvent>,
}

impl Bench {
    fn new(extra_env: &str, quiet: Duration) -> Self {
        Self::hearing(extra_env, quiet, Duration::ZERO)
    }

    fn hearing(extra_env: &str, quiet: Duration, page_takes: Duration) -> Self {
        LazyLock::force(&SURROUNDINGS);
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let folder = at.join("study");
        fs::create_dir_all(&folder).unwrap();
        executable(
            &at.join("claude"),
            &format!(
                "#!/bin/sh\n\
                 if [ -e '{at}/deadly' ]; then while read -r line; do case $line in *HISTORY*) exit 1 ;; esac; done; fi\n\
                 export STAND_IN_LOG='{at}/log' STAND_IN_STATE='{at}' {extra_env}\n\
                 exec python3 '{}/tests/stand_in_agent.py' \"$@\"\n",
                env!("CARGO_MANIFEST_DIR"),
                at = at.display(),
            ),
        );
        let (sender, events) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(Store::at(at.join("window"))),
            Arc::new(ClaudeCode::with_program(at.join("claude"))),
            Arc::new(move |event| {
                let ended = matches!(event, AgentEvent::TurnEnded { .. });
                let _ = sender.lock().unwrap().send(event);
                if ended {
                    std::thread::sleep(page_takes);
                }
            }),
        )
        .with_quiet(quiet);
        Self {
            dir,
            folder,
            manager,
            events,
            seen: Vec::new(),
        }
    }

    fn open(&self, resume: bool) {
        self.manager
            .open_session_at(&self.folder, resume, None, None)
            .unwrap();
    }

    fn until(&mut self, what: &str, matches: impl Fn(&AgentEvent) -> bool) -> AgentEvent {
        until(&self.events, &mut self.seen, what, matches)
    }

    fn reply(&mut self) -> String {
        self.seen.clear();
        self.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
        self.seen
            .iter()
            .filter_map(|event| match event {
                AgentEvent::TextDone { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn say(&mut self, words: &str) -> String {
        self.manager.send(words, None).unwrap();
        self.reply()
    }

    fn say_and_decide(&mut self, words: &str, decision: Decision) -> String {
        self.manager.send(words, None).unwrap();
        let asked = self.until("request", |e| matches!(e, AgentEvent::Permission { .. }));
        let AgentEvent::Permission { id, .. } = asked else {
            unreachable!()
        };
        self.manager.decide(&id, decision).unwrap();
        self.reply()
    }

    fn pause(&self, words: &str) {
        let at = self.dir.path();
        fs::write(at.join("hold"), "").unwrap();
        self.manager.send(words, None).unwrap();
        let started = Instant::now();
        while !at.join("held").exists() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::remove_file(at.join("held")).unwrap();
    }

    fn let_go(&self) {
        fs::remove_file(self.dir.path().join("hold")).unwrap();
    }

    fn marks_are_seen(&self) {
        for seen in ["right", "wrong"] {
            fs::write(self.folder.join(format!("seen-{seen}")), "").unwrap();
        }
    }

    fn told(&self) -> Vec<Value> {
        let all = self.logged("received").into_iter();
        let said = all.filter(|told| told["type"] == "assistant" || told["type"] == "user");
        said.map(|told| match &told["message"]["content"] {
            Value::Array(parts) => parts[0]["text"].clone(),
            text => text.clone(),
        })
        .collect()
    }

    fn lesson(&self) -> String {
        self.manager
            .store()
            .folder(&self.folder)
            .session_id
            .unwrap()
    }

    fn notices(&self) -> Vec<(NoticeKind, &str)> {
        self.seen
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Notice { kind, text } => Some((*kind, text.as_str())),
                _ => None,
            })
            .collect()
    }

    fn logged(&self, kind: &str) -> Vec<Value> {
        fs::read_to_string(self.dir.path().join("log"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|entry| entry["kind"] == kind)
            .map(|entry| entry["value"].clone())
            .collect()
    }

    fn starts(&self) -> Vec<Value> {
        let mut starts = self.logged("start");
        starts.retain(|start| start["args"][0] != "auth");
        starts
    }
}

fn flag<'a>(start: &'a Value, name: &str) -> Option<&'a str> {
    let args = start["args"].as_array().unwrap();
    let at = args.iter().position(|arg| arg == name)?;
    args[at + 1].as_str()
}

fn resumed(start: &Value) -> Option<&str> {
    let args = start["args"].as_array().unwrap();
    args.iter()
        .find_map(|arg| arg.as_str()?.strip_prefix("--resume="))
}

const HOUR: Duration = Duration::from_secs(60 * 60);
const NONE: Duration = Duration::ZERO;
const WENT_ON: [&str; 2] = ["Recorded.", "<study-window>Go on.</study-window>"];

#[test]
fn a_lesson_starts_with_the_tutors_instructions_and_cannot_touch_the_record() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    assert_eq!(bench.say("first"), "You said: first");
    assert_eq!(bench.notices(), []);
    let loaded = |event: &AgentEvent| matches!(event, AgentEvent::Ready { problems, .. } if problems.is_empty());
    assert!(bench.seen.iter().any(loaded), "{:#?}", bench.seen);

    let start = &bench.starts()[0];
    assert!(
        flag(start, "--append-system-prompt")
            .unwrap()
            .ends_with("Teach by asking.")
    );
    assert_eq!(start["MAGNESIUM_GUIDANCE"], "system");
    assert_eq!(start["MAGNESIUM_SURFACE"], "window");
    assert_eq!(start["MAGNESIUM_SESSION"], "on");
    assert_eq!(start["ENABLE_CLAUDEAI_MCP_SERVERS"], "false");
    assert_eq!(flag(start, "--setting-sources"), Some("project,local"));
    assert_eq!(flag(start, "--permission-mode"), Some("auto"));
    assert_eq!(
        flag(start, "--tools"),
        Some("Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash")
    );
    let settings: Value = serde_json::from_str(flag(start, "--settings").unwrap()).unwrap();
    assert_eq!(settings["sandbox"]["enabled"], true);
    assert_eq!(settings["sandbox"]["allowUnsandboxedCommands"], false);
    assert_eq!(settings["sandbox"]["autoAllowBashIfSandboxed"], false);
    assert_eq!(settings["enableAllProjectMcpServers"], false);
    let folder = bench.folder.display();
    let denied = settings["permissions"]["deny"].to_string();
    for tool in ["Edit", "Write"] {
        assert!(denied.contains(&format!("{tool}(/{folder}/.magnesium/**)")));
    }
    assert!(settings["permissions"]["allow"].is_null());
}

#[test]
fn making_a_new_space_leaves_the_lesson_in_another_one_running() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("first");
    let lesson = bench.lesson();
    bench.manager.send("SLOW", None).unwrap();
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    let made = bench.dir.path().join("another");
    bench.manager.new_folder(&made).unwrap();
    assert!(bench.reply().ends_with("word59"), "{:#?}", bench.seen);
    assert_eq!(bench.say("HISTORY"), format!("This is turn 3 of {lesson}."));
    assert_eq!(bench.starts().len(), 1);
}

#[test]
fn a_tutor_without_its_plugin_or_its_record_is_said() {
    let mut bench = Bench::new("STAND_IN_NO_PLUGIN=1", HOUR);
    bench.open(false);
    bench.say("DROPPED");
    let missing = |event: &AgentEvent| matches!(event, AgentEvent::Ready { plugin_missing: true, problems, .. } if problems[0].contains("plugin did not load"));
    assert!(bench.seen.iter().any(missing), "{:#?}", bench.seen);
    bench.say("UNOPENED");
    bench.until("the notice", |e| {
        matches!(e, AgentEvent::Notice { kind: NoticeKind::RecordUnopened, text } if text.ends_with("It ran on Opus 5.5 at Claude Code’s usual effort."))
    });
}

#[test]
fn a_study_folder_gets_the_new_tools_before_its_first_lesson_after_an_update() {
    let bench = Bench::new("", HOUR);
    fs::create_dir_all(bench.folder.join(".magnesium")).unwrap();
    let program = std::env::var(runtime::PROGRAM_ENV).unwrap();
    let prepared = || fs::read_to_string(format!("{program}-prepared")).unwrap_or_default();
    let here = format!("{}\n", bench.folder.display());

    bench.open(false);
    bench.open(false);
    assert_eq!(prepared(), here);
    fs::write(format!("{program}-version"), "2").unwrap();
    bench.open(true);
    assert_eq!(prepared(), here.repeat(2));
}

#[test]
fn the_plan_pays_even_with_an_api_key_on_the_mac_and_another_payer_is_named() {
    let mut bench = Bench::new("", HOUR);
    for (payment, had_a_key) in [(Payment::Plan, false), (Payment::ApiKey, true)] {
        let account = bench.manager.set_payment(payment);
        assert_eq!(account.problem, None);
        bench.open(false);
        bench.say("hello");
        assert_eq!(bench.starts().last().unwrap()["api_key"], had_a_key);
        assert_eq!(bench.notices(), []);
    }

    let mut bench = Bench::new("STAND_IN_KEY_SOURCE=apiKeyHelper", HOUR);
    let account = bench.manager.account();
    let problem = account.problem.unwrap();
    assert!(problem.contains("not your Claude plan"), "{problem}");
    bench.open(false);
    bench.say("hello");
    let notices = bench.notices();
    assert!(
        matches!(notices[..], [(NoticeKind::SignIn, text)] if text.contains("not your Claude plan"))
    );
}

#[test]
fn a_sign_in_that_ran_out_is_said_and_the_lesson_goes_on_after_signing_in() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("first");
    assert_eq!(bench.say("EXPIRED answer"), "", "never the tutor's words");
    let words = "Claude Code is signed out. Sign in, then send your message again.";
    assert!(bench.notices().contains(&(NoticeKind::SignIn, words)));
    assert!(!bench.manager.account().signed_in);

    bench.manager.sign_in().unwrap();
    let started = Instant::now();
    while !bench.manager.account().signed_in {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(bench.say("again"), "You said: again");
}

#[test]
fn a_tutor_that_hangs_is_ended_and_the_same_lesson_takes_the_next_message() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("first");
    let lesson = bench.lesson();
    bench.manager.send("HANGS", None).unwrap();
    bench.manager.interrupt().unwrap();
    let ended = bench.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    assert!(matches!(
        ended,
        AgentEvent::TurnEnded {
            interrupted: true,
            error: None,
            ..
        }
    ));
    bench.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    assert_eq!(bench.say("HISTORY"), format!("This is turn 3 of {lesson}."));
}

#[test]
fn a_lesson_claude_code_no_longer_has_goes_on_in_a_clean_conversation() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("first");
    let lesson = bench.lesson();
    bench.manager.shut_down();
    fs::remove_file(bench.dir.path().join(format!("{lesson}.json"))).unwrap();
    bench.open(true);
    bench.until("exit", |e| {
        matches!(e, AgentEvent::Exited { expected: false, detail: Some(why) } if why.contains("No conversation found"))
    });
    assert!(bench.say("HISTORY").starts_with("This is turn 1 of "));
    assert_eq!(bench.lesson(), lesson);
    let starts = bench.starts();
    assert_eq!(resumed(&starts[1]), Some(lesson.as_str()));
    assert_eq!(resumed(&starts[2]), None, "it is not asked for twice");
    assert_eq!(starts[2]["MAGNESIUM_LESSON"], lesson.as_str());
}

#[test]
fn a_clean_conversation_keeps_the_model_and_what_was_allowed_and_nothing_more() {
    let mut bench = Bench::new("", NONE);
    bench.open(false);
    let changed = bench.say_and_decide("PLANEDIT", Decision::AllowAlways);
    assert_eq!(changed, "The plan was changed.");
    let lesson = bench.lesson();
    bench
        .manager
        .set_model_at(&bench.folder, Some(&lesson), true, "sonnet", Some("high"))
        .unwrap();

    assert_eq!(bench.say("PLANEDIT"), changed, "it is not asked again");
    let start = &bench.starts()[1];
    assert_eq!(resumed(start), None);
    assert_eq!(start["MAGNESIUM_LESSON"], lesson.as_str());
    assert_eq!(flag(start, "--model"), Some("claude-sonnet-5-5"));
    assert_eq!(flag(start, "--effort"), Some("high"));

    let remembered = "The command ran and it is remembered.";
    assert_eq!(
        bench.say_and_decide("PERMISSION", Decision::AllowAlways),
        remembered
    );
    let once = bench.say_and_decide("PERMISSION", Decision::AllowOnce);
    assert_eq!(
        once, "The command ran.",
        "Claude Code's settings hold it, not the window"
    );
    assert_eq!(bench.lesson(), lesson);
}

#[test]
fn a_message_a_clean_conversation_dies_on_reaches_the_one_before_it_whole() {
    let mut bench = Bench::new("", NONE);
    bench.open(false);
    bench.say("first");
    let lesson = bench.lesson();
    fs::write(bench.dir.path().join("deadly"), "").unwrap();
    let signals = Signals {
        line: true,
        ..Signals::default()
    };
    bench.manager.send("HISTORY", Some(signals)).unwrap();
    assert_eq!(bench.reply(), format!("This is turn 2 of {lesson}."));
    assert_eq!(bench.notices(), []);
    let told = bench.logged("received").last().unwrap().to_string();
    assert!(told.contains("Sent from: the line"), "{told}");
}

#[test]
fn a_planning_run_follows_the_lessons_model_and_reports_to_the_tutor() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("first");
    let lesson = bench.lesson();
    bench
        .manager
        .set_model_at(&bench.folder, Some(&lesson), true, "haiku", Some("low"))
        .unwrap();
    assert_eq!(bench.say("PLANNING"), "You said: PLANNING");
    assert_eq!(
        bench.reply(),
        "You said: <agent-message from=\"magnesium:planner\">\nPlan built.\n</agent-message>"
    );
    let starts = bench.starts();
    let planner = starts.last().unwrap();
    assert_eq!(flag(planner, "--agent"), Some("planner"));
    assert_eq!(flag(planner, "--effort"), Some("low"));
    assert!(flag(planner, "--model").unwrap().contains("haiku"));
}

#[test]
fn only_the_turn_tool_starts_a_planning_run() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("PRINTED PLANNING");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(bench.say("next"), "You said: next");
    assert_eq!(bench.starts().len(), 1);
}

#[test]
fn a_planning_report_whose_lesson_closed_reaches_the_next_one_there_and_no_second_run_starts() {
    let mut bench = Bench::new("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(false);
    bench.say("PLANNING");
    bench.manager.shut_down();
    bench.open(false);
    bench.say("PLANNING");
    assert!(bench.reply().contains("is still going"));
    bench.manager.shut_down();
    fs::write(bench.dir.path().join("planner-goes"), "").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    bench.open(false);
    assert_eq!(bench.say("hello"), "You said: hello");
    assert!(bench.reply().contains("Plan built."));
    let planners = bench.logged("start").into_iter();
    let planners = planners.filter(|start| flag(start, "--agent").is_some());
    assert_eq!(planners.count(), 1);
}

#[test]
fn a_usage_limit_is_said_as_one_however_it_is_worded_and_not_as_a_terminals_business() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    for (sent, last) in [
        (
            "LIMIT",
            "You've hit your limit \u{b7} resets 3pm. Send your message again once it resets.",
        ),
        (
            "WEEKLY",
            "You've hit your weekly limit \u{b7} resets Dec 29 at 10am. Send your message again once it resets.",
        ),
    ] {
        bench.say(sent);
        let ended = bench.seen.last();
        assert!(matches!(
            ended,
            Some(AgentEvent::TurnEnded { error: None, .. })
        ));
        assert_eq!(
            bench.notices().last(),
            Some(&(NoticeKind::UsageLimit, last))
        );
    }
}

#[test]
fn a_turn_that_could_not_be_saved_is_said() {
    let mut bench = Bench::new("", HOUR);
    fs::create_dir_all(bench.dir.path().join("window")).unwrap();
    fs::write(bench.dir.path().join("window/transcripts"), "").unwrap();
    bench.open(false);
    bench.say("first");
    bench.until(
        "the notice",
        |e| matches!(e, AgentEvent::Notice { text, .. } if text.contains("could not be saved")),
    );
}

#[test]
fn a_late_mark_is_still_said_when_the_next_message_could_not_start_the_tutor() {
    let mut bench = Bench::new("", HOUR);
    let marks = bench.folder.join("marks.json");
    fs::write(&marks, r#"{"attempts":[]}"#).unwrap();
    bench.open(false);
    bench.say("first");
    bench.say("QUITS during");
    bench.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    let claude = bench.dir.path().join("claude");
    fs::set_permissions(claude, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(bench.folder.join("slow"), "").unwrap();
    assert!(bench.manager.send("next", None).is_err());
    fs::write(
        &marks,
        r#"{"attempts":[{"attempt_id":"a:1","answered_at":"2026-12-01 10:00","label":"Bayes","mark":"correct","help":"none","cold":true,"corrected":false}]}"#,
    )
    .unwrap();
    bench.until(
        "the mark",
        |e| matches!(e, AgentEvent::Marked { mark, .. } if mark.id == "a:1"),
    );
}

#[test]
fn a_model_can_be_picked_for_a_lesson_before_the_list_of_models_arrives() {
    let bench = Bench::new("", HOUR);
    let pick = |model: &str| {
        let folder = bench.folder.as_path();
        let picked = bench
            .manager
            .set_model_at(folder, Some("lesson"), false, model, None);
        picked.map(|choice| choice.on.map(|on| on.model))
    };
    assert_eq!(pick("claude-opus-5-5"), Ok(Some("claude-opus-5-5".into())));
    assert!(pick("--dangerously-skip-permissions").is_err());
}

#[test]
fn a_mark_belongs_to_the_turn_it_was_given_in_when_the_next_message_goes_at_once() {
    let mut bench = Bench::hearing("", HOUR, Duration::from_millis(500));
    let marks = bench.folder.join("marks.json");
    fs::write(&marks, r#"{"attempts":[]}"#).unwrap();
    bench.open(false);
    bench.say("first");
    bench.say("second");
    std::thread::sleep(Duration::from_millis(500));
    fs::write(
        &marks,
        r#"{"attempts":[{"attempt_id":"a:1","answered_at":"2099-12-01 10:00","label":"Bayes","mark":"correct","help":"none","cold":true,"corrected":false}]}"#,
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let turns = bench.manager.store().turns(&bench.folder, &bench.lesson());
    let kept: Vec<_> = turns.into_iter().map(|turn| turn.mark_ids).collect();
    assert_eq!(kept, [None, Some(vec!["a:1".to_owned()])]);
}

#[test]
fn a_mark_is_shown_before_the_reply_and_kept_once_as_the_tutor_left_it() {
    let mut bench = Bench::new("", HOUR);
    fs::write(bench.folder.join("marks.json"), r#"{"attempts":[]}"#).unwrap();
    bench.open(false);
    bench.manager.send("MARKED", None).unwrap();
    for given in ["wrong", "right"] {
        bench.until(
            "mark while the tutor is still at work",
            |e| matches!(e, AgentEvent::Marked { mark, quiet: false } if mark.mark == given),
        );
        fs::write(bench.folder.join(format!("seen-{given}")), "").unwrap();
    }
    bench.until("end", |e| matches!(e, AgentEvent::Settled));
    let marked = |event: &&AgentEvent| matches!(event, AgentEvent::Marked { .. });
    assert_eq!(bench.seen.iter().filter(marked).count(), 2);
    let turns = bench.manager.store().turns(&bench.folder, &bench.lesson());
    let kept: Vec<_> = turns.into_iter().map(|turn| turn.mark_ids).collect();
    assert_eq!(kept, [Some(vec!["a:1".to_owned()])]);
}

#[test]
fn a_reply_the_tutor_begins_again_after_a_drop_takes_the_place_of_the_first_half() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.say("CUT OFF");
    let mut shown = vec![String::new()];
    for event in &bench.seen {
        match event {
            AgentEvent::TextDelta { text } => shown.last_mut().unwrap().push_str(text),
            AgentEvent::TextDropped => shown.push(String::new()),
            _ => {}
        }
    }
    let halves = ["The first ", "The first half of", "The whole reply."];
    assert_eq!(shown, halves);
    let turns = bench.manager.store().turns(&bench.folder, &bench.lesson());
    assert_eq!(turns[0].tutor, "The whole reply.");
}

#[test]
fn a_message_or_a_stop_that_comes_while_the_tutor_is_paused_is_not_run_over() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.marks_are_seen();
    bench.pause("/one");
    bench.manager.send("/two", None).unwrap();
    bench.let_go();
    assert_eq!(bench.reply(), "You said: /one");
    assert_eq!(bench.reply(), "You said: /two");
    assert_eq!(bench.told(), ["/one", WENT_ON[0], WENT_ON[1], "/two"]);

    bench.pause("/three MARKED");
    bench.manager.interrupt().unwrap();
    bench.let_go();
    assert_eq!(bench.reply(), "");
    assert_eq!(bench.told()[4..], ["/three MARKED"]);
    assert_eq!(bench.say("/four"), "You said: /four");
}

#[test]
fn a_message_claude_code_still_holds_shares_one_reply_and_the_next_message_is_paused_once() {
    let mut bench = Bench::hearing("", HOUR, Duration::from_millis(500));
    bench.open(false);
    bench.marks_are_seen();
    bench.pause("/one");
    bench.manager.send("/two MARKED", None).unwrap();
    bench.let_go();
    assert_eq!(bench.reply(), "You said: /one");
    bench.manager.send("/three", None).unwrap();
    assert_eq!(bench.reply(), "You said: /two MARKED\n/three");

    let reply = bench.say("/four BACKGROUND MARKED");
    assert_eq!(
        reply,
        "You said: /four BACKGROUND MARKED\n<task-notification>"
    );

    let before = bench.told().len();
    assert_eq!(bench.say("/five MARKED"), "You said: /five MARKED");
    let once = ["/five MARKED", WENT_ON[0], WENT_ON[1]];
    assert_eq!(bench.told()[before..], once);
}

#[test]
fn a_stop_between_the_windows_two_lines_ends_the_turn_and_nothing_more_is_said() {
    let mut bench = Bench::new("", HOUR);
    bench.open(false);
    bench.manager.send("/first", None).unwrap();
    let lines = |bench: &Bench| {
        bench
            .logged("received")
            .iter()
            .map(Value::to_string)
            .collect::<String>()
    };
    bench.until("the turn", |e| matches!(e, AgentEvent::TurnStarted));
    let started = Instant::now();
    while !lines(&bench).contains("Recorded.") {
        assert!(started.elapsed() < Duration::from_secs(10));
    }
    bench.manager.interrupt().unwrap();
    assert_eq!(bench.reply(), "");
    assert_eq!(bench.say("/second"), "You said: /second");
    assert!(!lines(&bench).contains("Go on."));
}

#[test]
fn a_claude_code_that_will_not_pause_as_asked_still_gives_every_reply_once() {
    let again = "You said: <study-window>Go on.</study-window>";
    let first = "You said: /first";
    for (objects, reply, lines, starts) in [
        ("exits", again, "user assistant user user", 2),
        ("goes-silent", again, "user user user", 2),
        ("is-refused", again, "user assistant user user user", 2),
        ("complains", first, "user assistant user user", 1),
        ("answers", first, "user assistant user", 1),
    ] {
        let mut bench = Bench::new(&format!("STAND_IN_OBJECTS={objects}"), HOUR);
        bench.open(false);
        assert_eq!(bench.say("/first"), reply);
        assert_eq!(bench.say("/second"), "You said: /second");
        let told = bench.logged("received").into_iter();
        let told: Vec<_> = told
            .filter_map(|told| told["type"].as_str().map(str::to_owned))
            .filter(|kind| !kind.starts_with("control"))
            .collect();
        assert_eq!(told.join(" "), lines, "{objects}");
        assert_eq!(bench.starts().len(), starts, "{objects}");
        assert_eq!(bench.notices(), []);
        let turns = bench.manager.store().turns(&bench.folder, &bench.lesson());
        assert_eq!(turns.len(), 2, "{objects}");
    }
}
