use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mg_core::agent::{
    Account, AgentError, AgentEvent, AgentResult, Answer, Conversation, Decision, EventSink,
    Harness, NoticeKind, Payment, Signals, StartOptions, Sureness,
};
use mg_core::claude::ClaudeCode;
use mg_core::{Manager, Store};
use serde_json::Value;

struct Bench {
    _dir: tempfile::TempDir,
    folder: PathBuf,
    home: PathBuf,
    program: PathBuf,
    log: PathBuf,
}

impl Bench {
    fn new(extra_env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("study");
        let home = dir.path().join("home");
        let state = dir.path().join("agent-state");
        for path in [&folder, &home, &state] {
            fs::create_dir_all(path).unwrap();
        }
        let log = dir.path().join("agent.log");
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stand_in_agent.py");
        let mut wrapper = format!(
            "#!/bin/sh\nexport STAND_IN_LOG='{}'\nexport STAND_IN_STATE='{}'\n",
            log.display(),
            state.display()
        );
        for (name, value) in extra_env {
            wrapper.push_str(&format!("export {name}='{value}'\n"));
        }
        wrapper.push_str(&format!("exec python3 '{}' \"$@\"\n", script.display()));
        let program = dir.path().join("claude");
        fs::write(&program, wrapper).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            _dir: dir,
            folder,
            home,
            program,
            log,
        }
    }

    fn manager(&self) -> (Manager, Events) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(Store::at(self.home.clone())),
            Arc::new(ClaudeCode::with_program(self.program.clone())),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        );
        manager.open_folder(&self.folder).unwrap();
        (
            manager,
            Events {
                receiver,
                seen: Vec::new(),
            },
        )
    }

    fn logged(&self, kind: &str) -> Vec<Value> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|entry| entry["kind"] == kind)
            .map(|entry| entry["value"].clone())
            .collect()
    }
}

struct Events {
    receiver: Receiver<AgentEvent>,
    seen: Vec<AgentEvent>,
}

impl Events {
    fn until(&mut self, what: &str, matches: impl Fn(&AgentEvent) -> bool) -> AgentEvent {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self
                .receiver
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no {what} within 20 s; saw {:#?}", self.seen));
            self.seen.push(event.clone());
            if matches(&event) {
                return event;
            }
        }
    }

    fn turn_end(&mut self) -> AgentEvent {
        self.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }))
    }

    fn take_text(&mut self) -> String {
        let text = self
            .seen
            .iter()
            .filter_map(|event| match event {
                AgentEvent::TextDone { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        self.seen.clear();
        text
    }
}

fn ended_well(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::TurnEnded {
            ok: true,
            interrupted: false,
            error: None
        }
    )
}

#[test]
fn one_process_holds_a_lesson_across_several_turns() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    let opened = manager.open_session(true).unwrap();
    assert!(!opened.resumed, "a new folder has nothing to resume");

    manager.send("hello tutor").unwrap();
    let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    assert!(matches!(ready, AgentEvent::Ready { ref problems, .. } if problems.is_empty()));
    assert!(ended_well(&events.turn_end()));
    let streamed: String = events
        .seen
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        streamed, "You said: hello tutor",
        "the text arrives as it is written"
    );
    assert_eq!(events.take_text(), "You said: hello tutor");

    manager.send("HISTORY").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(events.take_text().starts_with("This is turn 2 of "));

    manager.send("HISTORY").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(events.take_text().starts_with("This is turn 3 of "));

    let starts = bench.logged("start");
    assert_eq!(starts.len(), 1, "three turns, one process");
    let args: Vec<&str> = starts[0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        !args.contains(&"--bare"),
        "bare mode would skip Magnesium's hooks"
    );
    assert!(args.contains(&"--include-partial-messages"));
    let after = |flag: &str| args.iter().position(|a| *a == flag).map(|at| args[at + 1]);
    assert_eq!(after("--setting-sources"), Some("project,local"));
    assert_eq!(
        after("--tools"),
        Some("Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash")
    );
    assert_eq!(after("--model"), None);
    assert_eq!(after("--effort"), None);
    assert_eq!(starts[0]["surface"], "window");
    assert_eq!(starts[0]["session"], "on");
    assert_eq!(starts[0]["connectors"], "false");
    assert_eq!(
        Path::new(starts[0]["cwd"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        bench.folder.canonicalize().unwrap(),
        "the agent runs in the study folder, so it loads that folder's settings"
    );
}

#[test]
fn a_permission_request_is_allowed_once_always_and_refused() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();

    for (decision, expected) in [
        (Decision::AllowOnce, "The command ran."),
        (
            Decision::AllowAlways,
            "The command ran and it is remembered.",
        ),
        (
            Decision::Refuse,
            "The command was refused: The learner refused this.",
        ),
    ] {
        manager.send("PERMISSION please").unwrap();
        let request = events.until("permission request", |e| {
            matches!(e, AgentEvent::Permission { .. })
        });
        let AgentEvent::Permission {
            id,
            title,
            detail,
            exact,
            always,
            ..
        } = request
        else {
            unreachable!()
        };
        assert_eq!(title, "The tutor asks to run a command");
        assert_eq!(detail, "Build the paper as a PDF");
        assert_eq!(exact.as_deref(), Some("tectonic paper.tex"));
        assert_eq!(always.as_deref(), Some("Always allow tectonic commands"));
        manager.decide(&id, decision).unwrap();
        assert!(ended_well(&events.turn_end()));
        let text = events.take_text();
        assert!(text.starts_with(expected), "{decision:?} gave {text:?}");
    }
    assert!(
        manager.decide("gone", Decision::AllowOnce).is_err(),
        "a request can be answered once"
    );
}

#[test]
fn a_question_from_the_tutor_is_answered() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("QUESTION").unwrap();
    let asked = events.until("question", |e| matches!(e, AgentEvent::Question { .. }));
    let AgentEvent::Question { id, questions } = asked else {
        unreachable!()
    };
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].options.len(), 2);
    manager
        .answer(
            &id,
            &[Answer {
                question: questions[0].question.clone(),
                chosen: vec![questions[0].options[1].label.clone()],
            }],
        )
        .unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(
        events.take_text(),
        r#"You chose: {"Which did you have in mind?": "the intercept is 1/Vmax"}"#
    );
}

#[test]
fn a_reply_is_interrupted_and_the_lesson_goes_on() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("SLOW").unwrap();
    events.until("first words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    manager.interrupt().unwrap();
    let end = events.turn_end();
    assert!(
        matches!(
            end,
            AgentEvent::TurnEnded {
                ok: true,
                interrupted: true,
                error: None
            }
        ),
        "{end:?}"
    );
    events.take_text();

    manager.send("still there?").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(events.take_text(), "You said: still there?");
    assert_eq!(
        bench.logged("start").len(),
        1,
        "an interrupt does not end the process"
    );
}

#[test]
fn a_closed_lesson_is_resumed_with_its_earlier_turns() {
    let bench = Bench::new(&[]);
    let session = {
        let (manager, mut events) = bench.manager();
        manager.open_session(true).unwrap();
        manager.send("first").unwrap();
        let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
        let AgentEvent::Ready { session_id, .. } = ready else {
            unreachable!()
        };
        events.turn_end();
        manager.send("second").unwrap();
        events.turn_end();
        manager.stop(Some("step 3: what result collects")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while bench.logged("end").is_empty() {
            assert!(Instant::now() < deadline, "the process never ended");
            std::thread::sleep(Duration::from_millis(50));
        }
        session_id
    };

    let (manager, mut events) = bench.manager();
    let home = manager.home().unwrap();
    assert!(home.can_resume);
    let opened = manager.open_session(true).unwrap();
    assert!(opened.resumed);
    assert_eq!(opened.turns.len(), 2);
    assert_eq!(opened.turns[0].learner, "first");
    assert_eq!(opened.turns[1].tutor, "You said: second");

    manager.send("HISTORY").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(events.take_text(), format!("This is turn 3 of {session}."));

    let starts = bench.logged("start");
    assert_eq!(starts.len(), 2);
    let resume = format!("--resume={session}");
    assert!(
        starts[1]["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == resume.as_str())
    );
    assert_eq!(
        manager.store().folder(&bench.folder).stopped_at.as_deref(),
        Some("step 3: what result collects")
    );

    let opened = manager.open_session(false).unwrap();
    assert!(!opened.resumed && opened.turns.is_empty());
    manager.send_new_lesson("teach me enzyme kinetics").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(
        events.take_text(),
        "You said: /magnesium:learn teach me enzyme kinetics"
    );
    let starts = bench.logged("start");
    assert!(
        !starts[2]["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str().unwrap().starts_with("--resume"))
    );
}

#[test]
fn a_replaced_conversation_says_nothing_more() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("SLOW").unwrap();
    events.until("first words", |e| matches!(e, AgentEvent::TextDelta { .. }));

    manager.open_session(false).unwrap();
    events.seen.clear();
    manager.send("hello new lesson").unwrap();
    let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    let AgentEvent::Ready { session_id, .. } = ready else {
        unreachable!()
    };
    assert!(ended_well(&events.turn_end()));
    assert_eq!(events.take_text(), "You said: hello new lesson");
    events.until("the record read", |e| matches!(e, AgentEvent::Settled));

    let deadline = Instant::now() + Duration::from_secs(20);
    while bench.logged("end").is_empty() {
        assert!(Instant::now() < deadline, "the old process never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(800));
    let late: Vec<AgentEvent> = events.receiver.try_iter().collect();
    assert!(
        late.is_empty(),
        "the old conversation still spoke: {late:#?}"
    );

    let folder = bench.folder.canonicalize().unwrap();
    assert_eq!(
        manager.store().folder(&folder).session_id,
        Some(session_id),
        "the new conversation's id is kept"
    );
}

#[test]
fn a_stopped_reply_says_nothing_more() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("SLOW").unwrap();
    events.until("first words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    manager.stop(None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while bench.logged("end").is_empty() {
        assert!(Instant::now() < deadline, "the process never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(800));
    let late: Vec<AgentEvent> = events.receiver.try_iter().collect();
    assert!(
        late.is_empty(),
        "the stopped conversation still spoke: {late:#?}"
    );
    assert!(
        bench
            .logged("received")
            .iter()
            .any(|m| m["request"]["subtype"] == "interrupt"),
        "a reply under way is interrupted before the input closes"
    );
}

#[test]
fn a_missing_plugin_is_reported_with_the_first_reply() {
    let bench = Bench::new(&[("STAND_IN_NO_PLUGIN", "1")]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("hello").unwrap();
    let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    let AgentEvent::Ready {
        problems,
        plugin_missing,
        ..
    } = ready
    else {
        unreachable!()
    };
    assert!(plugin_missing);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("plugin did not load"));
    assert!(
        !events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Notice { .. }))
    );
}

#[test]
fn a_reply_is_interrupted_before_its_first_word() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("WAIT a long time").unwrap();
    manager.interrupt().unwrap();
    let end = events.turn_end();
    assert!(
        matches!(
            end,
            AgentEvent::TurnEnded {
                ok: true,
                interrupted: true,
                error: None
            }
        ),
        "{end:?}"
    );
    assert!(events.take_text().is_empty());

    manager.send("and now?").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(events.take_text(), "You said: and now?");
    assert_eq!(bench.logged("start").len(), 1);
}

#[test]
fn words_written_before_an_interrupt_are_kept_for_the_next_sitting() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("SLOW").unwrap();
    events.until("first words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    manager.interrupt().unwrap();
    events.turn_end();
    let folder = bench.folder.canonicalize().unwrap();
    let session = manager.store().folder(&folder).session_id.unwrap();
    let turns = manager.store().turns(&folder, &session);
    assert_eq!(turns.len(), 1);
    assert!(turns[0].interrupted);
    assert!(turns[0].tutor.starts_with("word0"), "{:?}", turns[0].tutor);
}

#[test]
fn a_helpers_text_is_never_shown_as_the_tutors() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("HELPER at work").unwrap();
    assert!(ended_well(&events.turn_end()));
    let shown = format!("{:?}", events.seen);
    assert!(!shown.contains("SECRET HELPER TEXT"));
    assert_eq!(events.take_text(), "You said: HELPER at work");
}

#[test]
fn a_usage_limit_is_one_plain_line() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("LIMIT").unwrap();
    let notice = events.until("notice", |e| matches!(e, AgentEvent::Notice { .. }));
    assert!(
        matches!(notice, AgentEvent::Notice { kind: NoticeKind::UsageLimit, ref text } if text.contains("usage limit"))
    );
    let end = events.turn_end();
    assert!(
        matches!(
            end,
            AgentEvent::TurnEnded {
                ok: false,
                error: None,
                ..
            }
        ),
        "{end:?}"
    );
}

#[test]
fn a_sign_in_that_ran_out_is_a_notice_and_never_the_tutors_reply() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(true).unwrap();
    manager.send("first").unwrap();
    assert!(ended_well(&events.turn_end()));
    events.take_text();
    let folder = bench.folder.canonicalize().unwrap();
    let session = manager.store().folder(&folder).session_id.unwrap();

    manager.send("EXPIRED answer").unwrap();
    let end = events.turn_end();
    assert!(
        matches!(
            end,
            AgentEvent::TurnEnded {
                ok: false,
                interrupted: false,
                error: None,
            }
        ),
        "{end:?}"
    );
    assert!(
        events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Notice { kind: NoticeKind::SignIn, text } if text.contains("signed out"))),
        "{:#?}",
        events.seen
    );
    let shown = format!("{:?}", events.seen);
    assert!(!shown.contains("Failed to authenticate"), "{shown}");
    assert_eq!(events.take_text(), "");
    let turns = manager.store().turns(&folder, &session);
    assert_eq!(turns.len(), 1, "{turns:#?}");
    assert_eq!(turns[0].learner, "first");
}

#[test]
fn a_program_that_is_missing_gives_a_plain_message() {
    let bench = Bench::new(&[]);
    let (sender, _receiver) = channel::<AgentEvent>();
    let sender = Mutex::new(sender);
    let manager = Manager::new(
        Arc::new(Store::at(bench.home.clone())),
        Arc::new(ClaudeCode::with_program(
            bench.folder.join("no-such-program"),
        )),
        Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        }),
    );
    manager.open_folder(&bench.folder).unwrap();
    let error = manager
        .open_session(true)
        .expect_err("no program, no session");
    assert!(error.to_string().contains("Claude Code is not installed"));
}

#[test]
fn a_lesson_whose_conversation_the_agent_no_longer_has_goes_on_in_a_clean_one() {
    let bench = Bench::new(&[]);
    let lesson = "0b9f1c1e-7a52-4f6e-9a57-3f1b8d2c4e10";
    Store::at(bench.home.clone()).update(&bench.folder.canonicalize().unwrap(), |state| {
        state.session_id = Some(lesson.into());
    });
    let (manager, mut events) = bench.manager();
    assert!(manager.open_session(true).unwrap().resumed);
    let exit = events.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    let AgentEvent::Exited { expected, detail } = exit else {
        unreachable!()
    };
    assert!(!expected);
    assert!(detail.unwrap().contains("No conversation found"));

    assert!(manager.open_session(true).unwrap().resumed);
    manager.send("hello again").unwrap();
    assert!(ended_well(&events.turn_end()));
    let starts = bench.logged("start");
    assert_eq!(starts.len(), 2);
    assert_eq!(resumed(&starts[1]), None, "it is not asked for twice");
    assert_eq!(starts[1]["lesson"], lesson);
    assert_eq!(
        manager.store().folder(&bench.folder).session_id.as_deref(),
        Some(lesson)
    );
}

fn resumed(start: &Value) -> Option<String> {
    start["args"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|arg| arg.as_str()?.strip_prefix("--resume=").map(str::to_owned))
}

fn flag(start: &Value, name: &str) -> Option<String> {
    let args = start["args"].as_array().unwrap();
    let at = args.iter().position(|arg| arg == name)?;
    args[at + 1].as_str().map(str::to_owned)
}

fn hours_pass(store: &Store, home: &Path, folder: &Path, hours: i64) {
    time_passes(store, home, folder, hours * 3_600_000);
}

fn time_passes(store: &Store, home: &Path, folder: &Path, back: i64) {
    for file in fs::read_dir(home.join("transcripts")).unwrap() {
        let path = file.unwrap().path();
        let text: String = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| {
                let mut value: Value = serde_json::from_str(line).unwrap();
                value["ms"] = (value["ms"].as_i64().unwrap() - back).into();
                format!("{value}\n")
            })
            .collect();
        fs::write(&path, text).unwrap();
    }
    for lesson in store.folder(folder).sessions.keys() {
        store.note_session(folder, lesson, |note| {
            for later in &mut note.conversations {
                later.began_ms -= back;
            }
        });
    }
}

struct Lesson {
    bench: Bench,
    manager: Manager,
    events: Events,
    folder: PathBuf,
    id: String,
}

impl Lesson {
    fn begun(title: &str) -> Self {
        let bench = Bench::new(&[]);
        let (manager, mut events) = bench.manager();
        let folder = bench.folder.canonicalize().unwrap();
        manager
            .open_session_at(Some(&folder), false, None, Some(title))
            .unwrap();
        manager.send("first").unwrap();
        let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
        let AgentEvent::Ready { session_id: id, .. } = ready else {
            unreachable!()
        };
        assert!(ended_well(&events.turn_end()));
        events.take_text();
        Self {
            bench,
            manager,
            events,
            folder,
            id,
        }
    }

    fn hours_pass(&self, hours: i64) {
        hours_pass(self.manager.store(), &self.bench.home, &self.folder, hours);
    }

    fn a_minute_passes(&self) {
        time_passes(self.manager.store(), &self.bench.home, &self.folder, 60_000);
    }

    fn say(&mut self, words: &str) -> String {
        self.manager.send(words).unwrap();
        assert!(ended_well(&self.events.turn_end()));
        self.events.take_text()
    }

    fn quit_and_reopen(&mut self) {
        self.manager.shut_down();
        let (manager, events) = self.bench.manager();
        self.manager = manager;
        self.events = events;
        let opened = self
            .manager
            .open_session_at(Some(&self.folder), true, Some(&self.id), None)
            .unwrap();
        assert!(opened.resumed);
    }

    fn conversation(&self) -> String {
        let state = self.manager.store().folder(&self.folder);
        state.sessions[&self.id].conversation(&self.id).to_owned()
    }

    fn learner(&self) -> Vec<String> {
        self.manager
            .lesson_turns(Some(&self.folder), &self.id)
            .unwrap()
            .into_iter()
            .map(|turn| turn.learner)
            .collect()
    }
}

#[test]
fn after_an_hour_of_quiet_the_same_lesson_goes_on_in_a_clean_conversation() {
    let mut lesson = Lesson::begun("Sampling distributions");
    let id = lesson.id.clone();
    lesson
        .manager
        .set_model_at(
            Some(&lesson.folder),
            Some(&id),
            true,
            "sonnet",
            Some("high"),
        )
        .unwrap();
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 2 of {id}."));
    lesson.manager.set_pick("haiku", None).unwrap();
    assert_eq!(lesson.conversation(), id);

    lesson.hours_pass(2);
    lesson.manager.send("HISTORY").unwrap();
    let ready = lesson
        .events
        .until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    assert!(
        matches!(&ready, AgentEvent::Ready { session_id, .. } if *session_id == id),
        "the page is told of the lesson it shows: {ready:?}"
    );
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(
        !lesson
            .events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Exited { .. } | AgentEvent::Notice { .. })),
        "nothing of the change is drawn: {:#?}",
        lesson.events.seen
    );
    let second = lesson.conversation();
    assert_ne!(second, id);
    assert_eq!(
        lesson.events.take_text(),
        format!("This is turn 1 of {second}.")
    );
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 2 of {second}."),
        "one clean start for one break"
    );

    let starts = lesson.bench.logged("start");
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0]["lesson"], Value::Null);
    assert_eq!(resumed(&starts[1]), None);
    assert_eq!(starts[1]["lesson"], id.as_str());
    assert_eq!(
        (flag(&starts[1], "--model"), flag(&starts[1], "--effort")),
        (Some("claude-sonnet-5-5".into()), Some("high".into())),
        "the lesson keeps its own model and effort, not the one picked for the next lesson"
    );
    assert_eq!(
        flag(&starts[1], "--permission-mode").as_deref(),
        Some("auto")
    );

    let listed = lesson.manager.lessons(Some(&lesson.folder)).unwrap();
    assert_eq!(listed.len(), 1, "{listed:#?}");
    assert_eq!(listed[0].session, id);
    assert_eq!(listed[0].title.as_deref(), Some("Sampling distributions"));
    assert_eq!(listed[0].turns, 4);
    assert!(listed[0].current);
    assert_eq!(lesson.learner(), ["first", "HISTORY", "HISTORY", "HISTORY"]);
    let page = lesson
        .manager
        .lesson_page(Some(&lesson.folder), &id, None, 3)
        .unwrap();
    assert_eq!((page.total, page.turns.len()), (4, 3));

    let on = lesson
        .manager
        .set_model_at(Some(&lesson.folder), Some(&id), true, "haiku", None)
        .unwrap()
        .on
        .unwrap();
    assert_eq!((on.model.as_str(), on.live), ("claude-haiku-5-5", true));
    lesson
        .manager
        .rename_session(Some(&lesson.folder), &id, "The sampling distribution")
        .unwrap();
    let listed = lesson.manager.lessons(Some(&lesson.folder)).unwrap();
    assert_eq!(
        listed[0].title.as_deref(),
        Some("The sampling distribution")
    );
}

#[test]
fn a_lesson_quit_and_reopened_resumes_its_newest_conversation_within_the_hour_and_not_after() {
    let mut lesson = Lesson::begun("Intervals");
    lesson.hours_pass(2);
    lesson.say("second");
    let second = lesson.conversation();

    lesson.quit_and_reopen();
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 2 of {second}.")
    );
    lesson.hours_pass(30);
    lesson.quit_and_reopen();
    lesson.say("third");
    let third = lesson.conversation();
    assert_ne!(third, second);
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 2 of {third}."));

    let starts = lesson.bench.logged("start");
    assert_eq!(
        starts.iter().map(resumed).collect::<Vec<_>>(),
        [None, None, Some(second.clone()), None]
    );
    assert!(
        starts[1..]
            .iter()
            .all(|s| s["lesson"] == lesson.id.as_str())
    );
    let state = lesson.manager.store().folder(&lesson.folder);
    let chain: Vec<&str> = state.sessions[&lesson.id]
        .conversations
        .iter()
        .map(|later| later.id.as_str())
        .collect();
    assert_eq!(chain, [second.as_str(), third.as_str()]);
    assert_eq!(state.session_id.as_deref(), Some(lesson.id.as_str()));
    assert_eq!(
        lesson.learner(),
        ["first", "second", "HISTORY", "third", "HISTORY"]
    );
}

#[test]
fn an_ended_sitting_goes_on_in_the_same_conversation_until_the_quiet_hour_has_passed() {
    let mut lesson = Lesson::begun("Intervals");
    let id = lesson.id.clone();
    lesson.say("DONE FOR TODAY");
    lesson.a_minute_passes();
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 3 of {id}."),
        "a word a minute later goes to the tutor who closed the sitting"
    );

    lesson.say("DONE FOR TODAY");
    lesson.quit_and_reopen();
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 5 of {id}."));
    assert_eq!(lesson.bench.logged("start").len(), 2);

    lesson.say("DONE FOR TODAY");
    lesson.hours_pass(2);
    assert!(lesson.say("HISTORY").starts_with("This is turn 1 of "));
    let second = lesson.conversation();
    assert_ne!(second, id);
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 2 of {second}.")
    );
    assert_eq!(lesson.bench.logged("start").len(), 3);
}

#[test]
fn a_long_lesson_kept_by_an_older_window_is_listed_whole_and_goes_on_clean() {
    let bench = Bench::new(&[]);
    let folder = bench.folder.canonicalize().unwrap();
    let id = "0b9f1c1e-7a52-4f6e-9a57-3f1b8d2c4e10";
    let key = folder.to_string_lossy().into_owned();
    fs::create_dir_all(bench.home.join("transcripts")).unwrap();
    fs::write(
        bench.home.join("state.json"),
        serde_json::json!({"recent": [key], "folders": {(key.clone()): {
            "session_id": id, "engine": "plugin", "opened_ms": 1_765_000_000_000_i64,
            "sessions": {(id): {"title": "The whole course", "opened_ms": 1_765_000_000_000_i64, "engine": "plugin", "model": "claude-opus-5-5", "effort": "medium"}},
        }}})
        .to_string(),
    )
    .unwrap();
    let store = Store::at(bench.home.clone());
    let saved: String = (0..3)
        .map(|n| {
            format!(
                "{}\n",
                serde_json::json!({"session": id, "ms": 1_765_000_000_000_i64 + n, "learner": format!("message {n}"), "tutor": format!("reply {n}")})
            )
        })
        .collect();
    fs::write(store.transcript_file(&folder), saved).unwrap();

    let (manager, mut events) = bench.manager();
    let listed = manager.lessons(Some(&folder)).unwrap();
    assert_eq!((listed.len(), listed[0].turns), (1, 3));
    let opened = manager
        .open_session_at(Some(&folder), true, Some(id), None)
        .unwrap();
    assert_eq!(opened.turns.len(), 3);
    manager.send("HISTORY").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(events.take_text().starts_with("This is turn 1 of "));
    let starts = bench.logged("start");
    assert_eq!(starts.len(), 1, "one start, though two steps could make it");
    assert_eq!(resumed(&starts[0]), None);
    assert_eq!(starts[0]["lesson"], id);
    assert_eq!(flag(&starts[0], "--effort").as_deref(), Some("medium"));
    let listed = manager.lessons(Some(&folder)).unwrap();
    assert_eq!((listed.len(), listed[0].turns), (1, 4));
    assert_eq!(listed[0].title.as_deref(), Some("The whole course"));
}

#[test]
fn a_reply_being_written_or_a_request_waiting_is_never_a_break() {
    let mut lesson = Lesson::begun("Intervals");
    lesson.hours_pass(0);
    lesson.manager.send("SLOW").unwrap();
    lesson
        .events
        .until("first words", |e| matches!(e, AgentEvent::TextDelta { .. }));
    lesson.hours_pass(3);
    lesson.manager.send("HISTORY").unwrap();
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(
        lesson
            .events
            .take_text()
            .ends_with(&format!("This is turn 3 of {}.", lesson.id))
    );

    lesson.manager.send("OUTSIDE").unwrap();
    let asked = lesson.events.until("permission request", |e| {
        matches!(e, AgentEvent::Permission { .. })
    });
    let AgentEvent::Permission { id, .. } = asked else {
        unreachable!()
    };
    lesson.hours_pass(3);
    lesson.manager.send("HISTORY").unwrap();
    lesson.manager.decide(&id, Decision::AllowOnce).unwrap();
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(
        lesson
            .events
            .take_text()
            .ends_with(&format!("This is turn 5 of {}.", lesson.id))
    );
    assert_eq!(lesson.bench.logged("start").len(), 1);
}

#[test]
fn what_was_allowed_for_the_session_is_not_asked_again_after_a_break_and_nothing_more_is() {
    let mut lesson = Lesson::begun("Intervals");
    let ask = |lesson: &mut Lesson, words: &str, decision: Decision| {
        lesson.manager.send(words).unwrap();
        let asked = lesson.events.until("permission request", |e| {
            matches!(e, AgentEvent::Permission { .. })
        });
        let AgentEvent::Permission { id, .. } = asked else {
            unreachable!()
        };
        lesson.manager.decide(&id, decision).unwrap();
        assert!(ended_well(&lesson.events.turn_end()));
        lesson.events.take_text()
    };
    assert_eq!(
        ask(&mut lesson, "PLANEDIT", Decision::AllowAlways),
        "The plan was changed."
    );
    assert_eq!(
        ask(&mut lesson, "PERMISSION", Decision::AllowAlways),
        "The command ran and it is remembered."
    );
    assert_eq!(
        ask(&mut lesson, "OUTSIDE", Decision::AllowOnce),
        "It was read."
    );

    lesson.hours_pass(2);
    lesson.manager.send("PLANEDIT").unwrap();
    assert!(ended_well(&lesson.events.turn_end()));
    assert!(
        !lesson
            .events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Permission { .. }))
    );
    assert_eq!(lesson.events.take_text(), "The plan was changed.");
    let passed_on = lesson
        .bench
        .logged("received")
        .into_iter()
        .rfind(|m| m["type"] == "control_response")
        .unwrap();
    assert_eq!(
        passed_on["response"]["response"]["updatedPermissions"][0]["destination"], "session",
        "Claude Code is told to keep it for this conversation: {passed_on}"
    );
    assert_eq!(
        ask(&mut lesson, "PLANEDIT", Decision::Refuse),
        "The plan was left as it was.",
        "a conversation that asks again after that is asking the learner"
    );
    assert_eq!(
        ask(&mut lesson, "PERMISSION", Decision::AllowOnce),
        "The command ran.",
        "what was allowed for good is the settings file's to say"
    );
    assert_eq!(
        ask(&mut lesson, "OUTSIDE", Decision::Refuse),
        "It was left unread.",
        "what was allowed once was allowed once"
    );
    assert_eq!(lesson.bench.logged("start").len(), 2);

    lesson.quit_and_reopen();
    ask(&mut lesson, "PLANEDIT", Decision::AllowOnce);
}

#[test]
fn an_earlier_session_is_listed_by_its_name_and_continues_when_chosen() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    let folder = bench.folder.canonicalize().unwrap();

    manager
        .open_session_at(Some(&folder), false, None, Some("Sampling distributions"))
        .unwrap();
    manager.send("first").unwrap();
    let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    let AgentEvent::Ready {
        session_id: first, ..
    } = ready
    else {
        unreachable!()
    };
    assert!(ended_well(&events.turn_end()));

    manager
        .open_session_at(Some(&folder), false, None, Some("Confidence intervals"))
        .unwrap();
    events.seen.clear();
    manager.send("second").unwrap();
    let ready = events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }));
    let AgentEvent::Ready {
        session_id: second, ..
    } = ready
    else {
        unreachable!()
    };
    assert!(ended_well(&events.turn_end()));
    assert_ne!(first, second);

    let listed = manager.lessons(Some(&folder)).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].session, second);
    assert_eq!(listed[0].title.as_deref(), Some("Confidence intervals"));
    assert!(listed[0].current);
    assert_eq!(listed[1].title.as_deref(), Some("Sampling distributions"));
    let saved = manager.lesson_turns(Some(&folder), &first).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].learner, "first");

    let other = bench.folder.parent().unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    manager.visit_folder(&other).unwrap();
    assert_eq!(manager.folder().as_deref(), Some(folder.as_path()));
    assert!(manager.lessons(Some(&other)).unwrap().is_empty());
    events.seen.clear();
    manager.send("still here").unwrap();
    assert!(ended_well(&events.turn_end()));

    let opened = manager
        .open_session_at(Some(&folder), true, Some(&first), None)
        .unwrap();
    assert!(opened.resumed);
    assert_eq!(opened.turns.len(), 1);
    events.seen.clear();
    manager.send("HISTORY").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert_eq!(events.take_text(), format!("This is turn 2 of {first}."));
    assert_eq!(manager.store().folder(&folder).session_id, Some(first));
    let workspaces = manager.workspaces();
    assert_eq!(workspaces[0].folder, folder.to_string_lossy());
}

#[test]
fn a_new_window_takes_the_agents_default_then_starts_on_the_pick_and_a_session_resumes_on_its_own()
{
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    assert_eq!(
        manager.models().pick,
        None,
        "nothing picked before the list"
    );
    manager.open_session(false).unwrap();
    manager.send("first").unwrap();
    let AgentEvent::Ready { session_id, .. } =
        events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }))
    else {
        unreachable!()
    };
    events.turn_end();
    assert!(
        !events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Models { .. })),
        "the list is the window's own, not drawn in the lesson"
    );
    let choice = manager.models();
    assert_eq!(choice.models.len(), 7);
    assert_eq!(
        choice.models.iter().filter(|m| m.current).count(),
        5,
        "{:?}",
        choice.models
    );
    let pick = choice.pick.unwrap();
    assert_eq!(pick.model, "claude-opus-5-5");
    assert_eq!(pick.name.as_deref(), Some("Opus 5.5"));
    let note = manager.store().folder(&bench.folder).sessions[&session_id].clone();
    assert_eq!(note.model.as_deref(), Some("claude-opus-5-5"));

    assert!(manager.set_pick("claude-fable-4", None).is_err());
    assert!(manager.set_pick("haiku", Some("max")).is_err());
    let choice = manager.set_pick("sonnet", Some("high")).unwrap();
    assert_eq!(choice.pick.as_ref().unwrap().model, "claude-sonnet-5-5");

    manager.open_session(false).unwrap();
    manager.send("second").unwrap();
    events.turn_end();
    let starts = bench.logged("start");
    let args = |at: usize| -> Vec<String> {
        starts[at]["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect()
    };
    let after = |args: &[String], flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .map(|at| args[at + 1].clone())
    };
    let second = args(1);
    assert_eq!(
        after(&second, "--model").as_deref(),
        Some("claude-sonnet-5-5")
    );
    assert_eq!(after(&second, "--effort").as_deref(), Some("high"));

    manager
        .open_session_at(None, true, Some(&session_id), None)
        .unwrap();
    manager.send("third").unwrap();
    events.turn_end();
    let starts = bench.logged("start");
    let third: Vec<String> = starts[2]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    assert_eq!(after(&third, "--model").as_deref(), Some("claude-opus-5-5"));
    assert_eq!(after(&third, "--effort"), None);
}

#[test]
fn a_running_session_changes_its_model_and_effort_at_once_and_keeps_them() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    let folder = bench.folder.canonicalize().unwrap();
    manager.open_session(false).unwrap();
    manager.send("first").unwrap();
    let AgentEvent::Ready { session_id, .. } =
        events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }))
    else {
        unreachable!()
    };
    events.turn_end();
    events.seen.clear();

    let choice = manager.models_at(Some(&folder), Some(&session_id), true);
    let on = choice.on.unwrap();
    assert_eq!(on.model, "claude-opus-5-5");
    assert!(on.live);
    assert_eq!(on.effort, None);

    let choice = manager
        .set_model_at(Some(&folder), Some(&session_id), true, "haiku", Some("low"))
        .unwrap();
    let on = choice.on.unwrap();
    assert_eq!(on.model, "claude-haiku-5-5");
    assert_eq!(on.effort.as_deref(), Some("low"));
    assert_eq!(
        choice.pick.as_ref().unwrap().model,
        "claude-haiku-5-5",
        "new sessions start on it too"
    );
    manager.send("RUNS_ON").unwrap();
    events.turn_end();
    assert_eq!(events.take_text(), "On claude-haiku-5-5 at low.");
    assert_eq!(bench.logged("start").len(), 1, "the same process");
    let asked: Vec<String> = bench
        .logged("received")
        .iter()
        .filter_map(|m| m["request"]["subtype"].as_str().map(str::to_owned))
        .collect();
    for subtype in ["set_model", "apply_flag_settings", "get_settings"] {
        assert!(asked.iter().any(|a| a == subtype), "{subtype} in {asked:?}");
    }

    let choice = manager
        .set_model_at(Some(&folder), Some(&session_id), true, "sonnet", None)
        .unwrap();
    assert_eq!(choice.on.as_ref().unwrap().effort, None);
    manager.send("RUNS_ON").unwrap();
    events.turn_end();
    assert_eq!(events.take_text(), "On claude-sonnet-5-5 at medium.");

    assert!(
        manager
            .set_model_at(Some(&folder), Some(&session_id), true, "haiku", Some("max"))
            .is_err()
    );

    let note = manager.store().folder(&folder).sessions[&session_id].clone();
    assert_eq!(note.model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(note.effort, None);
    manager.open_session(false).unwrap();
    manager.send("second").unwrap();
    events.turn_end();

    let choice = manager
        .set_model_at(
            Some(&folder),
            Some(&session_id),
            false,
            "opus",
            Some("high"),
        )
        .unwrap();
    assert!(!choice.on.as_ref().unwrap().live);
    assert_eq!(choice.on.as_ref().unwrap().model, "claude-opus-5-5");
    manager
        .open_session_at(Some(&folder), true, Some(&session_id), None)
        .unwrap();
    events.seen.clear();
    manager.send("RUNS_ON").unwrap();
    events.turn_end();
    assert_eq!(events.take_text(), "On claude-opus-5-5 at high.");
    let starts = bench.logged("start");
    let args: Vec<String> = starts.last().unwrap()["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    let at = args.iter().position(|a| a == "--model").unwrap();
    assert_eq!(args[at + 1], "claude-opus-5-5");
}

#[test]
fn a_change_the_agent_refuses_leaves_the_session_on_what_it_runs() {
    let bench = Bench::new(&[("STAND_IN_REFUSE_MODEL", "1")]);
    let (manager, mut events) = bench.manager();
    let folder = bench.folder.canonicalize().unwrap();
    manager.open_session(false).unwrap();
    manager.send("first").unwrap();
    let AgentEvent::Ready { session_id, .. } =
        events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }))
    else {
        unreachable!()
    };
    events.turn_end();
    let error = manager
        .set_model_at(Some(&folder), Some(&session_id), true, "haiku", None)
        .unwrap_err();
    assert!(error.0.contains("did not change the model"), "{error}");
    let choice = manager.models_at(Some(&folder), Some(&session_id), true);
    assert_eq!(choice.on.unwrap().model, "claude-opus-5-5");
    let note = manager.store().folder(&folder).sessions[&session_id].clone();
    assert_eq!(note.model.as_deref(), Some("claude-opus-5-5"));
}

#[test]
fn a_list_that_does_not_come_leaves_the_pick_alone_and_the_session_keeps_the_model_it_ran_on() {
    let bench = Bench::new(&[("STAND_IN_NO_MODELS", "1")]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send("first").unwrap();
    let AgentEvent::Ready { session_id, .. } =
        events.until("ready", |e| matches!(e, AgentEvent::Ready { .. }))
    else {
        unreachable!()
    };
    events.turn_end();
    let choice = manager.models();
    assert!(choice.failed && choice.models.is_empty());
    assert_eq!(choice.pick, None);
    let note = manager.store().folder(&bench.folder).sessions[&session_id].clone();
    assert_eq!(note.model.as_deref(), Some("claude-opus-5-5"));
    manager.open_session(false).unwrap();
    manager.send("second").unwrap();
    events.turn_end();
    manager
        .open_session_at(None, true, Some(&session_id), None)
        .unwrap();
    manager.send("again").unwrap();
    events.turn_end();
    let starts = bench.logged("start");
    let resumed: Vec<String> = starts[2]["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    let at = resumed.iter().position(|a| a == "--model").unwrap();
    assert_eq!(resumed[at + 1], "claude-opus-5-5");
}

#[test]
fn the_list_is_asked_for_without_a_lesson_and_no_message_is_sent() {
    let bench = Bench::new(&[]);
    let (manager, _events) = bench.manager();
    assert!(manager.models().models.is_empty());
    let choice = manager.ask_models();
    assert_eq!(choice.models.len(), 7);
    assert!(!choice.failed);
    assert_eq!(choice.pick.unwrap().model, "claude-opus-5-5");
    let starts = bench.logged("start");
    assert_eq!(starts.len(), 1);
    assert_ne!(
        Path::new(starts[0]["cwd"].as_str().unwrap())
            .canonicalize()
            .ok(),
        bench.folder.canonicalize().ok()
    );
    let received = bench.logged("received");
    assert_eq!(received.len(), 1);
    assert_eq!(received[0]["request"]["subtype"], "initialize");
    assert_eq!(manager.ask_models().models.len(), 7);
    assert_eq!(bench.logged("start").len(), 1);
    let later = Store::at(bench.home.clone());
    assert_eq!(later.models().models.len(), 7);
}

#[test]
fn asked_without_a_lesson_an_agent_with_no_list_is_noted_and_the_pick_is_left_alone() {
    let bench = Bench::new(&[("STAND_IN_NO_MODELS", "1")]);
    let (manager, _events) = bench.manager();
    let choice = manager.ask_models();
    assert!(choice.failed && choice.models.is_empty());
    assert_eq!(choice.pick, None);
}

#[test]
fn a_new_lesson_that_never_opens_the_record_says_so_at_any_effort() {
    let bench = Bench::new(&[]);
    let (manager, mut events) = bench.manager();
    let unopened = |events: &Events| -> Vec<(NoticeKind, String)> {
        events
            .seen
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Notice { kind, text }
                    if matches!(
                        kind,
                        NoticeKind::RecordUnopened | NoticeKind::RecordUnopenedAtEffort
                    ) =>
                {
                    Some((*kind, text.clone()))
                }
                _ => None,
            })
            .collect()
    };
    manager.open_session(false).unwrap();
    manager.send("first").unwrap();
    events.turn_end();
    assert!(unopened(&events).is_empty());

    manager.open_session(false).unwrap();
    events.seen.clear();
    manager.send("BY_CONTEXT").unwrap();
    events.turn_end();
    assert!(unopened(&events).is_empty());

    manager.open_session(false).unwrap();
    events.seen.clear();
    manager.send("UNOPENED").unwrap();
    events.turn_end();
    let said = events.until("the notice", |e| {
        matches!(
            e,
            AgentEvent::Notice {
                kind: NoticeKind::RecordUnopened,
                ..
            }
        )
    });
    assert!(matches!(said, AgentEvent::Notice { .. }));
    assert_eq!(
        unopened(&events),
        [(
            NoticeKind::RecordUnopened,
            "This lesson started without opening your record, so its answers may not be marked. It ran on Opus 5.5 at Claude Code’s usual effort.".to_owned()
        )]
    );

    manager.set_pick("haiku", Some("low")).unwrap();
    manager.open_session(false).unwrap();
    events.seen.clear();
    manager.send("UNOPENED").unwrap();
    events.turn_end();
    events.until("the notice", |e| {
        matches!(
            e,
            AgentEvent::Notice {
                kind: NoticeKind::RecordUnopenedAtEffort,
                ..
            }
        )
    });
    assert_eq!(
        unopened(&events),
        [(
            NoticeKind::RecordUnopenedAtEffort,
            "This lesson started without opening your record, so its answers may not be marked. It ran at low effort.".to_owned()
        )]
    );

    manager.set_pick("opus", Some("xhigh")).unwrap();
    manager.open_session(false).unwrap();
    events.seen.clear();
    manager.send("a lesson at extra high effort").unwrap();
    events.turn_end();
    assert!(unopened(&events).is_empty());
}

struct Flaky {
    inside: ClaudeCode,
    fails: Arc<AtomicBool>,
}

impl Harness for Flaky {
    fn locate(&self) -> AgentResult<PathBuf> {
        self.inside.locate()
    }

    fn start(&self, options: StartOptions, sink: EventSink) -> AgentResult<Box<dyn Conversation>> {
        let started = self.inside.start(options, sink)?;
        if self.fails.load(Ordering::SeqCst) {
            return Err(AgentError("The tutor stopped listening.".into()));
        }
        Ok(started)
    }

    fn new_lesson(&self, goal: &str) -> String {
        self.inside.new_lesson(goal)
    }

    fn papers(&self, request: &str) -> String {
        self.inside.papers(request)
    }

    fn account(&self, payment: Payment) -> Account {
        self.inside.account(payment)
    }

    fn sign_in(&self, payment: Payment) -> AgentResult<()> {
        self.inside.sign_in(payment)
    }
}

impl Lesson {
    fn with_a_flaky_tutor(&mut self) -> Arc<AtomicBool> {
        self.manager.shut_down();
        let fails = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        self.manager = Manager::new(
            Arc::new(Store::at(self.bench.home.clone())),
            Arc::new(Flaky {
                inside: ClaudeCode::with_program(self.bench.program.clone()),
                fails: Arc::clone(&fails),
            }),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        );
        self.events = Events {
            receiver,
            seen: Vec::new(),
        };
        self.manager
            .open_session_at(Some(&self.folder), true, Some(&self.id), None)
            .unwrap();
        fails
    }

    fn program_is_there(&self, there: bool) {
        let away = self.bench.program.with_extension("away");
        let (from, to) = if there {
            (&away, &self.bench.program)
        } else {
            (&self.bench.program, &away)
        };
        fs::rename(from, to).unwrap();
    }

    fn left_out_of_the_window(&self) -> bool {
        !self
            .events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::Exited { .. } | AgentEvent::Notice { .. }))
    }

    fn all_seen(&mut self) {
        while let Ok(event) = self
            .events
            .receiver
            .recv_timeout(Duration::from_millis(700))
        {
            self.events.seen.push(event);
        }
    }
}

#[test]
fn a_clean_conversation_that_cannot_start_leaves_the_lesson_going_in_the_one_it_had() {
    let mut lesson = Lesson::begun("Sampling");
    let id = lesson.id.clone();
    lesson.hours_pass(2);
    lesson.program_is_there(false);
    for turn in [2, 3] {
        assert_eq!(
            lesson.say("HISTORY"),
            format!("This is turn {turn} of {id}."),
            "the words go to the tutor who is there"
        );
        lesson.hours_pass(2);
    }
    lesson.all_seen();
    assert!(lesson.left_out_of_the_window(), "{:#?}", lesson.events.seen);
    assert_eq!(lesson.conversation(), id);

    lesson.program_is_there(true);
    let said = lesson.say("HISTORY");
    let second = lesson.conversation();
    assert_ne!(second, id);
    assert_eq!(said, format!("This is turn 1 of {second}."));
    assert_eq!(lesson.learner().len(), 4);
}

#[test]
fn a_start_that_fails_late_is_not_heard_from_again() {
    let mut lesson = Lesson::begun("Sampling");
    let id = lesson.id.clone();
    let fails = lesson.with_a_flaky_tutor();
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 2 of {id}."));
    lesson.hours_pass(2);
    fails.store(true, Ordering::SeqCst);
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 3 of {id}."));
    lesson.hours_pass(2);
    fails.store(false, Ordering::SeqCst);
    let said = lesson.say("HISTORY");
    let second = lesson.conversation();
    assert_eq!(said, format!("This is turn 1 of {second}."));
    lesson.all_seen();
    assert!(lesson.left_out_of_the_window(), "{:#?}", lesson.events.seen);
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 2 of {second}.")
    );
}

#[test]
fn a_lesson_that_could_not_open_opens_with_the_next_message() {
    let mut lesson = Lesson::begun("Sampling");
    let id = lesson.id.clone();
    for hours in [0, 2] {
        lesson.hours_pass(hours);
        lesson.manager.shut_down();
        lesson.program_is_there(false);
        let why = lesson
            .manager
            .open_session_at(Some(&lesson.folder), true, Some(&id), None)
            .expect_err("no program, no lesson");
        assert!(why.to_string().contains("not installed"), "{why}");
        let why = lesson.manager.send("HISTORY").expect_err("still none");
        assert!(
            why.to_string().contains("not installed"),
            "the reason is the real one each time: {why}"
        );
        lesson.program_is_there(true);
        let said = lesson.say("HISTORY");
        let conversation = lesson.conversation();
        let turn = if hours == 0 { 2 } else { 1 };
        assert_eq!(said, format!("This is turn {turn} of {conversation}."));
        assert_eq!(conversation == id, hours == 0);
    }
}

#[test]
fn a_lesson_closed_or_ended_under_the_page_goes_on_with_the_next_message() {
    let mut lesson = Lesson::begun("Sampling");
    let id = lesson.id.clone();
    lesson.manager.stop(None).unwrap();
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 2 of {id}."));
    lesson.manager.shut_down();
    assert_eq!(lesson.say("HISTORY"), format!("This is turn 3 of {id}."));

    let other = lesson.bench.home.join("other");
    fs::create_dir_all(&other).unwrap();
    lesson.manager.open_folder(&other).unwrap();
    let why = lesson
        .manager
        .send("HISTORY")
        .expect_err("no lesson was opened in the other space");
    assert!(why.to_string().contains("not running"), "{why}");
    assert_eq!(lesson.bench.logged("start").len(), 3);
}

#[test]
fn a_clean_conversation_is_begun_once_whatever_the_clock_does() {
    let mut lesson = Lesson::begun("Sampling");
    let id = lesson.id.clone();
    let store = Store::at(lesson.bench.home.clone());
    lesson.manager.shut_down();
    store.conversation_over(&lesson.folder, &id, &id);
    lesson.quit_and_reopen();
    let said = lesson.say("HISTORY");
    let second = lesson.conversation();
    assert_eq!(said, format!("This is turn 1 of {second}."));
    lesson
        .manager
        .store()
        .note_session(&lesson.folder, &id, |note| {
            note.conversations.last_mut().unwrap().began_ms -= 1_000;
        });
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 2 of {second}.")
    );
    lesson
        .manager
        .store()
        .conversation_over(&lesson.folder, &id, &id);
    assert_eq!(
        lesson.say("HISTORY"),
        format!("This is turn 3 of {second}."),
        "the end of the one before is not the end of this one"
    );
}

#[test]
fn a_clean_conversation_that_dies_before_it_takes_the_message_leaves_it_to_the_one_it_had() {
    for dies in [
        "#!/bin/sh\nexit 1",
        "#!/bin/sh\nwhile read -r line; do case $line in *HISTORY*) exit 1 ;; esac; done",
    ] {
        let mut lesson = Lesson::begun("Sampling");
        let id = lesson.id.clone();
        lesson.hours_pass(2);
        lesson.program_is_there(false);
        let written = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s\\n' \"$1\" > \"$2\" && chmod 755 \"$2\"",
                "sh",
                dies,
            ])
            .arg(&lesson.bench.program)
            .status()
            .unwrap();
        assert!(written.success());
        assert_eq!(
            lesson.say("HISTORY"),
            format!("This is turn 2 of {id}."),
            "the tutor who is there answers: {dies}"
        );
        lesson.all_seen();
        assert!(lesson.left_out_of_the_window(), "{:#?}", lesson.events.seen);
        assert_eq!(lesson.conversation(), id);
        assert_eq!(lesson.learner(), ["first", "HISTORY"]);

        fs::remove_file(&lesson.bench.program).unwrap();
        lesson.program_is_there(true);
        lesson.hours_pass(2);
        let said = lesson.say("HISTORY");
        let second = lesson.conversation();
        assert_ne!(second, id);
        assert_eq!(said, format!("This is turn 1 of {second}."));
    }
}

#[test]
fn a_message_the_clean_conversation_dies_on_reaches_the_one_it_had_saying_where_it_was_typed_and_how_sure()
 {
    let mut lesson = Lesson::begun("Sampling");
    lesson.hours_pass(2);
    lesson.program_is_there(false);
    let written = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "printf '%s\\n' \"$1\" > \"$2\" && chmod 755 \"$2\"",
            "sh",
            "#!/bin/sh\nwhile read -r line; do case $line in *HISTORY*) exit 1 ;; esac; done",
        ])
        .arg(&lesson.bench.program)
        .status()
        .unwrap();
    assert!(written.success());
    let chosen = Signals {
        line: true,
        confidence: Some(Sureness::Unsure),
        ..Signals::default()
    };
    lesson
        .manager
        .send_beside("HISTORY", Some(chosen.clone()))
        .unwrap();
    assert!(ended_well(&lesson.events.turn_end()));
    lesson.all_seen();
    assert_eq!(lesson.conversation(), lesson.id);
    let told = lesson
        .bench
        .logged("received")
        .into_iter()
        .filter(|message| message["type"] == "user")
        .map(|message| message.to_string())
        .next_back()
        .unwrap_or_default();
    assert!(
        told.contains("HISTORY")
            && told.contains("Sent from: the line")
            && told.contains("Confidence: unsure"),
        "{told}"
    );
    let kept = lesson
        .manager
        .lesson_turns(Some(&lesson.folder), &lesson.id)
        .unwrap();
    assert_eq!(kept.last().unwrap().signals, Some(chosen));
}

#[derive(Default)]
struct Heard(
    Mutex<Vec<EventSink>>,
    Mutex<Vec<(usize, String)>>,
    Mutex<Vec<usize>>,
    AtomicBool,
    Mutex<Vec<usize>>,
);

struct Kept {
    heard: Arc<Heard>,
    at: usize,
}

impl Conversation for Kept {
    fn send(&mut self, text: &str) -> AgentResult<()> {
        if self.heard.2.lock().unwrap().contains(&self.at) {
            return Err(AgentError("closed".into()));
        }
        self.heard
            .1
            .lock()
            .unwrap()
            .push((self.at, text.to_owned()));
        Ok(())
    }

    fn interrupt(&mut self) -> AgentResult<()> {
        Ok(())
    }

    fn decide(&mut self, _id: &str, _decision: Decision) -> AgentResult<()> {
        Ok(())
    }

    fn answer(&mut self, _id: &str, _answers: &[Answer]) -> AgentResult<()> {
        Ok(())
    }

    fn close(&mut self) {
        if self.heard.3.load(Ordering::SeqCst) {
            let sink = Arc::clone(&self.heard.0.lock().unwrap()[self.at]);
            let (delivered, heard) = channel();
            std::thread::spawn(move || {
                sink(AgentEvent::SittingEnded);
                let _ = delivered.send(());
            });
            if heard.recv_timeout(Duration::from_secs(3)).is_err() {
                self.heard.4.lock().unwrap().push(self.at);
            }
        }
        self.heard.2.lock().unwrap().push(self.at);
    }
}

impl Heard {
    fn sent(&self) -> Vec<(usize, String)> {
        self.1
            .lock()
            .unwrap()
            .iter()
            .map(|(at, text)| (*at, text.lines().next().unwrap_or_default().to_owned()))
            .collect()
    }

    fn closed(&self) -> Vec<usize> {
        self.2.lock().unwrap().clone()
    }

    fn comes_to_close(&self, at: usize) -> bool {
        let waited = Instant::now();
        while waited.elapsed() < Duration::from_secs(10) {
            if self.closed().contains(&at) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn says(&self, conversation: usize, event: AgentEvent) {
        let sink = Arc::clone(&self.0.lock().unwrap()[conversation]);
        sink(event);
    }

    fn started(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

struct ByHand(Arc<Heard>);

impl Harness for ByHand {
    fn locate(&self) -> AgentResult<PathBuf> {
        Ok(PathBuf::new())
    }

    fn start(&self, _options: StartOptions, sink: EventSink) -> AgentResult<Box<dyn Conversation>> {
        let mut sinks = self.0.0.lock().unwrap();
        sinks.push(sink);
        Ok(Box::new(Kept {
            heard: Arc::clone(&self.0),
            at: sinks.len() - 1,
        }))
    }

    fn new_lesson(&self, goal: &str) -> String {
        goal.to_owned()
    }

    fn papers(&self, request: &str) -> String {
        request.to_owned()
    }

    fn account(&self, _payment: Payment) -> Account {
        unreachable!()
    }

    fn sign_in(&self, _payment: Payment) -> AgentResult<()> {
        unreachable!()
    }
}

#[test]
fn the_end_of_a_sitting_on_time_or_heard_late_leaves_the_conversation_going() {
    let base = tempfile::tempdir().unwrap();
    let folder = base.path().join("study");
    fs::create_dir_all(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let heard = Arc::new(Heard::default());
    let manager = Manager::new(
        Arc::new(Store::at(base.path().join("home"))),
        Arc::new(ByHand(Arc::clone(&heard))),
        Arc::new(|_| {}),
    );
    let ready = |conversation: usize, id: &str| {
        heard.says(
            conversation,
            AgentEvent::Ready {
                session_id: id.into(),
                problems: Vec::new(),
                plugin_missing: false,
                model: None,
            },
        );
    };
    manager.open_folder(&folder).unwrap();
    manager.open_session(false).unwrap();
    ready(0, "first");
    manager.send("done for today").unwrap();
    heard.says(0, AgentEvent::SittingEnded);
    manager.send("one more thing").unwrap();
    assert_eq!(heard.started(), 1);

    manager.stop(None).unwrap();
    manager.open_session(false).unwrap();
    ready(1, "second");
    heard.says(0, AgentEvent::SittingEnded);
    manager.send("hello").unwrap();
    assert_eq!(heard.started(), 2);
    let notes = manager.store().folder(&folder).sessions;
    assert_eq!(notes["first"].over, None);
    assert_eq!(notes["second"].over, None);
}

#[test]
fn the_earlier_conversation_is_closed_only_once_the_new_one_has_taken_the_message() {
    for dies in ["at the send", "after the send", "after it began"] {
        let base = tempfile::tempdir().unwrap();
        let folder = base.path().join("study");
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let heard = Arc::new(Heard::default());
        let manager = Manager::new(
            Arc::new(Store::at(base.path().join("home"))),
            Arc::new(ByHand(Arc::clone(&heard))),
            Arc::new(|_| {}),
        )
        .with_quiet(Duration::ZERO);
        let ready = |conversation: usize, id: &str| {
            heard.says(
                conversation,
                AgentEvent::Ready {
                    session_id: id.into(),
                    problems: Vec::new(),
                    plugin_missing: false,
                    model: None,
                },
            );
        };
        manager.open_folder(&folder).unwrap();
        manager.open_session(false).unwrap();
        manager.send("one").unwrap();
        ready(0, "first");
        heard.says(
            0,
            AgentEvent::TurnEnded {
                ok: true,
                interrupted: false,
                error: None,
            },
        );
        std::thread::sleep(Duration::from_millis(20));
        if dies == "at the send" {
            heard.2.lock().unwrap().push(1);
        }
        manager.send("two").unwrap();
        assert_eq!(heard.started(), 2, "{dies}");
        assert!(!heard.closed().contains(&0), "{dies}");
        if dies == "after it began" {
            ready(1, "second");
            assert!(heard.comes_to_close(0), "{dies}");
        }
        heard.says(
            1,
            AgentEvent::Exited {
                expected: false,
                detail: None,
            },
        );
        let waited = Instant::now();
        while dies != "after it began"
            && !heard.sent().contains(&(0, "two".to_owned()))
            && waited.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let to_the_first = heard
            .sent()
            .into_iter()
            .filter(|(at, _)| *at == 0)
            .map(|(_, text)| text)
            .collect::<Vec<_>>();
        if dies == "after it began" {
            assert_eq!(to_the_first, ["one"], "{dies}");
        } else {
            assert_eq!(to_the_first, ["one", "two"], "{dies}");
            assert!(!heard.closed().contains(&0), "{dies}");
        }
    }
}

#[test]
fn an_earlier_conversation_still_delivering_an_event_when_it_is_closed_holds_up_nothing() {
    let base = tempfile::tempdir().unwrap();
    let folder = base.path().join("study");
    fs::create_dir_all(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    let heard = Arc::new(Heard::default());
    let manager = Manager::new(
        Arc::new(Store::at(base.path().join("home"))),
        Arc::new(ByHand(Arc::clone(&heard))),
        Arc::new(|_| {}),
    )
    .with_quiet(Duration::ZERO);
    let ready = |conversation: usize, id: &str| {
        heard.says(
            conversation,
            AgentEvent::Ready {
                session_id: id.into(),
                problems: Vec::new(),
                plugin_missing: false,
                model: None,
            },
        );
    };
    manager.open_folder(&folder).unwrap();
    manager.open_session(false).unwrap();
    manager.send("one").unwrap();
    ready(0, "first");
    heard.says(
        0,
        AgentEvent::TurnEnded {
            ok: true,
            interrupted: false,
            error: None,
        },
    );
    std::thread::sleep(Duration::from_millis(20));
    manager.send("two").unwrap();
    assert_eq!(heard.started(), 2);
    heard.3.store(true, Ordering::SeqCst);
    let began = Instant::now();
    ready(1, "second");
    assert!(heard.comes_to_close(0));
    assert!(
        heard.4.lock().unwrap().is_empty(),
        "the close waited on an event it could not deliver"
    );
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "{:?}",
        began.elapsed()
    );
}
