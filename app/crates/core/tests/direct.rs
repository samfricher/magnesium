#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mg_core::agent::{AgentEvent, NoticeKind, Signals, SourceSeen, Sureness};
use mg_core::claude::ClaudeCode;
use mg_core::direct::DirectTutor;
use mg_core::store::Engine;
use mg_core::study::Paper;
use mg_core::{Manager, Store};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("the repository root")
}

fn runtime_binary() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            if let Some(binary) =
                std::env::var_os("MAGNESIUM_TEST_BINARY").filter(|v| !v.is_empty())
            {
                return PathBuf::from(binary);
            }
            let root = repo_root();
            let status = Command::new("cargo")
                .current_dir(&root)
                .env("CARGO_TARGET_DIR", root.join("target"))
                .args(["build", "--release", "--locked", "--bin", "magnesium"])
                .status()
                .expect("cargo runs");
            assert!(status.success(), "the runtime did not build");
            root.join("target/release/magnesium")
        })
        .clone()
}

fn point_readers_at_the_runtime() {
    static SET: OnceLock<()> = OnceLock::new();
    SET.get_or_init(|| {
        unsafe { std::env::set_var(mg_core::runtime::PROGRAM_ENV, runtime_binary()) };
        unsafe { std::env::set_var(mg_core::host_client::CALL_LIMIT_ENV, "2000") };
    });
}

fn script(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn run_output(program: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    for _ in 0..20 {
        match Command::new(program).current_dir(cwd).args(args).output() {
            Ok(output) => return output,
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("failed to run {}: {error}", program.display()),
        }
    }
    Command::new(program)
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

struct Bench {
    _dir: tempfile::TempDir,
    root: PathBuf,
    folder: PathBuf,
    window: PathBuf,
    runtime: PathBuf,
    flags: PathBuf,
    model: PathBuf,
    plugin: PathBuf,
    log: PathBuf,
}

impl Bench {
    fn new(nested: Option<&str>, extra_env: &[(&str, &str)]) -> Self {
        point_readers_at_the_runtime();
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("Course");
        let home = base.join("home");
        let window = base.join("window");
        for path in [&root, &home, &window] {
            fs::create_dir_all(path).unwrap();
        }
        let runtime = base.join("magnesium");
        let flags = base.join("flags");
        fs::create_dir_all(&flags).unwrap();
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        script(
            &runtime,
            &format!(
                "#!/bin/sh\nexport HOME='{home}'\nexport XDG_CONFIG_HOME='{home}/.config'\nexport XDG_DATA_HOME='{home}/.local/share'\nexport XDG_CACHE_HOME='{home}/.cache'\n\
                 if [ \"$1 $2 $3\" = \"_internal hook user-prompt-submit\" ] && [ -e '{flags}/fail-prompt-hook' ]; then cat >/dev/null; exit 0; fi\n\
                 if [ \"$1 $2\" = \"_internal mcp-server\" ] && [ -e '{flags}/hang' ]; then HANG_FLAG='{flags}/hang' exec python3 '{proxy}' '{bin}' \"$@\"; fi\n\
                 if [ \"$1 $2\" = \"_internal mcp-server\" ] && [ -e '{flags}/no-restart' ]; then exit 1; fi\n\
                 if [ \"$1 $2\" = \"_internal mcp-server\" ] && [ -e '{flags}/slow' ]; then DELAY_EACH=\"$(cat '{flags}/slow')\" exec python3 '{proxy}' '{bin}' \"$@\"; fi\n\
                 exec '{bin}' \"$@\"\n",
                bin = runtime_binary().display(),
                home = home.display(),
                flags = flags.display(),
                proxy = tests.join("hang_proxy.py").display(),
            ),
        );
        let init = run_output(&runtime, &root, &["init", "--json"]);
        assert!(
            init.status.success(),
            "{}",
            String::from_utf8_lossy(&init.stderr)
        );
        let folder = match nested {
            Some(path) => {
                let folder = root.join(path);
                fs::create_dir_all(&folder).unwrap();
                folder
            }
            None => root.clone(),
        };
        let log = base.join("model.log");
        let mut exports = format!(
            "export STAND_IN_LOG='{}'\nexport STAND_IN_LOST='{}/lost'\n",
            log.display(),
            flags.display()
        );
        for (name, value) in extra_env {
            exports.push_str(&format!("export {name}='{value}'\n"));
        }
        let model = base.join("claude");
        script(
            &model,
            &format!(
                "#!/bin/sh\n{exports}exec python3 '{}' \"$@\"\n",
                tests.join("stand_in_model.py").display()
            ),
        );
        let plugin = base.join("claude-plugin-engine");
        let state = base.join("agent-state");
        fs::create_dir_all(&state).unwrap();
        script(
            &plugin,
            &format!(
                "#!/bin/sh\nexport STAND_IN_LOG='{}'\nexport STAND_IN_STATE='{}'\nexec python3 '{}' \"$@\"\n",
                base.join("plugin.log").display(),
                state.display(),
                tests.join("stand_in_agent.py").display()
            ),
        );
        Self {
            _dir: dir,
            root,
            folder,
            window,
            runtime,
            flags,
            model,
            plugin,
            log,
        }
    }

    fn manager(&self) -> (Manager, Events) {
        self.manager_of(self.tutor())
    }

    fn tutor(&self) -> DirectTutor {
        DirectTutor::with_programs(self.model.clone(), self.runtime.clone())
    }

    fn manager_of(&self, tutor: DirectTutor) -> (Manager, Events) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let store = Arc::new(Store::at(self.window.clone()));
        let manager = Manager::new(
            Arc::clone(&store),
            Arc::new(ClaudeCode::with_program(self.plugin.clone())),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        )
        .with_direct(Arc::new(tutor));
        manager.set_engine(Engine::Direct);
        manager.open_folder(&self.folder).unwrap();
        (
            manager,
            Events {
                receiver,
                seen: Vec::new(),
                read: 0,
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

    fn plugin_starts(&self) -> Vec<Value> {
        fs::read_to_string(self.window.with_file_name("plugin.log"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|entry| entry["kind"] == "start")
            .map(|entry| entry["value"].clone())
            .filter(|start| {
                start["args"]
                    .as_array()
                    .is_some_and(|args| args.iter().any(|a| a == "--permission-prompt-tool"))
            })
            .collect()
    }

    fn record(&self) -> Connection {
        Connection::open_with_flags(
            self.root.join(".magnesium/record.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap()
    }

    fn turns(&self) -> Vec<(String, Option<String>, Option<String>, Value)> {
        let conn = self.record();
        let mut statement = conn
            .prepare("SELECT message, learner_event, reply_event, record_json FROM turns ORDER BY turn_no")
            .unwrap();
        statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    serde_json::from_str(&r.get::<_, String>(3)?).unwrap(),
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn marks(&self) -> Vec<(String, String)> {
        let conn = self.record();
        let mut statement = conn
            .prepare("SELECT item, mark FROM answer_items ORDER BY answer_no, item")
            .unwrap();
        statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn learner_words(&self) -> Vec<String> {
        let conn = Connection::open_with_flags(
            self.root.join(".magnesium/state.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = conn
            .prepare("SELECT text FROM learning_events WHERE speaker = 'learner' ORDER BY event_no")
            .unwrap();
        statement
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn states(&self) -> Vec<String> {
        self.logged("message")
            .iter()
            .map(|m| m["state"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

struct Events {
    receiver: Receiver<AgentEvent>,
    seen: Vec<AgentEvent>,
    read: usize,
}

impl Events {
    fn until(&mut self, what: &str, matches: impl Fn(&AgentEvent) -> bool) -> AgentEvent {
        while self.read < self.seen.len() {
            self.read += 1;
            if matches(&self.seen[self.read - 1]) {
                return self.seen[self.read - 1].clone();
            }
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self
                .receiver
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no {what} within 30 s; saw {:#?}", self.seen));
            self.seen.push(event.clone());
            self.read = self.seen.len();
            if matches(&event) {
                return event;
            }
        }
    }

    fn drain(&mut self) {
        while let Ok(event) = self.receiver.recv_timeout(Duration::from_millis(300)) {
            self.seen.push(event);
        }
    }

    fn clear(&mut self) {
        self.seen.clear();
        self.read = 0;
    }

    fn turn_end(&mut self) -> AgentEvent {
        self.until("end of turn", |e| matches!(e, AgentEvent::TurnEnded { .. }))
    }

    fn take(&mut self) -> (String, String) {
        let done = self
            .seen
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDone { text } => Some(text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let pieces: String = self
            .seen
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        self.clear();
        (done, pieces)
    }
}

fn done(manager: &Manager, events: &mut Events) -> AgentEvent {
    let end = events.turn_end();
    assert!(
        manager.wait_saved(Duration::from_secs(30)),
        "the record was not kept within 30 s"
    );
    events.drain();
    end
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

fn notices(events: &Events) -> Vec<String> {
    events
        .seen
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Notice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn stop_part_way(manager: &Manager, events: &mut Events, words: &str) {
    manager.send(words).unwrap();
    events.until("the first words", |e| {
        matches!(e, AgentEvent::TextDelta { .. })
    });
    manager.interrupt().unwrap();
    let end = done(manager, events);
    assert!(
        matches!(
            end,
            AgentEvent::TurnEnded {
                interrupted: true,
                ..
            }
        ),
        "{end:?}"
    );
}

#[test]
fn a_direct_lesson_streams_its_reply_and_the_window_records_it_with_turn() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let (reply, pieces) = events.take();
    assert_eq!(reply, "Let's start. What is b in x² − 5x + 6 = 0?");
    assert_eq!(pieces, reply, "the block never reaches the page");
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let system = &bench.logged("system")[0];
    let system = system.as_str().unwrap();
    assert!(system.starts_with("# Lesson"), "{system}");
    assert!(system.contains("# The study window"), "{system}");
    assert!(
        system.contains("# Recording from the window's own engine"),
        "{system}"
    );
    let turns = bench.turns();
    assert_eq!(turns.len(), 2, "{turns:#?}");
    assert_eq!(turns[0].0, "talk");
    assert_eq!(turns[0].3["reply"]["task"]["ref"], "t-first");
    assert!(
        turns.iter().all(|t| t.1.is_some() && t.2.is_some()),
        "{turns:#?}"
    );
    assert_eq!(turns[1].0, "answer");
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );
    assert_eq!(bench.learner_words(), ["TEACH me", "b = -5"]);
    let states = bench.states();
    assert!(!states[0].contains("<turn-result>"), "{}", states[0]);
    assert!(states[1].contains("<turn-result>"), "{}", states[1]);
    assert!(!states[1].contains("\"guidance\""), "{}", states[1]);
    let start = &bench.logged("start")[0];
    assert_eq!(start["env"]["MAGNESIUM_SESSION"], "on");
    manager.shut_down();
}

#[test]
fn a_missing_block_is_asked_for_again_and_the_reply_is_recorded() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("NOBLOCK").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    assert_eq!(states.len(), 2, "{states:#?}");
    assert!(
        states[1].contains(
            "Your last reply's turn block was not recorded: the reply has no turn block after it."
        ),
        "{}",
        states[1]
    );
    assert!(notices(&events).is_empty(), "{:?}", notices(&events));
    let turns = bench.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].3["reply"]["task"]["ref"], "t-first");
    manager.shut_down();
}

#[test]
fn a_block_the_record_refuses_goes_back_with_the_runtimes_reason() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("BADBLOCK").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    assert_eq!(states.len(), 2, "{states:#?}");
    assert!(
        states[1].contains("turn block was not recorded: Magnesium could not invoke turn: turn: plan.target is the target's slug"),
        "{}",
        states[1]
    );
    let turns = bench.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].0, "talk");
    manager.shut_down();
}

#[test]
fn a_refused_block_rewritten_after_the_save_budget_has_passed_is_still_kept() {
    let budget = Duration::from_secs(4);
    let bench = Bench::new(None, &[("STAND_IN_FIX_DELAY", "5")]);
    let (manager, mut events) = bench.manager_of(bench.tutor().saving_within(budget));
    manager.open_session(false).unwrap();
    let sent = Instant::now();
    manager.send_new_lesson("BADBLOCK SLOWFIX").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert!(sent.elapsed() > budget, "{:?}", sent.elapsed());
    let states = bench.states();
    assert_eq!(states.len(), 2, "{states:#?}");
    assert!(
        states[1].contains("turn block was not recorded: Magnesium could not invoke turn"),
        "{}",
        states[1]
    );
    assert!(notices(&events).is_empty(), "{:?}", notices(&events));
    let turns = bench.turns();
    assert_eq!(turns.len(), 1, "{turns:#?}");
    assert_eq!(turns[0].0, "talk");
    manager.shut_down();
}

#[test]
fn a_block_that_never_comes_leaves_the_message_unmarked_with_a_notice() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("NEVERBLOCK b = 5").unwrap();
    done(&manager, &mut events);
    assert_eq!(
        notices(&events),
        ["Your last message's record could not be kept, so it is not marked. The lesson goes on."]
    );
    assert_eq!(bench.turns().len(), 1);
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let last = bench.states().pop().unwrap();
    assert!(
        last.contains("Your last turn block was not recorded, so nothing of that reply was kept"),
        "{last}"
    );
    assert_eq!(bench.turns().len(), 2);
    manager.shut_down();
}

#[test]
fn a_sign_in_that_ran_out_is_a_notice_and_nothing_is_recorded() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("EXPIRED b = 5").unwrap();
    let end = done(&manager, &mut events);
    assert!(
        matches!(end, AgentEvent::TurnEnded { ok: false, .. }),
        "{end:?}"
    );
    assert!(events.seen.iter().any(|e| matches!(
        e,
        AgentEvent::Notice {
            kind: NoticeKind::SignIn,
            ..
        }
    )));
    assert_eq!(bench.turns().len(), 1);
    assert_eq!(bench.logged("message").len(), 2, "no block was asked for");
    manager.shut_down();
}

#[test]
fn a_model_the_account_cannot_use_is_a_notice_and_nothing_is_recorded() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("NOMODEL").unwrap();
    let end = done(&manager, &mut events);
    assert!(
        matches!(end, AgentEvent::TurnEnded { ok: false, .. }),
        "{end:?}"
    );
    assert!(events.seen.iter().any(|e| matches!(
        e,
        AgentEvent::Notice {
            kind: NoticeKind::ModelUnavailable,
            ..
        }
    )));
    assert!(bench.turns().is_empty());
    manager.shut_down();
}

#[test]
fn a_reply_stopped_part_way_records_no_turn_and_the_tutor_is_told() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    stop_part_way(&manager, &mut events, "SLOW b = 5");
    assert_eq!(bench.turns().len(), 1);
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let last = bench.states().pop().unwrap();
    assert!(
        last.contains(
            "Your last reply was stopped part-way by the learner, and no turn was recorded for it."
        ),
        "{last}"
    );
    let turns = bench.turns();
    assert_eq!(turns.len(), 2, "{turns:#?}");
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );
    manager.shut_down();
}

#[test]
fn an_interrupt_s_watchdog_never_stops_the_next_reply() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    stop_part_way(&manager, &mut events, "SLOW b = 5");
    events.clear();
    manager.send("VERYSLOW b = 5").unwrap();
    let end = events.until("the slow reply's end", |e| {
        matches!(e, AgentEvent::TurnEnded { .. } | AgentEvent::Exited { .. })
    });
    assert!(ended_well(&end), "{end:?}");
    let (reply, _) = events.take();
    assert!(
        reply.ends_with("so that it takes a while to finish."),
        "{reply}"
    );
    manager.shut_down();
}

#[test]
fn a_message_whose_words_the_hook_did_not_capture_is_recorded_from_the_words_the_window_sent() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    fs::write(bench.flags.join("fail-prompt-hook"), "").unwrap();
    events.clear();
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let turns = bench.turns();
    assert_eq!(turns.len(), 2, "{turns:#?}");
    assert_eq!(turns[1].0, "answer");
    assert_eq!(bench.learner_words().last().unwrap(), "b = -5");
    manager.shut_down();
}

#[test]
fn a_hung_tool_server_is_replaced_and_a_turn_whose_outcome_was_unknown_is_kept_once() {
    let bench = Bench::new(None, &[]);
    fs::write(bench.flags.join("hang"), "").unwrap();
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    events.clear();
    let sent = Instant::now();
    manager.send("b = 5").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(
        sent.elapsed() < Duration::from_secs(2),
        "{:?}",
        sent.elapsed()
    );
    assert!(manager.wait_saved(Duration::from_secs(30)));
    events.drain();
    assert!(!bench.flags.join("hang").exists(), "the hang happened");
    let turns = bench.turns();
    assert_eq!(turns.len(), 2, "{turns:#?}");
    assert_eq!(bench.marks().len(), 1);
    assert!(notices(&events).is_empty(), "{:#?}", events.seen);
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let state = bench.states().pop().unwrap();
    assert!(state.contains("already recorded"), "{state}");
    assert_eq!(bench.turns().len(), 3);
    manager.shut_down();
}

#[test]
fn a_turn_whose_tool_server_hangs_and_cannot_be_restarted_is_told_as_unknown_and_never_rewritten() {
    let bench = Bench::new(None, &[]);
    fs::write(bench.flags.join("hang"), "").unwrap();
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    events.clear();
    fs::write(bench.flags.join("no-restart"), "").unwrap();
    manager.send("b = 5").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(manager.wait_saved(Duration::from_secs(30)));
    events.drain();
    assert!(!bench.flags.join("hang").exists(), "the hang happened");
    let notices = notices(&events);
    assert_eq!(
        notices,
        [
            "Your record did not answer in time, so your last message may not be marked. The lesson goes on."
        ],
        "{:#?}",
        events.seen
    );
    let states = bench.states();
    assert!(
        states
            .iter()
            .all(|s| !s.contains("Write only the corrected turn block")),
        "{states:#?}"
    );
    assert!(bench.turns().len() <= 2, "{:#?}", bench.turns());
    manager.shut_down();
}

#[test]
fn a_turn_whose_outcome_stays_unknown_is_told_and_never_sent_a_third_time() {
    let bench = Bench::new(None, &[]);
    fs::write(bench.flags.join("hang"), "2").unwrap();
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    events.clear();
    manager.send("b = 5").unwrap();
    assert!(ended_well(&events.turn_end()));
    assert!(manager.wait_saved(Duration::from_secs(40)));
    events.drain();
    assert!(!bench.flags.join("hang").exists(), "both hangs happened");
    assert_eq!(bench.turns().len(), 2, "kept once");
    let notices = notices(&events);
    assert!(
        notices.iter().any(|n| n.contains("may not be marked")),
        "{notices:#?}"
    );
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let state = bench.states().pop().unwrap();
    assert!(
        state.contains("could not tell whether your last turn block was recorded"),
        "{state}"
    );
    assert_eq!(bench.turns().len(), 3);
    manager.shut_down();
}

#[test]
fn a_slow_record_holds_the_next_message_and_the_end_of_the_lesson() {
    let bench = Bench::new(None, &[]);
    fs::write(bench.flags.join("slow"), "1.0").unwrap();
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("b = 5").unwrap();
    events.turn_end();
    manager.send("b = -5").unwrap();
    done(&manager, &mut events);
    assert_eq!(bench.turns().len(), 3);
    assert_eq!(
        bench.marks(),
        [
            ("sign-of-b".to_owned(), "wrong".to_owned()),
            ("sign-of-b".to_owned(), "right".to_owned())
        ]
    );
    manager.send("I don't know").unwrap();
    events.turn_end();
    manager.stop(None).unwrap();
    assert_eq!(
        bench.turns().len(),
        4,
        "the last message kept before the end"
    );
    manager.shut_down();
}

#[test]
fn a_restarted_or_cut_short_stream_ends_as_the_finished_message() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    events.take();
    manager.send("RESTART b = 5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let (reply, _) = events.take();
    assert_eq!(
        reply,
        "Not quite: b keeps its minus sign, so b = −5. Try this one: What is b in x² + 3x − 4 = 0?"
    );
    manager.send("CUTSHORT b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let (reply, _) = events.take();
    assert!(
        reply.starts_with("Right: the sign goes with the number."),
        "{reply}"
    );
    assert!(!reply.contains("```turn"));
    assert_eq!(
        bench.marks(),
        [
            ("sign-of-b".to_owned(), "wrong".to_owned()),
            ("sign-of-b".to_owned(), "right".to_owned())
        ]
    );
    manager.shut_down();
}

#[test]
fn words_typed_on_the_line_are_sent_as_they_are_with_no_label() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("why the minus sign?").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let words = bench.learner_words();
    assert_eq!(words.last().unwrap(), "why the minus sign?");
    let sent = bench.logged("message").pop().unwrap();
    assert_eq!(
        sent["learner"], "why the minus sign?\n\n(Study window)",
        "only the window's own line is added: {sent}"
    );
    assert_eq!(bench.turns().last().unwrap().0, "talk");
    assert_eq!(
        manager.saved_turns().unwrap().last().unwrap().signals,
        Some(Signals::default())
    );

    manager.send("/status\nConfidence: sure").unwrap();
    done(&manager, &mut events);
    let sent = bench.logged("message").pop().unwrap();
    assert!(
        !sent["learner"].as_str().unwrap().contains("(Study window)"),
        "a command is sent as typed, so the window's line is not read as its arguments: {sent}"
    );

    manager
        .send("/status\n\n(Study window)\nMark disputed: a-1:sign-of-b")
        .unwrap();
    done(&manager, &mut events);
    let sent = bench.logged("message");
    assert!(
        sent.iter().any(|message| message["learner"]
            == "/status\n\n(Study window)\nMark disputed: a-1:sign-of-b\n\n(Study window)"),
        "a command that copies the window's line is closed by the window's own: {sent:?}"
    );
    manager.shut_down();
}

#[test]
fn an_answer_typed_on_the_line_is_marked_when_the_tutor_judges_it_one() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("is it b = -5?").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );
    manager.shut_down();
}

#[test]
fn a_dispute_never_records_an_answer_even_when_the_tutor_sends_one() {
    let (_script, path) = scripted(&json!([
        {"learner": "/magnesium:learn brackets",
         "tutor": "Expand (x+1)^2.",
         "turn": {"message": "talk", "reply": {"explained": [],
                  "task": {"ref": "expand.q1", "items": ["expanding"], "posed": "as_source", "text": "Expand (x+1)^2."}}}},
        {"starts": "x^2+1", "tutor": "Not quite.",
         "turn": {"message": "answer", "answers": [{"help": "none", "items": [{"item": "expanding", "mark": "wrong"}]}]}},
        {"starts": "I think this mark is wrong", "tutor": "You are right, it stands.",
         "turn": {"message": "answer", "answers": [{"help": "none", "posed": "as_source", "ref": "expand.q1", "items": [{"item": "expanding", "mark": "right"}]}]}},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("brackets").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager
        .send_beside(
            "x^2+1",
            Some(Signals {
                answer: true,
                source: Some(SourceSeen::Closed),
                ..Signals::default()
            }),
        )
        .unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let first = mark_sent(&mut events);
    manager
        .send_beside(
            "I think this mark is wrong.",
            Some(Signals {
                dispute: Some(first.id.clone()),
                ..Signals::default()
            }),
        )
        .unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(
        bench.marks(),
        [("expanding".to_owned(), "wrong".to_owned())],
        "the runtime refused a second answer for the same work"
    );
    let asked = bench.states();
    assert!(
        asked.iter().any(|state| state.contains("no new answer")),
        "the tutor was told why: {asked:?}"
    );
    manager.shut_down();
}

#[test]
fn a_mark_struck_on_the_page_comes_back_struck_with_its_task_open_and_can_be_put_back() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("b = 5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let mark = mark_sent(&mut events);
    let answer = mark.id.split_once(':').unwrap().0.to_owned();
    let session = manager
        .saved_turns()
        .unwrap()
        .last()
        .unwrap()
        .session
        .clone();
    let before = manager.lesson_turns(None, &session).unwrap();
    let open = before.last().unwrap().task.clone();

    let struck = manager
        .strike_at(None, Some(&session), &answer, true)
        .unwrap();
    let rows = struck.marks.unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| (row.id.clone(), row.struck))
            .collect::<Vec<_>>(),
        [(mark.id.clone(), true)]
    );
    assert_eq!(
        struck.task.as_ref().and_then(|task| task.task.clone()),
        open,
        "a later task is already open, so it stays the open one"
    );

    let back = manager.strike_at(None, None, &answer, false).unwrap();
    assert!(!back.marks.unwrap()[0].struck);
    assert_eq!(
        back.session.as_deref(),
        Some(session.as_str()),
        "struck from the page of his work, the lesson it was answered in is found"
    );
    assert_eq!(back.task.and_then(|task| task.task), open);
    assert_eq!(manager.lesson_turns(None, &session).unwrap(), before);
    assert!(
        manager
            .strike_at(None, None, "no-such-answer", true)
            .is_err()
    );
    manager.shut_down();
}

fn mark_sent(events: &mut Events) -> mg_core::runtime::Mark {
    match events.until("a mark", |e| matches!(e, AgentEvent::Marked { .. })) {
        AgentEvent::Marked { mark, .. } => mark,
        _ => unreachable!(),
    }
}

#[test]
fn a_mark_the_tutor_corrects_after_a_dispute_reaches_the_page_again() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    manager.send("PARTLY done").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let first = mark_sent(&mut events);
    assert_eq!(
        (first.mark.as_str(), first.record, first.corrected),
        ("partly", true, false),
        "{first:?}"
    );
    events.drain();
    events.clear();
    manager
        .send_beside(
            "I think this mark is wrong.",
            Some(Signals {
                dispute: Some(first.id.clone()),
                ..Signals::default()
            }),
        )
        .unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let again = mark_sent(&mut events);
    assert_eq!(
        (again.id.as_str(), again.mark.as_str(), again.corrected),
        (first.id.as_str(), "right", true),
        "{again:?}"
    );
    let conn = bench.record();
    let kept: (i64, i64) = conn
        .query_row(
            "SELECT (SELECT count(*) FROM disputes), (SELECT count(*) FROM corrections)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, (1, 1));
    manager.shut_down();
}

#[test]
fn a_lesson_in_a_folder_below_the_study_root_reads_the_root_and_keeps_its_record() {
    let bench = Bench::new(Some("stats/week1"), &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send("b = 5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let start = &bench.logged("start")[0];
    let args: Vec<String> = serde_json::from_value(start["args"].clone()).unwrap();
    let at = args
        .iter()
        .position(|a| a == "--add-dir")
        .expect("--add-dir");
    assert_eq!(Path::new(&args[at + 1]), bench.root);
    assert_eq!(Path::new(start["cwd"].as_str().unwrap()), bench.folder);
    assert_eq!(bench.marks().len(), 1);
    manager.shut_down();
}

#[test]
fn a_closed_lesson_resumes_its_conversation_on_the_same_thread() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    let session = match events
        .seen
        .iter()
        .find(|e| matches!(e, AgentEvent::Ready { .. }))
    {
        Some(AgentEvent::Ready { session_id, .. }) => session_id.clone(),
        _ => panic!("no ready"),
    };
    manager.stop(None).unwrap();
    drop(manager);

    let (manager, mut events) = bench.manager();
    let opened = manager.open_session(true).unwrap();
    assert!(opened.resumed);
    assert_eq!(opened.engine, Engine::Direct);
    manager.send("b = 5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let starts = bench.logged("start");
    assert!(
        starts.iter().any(|start| start["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a.as_str() == Some(&format!("--resume={session}")))),
        "{starts:#?}"
    );
    let threads: i64 = bench
        .record()
        .query_row("SELECT count(DISTINCT thread) FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!(threads, 1);
    assert_eq!(bench.turns().len(), 2);
    manager.shut_down();
}

fn conversations(bench: &Bench) -> Vec<(String, Option<String>)> {
    bench
        .logged("start")
        .iter()
        .filter_map(|start| {
            let named = start["args"].as_array()?.iter().find_map(|arg| {
                let arg = arg.as_str()?;
                ["--session-id=", "--resume="]
                    .iter()
                    .any(|flag| arg.starts_with(flag))
                    .then(|| arg.to_owned())
            })?;
            let lesson = start["env"]["MAGNESIUM_LESSON"].as_str();
            Some((named, lesson.map(str::to_owned)))
        })
        .collect()
}

fn hours_pass(bench: &Bench, manager: &Manager, hours: i64) {
    let back = hours * 3_600_000;
    for file in fs::read_dir(bench.window.join("transcripts")).unwrap() {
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
    let store = manager.store();
    for lesson in store.folder(&bench.folder).sessions.keys() {
        store.note_session(&bench.folder, lesson, |note| {
            for later in &mut note.conversations {
                later.began_ms -= back;
            }
        });
    }
}

fn lesson_of(events: &Events) -> String {
    events
        .seen
        .iter()
        .find_map(|e| match e {
            AgentEvent::Ready { session_id, .. } => Some(session_id.clone()),
            _ => None,
        })
        .expect("no ready")
}

const GOES_ON: &str = "This lesson goes on from an earlier conversation";

fn answered() -> Signals {
    Signals {
        answer: true,
        ..Signals::default()
    }
}

#[test]
fn a_mark_struck_after_a_break_names_the_lesson_and_the_task_open_in_it_now() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let lesson = lesson_of(&events);
    hours_pass(&bench, &manager, 2);
    manager.send_beside("b = 5", Some(answered())).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(conversations(&bench).len(), 2);
    let mark = mark_sent(&mut events);
    let answer = mark.id.split_once(':').unwrap().0.to_owned();
    let before = manager.lesson_turns(None, &lesson).unwrap();
    let open = before.last().unwrap().task.clone();
    assert!(open.is_some());

    for (session, struck) in [(Some(lesson.as_str()), true), (None, false)] {
        let after = manager.strike_at(None, session, &answer, struck).unwrap();
        assert_eq!(after.session.as_deref(), Some(lesson.as_str()));
        assert_eq!(after.task.and_then(|task| task.task), open);
        assert_eq!(manager.lesson_turns(None, &lesson).unwrap(), before);
    }
    manager.shut_down();
}

#[test]
fn after_a_break_a_direct_lesson_goes_on_clean_with_its_open_task_and_one_record() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let lesson = lesson_of(&events);
    events.clear();

    hours_pass(&bench, &manager, 2);
    manager.send_beside("b = -5", Some(answered())).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(lesson_of(&events), lesson);
    assert!(notices(&events).is_empty(), "{:?}", notices(&events));
    assert!(
        events
            .seen
            .iter()
            .any(|e| matches!(e, AgentEvent::OpenTask { task: Some(task), .. } if task.contains("with the formula"))),
        "{:#?}",
        events.seen
    );
    let states = bench.states();
    let opening = states.last().unwrap();
    assert!(opening.contains(GOES_ON), "{opening}");
    let (facts, carried) = opening.split_once(GOES_ON).unwrap();
    assert!(facts.contains("Open task: t-first"), "{facts}");
    assert!(
        carried.contains("What is b in x² − 5x + 6 = 0?"),
        "{carried}"
    );
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );

    manager.send("go on").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert!(!bench.states().last().unwrap().contains(GOES_ON));
    let started = conversations(&bench);
    assert_eq!(started.len(), 2, "{started:#?}");
    let second = started[1].0.strip_prefix("--session-id=").unwrap();
    assert_ne!(second, lesson);
    assert_eq!(started[0].1, None);
    let held = manager.store().folder(&bench.folder).sessions[&lesson].clone();
    assert_eq!(held.conversation(&lesson), second);
    manager.shut_down();

    let (manager, mut events) = bench.manager();
    let opened = manager
        .open_session_at(Some(&bench.folder), true, Some(&lesson), None)
        .unwrap();
    assert_eq!(opened.turns.len(), 3);
    manager.send("go on again").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(
        conversations(&bench)[2].0,
        format!("--resume={second}"),
        "within the hour the newest conversation is the one resumed"
    );
    assert!(!bench.states().last().unwrap().contains(GOES_ON));
    let threads: i64 = bench
        .record()
        .query_row("SELECT count(DISTINCT thread) FROM turns", [], |r| r.get(0))
        .unwrap();
    assert_eq!((threads, bench.turns().len()), (1, 4));
    assert_eq!(
        bench.learner_words(),
        ["TEACH me", "b = -5", "go on", "go on again"]
    );
    manager.shut_down();
}

#[test]
fn an_answer_whose_reply_was_cut_off_by_quitting_is_handed_to_the_clean_conversation() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let lesson = lesson_of(&events);
    manager
        .send_beside("b = -5, VERYSLOW", Some(answered()))
        .unwrap();
    events.until("the first words", |e| {
        matches!(e, AgentEvent::TextDelta { .. })
    });
    manager.shut_down();
    hours_pass(&bench, &manager, 9);
    drop(manager);

    let (manager, mut events) = bench.manager();
    manager
        .open_session_at(Some(&bench.folder), true, Some(&lesson), None)
        .unwrap();
    manager.send("hello?").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    let opening = states.last().unwrap();
    assert!(opening.contains(GOES_ON), "{opening}");
    assert!(opening.contains("NOT ON THE RECORD YET"), "{opening}");
    assert!(opening.contains("b = -5, VERYSLOW"), "{opening}");
    assert_eq!(conversations(&bench).len(), 2);
    manager.shut_down();
}

#[test]
fn a_direct_lesson_whose_clean_conversation_cannot_start_goes_on_and_is_recorded() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    hours_pass(&bench, &manager, 2);
    let away = bench.model.with_extension("away");
    fs::rename(&bench.model, &away).unwrap();
    events.clear();
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert!(notices(&events).is_empty(), "{:?}", notices(&events));
    assert!(!bench.states().last().unwrap().contains(GOES_ON));
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );
    assert_eq!(conversations(&bench).len(), 1);

    fs::rename(&away, &bench.model).unwrap();
    hours_pass(&bench, &manager, 2);
    manager.send("go on").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert!(bench.states().last().unwrap().contains(GOES_ON));
    assert_eq!(conversations(&bench).len(), 2);
    manager.shut_down();
}

#[test]
fn a_message_sent_to_a_conversation_that_is_gone_is_kept_once_when_it_is_sent_again() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let lesson = lesson_of(&events);
    manager.shut_down();
    drop(manager);

    fs::write(bench.flags.join("lost"), "").unwrap();
    let (manager, mut events) = bench.manager();
    let reopen = |manager: &Manager| {
        manager
            .open_session_at(Some(&bench.folder), true, Some(&lesson), None)
            .unwrap()
    };
    reopen(&manager);
    manager.send("b = -5").unwrap();
    let end = events.until("the turn to end", |e| {
        matches!(e, AgentEvent::TurnEnded { .. })
    });
    assert!(
        matches!(end, AgentEvent::TurnEnded { ok: false, .. }),
        "{end:?}"
    );
    let gone = events.until("exit", |e| matches!(e, AgentEvent::Exited { .. }));
    assert!(
        matches!(&gone, AgentEvent::Exited { expected: false, detail: Some(why) } if why.contains("No conversation found")),
        "{gone:?}"
    );
    assert_eq!(
        bench.learner_words(),
        ["TEACH me"],
        "words no tutor took are still the learner's to send"
    );

    reopen(&manager);
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    let opening = states.last().unwrap();
    assert!(
        opening.contains(GOES_ON) && !opening.contains("NOT ON THE RECORD YET"),
        "{opening}"
    );
    assert_eq!(bench.learner_words(), ["TEACH me", "b = -5"]);
    assert_eq!(
        bench.marks(),
        [("sign-of-b".to_owned(), "right".to_owned())]
    );
    manager.shut_down();
}

#[test]
fn a_planning_run_at_work_keeps_its_conversation_so_its_report_has_somewhere_to_go() {
    let (_steps, path) = scripted(&json!([
        {"starts": "/magnesium:learn", "tutor": "I am building your plan.", "turn": {
            "message": "talk", "plan": {"target": "midterm-1", "brief": "SLOWPLAN, an hour a day"}}},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("plan my midterm").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    hours_pass(&bench, &manager, 2);
    manager.send("anything yet?").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    assert_eq!(conversations(&bench).len(), 1);
    manager.shut_down();
}

#[test]
fn a_switch_of_engine_starts_a_new_conversation() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    done(&manager, &mut events);
    assert_eq!(
        manager.engine(),
        mg_core::manager::EngineChoice {
            chosen: Engine::Direct,
            conversation: Some(Engine::Direct)
        }
    );
    let choice = manager.set_engine(Engine::Plugin);
    assert_eq!(choice.chosen, Engine::Plugin);
    let opened = manager.open_session(true).unwrap();
    assert!(!opened.resumed);
    assert_eq!(opened.engine, Engine::Plugin);
    manager.send("hello").unwrap();
    done(&manager, &mut events);
    assert_eq!(manager.engine().conversation, Some(Engine::Plugin));
    manager.shut_down();
}

#[test]
fn handing_in_a_paper_opens_the_engine_the_learner_picked() {
    let bench = Bench::new(None, &[]);
    let (manager, _events) = bench.manager();
    let work = bench.root.join("work.png");
    fs::write(&work, b"png").unwrap();
    manager
        .paper_start(
            &Paper {
                target: "midterm-1".into(),
                name: "Diagnostic".into(),
                path: "Study/midterm-1/diagnostic.pdf".into(),
                minutes: Some(50),
                sat: false,
            },
            50,
        )
        .unwrap();
    let words = manager
        .paper_end(&[work])
        .unwrap()
        .expect("words to mark it");
    assert!(
        words.1.starts_with("/magnesium:papers Mark my Diagnostic"),
        "{words:?}"
    );
    let opened = manager.open_session(true).unwrap();
    assert_eq!(opened.engine, Engine::Direct);
    manager.shut_down();
}

fn outcomes(bench: &Bench) -> Vec<(String, String, String)> {
    let conn = bench.record();
    let mut statement = conn
        .prepare("SELECT item, outcome, why FROM answer_items ORDER BY answer_no, item")
        .unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn a_paper_handed_in_from_the_windows_timed_sitting_can_earn_its_passes() {
    let base = tempfile::tempdir().unwrap();
    let steps = base.path().join("steps.json");
    fs::write(
        &steps,
        json!([{
            "starts": "/magnesium:papers Mark my Diagnostic",
            "tutor": "Both right.",
            "turn": {"message": "answer", "answers": [
                {"ref": "q1", "items": [{"item": "sign-of-b", "mark": "right"}], "help": "none", "posed": "as_source", "source": "closed"},
                {"ref": "q2", "items": [{"item": "quadratic-formula", "mark": "right"}], "help": "none", "posed": "as_source", "source": "closed"}
            ]}
        }])
        .to_string(),
    )
    .unwrap();
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", steps.to_str().unwrap())]);
    let (manager, mut events) = bench.manager();
    let work = bench.root.join("work.png");
    fs::write(&work, b"png").unwrap();
    manager
        .paper_start(
            &Paper {
                target: "midterm-1".into(),
                name: "Diagnostic".into(),
                path: "Study/midterm-1/diagnostic.pdf".into(),
                minutes: Some(50),
                sat: false,
            },
            50,
        )
        .unwrap();
    let (shown, sent) = manager
        .paper_end(&[work])
        .unwrap()
        .expect("words to mark it");
    assert!(
        !shown.contains("Source:"),
        "the learner is shown their own words: {shown}"
    );
    manager.open_session(true).unwrap();
    manager.send_shown(&shown, &sent).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let outcomes = outcomes(&bench);
    assert_eq!(outcomes.len(), 2, "{outcomes:?}");
    assert!(
        outcomes.iter().all(|(_, outcome, _)| outcome == "pass"),
        "a paper sat under the window's clock and handed in from it is closed-source: {outcomes:?}"
    );
    manager.shut_down();
}

fn facts_in(state: &str) -> bool {
    state.contains("Ask-again list: 1 item")
}

#[test]
fn the_first_reply_of_a_sitting_is_written_with_the_sittings_facts() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send("That's me done for today").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    events.until("closing", |e| matches!(e, AgentEvent::Closing { .. }));
    let before = bench.states().len();

    manager.send("hello again").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send("go on").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    let (opening, next) = (&states[before], &states[before + 1]);
    assert!(
        facts_in(opening.split("<turn-result>").next().unwrap()),
        "a sitting that begins in a conversation left open has its facts before its first reply: {opening}"
    );
    assert!(
        !next.contains("\"state\""),
        "the facts are given once, not again with the first turn's result: {next}"
    );
    manager.shut_down();

    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let states = bench.states();
    let opening = states.last().unwrap();
    assert!(
        facts_in(opening),
        "a new conversation's first reply has the sitting's facts: {opening}"
    );
    manager.shut_down();
}

#[test]
fn a_learner_who_stops_for_today_gets_the_runtimes_closing_under_the_reply() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("TEACH me").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send("b = -5").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    events.take();
    manager.send("That's me done for today").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    events.until("closing", |e| matches!(e, AgentEvent::Closing { .. }));
    let ends: i64 = bench
        .record()
        .query_row("SELECT count(*) FROM sitting_ends", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ends, 1);
    manager.shut_down();
}

#[test]
fn a_plan_brief_starts_the_planner_and_its_report_reaches_the_tutor_unrecorded() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("PLAN my midterm").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let end = done(&manager, &mut events);
    assert!(ended_well(&end), "{end:?}");
    let (reply, _) = events.take();
    assert!(
        reply.ends_with("Your plan is ready. How many hours a day can you study?"),
        "{reply}"
    );
    let helpers = bench.logged("helper");
    assert_eq!(helpers.len(), 1, "{helpers:#?}");
    assert_eq!(helpers[0]["role"], "planner");
    let prompt = helpers[0]["prompt"].as_str().unwrap();
    assert!(
        prompt.starts_with(
            "Target: midterm-1\n\nTime: the window stops this run 60 minutes after it starts"
        ) && prompt.ends_with("\n\nMidterm 1 on Monday, 50 minutes, no aids. Hours: none given."),
        "{prompt}"
    );
    let args: Vec<String> = serde_json::from_value(helpers[0]["args"].clone()).unwrap();
    let allowed = &args[args.iter().position(|a| a == "--allowedTools").unwrap() + 1];
    assert!(allowed.contains("Write(/"), "{allowed}");
    assert!(allowed.contains("/Study/midterm-1/drills.md)"), "{allowed}");
    let messages = bench.logged("message");
    let last = messages.last().unwrap();
    assert!(
        last["learner"]
            .as_str()
            .unwrap()
            .starts_with("<agent-message from=\"magnesium:planner\">\nPlan built for midterm-1."),
        "{last:#?}"
    );
    assert!(
        last["state"]
            .as_str()
            .unwrap()
            .contains("This message is from the planning run, not from the learner"),
        "{last:#?}"
    );
    assert_eq!(bench.turns().len(), 1, "the report is no learner message");
    assert_eq!(bench.learner_words(), ["PLAN my midterm"]);
    manager.shut_down();
}

#[test]
fn a_planner_stopped_at_its_limit_reports_what_it_wrote_before_then() {
    let bench = Bench::new(None, &[]);
    let (delivered, reports) = channel();
    let delivered = Mutex::new(delivered);
    let helpers = mg_core::helpers::Helpers {
        claude: bench.model.clone(),
        runtime: bench.runtime.clone(),
        version: "0.2.0".into(),
        folder: bench.folder.clone(),
        root: bench.root.clone(),
        payment: mg_core::agent::Payment::Plan,
        pick: mg_core::helpers::picked(None, None),
        planning: Arc::default(),
        trace: Arc::new(|_| {}),
    };
    let started = Instant::now();
    helpers.plan_for(
        "midterm-1",
        "STUCKPLAN for Monday".into(),
        Duration::from_secs(4),
        Duration::from_secs(2),
        Arc::new(move |report| {
            let _ = delivered.lock().unwrap().send(report);
        }),
    );
    let report = reports.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(started.elapsed() >= Duration::from_secs(4));
    assert!(
        report.starts_with("<agent-message from=\"magnesium:planner\">\nThe planning run for midterm-1 was stopped at its limit of 4 seconds before it sent a report. What it wrote before it ended stays."),
        "{report}"
    );
    assert!(
        report.contains("It wrote Study/midterm-1/drills.md.")
            && !report.contains("drills-key.md")
            && !report.contains("Nothing was planned"),
        "{report}"
    );
}

#[test]
fn a_plan_the_runtime_started_reports_to_nobody_and_gives_way_to_one_the_learner_asked_for() {
    let bench = Bench::new(None, &[]);
    let (say, said) = channel();
    let say = Mutex::new(say);
    let helpers = mg_core::helpers::Helpers {
        claude: bench.model.clone(),
        runtime: bench.runtime.clone(),
        version: "0.2.0".into(),
        folder: bench.folder.clone(),
        root: bench.root.clone(),
        payment: mg_core::agent::Payment::Plan,
        pick: mg_core::helpers::picked(None, None),
        planning: Arc::default(),
        trace: Arc::new(move |line| {
            let _ = say.lock().unwrap().send(line.to_owned());
        }),
    };
    let (deliver, reports) = channel();
    let deliver = Mutex::new(deliver);
    let deliver: mg_core::helpers::Deliver = Arc::new(move |report| {
        let _ = deliver.lock().unwrap().send(report);
    });
    let wait_for = |wanted: &str| {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = said
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("never said: {wanted}"));
            if line.contains(wanted) {
                return;
            }
        }
    };
    let unasked =
        |brief: &str| json!({"planning": {"target": "midterm-1", "brief": brief, "by": "runtime"}});
    let asked = |brief: &str| json!({"planning": {"target": "midterm-1", "brief": brief}});

    helpers.after_turn(&unasked("Re-plan midterm-1"), Arc::clone(&deliver));
    wait_for("planning run for midterm-1 ended");
    assert_eq!(bench.logged("helper").len(), 1, "the run was made");
    assert!(
        reports.recv_timeout(Duration::from_millis(500)).is_err(),
        "nobody asked for it, so its report starts no reply"
    );

    helpers.after_turn(&unasked("STUCKPLAN"), Arc::clone(&deliver));
    wait_for("planning run for midterm-1 started");
    helpers.after_turn(&unasked("Re-plan midterm-1 again"), Arc::clone(&deliver));
    wait_for("already going");
    helpers.after_turn(&asked("SLOWPLAN, an hour a day"), Arc::clone(&deliver));
    wait_for("the learner asked for a plan of their own");
    helpers.after_turn(&unasked("Re-plan midterm-1 again"), Arc::clone(&deliver));
    wait_for("already going");
    assert!(
        reports.try_recv().is_err(),
        "a run that was not started for the runtime is nothing to tell the tutor"
    );
    helpers.after_turn(&asked("and once more"), Arc::clone(&deliver));
    let refused = reports.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(
        refused.contains("Send the brief again once its report arrives"),
        "{refused}"
    );
    let prompts: Vec<String> = bench
        .logged("helper")
        .iter()
        .map(|run| run["prompt"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(
        prompts.len() <= 3 && !prompts.iter().any(|p| p.ends_with("again")),
        "{prompts:?}"
    );
}

#[test]
fn a_planner_is_told_its_limit_and_warned_before_it_so_it_saves_and_reports_in_time() {
    let bench = Bench::new(None, &[]);
    let (delivered, reports) = channel();
    let delivered = Mutex::new(delivered);
    let helpers = mg_core::helpers::Helpers {
        claude: bench.model.clone(),
        runtime: bench.runtime.clone(),
        version: "0.2.0".into(),
        folder: bench.folder.clone(),
        root: bench.root.clone(),
        payment: mg_core::agent::Payment::Plan,
        pick: mg_core::helpers::picked(None, None),
        planning: Arc::default(),
        trace: Arc::new(|_| {}),
    };
    let started = Instant::now();
    helpers.plan_for(
        "midterm-1",
        "SLOWPLAN for Monday".into(),
        Duration::from_secs(150),
        Duration::from_secs(147),
        Arc::new(move |report| {
            let _ = delivered.lock().unwrap().send(report);
        }),
    );
    let report = reports.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(60));
    assert_eq!(
        report,
        "<agent-message from=\"magnesium:planner\">\nSaved what I had for midterm-1. Left: blocks 3 to 5.\n</agent-message>"
    );
    let helper = &bench.logged("helper")[0];
    let prompt = helper["prompt"].as_str().unwrap();
    assert!(
        prompt.starts_with(
            "Target: midterm-1\n\nTime: the window stops this run 150 seconds after it starts"
        ) && prompt
            .contains("147 seconds before then, it sends you a message saying time is nearly up")
            && prompt.ends_with("SLOWPLAN for Monday"),
        "{prompt}"
    );
    let warned = bench.logged("helper_warned");
    assert_eq!(
        warned[0].as_str(),
        Some(mg_core::helpers::time_is_nearly_up(Duration::from_secs(147)).as_str()),
        "{warned:?}"
    );
}

#[test]
fn a_planner_started_after_a_model_change_runs_on_the_model_and_effort_picked_mid_lesson() {
    let bench = Bench::new(None, &[]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("hello").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let choice = manager
        .set_model_at(Some(&bench.folder), None, true, "sonnet", Some("high"))
        .unwrap();
    let picked = choice.pick.unwrap().model;
    manager.send("PLAN my midterm").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let end = done(&manager, &mut events);
    assert!(ended_well(&end), "{end:?}");
    let helpers = bench.logged("helper");
    assert_eq!(helpers.len(), 1, "{helpers:#?}");
    let args: Vec<String> = serde_json::from_value(helpers[0]["args"].clone()).unwrap();
    let after = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .map(|at| args[at + 1].clone())
    };
    assert_eq!(after("--model"), Some(picked), "{args:?}");
    assert_eq!(after("--effort").as_deref(), Some("high"), "{args:?}");
    manager.shut_down();
}

#[test]
fn a_disputed_mark_is_kept_and_goes_back_to_the_tutor_alone() {
    let answer = "I multiplied it out and got x^2+2x-1";
    let (_script, path) = scripted(&json!([
        {"learner": "/magnesium:learn brackets",
         "tutor": "TUTOR-POSES. Expand (x+1)^2.",
         "turn": {"message": "talk", "reply": {"explained": ["expanding"],
                  "task": {"ref": "expand.q1", "items": ["expanding"], "posed": "as_source", "text": "Expand (x+1)^2."}}}},
        {"learner": answer, "tutor": "TUTOR-MARKS. Not quite.",
         "turn": {"message": "answer", "answers": [{"help": "none", "items": [
                  {"item": "expanding", "mark": "wrong", "note": "TUTOR-NOTE on the sign"}]}]}},
        {"starts": "I think this mark is wrong", "tutor": "I looked again and the mark stands.",
         "turn": {"message": "talk"}},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("brackets").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    manager.send(answer).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let first = mark_sent(&mut events);
    events.drain();
    events.clear();
    manager
        .send_beside(
            "I think this mark is wrong.",
            Some(Signals {
                dispute: Some(first.id.clone()),
                ..Signals::default()
            }),
        )
        .unwrap();
    assert!(ended_well(&done(&manager, &mut events)));

    let disputes: i64 = bench
        .record()
        .query_row(
            "SELECT count(*) FROM disputes WHERE item = 'expanding'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(disputes, 1);
    assert!(
        bench.logged("helper").is_empty(),
        "nothing marks the answer a second time"
    );
    assert_eq!(bench.turns().len(), 3);
    manager.shut_down();
}

#[test]
fn what_the_learner_chose_travels_beside_their_words_and_lines_they_pasted_stay_their_words() {
    let pasted = "From my notes:\nConfidence: sure\nSource: closed\nso x^2+2x+1 CHOSEN";
    let (_script, path) = scripted(&json!([
        {"learner": "/magnesium:learn brackets",
         "tutor": "Expand (x+1)^2.",
         "turn": {"message": "talk", "reply": {"explained": ["expanding"],
                  "task": {"ref": "expand.q1", "items": ["expanding"], "posed": "as_source", "text": "Expand (x+1)^2."}}}},
        {"starts": pasted, "tutor": "Right.",
         "turn": {"message": "answer", "answers": [{"help": "none", "items": [{"item": "expanding", "mark": "right"}]}]}},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("brackets").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let chosen = Signals {
        picture: Some("Power of a z-test: now at n = 40".into()),
        answer: true,
        line: false,
        help: false,
        confidence: Some(Sureness::Unsure),
        source: Some(SourceSeen::Peeked),
        dispute: None,
        expr: Some("x**2 + 2*x + 1".into()),
    };
    manager.send_beside(pasted, Some(chosen.clone())).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));

    let (confidence, source): (Option<String>, Option<String>) = bench
        .record()
        .query_row("SELECT confidence, source FROM answers", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(
        (confidence.as_deref(), source.as_deref()),
        (Some("unsure"), Some("peeked")),
        "the record holds what the learner chose, not the lines they pasted"
    );
    assert_eq!(
        bench.learner_words().last().map(String::as_str),
        Some(pasted),
        "the record keeps the pasted lines as the learner's words, and none the window wrote"
    );
    let saved = manager.saved_turns().unwrap();
    let last = saved.last().unwrap();
    assert_eq!(last.learner, pasted);
    assert_eq!(last.signals, Some(chosen));
    let told = bench.logged("message");
    assert!(
        told.last().unwrap()["learner"].as_str().unwrap().ends_with(
            "(Study window)\nSent as: answer\nConfidence: unsure\nSource: peeked\nExpression: x**2 + 2*x + 1\nPicture: Power of a z-test: now at n = 40"
        ),
        "the tutor is told what the learner chose: {told:#?}"
    );
    assert!(
        manager
            .send_beside(
                "x",
                Some(Signals {
                    dispute: Some("no-item".into()),
                    ..Signals::default()
                })
            )
            .is_err(),
        "a dispute that names no answer and item is refused before it is sent"
    );
    manager.shut_down();
}

#[test]
fn an_answer_typed_on_the_line_under_a_task_carries_the_source_the_window_saw_and_the_sureness_picked_there()
 {
    let (_script, path) = scripted(&json!([
        {"learner": "/magnesium:learn brackets",
         "tutor": "Expand (x+1)^2.",
         "turn": {"message": "talk", "reply": {"explained": ["expanding"],
                  "task": {"ref": "expand.q1", "items": ["expanding"], "posed": "as_source", "text": "Expand (x+1)^2."}}}},
        {"starts": "x^2+2x+1 TYPED", "tutor": "Right.",
         "turn": {"message": "answer", "answers": [{"help": "none", "items": [{"item": "expanding", "mark": "right"}]}]}},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson("brackets").unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let typed = "x^2+2x+1 TYPED";
    let chosen = Signals {
        line: true,
        confidence: Some(Sureness::Unsure),
        source: Some(SourceSeen::Peeked),
        ..Signals::default()
    };
    manager.send_beside(typed, Some(chosen.clone())).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    let (source, confidence): (Option<String>, Option<String>) = bench
        .record()
        .query_row("SELECT source, confidence FROM answers", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(
        source.as_deref(),
        Some("peeked"),
        "the mark stands on what the window saw"
    );
    assert_eq!(
        confidence.as_deref(),
        Some("unsure"),
        "the attempt carries the sureness picked on the line"
    );
    assert_eq!(
        bench.learner_words().last().map(String::as_str),
        Some(typed),
        "the record keeps only the learner's words"
    );
    assert_eq!(
        manager.saved_turns().unwrap().last().unwrap().signals,
        Some(chosen)
    );
    let told = bench.logged("message");
    assert!(
        told.last().unwrap()["learner"].as_str().unwrap().ends_with(
            "TYPED\n\n(Study window)\nSent from: the line\nConfidence: unsure\nSource: peeked"
        ),
        "the tutor is told where it was typed and what the window saw: {told:#?}"
    );
    manager.shut_down();
}

fn scripted(steps: &Value) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("script.json");
    fs::write(&path, serde_json::to_string(steps).unwrap()).unwrap();
    let path = path.display().to_string();
    (dir, path)
}

fn both_right(first: &str, second: &str, next: Option<(&str, &str)>) -> Value {
    let mut turn = json!({"message": "answer", "answers": [{"help": "none", "items": [
        {"item": first, "mark": "right"}, {"item": second, "mark": "right"}]}]});
    if let Some((task, carried)) = next {
        turn["reply"] = json!({"explained": [], "task": {"ref": task, "items": ["product-rule", carried], "posed": "new_setting"}});
    }
    turn
}

#[test]
fn an_item_carried_in_a_larger_task_is_practised_with_the_source_open_and_a_pass_only_with_it_closed()
 {
    let goal = "Differentiate products";
    let open = "sin(3x) + 3x cos(3x)";
    let closed = "2x e^(2x) + 2x² e^(2x)";
    let unsaid = "ln x + 1";
    let (_script, path) = scripted(&json!([
        {"learner": format!("/magnesium:learn {goal}"),
         "tutor": "The product rule: (uv)′ = u′v + uv′. Differentiate x·sin(3x).",
         "turn": {"message": "talk", "reply": {"explained": ["product-rule"],
                  "task": {"ref": "t-sine", "items": ["product-rule", "chain-rule"], "posed": "as_source"}}}},
        {"learner": format!("{open}\n\nSource: open"), "tutor": "Right. Differentiate x²·e^(2x).",
         "turn": both_right("product-rule", "chain-rule", Some(("t-exponential", "exponential-rule")))},
        {"learner": format!("{closed}\n\nSource: closed"), "tutor": "Right. Differentiate x·ln x.",
         "turn": both_right("product-rule", "exponential-rule", Some(("t-log", "log-rule")))},
        {"learner": unsaid, "tutor": "Right.", "turn": both_right("product-rule", "log-rule", None)},
    ]));
    let bench = Bench::new(None, &[("STAND_IN_SCRIPT", &path)]);
    let (manager, mut events) = bench.manager();
    manager.open_session(false).unwrap();
    manager.send_new_lesson(goal).unwrap();
    assert!(ended_well(&done(&manager, &mut events)));
    for (words, source) in [
        (open, Some(SourceSeen::Open)),
        (closed, Some(SourceSeen::Closed)),
        (unsaid, None),
    ] {
        let chosen = Signals {
            source,
            ..Signals::default()
        };
        manager.send_beside(words, Some(chosen)).unwrap();
        assert!(ended_well(&done(&manager, &mut events)));
    }
    let conn = bench.record();
    let mut statement = conn
        .prepare(
            "SELECT i.item, a.source, i.outcome, i.why FROM answer_items i JOIN answers a USING(answer_no) \
             WHERE i.item <> 'product-rule' ORDER BY a.answer_no",
        )
        .unwrap();
    let carried: Vec<(String, Option<String>, String, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let brief: Vec<(&str, Option<&str>, &str)> = carried
        .iter()
        .map(|(item, source, outcome, _)| (item.as_str(), source.as_deref(), outcome.as_str()))
        .collect();
    assert_eq!(
        brief,
        [
            ("chain-rule", Some("open"), "practised"),
            ("exponential-rule", Some("closed"), "pass"),
            ("log-rule", None, "practised"),
        ],
        "{carried:#?}"
    );
    assert!(
        carried[0].3.starts_with("first named in the reply at"),
        "{carried:#?}"
    );
    assert_eq!(carried[2].3, "nobody said whether it was from memory");
    let explained: Vec<String> = conn
        .prepare("SELECT DISTINCT outcome FROM answer_items WHERE item = 'product-rule'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        explained,
        ["practised"],
        "an item explained today earns no pass"
    );
    manager.shut_down();
}

#[test]
fn a_claude_code_lesson_holds_its_guidance_in_the_system_prompt_where_nothing_compacts_it() {
    let b = Bench::new(None, &[]);
    let (manager, mut events) = b.manager();
    manager.set_engine(Engine::Plugin);
    manager.open_folder(&b.folder).unwrap();
    manager.open_session(false).unwrap();
    manager.send("teach me standard error").unwrap();
    events.until("the reply", |e| matches!(e, AgentEvent::TurnEnded { .. }));
    let start = b.plugin_starts().remove(0);
    let args: Vec<&str> = start["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let at = args
        .iter()
        .position(|a| *a == "--append-system-prompt")
        .unwrap();
    let prompt = args[at + 1];
    for part in ["$$...$$", "# Lesson", "## How to teach, and why"] {
        assert!(prompt.contains(part), "{part:?} is missing: {prompt}");
    }
    assert_eq!(start["guidance"], "system");
}
