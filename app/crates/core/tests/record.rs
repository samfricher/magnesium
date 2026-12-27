#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use common::{executable, until};
use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::workspace::workspaces;
use mg_core::{Manager, Store, runtime};
use serde_json::{Value, json};

static MAGNESIUM: LazyLock<()> = LazyLock::new(|| {
    let name = format!("magnesium-record-{}", std::process::id());
    let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    executable(
        &program,
        r#"#!/bin/sh
[ "$1" = _internal ] && shift
until [ -d .magnesium ] || [ "$PWD" = / ]; do cd ..; done
echo "$1" >> asked
cd .magnesium
if [ "$1" = reply ]; then cat attempts.json lesson.json 2>/dev/null | sed 's/}{/,/'
else cat "$1.json" 2>/dev/null; fi"#,
    );
    unsafe { std::env::set_var(runtime::PROGRAM_ENV, program) };
});

struct Course {
    dir: tempfile::TempDir,
    folder: PathBuf,
}

impl Course {
    fn new() -> Self {
        LazyLock::force(&MAGNESIUM);
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap().join("course");
        for made in [&folder.join(".magnesium"), &dir.path().join("agent")] {
            fs::create_dir_all(made).unwrap();
        }
        let course = Self { dir, folder };
        executable(
            &course.dir.path().join("claude"),
            &format!(
                "#!/bin/sh\nexport STAND_IN_LOG='{0}/agent.log' STAND_IN_STATE='{0}/agent'\nexec python3 '{1}/tests/stand_in_agent.py' \"$@\"",
                course.dir.path().display(),
                env!("CARGO_MANIFEST_DIR")
            ),
        );
        course.marks(&[]);
        course
    }

    fn kept(&self, command: &str) -> PathBuf {
        self.folder.join(format!(".magnesium/{command}.json"))
    }

    fn says(&self, command: &str, value: Value) {
        let temp = self.dir.path().join("said.tmp");
        fs::write(&temp, value.to_string()).unwrap();
        fs::rename(temp, self.kept(command)).unwrap();
    }

    fn marks(&self, rows: &[Value]) {
        self.says("attempts", json!({ "attempts": rows }));
    }

    fn store(&self) -> Store {
        Store::at(self.dir.path().join("window"))
    }

    fn manager(&self) -> (Manager, Events) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let manager = Manager::new(
            Arc::new(self.store()),
            Arc::new(ClaudeCode::with_program(self.dir.path().join("claude"))),
            Arc::new(move |event| {
                let _ = sender.lock().unwrap().send(event);
            }),
        );
        manager
            .open_session_at(&self.folder, true, None, None)
            .unwrap();
        (manager, Events(receiver))
    }
}

struct Events(Receiver<AgentEvent>);

impl Events {
    fn until(&self, what: &str, matches: impl Fn(&AgentEvent) -> bool) -> Vec<AgentEvent> {
        let mut seen = Vec::new();
        until(&self.0, &mut seen, what, matches);
        seen
    }

    fn settled(&self) -> Vec<AgentEvent> {
        self.until("end", |event| matches!(event, AgentEvent::Settled))
    }

    fn marked(&self) -> Vec<String> {
        let settled = self.settled().into_iter();
        let ids = settled.filter_map(|event| match event {
            AgentEvent::Marked { mark, .. } => Some(mark.id),
            _ => None,
        });
        ids.collect()
    }
}

fn row(id: &str) -> Value {
    json!({"attempt_id": id, "answered_at": "2026-11-13 13:15", "mark": "right", "help": "none",
        "cold": false, "label": "sign of b", "paper": null, "corrected": false})
}

#[test]
fn every_turn_keeps_its_own_marks_and_task_through_a_torn_file_and_a_restart() {
    let course = Course::new();
    let (manager, events) = course.manager();
    let task = |text: &str| {
        let open = json!({"text": text, "posed_at_ms": i64::MAX, "check": false});
        course.says(
            "lesson",
            json!({"lesson": {"goal": "Sums", "open_task": open}}),
        );
    };
    task("What is 2 + 2?");
    manager.send("first", None).unwrap();
    course.marks(&[row("a-1")]);
    assert_eq!(events.marked(), ["a-1"]);

    task("What is 3 + 3?");
    manager.send("second", None).unwrap();
    events.until("turn", |event| {
        matches!(event, AgentEvent::TurnEnded { .. })
    });
    std::thread::sleep(Duration::from_millis(500));
    manager.send("third", None).unwrap();
    course.marks(&["a-1", "a-2", "a-3"].map(row));
    assert_eq!(events.marked(), ["a-2", "a-3"]);
    std::thread::sleep(Duration::from_millis(700));
    manager.shut_down();

    let session = manager.store().folder(&course.folder).session_id.unwrap();
    let file = manager.store().transcript_file(&course.folder);
    let torn = format!("{{\"session\":\"{session}\",\"ms\":1,\"learner\":\"caf\u{e9}");
    let torn = &torn.as_bytes()[..torn.len() - 1];
    fs::write(&file, [&fs::read(&file).unwrap(), torn].concat()).unwrap();
    let (manager, events) = course.manager();
    manager.send("fourth", None).unwrap();
    course.marks(&["a-1", "a-2", "a-3", "a-4"].map(row));
    assert_eq!(events.marked(), ["a-4"]);

    let page = course.store().page(&course.folder, "another", None, 40);
    let page = json!(page);
    assert_eq!(page, json!({"from": 0, "turns": []}));
    let kept = course.store().turns(&course.folder, &session);
    let kept: Vec<_> = kept
        .iter()
        .map(|turn| {
            let marks = turn.mark_ids.as_ref().map(|ids| ids.join(" "));
            (turn.learner.as_str(), marks, turn.task.as_deref())
        })
        .collect();
    let marks = |ids: &str| Some(ids.to_owned());
    assert_eq!(
        kept,
        [
            ("first", marks("a-1"), Some("What is 2 + 2?")),
            ("second", None, Some("What is 3 + 3?")),
            ("third", marks("a-2 a-3"), Some("What is 3 + 3?")),
            ("fourth", marks("a-4"), Some("What is 3 + 3?")),
        ]
    );
}

#[test]
fn the_last_turn_is_found_behind_a_very_long_one_and_a_torn_one() {
    let course = Course::new();
    let store = course.store();
    store.opened(&course.folder);
    let said = |session: &str, ms: i64, learner: &str| {
        let turn = json!({"session": session, "ms": ms, "learner": learner});
        store.append(&course.folder, &turn).unwrap();
    };
    let last = |session: &str| store.last_turn_ms(&course.folder, session);
    let latest = || workspaces(&store)[0].latest.clone().unwrap().session;
    said("older", 1, "a");
    said("newer", 2, &("\u{e9}".repeat(300_000) + "older"));
    let file = store.transcript_file(&course.folder);
    let torn = format!(
        "{{\"session\":\"older\",\"ms\":3,\"learner\":\"{}",
        "b".repeat(20_000)
    );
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
fn a_mark_is_shown_though_the_marks_could_not_be_read_when_the_message_was_sent() {
    let course = Course::new();
    let (manager, events) = course.manager();
    fs::remove_file(course.kept("attempts")).unwrap();
    manager.send("first", None).unwrap();
    let mut new = row("a-2");
    new["answered_at"] = json!("2999-01-01 09:00");
    course.marks(&[row("a-1"), new]);
    assert_eq!(events.marked(), ["a-2"]);
}

#[test]
fn an_unchanged_record_is_read_once_and_a_mark_saved_after_the_reply_is_shown() {
    let course = Course::new();
    course.says("home", json!({"active": true, "plans": []}));
    let (manager, events) = course.manager();
    manager.send("first", None).unwrap();
    std::thread::sleep(Duration::from_millis(1_500));
    let asked = course.folder.join("asked");
    fs::remove_file(&asked).unwrap();
    manager.send("second", None).unwrap();
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(fs::read_to_string(asked).unwrap(), "reply\n");
    course.marks(&[row("a-1")]);
    events.until("mark", |event| matches!(event, AgentEvent::Marked { .. }));
}

#[test]
fn a_mark_put_right_later_is_shown_again_and_announced_only_when_the_answer_changed() {
    let course = Course::new();
    let mut mark = row("a-1");
    course.marks(std::slice::from_ref(&mark));
    let (manager, events) = course.manager();
    for (field, value, quiet) in [
        ("source", json!("open"), false),
        ("cold", json!(true), false),
        ("next_day", json!("2026-11-15"), true),
    ] {
        manager.send("the notes were open", None).unwrap();
        mark[field] = value;
        course.marks(std::slice::from_ref(&mark));
        let seen = events.until("mark", |event| matches!(event, AgentEvent::Marked { .. }));
        let Some(AgentEvent::Marked { mark, quiet: said }) = seen.last() else {
            unreachable!()
        };
        assert_eq!((mark.id.as_str(), *said), ("a-1", quiet), "{field}");
    }
    manager.send("that was no answer", None).unwrap();
    course.marks(&[]);
    let seen = events.until("mark", |event| matches!(event, AgentEvent::Unmarked { .. }));
    assert_eq!(json!(seen.last()), json!({"type": "unmarked", "id": "a-1"}));
}

#[test]
fn the_page_hears_of_a_task_only_when_the_record_could_be_read() {
    let course = Course::new();
    let (manager, events) = course.manager();
    let heard = |lesson: Option<Value>| {
        if let Some(open) = lesson {
            course.says(
                "lesson",
                json!({"lesson": {"goal": "Sums", "open_task": open}}),
            );
        }
        manager.send("A task, please.", None).unwrap();
        let ended = events.until("turn", |event| {
            matches!(event, AgentEvent::TurnEnded { .. })
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        let after = std::iter::from_fn(|| {
            let left = deadline.saturating_duration_since(Instant::now());
            events.0.recv_timeout(left).ok()
        });
        ended
            .into_iter()
            .chain(after)
            .find_map(|event| match event {
                AgentEvent::OpenTask { task, .. } => Some(task),
                _ => None,
            })
    };
    assert_eq!(heard(None), None);
    assert_eq!(heard(Some(Value::Null)), Some(None));
    let open = json!({"text": "What is 2 + 2?", "posed_at_ms": i64::MAX, "check": false});
    let named = Some("What is 2 + 2?".to_owned());
    assert_eq!(heard(Some(open)), Some(named));
}

#[test]
fn a_course_opened_at_an_inner_folder_offers_its_papers_unsat_first_and_no_key() {
    let course = Course::new();
    let papers = course.folder.join("Study/exam/papers");
    let inner = course.folder.join("week-3");
    fs::create_dir_all(&papers).unwrap();
    fs::create_dir_all(&inner).unwrap();
    for name in ["Mock A.pdf", "Mock B.pdf", "Mock B key.pdf"] {
        fs::write(papers.join(name), b"%PDF-1.4").unwrap();
    }
    let plans = json!([{"target": "exam", "title": "Exam", "days_left": 5, "length_minutes": 110}]);
    let record = json!({"schedule": {}, "papers_sat": ["mock-a"]});
    course.says(
        "home",
        json!({"active": true, "plans": plans, "record": record}),
    );

    let home = mg_core::study::home(&inner);
    let shown: Vec<_> = home
        .papers
        .iter()
        .map(|paper| (paper.path.as_str(), paper.minutes, paper.sat))
        .collect();
    assert_eq!(
        shown,
        [
            ("Study/exam/papers/Mock B.pdf", Some(110), false),
            ("Study/exam/papers/Mock A.pdf", Some(110), true),
        ]
    );
}

#[test]
fn the_window_sets_an_unreadable_state_aside() {
    let course = Course::new();
    let root = course.dir.path().join("window");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("state.json");
    fs::write(&file, "{\"recent\": [").unwrap();
    course.store().opened(&course.folder);
    let kept = fs::read_to_string(root.join("state.unreadable.json")).unwrap();
    assert_eq!(kept, "{\"recent\": [");
    assert_eq!(course.store().recent().len(), 1);

    let whole = fs::read_to_string(&file).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    course.store().opened(&course.folder);
    let aside = root.join("state.unreadable.json");
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read_to_string(aside).unwrap(), whole);
}
