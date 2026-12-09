#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use chrono::{Days, Local, NaiveDate};
use serde_json::{Value, json};

use mg_core::Store;
use mg_core::study;

const THREAD: &str = "window-readers";
const GAP_LOG: &str = "Study/midterm-1/gap-log.md";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("the repository root")
}

fn runtime_binary() -> PathBuf {
    if let Some(binary) = std::env::var_os("MAGNESIUM_TEST_BINARY").filter(|v| !v.is_empty()) {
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
}

struct Scratch {
    _dir: tempfile::TempDir,
    root: PathBuf,
    folder: PathBuf,
    binary: PathBuf,
}

impl Scratch {
    fn new(binary: PathBuf) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["home", "data", "config", "tmp", "window", "Course"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let folder = root.join("Course");
        Self {
            _dir: dir,
            root,
            folder,
            binary,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.binary);
        command.env_clear();
        for (name, value) in self.environment() {
            command.env(name, value);
        }
        command.current_dir(&self.folder);
        command
    }

    fn environment(&self) -> Vec<(String, String)> {
        let path = |name: &str| self.root.join(name).to_string_lossy().into_owned();
        let mut vars = vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), path("home")),
            ("XDG_DATA_HOME".to_owned(), path("data")),
            ("XDG_CONFIG_HOME".to_owned(), path("config")),
            ("TMPDIR".to_owned(), path("tmp")),
            ("CLAUDE_CODE_SESSION_ID".to_owned(), THREAD.to_owned()),
            ("MAGNESIUM_SESSION".to_owned(), "on".to_owned()),
        ];
        if let Ok(zone) = std::env::var("TZ") {
            vars.push(("TZ".to_owned(), zone));
        }
        vars
    }

    fn wrapper(&self) -> PathBuf {
        let wrapper = self.root.join("magnesium");
        let mut script = String::from("#!/bin/sh\nexec env -i");
        for (name, value) in self.environment() {
            script.push_str(&format!(" {name}='{value}'"));
        }
        script.push_str(&format!(" '{}' \"$@\"\n", self.binary.display()));
        std::fs::write(&wrapper, script).unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        wrapper
    }

    fn run(&self, args: &[&str], input: Option<&Value>) -> Value {
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the runtime starts");
        let mut stdin = child.stdin.take().unwrap();
        if let Some(input) = input {
            stdin.write_all(input.to_string().as_bytes()).unwrap();
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "magnesium {args:?}: {output:?}");
        serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|e| panic!("magnesium {args:?} printed no JSON ({e}): {output:?}"))
    }

    fn tool(&self, name: &str, request: Value) -> Value {
        let value = self.run(
            &[
                "adapter",
                "call",
                name,
                "--protocol-version",
                "2",
                "--json-input",
                "-",
            ],
            Some(&request),
        );
        assert!(value.get("error").is_none(), "{name}: {value}");
        value
    }

    fn step(&self, request: Value) -> Value {
        let value = self.tool("learning_step", request);
        assert_eq!(value["update_status"], "committed", "{value}");
        value
    }

    fn prompt(&self, id: &str, text: &str) -> String {
        let input = json!({"session_id": THREAD, "cwd": self.folder, "hook_event_name": "UserPromptSubmit",
            "prompt_id": id, "prompt": text});
        let output = self.run(
            &[
                "_internal",
                "hook",
                "user-prompt-submit",
                "--plugin-version",
                "0.2.0",
                "--adapter-protocol-version",
                "2",
                "--host-kind",
                "claude",
            ],
            Some(&input),
        );
        let context = output["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or_default();
        context
            .split_once("current event ")
            .and_then(|(_, rest)| rest.split(['.', ' ']).next())
            .unwrap_or_else(|| panic!("the hook named no event: {output}"))
            .to_owned()
    }

    fn hook(&self, event: &str, input: Value) -> Value {
        self.run(
            &[
                "_internal",
                "hook",
                event,
                "--plugin-version",
                "0.2.0",
                "--adapter-protocol-version",
                "2",
                "--host-kind",
                "claude",
            ],
            Some(&input),
        )
    }

    fn says(&self, id: &str, text: &str) {
        self.hook(
            "user-prompt-submit",
            json!({"session_id": THREAD, "cwd": self.folder, "hook_event_name": "UserPromptSubmit",
                "prompt_id": id, "prompt": text}),
        );
    }

    fn replies(&self, id: &str, text: &str) {
        self.hook(
            "stop",
            json!({"session_id": THREAD, "cwd": self.folder, "hook_event_name": "Stop", "prompt_id": id,
                "stop_hook_active": false, "last_assistant_message": text}),
        );
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn day(today: NaiveDate, offset: i64) -> String {
    let shifted = if offset >= 0 {
        today.checked_add_days(Days::new(offset as u64))
    } else {
        today.checked_sub_days(Days::new(offset.unsigned_abs()))
    };
    shifted.unwrap().to_string()
}

#[test]
fn the_readers_follow_what_the_runtime_in_this_checkout_writes() {
    let scratch = Scratch::new(runtime_binary());
    let today = Local::now().date_naive();
    let d = |offset| day(today, offset);
    let study_today = (Local::now().naive_local() - chrono::Duration::hours(4)).date();
    let s = |offset| day(study_today, offset);

    scratch.run(&["init", "--json"], None);

    scratch.write(
        "Study/midterm-1/plan.md",
        &format!(
            "# Midterm 1: study plan\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Midterm 1 |\n| When | {} |\n| Length | 50 minutes |\n",
            d(14)
        ),
    );
    scratch.write(
        GAP_LOG,
        &format!(
            "# Gap log: midterm-1\n\n## Gaps\n\n\
             | # | Date | Paper | Q | Tag | What went wrong | Type | Conf | Repair done | Passes | Next redo | Status |\n\
             |---|---|---|---|---|---|---|---|---|---|---|---|\n\
             | 1 | {d21} | Diagnostic | 1 | km | read Km as the intercept | K | S | taught | {d20} pass, {d17} pass, {d10} pass |  | closed |\n\
             | 2 | {d21} | Diagnostic | 2 | vmax | took the slope for Vmax | K | U | repaired | {d4} pass | {d1} | 1 of 3 |\n\
             | 3 | {d21} | Diagnostic | 3 | slope | lost the sign of the slope | N | G | repaired | {d9} pass, {d6} pass, {d2} fail | {n1} | open |\n\n\
             ## Scores\n\n| Paper | Date | Score | Time used | Notes |\n|---|---|---|---|---|\n\
             | Diagnostic | {d21} | 17/30 | 48/50 min | Conf right: S 4/6, U 2/3 |\n",
            d21 = d(-21), d20 = d(-20), d17 = d(-17), d10 = d(-10), d9 = d(-9), d6 = d(-6),
            d4 = d(-4), d2 = d(-2), d1 = d(-1), n1 = d(1),
        ),
    );

    let loaded = scratch.tool(
        "context",
        json!({"action": "instructions", "host": "claude", "stage": "papers_loop"}),
    );
    assert_eq!(loaded["gap_logs"]["imported"], json!([GAP_LOG]), "{loaded}");

    let started = scratch.step(json!({"schema": "learner-model/v2", "action": "update", "request_id": "start",
        "session": {"operation": "start", "client_ref": "s", "goal": "Read Vmax from a Lineweaver-Burk plot"}}));
    let session = started["references"]["s"]
        .as_str()
        .expect("a session id")
        .to_owned();
    scratch.step(json!({"schema": "learner-model/v2", "action": "update", "request_id": "steps",
        "session": {"operation": "use", "session_id": session, "expected_revision": 1},
        "checkpoint": {"current_problem": "Vmax from the intercept", "working_diagnosis": "Reads the slope for Vmax",
            "next_action": "Ask for Vmax from intercept 0.25", "pending_task": null,
            "goal_steps": [
                {"step": "Find the y-intercept", "status": "done"},
                {"step": "Take its reciprocal", "status": "doing"},
                {"step": "Check the units", "status": "todo"}]}}));
    let event = scratch.prompt("p-1", "Vmax is 0.25");
    let answered = scratch.step(json!({"schema": "learner-model/v2", "action": "update", "request_id": "answers",
        "observations": [
            {"client_ref": "wrong", "kind": "learner_work", "description": "Took the intercept itself as Vmax.",
             "events": [{"event_id": event, "role": "learner_response"}],
             "attempt": {"label": "reciprocal of the intercept", "question": "Intercept 0.25: find Vmax",
                 "first_try": "wrong", "help": "none", "cold": true}},
            {"client_ref": "helped", "kind": "learner_work", "description": "Gave the units after a hint.",
             "events": [{"event_id": event, "role": "learner_response"}],
             "attempt": {"label": "units of a rate", "question": "Give the units of Vmax",
                 "first_try": "right", "help": "hint", "cold": false}}]}));
    assert_eq!(
        answered["practice"]["items"][0]["status"], "open",
        "a quick check was made: {answered}"
    );

    unsafe { std::env::set_var(mg_core::runtime::PROGRAM_ENV, scratch.wrapper()) };
    let store = Store::at(scratch.root.join("window"));
    let digest = scratch.run(&["digest"], None);
    let plan = &digest["plans"][0];
    assert_eq!(plan["scores"][0]["score"], "17/30", "{plan}");
    assert!(
        plan.get("unfixed_gaps").is_none()
            && plan.get("redos_due").is_none()
            && plan.get("first_due").is_none(),
        "the rows of a log kept the older way are counted nowhere: {plan}"
    );
    assert_eq!(digest["record"]["checks"]["due"], 0, "{digest}");

    assert!(mg_core::runtime::fits_window(&scratch.wrapper()));

    let home = study::home(&scratch.folder, &store);
    let exam = home.exam.as_ref().expect("the plan's exam");
    assert_eq!(
        (exam.target.as_str(), exam.days_left),
        ("midterm-1", Some(14))
    );
    assert_eq!(
        (home.checks_due, home.checks_alone, home.first_due.clone()),
        (Some(0), Some(0), None),
        "before a lesson uses turn nothing is due, whatever the older store holds: {home:#?}"
    );
    let shown = serde_json::to_value(&home).unwrap();
    assert!(
        shown.get("redos_due").is_none() && shown.get("first_redo").is_none(),
        "the older store has a redo due, and the window does not count it: {shown:#}"
    );
    assert!(home.opening.is_none(), "{home:#?}");
    let last = home.last.as_ref().expect("the earlier lesson");
    assert_eq!(last.goal, "Read Vmax from a Lineweaver-Burk plot");

    let lesson = mg_core::runtime::lesson(&scratch.folder, Some(THREAD))
        .expect("the runtime says")
        .expect("the conversation has a lesson");
    assert_eq!(lesson.goal, "Read Vmax from a Lineweaver-Burk plot");
    let steps: Vec<(String, String)> = lesson
        .steps
        .iter()
        .map(|s| (s.step.clone(), s.status.clone()))
        .collect();
    assert_eq!(
        steps,
        vec![
            ("Find the y-intercept".to_owned(), "done".to_owned()),
            ("Take its reciprocal".to_owned(), "doing".to_owned()),
            ("Check the units".to_owned(), "todo".to_owned()),
        ]
    );
    assert_eq!(lesson.open_task, None);
    assert_eq!(
        mg_core::runtime::lesson(&scratch.folder, Some("another-conversation")),
        Some(None)
    );

    let earlier = mg_core::runtime::marks(&scratch.folder).expect("the runtime has attempts");
    assert_eq!(earlier.len(), 2, "{earlier:#?}");
    assert!(
        earlier
            .iter()
            .all(|mark| !mark.record && mark.pass.is_none() && mark.receipt.is_none()),
        "an answer from before the record is no pass: {earlier:#?}"
    );

    scratch.tool(
        "course_map",
        json!({"action": "write", "target": "midterm-1",
            "facts": {"label": "Midterm 1", "at": format!("{} 09:00", d(14))},
            "items": [
                {"kind": "idea", "title": "Reading Vmax from the intercept", "ref": "vmax"},
                {"kind": "idea", "title": "Reading Km from the slope", "ref": "km"}],
            "scope": [{"ref": "outline.vmax", "state": "in"}, {"ref": "outline.km", "state": "in"}]}),
    );
    scratch.says("r-0", "/magnesium:learn midterm 1");
    scratch.tool("turn", json!({"message": "talk", "target": "midterm-1"}));
    scratch.replies("r-0", "Where would you like to start?");
    {
        let at = Local::now().timestamp_millis() - 72 * 60 * 60 * 1000;
        let record =
            rusqlite::Connection::open(scratch.folder.join(".magnesium/record.sqlite")).unwrap();
        record
            .execute(
                "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, record_json)
                 VALUES('before', 'before', 'midterm-1', ?1, ?2, 'answer', '{}')",
                rusqlite::params![at, s(-3)],
            )
            .unwrap();
        let turn_no = record.last_insert_rowid();
        record
            .execute(
                "INSERT INTO answers(answer_id, turn_no, kind, posed, help, at_ms, day)
                 VALUES('a-before', ?1, 'practice', 'as_source', 'none', ?2, ?3)",
                rusqlite::params![turn_no, at, s(-3)],
            )
            .unwrap();
        let answer_no = record.last_insert_rowid();
        record
            .execute(
                "INSERT INTO answer_items(answer_no, item, mark, outcome, why)
                 VALUES(?1, 'outline.vmax', 'wrong', 'missed', 'wrong')",
                [answer_no],
            )
            .unwrap();
        record
            .execute(
                "INSERT INTO notes(answer_no, item, text) VALUES(?1, 'outline.vmax', 'Took the intercept itself as Vmax.')",
                [answer_no],
            )
            .unwrap();
    }

    let home = study::home(&scratch.folder, &store);
    assert_eq!(
        (home.checks_due, home.checks_alone),
        (Some(1), Some(1)),
        "the miss on the record is due: {home:#?}"
    );
    let first = home.first_due.as_ref().expect("the first check's name");
    assert_eq!(
        (first.name.as_str(), first.day.as_deref()),
        ("Reading Vmax from the intercept", Some(s(-3).as_str())),
        "{home:#?}"
    );
    assert!(
        home.pace_minutes.is_none(),
        "no check has been timed yet, so no minutes are said: {home:#?}"
    );
    let last = home.last.as_ref().expect("the lesson on the record");
    assert_eq!(
        last.goal, "Midterm 1",
        "the last lesson is the record's, named by its test: {home:#?}"
    );
    let card = study::card(&scratch.folder, &store);
    assert_eq!(card.due, 1, "{card:#?}");
    assert_eq!(
        card.exam.as_ref().map(|exam| exam.target.as_str()),
        Some("midterm-1")
    );

    scratch.says("r-1", "ask me the one that is due");
    scratch.tool(
        "turn",
        json!({"message": "talk", "target": "midterm-1",
            "reply": {"explained": [], "task": {"ref": "v1", "items": ["outline.vmax"], "posed": "new_setting"}}}),
    );
    scratch.replies("r-1", "A plot crosses the y axis at 0.2. What is Vmax?");
    scratch.says("r-2", "5, the reciprocal of the intercept");
    scratch.tool(
        "turn",
        json!({"message": "answer", "target": "midterm-1", "answers": [{"items": [{"item": "outline.vmax", "mark": "right"}],
            "help": "none", "confidence": "sure", "source": "closed"}]}),
    );
    scratch.replies("r-2", "Right.");

    let marks = mg_core::runtime::marks(&scratch.folder).expect("the runtime has attempts");
    let pass = marks
        .iter()
        .find(|mark| mark.record && mark.mark == "right")
        .unwrap_or_else(|| panic!("no answer from the record in {marks:#?}"));
    assert_eq!(pass.pass, Some(1), "{pass:#?}");
    assert_eq!(
        pass.next_day.as_deref(),
        Some(s(2).as_str()),
        "a first pass, right and sure, is next due in two days: {pass:#?}"
    );
    let receipt = pass
        .receipt
        .as_deref()
        .expect("the pass says what it answers");
    assert!(
        receipt.ends_with(
            ": Took the intercept itself as Vmax. It held through the 3 days since you last answered it."
        ),
        "{receipt}"
    );
    assert!(
        marks
            .iter()
            .filter(|mark| !mark.record)
            .all(|mark| mark.pass.is_none() && mark.receipt.is_none()),
        "{marks:#?}"
    );
    let home = study::home(&scratch.folder, &store);
    assert_eq!(home.checks_due, Some(0), "{home:#?}");
    assert_eq!(home.first_due, None, "{home:#?}");
    assert_eq!(
        home.last.as_ref().and_then(|last| last.days_ago),
        Some(0),
        "{home:#?}"
    );
}
