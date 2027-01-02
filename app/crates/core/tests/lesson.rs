#![expect(
    clippy::unwrap_used,
    reason = "a test stops at the first thing that is not there"
)]
#![expect(
    clippy::needless_pass_by_value,
    reason = "a test hands over the JSON it writes in place"
)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use mg_core::agent::{AgentEvent, NoticeKind, Payment};
use mg_core::provider::Provider;
use mg_core::store::Turn;
use mg_core::workspace::workspaces;
use mg_core::{Manager, Store, commands, runtime};
use serde_json::{Value, json};

const MAGNESIUM: &str = r#"#!/bin/sh
[ "$1" = _internal ] && shift
until [ -d .magnesium ] || [ "$PWD" = / ]; do cd ..; done
cd .magnesium || exit 2
[ -f slow ] && sleep 2
case "$1" in
--version) echo magnesium 1 ;;
init) echo "$PWD" >> prepared; echo '{}' ;;
adapter) echo '{"text":"Teach by asking."}' ;;
reply) cat attempts.json lesson.json 2>/dev/null | sed 's/}{/,/' ;;
*) cat "$1.json" 2>/dev/null ;;
esac
"#;

static SURROUNDINGS: LazyLock<()> = LazyLock::new(|| {
    let name = format!("magnesium-{}", std::process::id());
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    executable(&program, MAGNESIUM);
    unsafe {
        std::env::set_var(runtime::PROGRAM_ENV, program);
        std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-not-a-real-key");
    }
});

fn executable(path: &Path, script: &str) {
    let written_outside_this_process = Command::new("/bin/sh")
        .args(["-c", r#"printf %s "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(script)
        .status()
        .unwrap();
    assert!(written_outside_this_process.success());
}

const HOUR: i64 = 60 * 60 * 1000;

struct Bench {
    dir: tempfile::TempDir,
    folder: PathBuf,
    manager: Manager,
    events: Receiver<AgentEvent>,
    seen: Vec<AgentEvent>,
}

impl Bench {
    fn new() -> Self {
        Self::with("", HOUR)
    }

    fn with(extra_env: &str, quiet_ms: i64) -> Self {
        LazyLock::force(&SURROUNDINGS);
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let folder = at.join("study");
        fs::create_dir_all(folder.join(".magnesium")).unwrap();
        let agent = format!(
            "#!/bin/sh\nexport STAND_IN_LOG='{0}/log' STAND_IN_STATE='{0}' {extra_env}\n\
             exec python3 '{1}/tests/stand_in_agent.py' \"$@\"\n",
            at.display(),
            env!("CARGO_MANIFEST_DIR"),
        );
        executable(&at.join("claude"), &agent);
        let (manager, events) = manager(&at, quiet_ms);
        let bench = Self {
            dir,
            folder,
            manager,
            events,
            seen: Vec::new(),
        };
        bench.record("attempts", json!({"attempts": []}));
        bench.record("home", json!({"active": true, "plans": []}));
        bench
    }

    fn restart(&mut self) {
        let at = self.dir.path().canonicalize().unwrap();
        (self.manager, self.events) = manager(&at, HOUR);
    }

    fn record(&self, name: &str, said: Value) {
        let file = format!(".magnesium/{name}.json");
        fs::write(self.folder.join(file), said.to_string()).unwrap();
    }

    fn touch(&self, name: &str) {
        fs::write(self.dir.path().join(name), "").unwrap();
    }

    fn will_mark(&self, rows: &[Value]) {
        let marks = json!({ "attempts": rows }).to_string();
        fs::write(self.dir.path().join("marks.json"), marks).unwrap();
    }

    fn ask(&self, name: &str, args: Value) -> Result<(), String> {
        commands::find(name).unwrap()(&self.manager, &args).map(drop)
    }

    fn open(&self, session: Option<&str>) {
        let (folder, resume) = (&self.folder, session.is_some());
        self.manager
            .open_session(folder, resume, session, None)
            .unwrap();
    }

    fn until(&mut self, what: &str, matches: impl Fn(&AgentEvent) -> bool) -> AgentEvent {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left);
            let event = event.unwrap_or_else(|_| panic!("no {what}; saw {:#?}", self.seen));
            self.seen.push(event.clone());
            if matches(&event) {
                return event;
            }
        }
    }

    fn send(&mut self, text: &str) {
        self.seen.clear();
        self.ask("send", json!({ "text": text })).unwrap();
    }

    fn reply(&mut self) -> String {
        let from = self.seen.len();
        let over = |event: &AgentEvent| matches!(event, AgentEvent::TurnEnded { .. });
        let rests =
            |event: &AgentEvent| matches!(event, AgentEvent::Settled | AgentEvent::TurnStarted);
        while self.until("end of turn", rests) == AgentEvent::TurnStarted
            && !self.seen[from..].iter().any(over)
        {}
        let done = self.seen.iter().filter_map(|event| match event {
            AgentEvent::TextDone { text } => Some(text.as_str()),
            _ => None,
        });
        done.collect()
    }

    fn say(&mut self, words: &str) -> String {
        self.send(words);
        self.reply()
    }

    fn next_reply(&mut self) -> String {
        self.seen.clear();
        self.reply()
    }

    fn say_and_decide(&mut self, words: &str, decision: &str) -> String {
        self.send(words);
        let asked = self.until("request", |e| matches!(e, AgentEvent::Permission { .. }));
        let AgentEvent::Permission { id, .. } = asked else {
            unreachable!()
        };
        self.ask("decide", json!({"id": id, "decision": decision}))
            .unwrap();
        self.reply()
    }

    fn lesson(&self) -> String {
        let sessions = self.manager.store().folder(&self.folder).sessions;
        let latest = sessions.into_iter().max_by_key(|(_, note)| note.opened_ms);
        latest.unwrap().0
    }

    fn turns(&self) -> Vec<Turn> {
        self.manager.store().turns(&self.folder, &self.lesson())
    }

    fn pick(&self, model: &str, effort: &str) {
        let (lesson, effort) = (self.lesson(), Some(effort.to_owned()));
        let picked = self.manager.set_model_at(
            &self.folder,
            Some(&lesson),
            true,
            Provider::Claude,
            model,
            effort,
        );
        assert!(picked.is_ok_and(|choice| choice.on.is_some_and(|on| on.live)));
    }

    fn notices(&self) -> Vec<(NoticeKind, &str)> {
        let notices = self.seen.iter().filter_map(|event| match event {
            AgentEvent::Notice { kind, text } => Some((*kind, text.as_str())),
            _ => None,
        });
        notices.collect()
    }

    fn marked(&self) -> Vec<(&str, bool)> {
        let marks = self.seen.iter().filter_map(|event| match event {
            AgentEvent::Marked { mark, quiet } => Some((mark.id.as_str(), *quiet)),
            _ => None,
        });
        marks.collect()
    }

    fn logged(&self, kind: &str) -> Vec<Value> {
        let log = fs::read_to_string(self.dir.path().join("log")).unwrap();
        let entries = log
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        let entries = entries.filter(|entry| entry["kind"] == kind);
        entries.map(|entry| entry["value"].clone()).collect()
    }

    fn starts(&self) -> Vec<Value> {
        let mut starts = self.logged("start");
        starts.retain(|start| start["args"][0] != "auth");
        starts
    }
}

fn manager(at: &Path, quiet_ms: i64) -> (Manager, Receiver<AgentEvent>) {
    let (sender, events) = channel();
    let sender = Mutex::new(sender);
    let hear = move |event| drop(sender.lock().unwrap().send(event));
    let store = Store::at(at.join("window"));
    let out = std::sync::Arc::new(hear);
    (
        Manager::with(store, out, Some(at.join("claude")), quiet_ms),
        events,
    )
}

fn flag<'a>(start: &'a Value, name: &str) -> Option<&'a str> {
    let args = start["args"].as_array().unwrap();
    let at = args.iter().position(|arg| arg == name)?;
    args[at + 1].as_str()
}

fn runs(start: &Value) -> bool {
    let pid = start["pid"].to_string();
    let asked = Command::new("/bin/kill").args(["-0", &pid]).output();
    asked.unwrap().status.success()
}

fn resumed(start: &Value) -> Option<&str> {
    let mut args = start["args"].as_array().unwrap().iter();
    args.find_map(|arg| arg.as_str()?.strip_prefix("--resume="))
}

fn row(id: &str) -> Value {
    json!({"attempt_id": id, "answered_at": "2026-11-13 13:15", "mark": "right", "help": "none",
        "cold": false, "label": "sign of b", "paper": null, "corrected": false})
}

#[test]
fn a_lesson_starts_with_the_tutors_instructions_and_cannot_touch_the_record() {
    let mut bench = Bench::new();
    bench.open(None);
    assert_eq!(bench.say("first"), "You said: first");
    assert_eq!(bench.notices(), []);
    let loaded = |event: &AgentEvent| matches!(event, AgentEvent::Ready { problems, .. } if problems.is_empty());
    assert!(bench.seen.iter().any(loaded), "{:#?}", bench.seen);

    let start = &bench.starts()[0];
    let told = flag(start, "--append-system-prompt").unwrap();
    assert!(told.ends_with("Teach by asking."));
    assert_eq!(start["MAGNESIUM_GUIDANCE"], "system");
    assert_eq!(start["MAGNESIUM_SURFACE"], "window");
    assert_eq!(start["ENABLE_CLAUDEAI_MCP_SERVERS"], "false");
    assert_eq!(flag(start, "--setting-sources"), Some("project,local"));
    assert_eq!(flag(start, "--permission-mode"), Some("auto"));
    let tools = "Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash";
    assert_eq!(flag(start, "--tools"), Some(tools));
    let record = format!("(/{}/.magnesium/**)", bench.folder.display());
    let settings: Value = serde_json::from_str(flag(start, "--settings").unwrap()).unwrap();
    let closed = json!({
        "sandbox": {"enabled": true, "allowUnsandboxedCommands": false, "autoAllowBashIfSandboxed": false},
        "permissions": {"deny": [format!("Edit{record}"), format!("Write{record}")]},
        "enableAllProjectMcpServers": false,
        "autoCompactWindow": 600_000,
    });
    assert_eq!(settings, closed);
}

#[test]
fn making_a_new_space_leaves_the_lesson_in_another_one_running() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    bench.send("SLOW");
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    let made = bench.dir.path().join("another");
    bench.manager.new_folder(&made).unwrap();
    assert!(bench.reply().ends_with("word59"), "{:#?}", bench.seen);
    let third = format!("This is turn 3 of {}.", bench.lesson());
    assert_eq!(bench.say("HISTORY"), third);
    assert_eq!(bench.starts().len(), 1);
}

#[test]
fn a_tutor_without_its_plugin_or_its_record_is_said() {
    let mut bench = Bench::with("STAND_IN_NO_PLUGIN=1", HOUR);
    bench.open(None);
    bench.say("DROPPED");
    let missing = |event: &AgentEvent| matches!(event, AgentEvent::Ready { plugin_missing: true, problems, .. } if problems[0].contains("plugin did not load"));
    assert!(bench.seen.iter().any(missing), "{:#?}", bench.seen);
    bench.say("UNOPENED");
    bench.until("the notice", |e| {
        matches!(e, AgentEvent::Notice { kind: NoticeKind::RecordUnopened, text } if text.ends_with("It ran on Opus 5.5 at its usual effort."))
    });
}

#[test]
fn a_study_folder_gets_the_new_tools_before_its_first_lesson_of_each_run() {
    let mut bench = Bench::new();
    let prepared = bench.folder.join(".magnesium/prepared");
    let times = || fs::read_to_string(&prepared).unwrap().lines().count();
    bench.open(None);
    bench.open(None);
    assert_eq!(times(), 1);
    bench.restart();
    bench.open(None);
    assert_eq!(times(), 2);
}

#[test]
fn the_plan_pays_even_with_an_api_key_on_the_mac_and_another_payer_is_named() {
    let mut bench = Bench::new();
    for (payment, had_a_key) in [(Payment::Plan, false), (Payment::ApiKey, true)] {
        assert_eq!(bench.manager.set_payment(payment).problem, None);
        bench.open(None);
        bench.say("hello");
        assert_eq!(bench.starts().last().unwrap()["api_key"], had_a_key);
        assert_eq!(bench.notices(), []);
    }

    let mut bench = Bench::with("STAND_IN_KEY_SOURCE=apiKeyHelper", HOUR);
    let problem = bench.manager.account(Provider::Claude).problem.unwrap();
    assert!(problem.contains("not your Claude plan"), "{problem}");
    bench.open(None);
    bench.say("hello");
    let notices = bench.notices();
    assert!(
        matches!(notices[..], [(NoticeKind::SignIn, text)] if text.contains("not your Claude plan"))
    );
}

#[test]
fn a_sign_in_that_ran_out_is_said_and_the_lesson_goes_on_after_signing_in() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    assert_eq!(bench.say("EXPIRED answer"), "", "never the tutor's words");
    let words = "Your provider is signed out. Sign in, then send your message again.";
    assert!(bench.notices().contains(&(NoticeKind::SignIn, words)));
    assert!(!bench.manager.account(Provider::Claude).signed_in);

    bench.manager.sign_in(Provider::Claude).unwrap();
    let started = Instant::now();
    while !bench.manager.account(Provider::Claude).signed_in {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(bench.say("again"), "You said: again");
}

#[test]
fn a_tutor_that_hangs_is_ended_and_the_same_lesson_takes_the_next_message() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    bench.send("HANGS");
    bench.ask("interrupt", json!({})).unwrap();
    let ended = bench.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    let stopped = AgentEvent::TurnEnded {
        ok: true,
        interrupted: true,
        error: None,
    };
    assert_eq!(ended, stopped);
    bench.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    let third = format!("This is turn 3 of {}.", bench.lesson());
    assert_eq!(bench.say("HISTORY"), third);
}

#[test]
fn a_lesson_claude_code_no_longer_has_goes_on_in_a_clean_conversation() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    let lesson = bench.lesson();
    bench.manager.shut_down();
    fs::remove_file(bench.dir.path().join(format!("{lesson}.json"))).unwrap();
    bench.open(Some(&lesson));
    assert!(bench.say("HISTORY").starts_with("This is turn 1 of "));
    assert_eq!(bench.lesson(), lesson);
    let starts = bench.starts();
    let asked_for: Vec<_> = starts.iter().map(resumed).collect();
    assert_eq!(asked_for, [None, Some(&*lesson), None]);
    assert_eq!(starts[2]["MAGNESIUM_LESSON"], lesson.as_str());
    let exited = |event: &AgentEvent| matches!(event, AgentEvent::Exited { .. });
    assert!(!bench.seen.iter().any(exited), "{:#?}", bench.seen);
}

#[test]
fn a_clean_conversation_keeps_the_model_and_what_was_allowed_and_nothing_more() {
    let mut bench = Bench::with("", 0);
    bench.open(None);
    let changed = bench.say_and_decide("PLANEDIT", "allow_always");
    assert_eq!(changed, "The plan was changed.");
    let lesson = bench.lesson();
    bench.pick("sonnet", "high");

    assert_eq!(bench.say("PLANEDIT"), changed, "it is not asked again");
    let start = &bench.starts()[1];
    assert_eq!(resumed(start), None);
    assert_eq!(start["MAGNESIUM_LESSON"], lesson.as_str());
    assert_eq!(flag(start, "--model"), Some("claude-sonnet-5-5"));
    assert_eq!(flag(start, "--effort"), Some("high"));

    let remembered = "The command ran and it is remembered.";
    assert_eq!(
        bench.say_and_decide("PERMISSION", "allow_always"),
        remembered
    );
    let once = bench.say_and_decide("PERMISSION", "allow_once");
    assert_eq!(
        once, "The command ran.",
        "Claude Code's settings hold it, not the window"
    );
    assert_eq!(bench.lesson(), lesson);
}

#[test]
fn a_planning_run_follows_the_lessons_model_and_reports_to_the_tutor() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    bench.pick("haiku", "low");
    assert_eq!(bench.say("PLANNING"), "You said: PLANNING");
    let report =
        "You said: <agent-message from=\"magnesium:planner\">\nPlan built.\n</agent-message>";
    assert_eq!(bench.next_reply(), report);
    let starts = bench.starts();
    let planner = starts.last().unwrap();
    assert_eq!(flag(planner, "--agent"), Some("planner"));
    assert_eq!(flag(planner, "--effort"), Some("low"));
    assert!(flag(planner, "--model").unwrap().contains("haiku"));
}

#[test]
fn only_the_turn_tool_starts_a_planning_run() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("PRINTED PLANNING");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(bench.say("next"), "You said: next");
    assert_eq!(bench.starts().len(), 1);
}

#[test]
fn a_plan_is_shown_as_soon_as_the_tutor_or_the_planner_saves_it() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    let plan_changed = |event: &AgentEvent| *event == AgentEvent::PlanChanged;
    bench.send("MAPPED");
    bench.until("plan from the tutor", plan_changed);
    bench.touch("planner-saves");
    bench.until("plan from the planner", plan_changed);
    let over = |event: &AgentEvent| matches!(event, AgentEvent::TurnEnded { .. });
    assert!(!bench.seen.iter().any(over), "{:#?}", bench.seen);
    bench.touch("seen-plan");
    bench.reply();
    bench.touch("planner-goes");
    assert!(bench.next_reply().contains("Plan built."));
}

#[test]
fn a_planning_report_whose_lesson_closed_reaches_the_next_one_there_and_no_second_run_starts() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    bench.manager.shut_down();
    bench.open(None);
    bench.say("PLANNING");
    assert!(bench.next_reply().contains("is still going"));
    bench.manager.shut_down();
    bench.touch("planner-saves");
    bench.touch("planner-goes");
    std::thread::sleep(Duration::from_secs(1));
    bench.open(None);
    assert_eq!(bench.say("hello"), "You said: hello");
    assert!(bench.next_reply().contains("Plan built."));
    let starts = bench.starts();
    let planners = starts
        .iter()
        .filter(|start| flag(start, "--agent").is_some());
    assert_eq!(planners.count(), 1);
}

#[test]
fn a_planning_report_that_comes_during_a_reply_outlives_stopping_that_reply() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    bench.send("SLOW");
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    bench.touch("planner-saves");
    bench.touch("planner-goes");
    std::thread::sleep(Duration::from_secs(1));
    bench.ask("interrupt", json!({})).unwrap();
    bench.reply();
    fs::write(bench.folder.join(".magnesium/slow"), "").unwrap();
    bench.send("next");
    bench.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    bench.ask("send", json!({"text": "waiting"})).unwrap();
    assert_eq!(bench.reply(), "You said: next");
    assert_eq!(bench.next_reply(), "You said: waiting");
    assert!(bench.next_reply().contains("Plan built."));
}

#[test]
fn a_message_sent_while_the_tutor_answers_a_planning_report_is_not_filed_with_that_answer() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1 STAND_IN_REPORT=SLOW", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    bench.seen.clear();
    bench.touch("planner-saves");
    bench.touch("planner-goes");
    bench.until("answer", |e| matches!(e, AgentEvent::TextDelta { .. }));
    let refused = bench.ask("send", json!({"text": "mine"})).unwrap_err();
    assert!(refused.contains("still answering"), "{refused}");
    bench.ask("interrupt", json!({})).unwrap();
    bench.reply();
    assert_eq!(bench.say("mine"), "You said: mine");
    let turns = bench.turns();
    let kept: Vec<_> = turns.iter().map(|turn| &*turn.learner).collect();
    assert_eq!(kept, ["PLANNING", "", "mine"]);
    assert!(turns[1].tutor.starts_with("word0"), "{}", turns[1].tutor);
}

#[test]
fn a_planning_report_waits_until_the_turn_before_it_has_shown_its_task() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    bench.send("SLOW");
    let posed_at_ms = chrono::Utc::now().timestamp_millis();
    let open = json!({"text": "What is 2 + 2?", "posed_at_ms": posed_at_ms, "check": false});
    bench.record(
        "lesson",
        json!({"lesson": {"goal": "Sums", "open_task": open}}),
    );
    bench.touch("planner-saves");
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    fs::write(bench.folder.join(".magnesium/slow"), "").unwrap();
    bench.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    bench.seen.clear();
    bench.touch("planner-goes");
    let told = |event: &AgentEvent| matches!(event, AgentEvent::OpenTask { posed: false, .. });
    bench.until("the task after the report", told);
    bench.until("rest", |e| *e == AgentEvent::Settled);
    let order = bench.seen.iter().filter_map(|event| match event {
        AgentEvent::OpenTask { posed, .. } => Some(if *posed { "posed" } else { "still open" }),
        AgentEvent::TurnStarted => Some("report told"),
        AgentEvent::Settled => Some("settled"),
        _ => None,
    });
    let order: Vec<_> = order.collect();
    assert_eq!(order, ["posed", "report told", "still open", "settled"]);
}

#[test]
fn quitting_ends_a_planning_run() {
    let mut bench = Bench::with("STAND_IN_PLANNER_WAITS=1", HOUR);
    bench.open(None);
    bench.say("PLANNING");
    let started = Instant::now();
    let planner = loop {
        assert!(started.elapsed() < Duration::from_secs(10));
        let mut starts = bench.starts().into_iter();
        if let Some(planner) = starts.find(|start| flag(start, "--agent").is_some()) {
            break planner;
        }
    };
    assert!(runs(&planner));
    bench.manager.quit();
    while runs(&planner) {
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

#[test]
fn quitting_does_not_wait_for_a_lesson_that_is_still_opening_and_leaves_no_tutor() {
    let bench = Bench::new();
    fs::write(bench.folder.join(".magnesium/slow"), "").unwrap();
    let (manager, folder) = (&bench.manager, &bench.folder);
    std::thread::scope(|all| {
        let opening = all.spawn(|| manager.open_session(folder, false, None, None));
        std::thread::sleep(Duration::from_secs(1));
        let asked = Instant::now();
        manager.quit();
        assert!(asked.elapsed() < Duration::from_secs(1));
        assert!(opening.join().unwrap().is_err());
    });
    let started = Instant::now();
    let log = bench.dir.path().join("log");
    while !log.exists() || bench.starts().first().is_none_or(runs) {
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_message_stopped_before_the_lesson_was_back_is_not_sent_again() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    let lesson = bench.lesson();
    bench.manager.shut_down();
    bench.open(Some(&lesson));
    bench.send("STALLS");
    bench.ask("interrupt", json!({})).unwrap();
    bench.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    let second = format!("This is turn 2 of {lesson}.");
    assert_eq!(bench.say("HISTORY"), second);
}

#[test]
fn a_cleared_new_lesson_goes_on_as_the_same_lesson() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.say("first");
    let lesson = bench.lesson();
    bench.say("/clear");
    assert!(bench.say("HISTORY").starts_with("This is turn 1 of "));
    assert_eq!(bench.lesson(), lesson);
    let start = &bench.starts()[1];
    assert_eq!(start["MAGNESIUM_LESSON"], lesson.as_str());
    assert_eq!(resumed(start), None);
}

#[test]
fn a_usage_limit_is_said_as_one_however_it_is_worded_and_not_as_a_terminals_business() {
    let mut bench = Bench::new();
    bench.open(None);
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
        let over = AgentEvent::TurnEnded {
            ok: false,
            interrupted: false,
            error: None,
        };
        assert!(bench.seen.contains(&over), "{:#?}", bench.seen);
        assert_eq!(
            bench.notices().last(),
            Some(&(NoticeKind::UsageLimit, last))
        );
    }
}

#[test]
fn a_turn_that_could_not_be_saved_is_said() {
    let mut bench = Bench::new();
    fs::create_dir_all(bench.dir.path().join("window")).unwrap();
    bench.touch("window/transcripts");
    bench.open(None);
    bench.say("first");
    assert!(bench.notices()[0].1.contains("could not be saved"));
}

#[test]
fn a_model_can_be_picked_for_a_lesson_before_the_list_of_models_arrives() {
    let bench = Bench::new();
    let pick = |model: &str| {
        let picked = bench.manager.set_model_at(
            &bench.folder,
            Some("lesson"),
            false,
            Provider::Claude,
            model,
            None,
        );
        picked.map(|choice| choice.on.map(|on| on.model))
    };
    assert_eq!(pick("claude-opus-5-5"), Ok(Some("claude-opus-5-5".into())));
    assert!(pick("--dangerously-skip-permissions").is_err());
}

#[test]
fn a_mark_is_shown_while_the_tutor_still_works_and_only_once() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.will_mark(&[row("a-1")]);
    bench.send("WAITS");
    bench.until("the mark", |e| {
        matches!(e, AgentEvent::Marked { quiet: false, .. })
    });
    bench.touch("seen-mark");
    bench.reply();
    assert_eq!(bench.marked(), [("a-1", false)]);
}

#[test]
fn every_turn_keeps_its_own_marks_and_task_through_a_torn_file_and_a_restart() {
    let mut bench = Bench::new();
    let task = |bench: &Bench, text: &str| {
        let open = json!({"text": text, "posed_at_ms": i64::MAX, "check": false});
        bench.record(
            "lesson",
            json!({"lesson": {"goal": "Sums", "open_task": open}}),
        );
    };
    bench.open(None);
    task(&bench, "What is 2 + 2?");
    bench.will_mark(&[row("a-1")]);
    bench.say("first");
    assert_eq!(bench.marked(), [("a-1", false)]);
    task(&bench, "What is 3 + 3?");
    bench.say("second");
    bench.will_mark(&["a-1", "a-2", "a-3"].map(row));
    bench.say("third");
    assert_eq!(bench.marked(), [("a-2", false), ("a-3", false)]);
    bench.manager.shut_down();

    let session = bench.lesson();
    let file = bench.manager.store().transcript_file(&bench.folder);
    let torn = format!("{{\"session\":\"{session}\",\"ms\":1,\"learner\":\"caf\u{e9}");
    let torn = &torn.as_bytes()[..torn.len() - 1];
    fs::write(&file, [&fs::read(&file).unwrap(), torn].concat()).unwrap();
    bench.restart();
    bench.open(Some(&session));
    bench.will_mark(&["a-1", "a-2", "a-3", "a-4"].map(row));
    bench.say("fourth");
    assert_eq!(bench.marked(), [("a-4", false)]);

    let page = bench
        .manager
        .store()
        .page(&bench.folder, "another", None, 40);
    assert_eq!(json!(page), json!({"from": 0, "turns": []}));
    let turns = bench.turns();
    let kept = turns.iter().map(|turn| {
        let marks = turn.after.mark_ids.as_ref().unwrap().join(" ");
        (&*turn.learner, marks, turn.after.task.as_deref().unwrap())
    });
    let expected = [
        ("first", "a-1", "What is 2 + 2?"),
        ("second", "", "What is 3 + 3?"),
        ("third", "a-2 a-3", "What is 3 + 3?"),
        ("fourth", "a-4", "What is 3 + 3?"),
    ];
    let expected = expected.map(|(said, marks, task)| (said, marks.to_owned(), task));
    assert_eq!(kept.collect::<Vec<_>>(), expected);
}

#[test]
fn a_mark_is_shown_though_the_marks_could_not_be_read_when_the_message_was_sent() {
    let mut bench = Bench::new();
    bench.open(None);
    fs::remove_file(bench.folder.join(".magnesium/attempts.json")).unwrap();
    let mut new = row("a-2");
    new["answered_at"] = json!("2999-01-01 09:00");
    bench.will_mark(&[row("a-1"), new]);
    bench.say("first");
    assert_eq!(bench.marked(), [("a-2", false)]);
}

#[test]
fn a_mark_belongs_to_the_turn_it_was_given_in_when_the_next_message_goes_at_once() {
    let mut bench = Bench::new();
    bench.open(None);
    bench.will_mark(&[row("a-1")]);
    bench.send("first");
    bench.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    bench.ask("send", json!({"text": "second"})).unwrap();
    bench.reply();
    bench.reply();
    let turns = bench.turns();
    let kept = turns
        .iter()
        .map(|turn| turn.after.mark_ids.as_ref().unwrap().len());
    assert_eq!(kept.collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn a_mark_put_right_later_is_shown_again_and_announced_only_when_the_answer_changed() {
    let mut bench = Bench::new();
    let mut mark = row("a-1");
    bench.record("attempts", json!({"attempts": [mark]}));
    bench.open(None);
    for (field, value, quiet) in [
        ("source", json!("open"), false),
        ("cold", json!(true), false),
        ("next_day", json!("2026-11-15"), true),
    ] {
        mark[field] = value;
        bench.will_mark(std::slice::from_ref(&mark));
        bench.say("the notes were open");
        assert_eq!(bench.marked(), [("a-1", quiet)], "{field}");
    }
    bench.will_mark(&[]);
    bench.say("that was no answer");
    assert!(
        bench
            .seen
            .contains(&AgentEvent::Unmarked { id: "a-1".into() })
    );
}

#[test]
fn the_page_hears_of_a_task_only_when_the_record_could_be_read() {
    let mut bench = Bench::new();
    bench.open(None);
    let mut heard = |lesson: Option<Value>| {
        if let Some(open) = lesson {
            bench.record(
                "lesson",
                json!({"lesson": {"goal": "Sums", "open_task": open}}),
            );
        }
        bench.say("A task, please.");
        bench.seen.iter().find_map(|event| match event {
            AgentEvent::OpenTask { task, .. } => Some(task.clone()),
            _ => None,
        })
    };
    assert_eq!(heard(None), None);
    assert_eq!(heard(Some(Value::Null)), Some(None));
    let open = json!({"text": "What is 2 + 2?", "posed_at_ms": i64::MAX, "check": false});
    assert_eq!(heard(Some(open)), Some(Some("What is 2 + 2?".to_owned())));
}

fn drawn(events: &[AgentEvent]) -> String {
    let (mut done, mut begun) = (String::new(), String::new());
    for event in events {
        match event {
            AgentEvent::TextDelta { text } => begun.push_str(text),
            AgentEvent::TextDropped => begun.clear(),
            AgentEvent::TextDone { text } => {
                done.push_str(text);
                begun.clear();
            }
            _ => {}
        }
    }
    done + &begun
}

#[test]
fn a_reply_is_shown_once_and_one_that_was_stopped_is_told_to_the_tutor_even_after_a_break() {
    let mut bench = Bench::new();
    bench.open(None);
    for words in ["HALVES", "HALVES REFUSED", "HALVES EARLY"] {
        bench.say(words);
        assert_eq!(drawn(&bench.seen), "Because $y$\nrises.");
    }
    bench.send("HALVES STOPS");
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    bench.ask("interrupt", json!({})).unwrap();
    bench.reply();
    assert_eq!(drawn(&bench.seen), "Because $y$\nri");
    bench.manager.shut_down();
    bench.open(Some(&bench.lesson()));
    bench.say("/magnesium:papers for Monday");
    bench.send("/magnesium:papers SLOW");
    bench.until("words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    bench.manager.shut_down();
    bench.open(Some(&bench.lesson()));
    let asked = json!({"text": "go on", "signals": {}});
    bench.ask("send", asked).unwrap();
    bench.next_reply();
    bench.say("and then");

    let turns = bench.turns();
    let kept: Vec<_> = turns.iter().map(|turn| &*turn.tutor).collect();
    let whole = "Because $y$\nrises.";
    assert_eq!(kept[..4], [whole, whole, whole, "Because $y$\nri"]);
    let received = bench.logged("received");
    let words = received
        .iter()
        .filter_map(|told| told["message"]["content"].as_str());
    let heard: Vec<_> = words
        .filter(|words| words.contains("Reply cut off"))
        .collect();
    assert_eq!(
        heard,
        ["go on\n\n(Study window)\nReply cut off: \"Because $y$\\nri\""]
    );
}

#[test]
fn the_last_turn_is_found_behind_a_very_long_one_and_a_torn_one() {
    let bench = Bench::new();
    let store = bench.manager.store();
    store.opened(&bench.folder);
    let said = |session: &str, ms: i64, learner: &str| {
        let turn = json!({"session": session, "ms": ms, "learner": learner});
        store.append(&bench.folder, &turn).unwrap();
    };
    let last = |session: &str| store.last_turn_ms(&bench.folder, session);
    let latest = || workspaces(store).remove(0).latest.unwrap().session;
    said("older", 1, "a");
    said("newer", 2, &("\u{e9}".repeat(300_000) + "older"));
    let file = store.transcript_file(&bench.folder);
    let torn = "{\"session\":\"older\",\"ms\":3,\"learner\":\"".to_owned() + &"b".repeat(20_000);
    fs::write(&file, [&fs::read(&file).unwrap(), torn.as_bytes()].concat()).unwrap();
    assert_eq!(
        ["older", "newer", "neither"].map(last),
        [Some(1), Some(2), None]
    );
    assert_eq!(latest(), "newer");
    said("older", 4, "c");
    said("older", 5, "d");
    assert_eq!((last("older"), latest().as_str()), (Some(5), "older"));
}

#[test]
fn a_course_opened_at_an_inner_folder_offers_its_papers_unsat_first_and_no_key() {
    let bench = Bench::new();
    let papers = bench.folder.join("Study/exam/papers");
    let inner = bench.folder.join("week-3");
    fs::create_dir_all(&papers).unwrap();
    fs::create_dir_all(&inner).unwrap();
    for name in ["Mock A.pdf", "Mock B.pdf", "Mock B key.pdf"] {
        fs::write(papers.join(name), b"%PDF-1.4").unwrap();
    }
    let plans = json!([{"target": "exam", "title": "Exam", "days_left": 5, "length_minutes": 110}]);
    let record = json!({"schedule": {}, "papers_sat": ["mock-a"]});
    bench.record(
        "home",
        json!({"active": true, "plans": plans, "record": record}),
    );

    let home = mg_core::study::home(&inner);
    let papers = home.papers.iter();
    let shown: Vec<_> = papers
        .map(|paper| (&*paper.path, paper.minutes, paper.sat))
        .collect();
    let place = "Study/exam/papers/Mock";
    let expected = [
        (format!("{place} B.pdf"), false),
        (format!("{place} A.pdf"), true),
    ];
    assert_eq!(
        shown,
        expected
            .each_ref()
            .map(|(path, sat)| (&**path, Some(110), *sat))
    );
}

#[test]
fn the_window_sets_an_unreadable_state_aside() {
    let dir = tempfile::tempdir().unwrap();
    let store = || Store::at(dir.path().into());
    let (file, aside) = (
        dir.path().join("state.json"),
        dir.path().join("state.unreadable.json"),
    );
    fs::write(&file, "{\"recent\": [").unwrap();
    store().opened(dir.path());
    assert_eq!(fs::read_to_string(&aside).unwrap(), "{\"recent\": [");
    assert_eq!(store().recent().len(), 1);

    let whole = fs::read_to_string(&file).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    store().opened(dir.path());
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read_to_string(aside).unwrap(), whole);
}
