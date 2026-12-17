use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};

use super::super::log_tests::folder;
use super::super::{log, old_store, store};
use super::{IN_USE, Old, TRIAL, beside, read};
use crate::message::{HostContext, MESSAGE, NewMessage, Origin, Speaker};
use crate::workspace::Workspace;

const SCHEMAS: [(i64, &str); 4] = [
    (
        2,
        include_str!("../../../tests/fixtures/learner_model/schema-2.sql"),
    ),
    (
        3,
        include_str!("../../../tests/fixtures/learner_model/schema-3.sql"),
    ),
    (
        4,
        include_str!("../../../tests/fixtures/learner_model/schema-4.sql"),
    ),
    (
        5,
        include_str!("../../../tests/fixtures/learner_model/schema-5.sql"),
    ),
];
const HANDLED: &str = "2";

fn seed(workspace: &Workspace, version: i64, messages: usize) -> PathBuf {
    let path = old_store::path(workspace);
    let schema = SCHEMAS.iter().find(|(v, _)| *v == version).unwrap().1;
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(schema).unwrap();
    conn.execute(
        "INSERT INTO workspace_meta(singleton, workspace_id, storage_family, schema_version, created_at_ms)
         VALUES(1, ?1, 'learner-model/v2', ?2, 1000)",
        (workspace.id().unwrap(), version),
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO learning_sessions VALUES('s-1', 'Quadratic formula', 'active', '{}', 2, 900, 2000);
         INSERT INTO learning_sessions VALUES('s-2', 'Closed lesson', 'completed', '{}', 2, 950, 2000);
         INSERT INTO host_bindings VALUES('claude', 'conv', 's-1', 1, 1);
         INSERT INTO host_bindings VALUES('claude', 'done', 's-2', 0, 1);",
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for n in 0..messages {
        let learner = n % 2 == 0;
        tx.execute(
            "INSERT INTO learning_events(event_id, session_id, host_kind, host_thread_id, external_event_key, speaker,
                                         kind, origin, text, metadata_json, occurred_at_ms, captured_at_ms, processing)
             VALUES(?1, 's-1', 'claude', 'conv', ?2, ?3, ?4, 'host_observed', ?5, ?6, ?7, ?8, ?9)",
            rusqlite::params![
                format!("e-{n}"),
                format!("native:{n}"),
                if learner { "learner" } else { "tutor" },
                if learner { "message" } else { "delivery" },
                format!("message {n}: −b is not +b, π ≠ 3\n{}", "long ".repeat(n % 97)),
                if learner {
                    r#"{"said": {"confidence": "sure"}, "attachments": ["a.png"]}"#
                } else {
                    r#"{"delivery":"observed"}"#
                },
                (n % 3 == 0).then_some(1_000 + n as i64),
                1_000 + n as i64,
                match (learner, n) {
                    (false, _) => "not_applicable",
                    (true, 0) => "processed",
                    (true, 2) => "no_change",
                    _ => "pending",
                }
            ],
        )
        .unwrap();
    }
    if version > 2 && messages > 0 {
        tx.execute_batch(
            "INSERT INTO observations(observation_id, session_id, kind, description, source_refs_json, created_at_ms)
               VALUES('o-1', 's-1', 'learner_work', 'Took b as 7.', '[]', 1600);",
        )
        .unwrap();
        for (n, mark) in ["right", "partly", "wrong"].into_iter().enumerate() {
            tx.execute(
                "INSERT INTO attempts(attempt_id, observation_id, response_event_id, session_id, question, paper,
                                      paper_question, label, label_key, mark, marks, out_of, help, confidence, cold,
                                      answered_at_ms, seconds, problem_kind, created_at_ms)
                 VALUES(?1, 'o-1', 'e-0', 's-1', 'What is b?', 'Midterm', '3', 'sign of b', 'sign of b', ?2, 1.5, 4,
                        'none', 'sure', 1, ?3, 40, 'reading', 1600)",
                rusqlite::params![format!("a-{n}"), mark, 1_000 + n as i64],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    path
}

type Then = (&'static str, Box<dyn FnOnce()>);

thread_local! {
    static THEN: RefCell<Option<Then>> = const { RefCell::new(None) };
}
const STOP_AT: &str = "MAGNESIUM_TEST_STOP_AT";
const MOVE_IN: &str = "MAGNESIUM_TEST_MOVE_IN";
const RUN_SQL_ON: &str = "MAGNESIUM_TEST_RUN_SQL_ON";
const SAYS: &str = "another program says: ";

pub(super) fn reached(step: &str) {
    let due = THEN.with(|then| then.borrow_mut().take_if(|(wanted, _)| *wanted == step));
    if let Some((_, act)) = due {
        act();
    }
    if std::env::var(STOP_AT).is_ok_and(|wanted| wanted == step) {
        println!("{SAYS}reached {step}");
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}

#[test]
fn as_another_program_move_the_store_in_the_folder_it_is_given() {
    let Ok(folder) = std::env::var(MOVE_IN) else {
        return;
    };
    let workspace = Workspace::discover(Path::new(&folder)).unwrap().unwrap();
    let (_, waiting) = store::open_and_say(&workspace).unwrap();
    println!("{SAYS}{}", waiting.unwrap_or_else(|| "moved".into()));
}

#[test]
fn as_an_older_program_run_the_sql_it_is_given() {
    let Ok(path) = std::env::var(RUN_SQL_ON) else {
        return;
    };
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_millis(50)).unwrap();
    println!("{SAYS}ready");
    for sql in std::io::stdin().lines() {
        match conn.execute_batch(&sql.unwrap()) {
            Ok(()) => println!("{SAYS}done"),
            Err(error) => println!("{SAYS}{error}"),
        }
    }
}

struct Program {
    child: Child,
    said: BufReader<ChildStdout>,
    stdin: Option<ChildStdin>,
}

impl Program {
    fn start(test: &str, variables: &[(&str, &std::ffi::OsStr)]) -> Self {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                &format!("record::old_store::tests::{test}"),
                "--nocapture",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        for (name, value) in variables {
            command.env(name, value);
        }
        let mut child = command.spawn().unwrap();
        Self {
            said: BufReader::new(child.stdout.take().unwrap()),
            stdin: child.stdin.take(),
            child,
        }
    }

    fn older(path: &Path) -> Self {
        let mut program = Self::start(
            "as_an_older_program_run_the_sql_it_is_given",
            &[(RUN_SQL_ON, path.as_os_str())],
        );
        assert_eq!(program.next(), "ready");
        program
    }

    fn moving(workspace: &Workspace, stop_at: &str) -> Self {
        let mut program = Self::start(
            "as_another_program_move_the_store_in_the_folder_it_is_given",
            &[
                (MOVE_IN, workspace.root().as_os_str()),
                (STOP_AT, stop_at.as_ref()),
            ],
        );
        assert_eq!(program.next(), format!("reached {stop_at}"));
        program
    }

    fn next(&mut self) -> String {
        loop {
            let mut line = String::new();
            assert!(self.said.read_line(&mut line).unwrap() > 0, "it ended");
            if let Some((_, said)) = line.split_once(SAYS) {
                return said.trim().to_owned();
            }
        }
    }

    fn run(&mut self, sql: &str) -> String {
        writeln!(self.stdin.as_mut().unwrap(), "{}", sql.replace('\n', " ")).unwrap();
        self.next()
    }

    fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    fn quit(mut self) {
        drop(self.stdin.take());
        self.child.wait().unwrap();
    }
}

fn insert(event: &str, captured_ms: i64) -> String {
    format!(
        "INSERT INTO learning_events(event_id, session_id, host_kind, host_thread_id, external_event_key, speaker,
                                     kind, origin, text, metadata_json, captured_at_ms, processing)
         VALUES('{event}', 's-1', 'claude', 'conv', 'native:{event}', 'learner', 'message', 'host_observed',
                'said as {event}', '{{}}', {captured_ms}, 'pending')"
    )
}

fn table(conn: &Connection, sql: &str) -> Vec<Vec<Value>> {
    let mut statement = conn.prepare(sql).unwrap();
    let width = statement.column_count();
    statement
        .query_map([], |r| (0..width).map(|at| r.get(at)).collect())
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn old_messages(conn: &Connection) -> Vec<Vec<Value>> {
    table(
        conn,
        "SELECT event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text, metadata_json,
                occurred_at_ms, captured_at_ms FROM learning_events ORDER BY event_no",
    )
}

fn kept_messages(conn: &Connection) -> Vec<Vec<Value>> {
    table(
        conn,
        "SELECT event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text, metadata,
                occurred_ms, captured_ms FROM messages ORDER BY message_no",
    )
}

fn backups(workspace: &Workspace) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(workspace.control().join("backups"))
        .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn receipts(conn: &Connection) -> Vec<(String, i64, i64, String)> {
    conn.prepare(
        "SELECT outcome, messages, answers, kept_as FROM earlier_stores ORDER BY import_no",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn host() -> HostContext {
    HostContext {
        host_kind: "claude".into(),
        host_thread_id: "conv".into(),
    }
}

fn say(workspace: &Workspace, key: &str, at_ms: i64) -> Result<String, String> {
    crate::record::open_lesson(workspace, &host())?;
    crate::record::keep_prompt(
        workspace,
        &host(),
        &NewMessage {
            key: key.into(),
            speaker: Speaker::Learner,
            kind: MESSAGE.into(),
            text: format!("said as {key}"),
            metadata: Default::default(),
        },
        at_ms,
    )
}

fn beside_it(path: &Path) -> Vec<PathBuf> {
    ["-wal", "-shm", "-journal"]
        .into_iter()
        .map(|suffix| beside(path, suffix))
        .filter(|path| path.exists())
        .collect()
}

fn on_its_own(kept: &Path) -> Connection {
    let alone = kept
        .ancestors()
        .nth(3)
        .unwrap()
        .join(crate::ids::new_id("alone").unwrap());
    std::fs::copy(kept, &alone).unwrap();
    let conn = Connection::open_with_flags(&alone, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let whole: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(whole, "ok");
    assert!(beside_it(&alone).is_empty());
    conn
}

fn brought_in_whole(workspace: &Workspace, before: &[Vec<Value>]) -> store::Record {
    let (conn, waiting) = store::open_and_say(workspace).unwrap();
    assert_eq!(waiting, None);
    let path = old_store::path(workspace);
    assert!(!path.exists());
    assert!(beside_it(&path).is_empty());
    assert!(!workspace.control().join(TRIAL).exists());
    let receipts = receipts(&conn);
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert_eq!(receipts[0].0, "whole");
    assert_eq!(receipts[0].1, before.len() as i64);
    let kept = backups(workspace);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].ends_with(&receipts[0].3));
    assert_eq!(kept_messages(&conn), before);
    let alone = on_its_own(&kept[0]);
    assert_eq!(old_messages(&alone), before);
    let digest: String = conn
        .query_row("SELECT digest FROM earlier_stores", [], |r| r.get(0))
        .unwrap();
    assert_eq!(read(&held(alone)).unwrap().digest(), digest);
    conn
}

fn held(conn: Connection) -> Old {
    Old {
        conn: Some(conn),
        broken: None,
    }
}

fn nothing_changed(workspace: &Workspace, before: &[Vec<Value>]) {
    let conn = Connection::open(store::path(workspace)).unwrap();
    for table in ["messages", "earlier_stores", "earlier_lessons", "threads"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
    let path = old_store::path(workspace);
    assert_eq!(old_messages(&Connection::open(&path).unwrap()), before);
    assert!(backups(workspace).is_empty());
    assert!(!workspace.control().join(TRIAL).exists());
}

#[test]
fn every_message_and_mark_of_every_old_version_is_copied_field_by_field_and_the_file_set_aside() {
    for (version, _) in SCHEMAS {
        let (root, workspace) = folder("old-store-whole");
        let path = seed(&workspace, version, 300);
        let before = old_messages(&Connection::open(&path).unwrap());
        assert_eq!(before.len(), 300);
        let conn = brought_in_whole(&workspace, &before);
        let answers = table(
            &conn,
            "SELECT answer, mark, marks, out_of, question, paper, learner_event, observation, session
               FROM earlier_answers ORDER BY answered_ms",
        );
        assert_eq!(answers.len(), if version > 2 { 3 } else { 0 }, "{version}");
        if let Some(first) = answers.first() {
            assert_eq!(first[0], Value::Text("a-0".into()));
            assert_eq!(first[2], Value::Real(1.5));
            assert_eq!(first[6], Value::Text("e-0".into()));
        }
        assert_eq!(
            table(
                &conn,
                "SELECT event_id, outcome FROM earlier_handled WHERE outcome <> 'moved' ORDER BY event_id"
            ),
            [
                ["e-0", "processed"].map(|v| Value::Text(v.into())).to_vec(),
                [&format!("e-{HANDLED}"), "no_change"]
                    .map(|v| Value::Text(v.into()))
                    .to_vec()
            ]
        );
        let handled: i64 = conn
            .query_row("SELECT count(*) FROM earlier_handled", [], |r| r.get(0))
            .unwrap();
        assert_eq!(handled, 300);
        assert!(log::waiting(&conn, &host()).unwrap().is_empty());
        assert!(log::lesson_open(&conn, &host()).unwrap());
        assert!(
            !log::lesson_open(
                &conn,
                &HostContext {
                    host_thread_id: "done".into(),
                    ..host()
                }
            )
            .unwrap()
        );
        drop(conn);
        let again = brought_in_whole(&workspace, &before);
        drop(again);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn messages_kept_by_a_newer_build_first_keep_their_place_after_the_older_ones() {
    let (root, workspace) = folder("old-store-order");
    say(&workspace, "native:0", 50_000).unwrap();
    say(&workspace, "later", 50_001).unwrap();
    seed(&workspace, 5, 4);
    let conn = store::open(&workspace).unwrap();
    let order: Vec<(String, String)> = conn
        .prepare("SELECT external_event_key, text FROM messages ORDER BY message_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        order
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        [
            "native:0#e-0",
            "native:1",
            "native:2",
            "native:3",
            "native:0",
            "later"
        ],
        "one key, two messages: both are kept"
    );
    assert_eq!(order[4].1, "said as native:0");
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Plain,
    Logged,
    LogNotFoldedIn,
    StoppedMidWrite,
}

const SHAPES: [Shape; 4] = [
    Shape::Plain,
    Shape::Logged,
    Shape::LogNotFoldedIn,
    Shape::StoppedMidWrite,
];

fn shaped(workspace: &Workspace, shape: Shape, messages: usize) -> (PathBuf, Vec<Vec<Value>>) {
    let path = seed(workspace, 5, messages);
    let log_mode = || {
        Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
            .unwrap()
    };
    match shape {
        Shape::Plain => {}
        Shape::Logged => {
            log_mode();
            assert!(beside_it(&path).is_empty());
        }
        Shape::LogNotFoldedIn => {
            log_mode();
            let mut older = Program::older(&path);
            assert_eq!(older.run("PRAGMA wal_autocheckpoint=0"), "done");
            for n in 0..40 {
                assert_eq!(older.run(&insert(&format!("w-{n}"), 5_000 + n)), "done");
            }
            older.kill();
            assert!(std::fs::metadata(beside(&path, "-wal")).unwrap().len() > 0);
            let main = std::fs::read(&path).unwrap();
            assert!(
                !main.windows(12).any(|found| found == b"said as w-39"),
                "the newest message is in the log alone"
            );
        }
        Shape::StoppedMidWrite => {
            let mut older = Program::older(&path);
            assert_eq!(older.run("PRAGMA cache_size=1; BEGIN IMMEDIATE"), "done");
            for n in 0..60 {
                assert_eq!(older.run(&insert(&format!("never-{n}"), 5_000 + n)), "done");
            }
            older.kill();
            assert!(std::fs::metadata(beside(&path, "-journal")).unwrap().len() > 0);
        }
    }
    let copy = workspace.root().join("as-it-was.sqlite");
    for suffix in ["", "-wal", "-journal"] {
        let _ = std::fs::copy(beside(&path, suffix), beside(&copy, suffix));
    }
    let before = old_messages(&Connection::open(&copy).unwrap());
    assert_eq!(
        before.len(),
        messages
            + if shape == Shape::LogNotFoldedIn {
                40
            } else {
                0
            }
    );
    (path, before)
}

#[test]
fn a_move_killed_at_any_step_ends_with_every_message_kept_once_and_the_file_whole() {
    for shape in SHAPES {
        for step in ["held", "read", "copied", "committed", "beside", "moved"] {
            let told = format!("{shape:?} stopped at {step}");
            let (root, workspace) = folder("old-store-killed");
            drop(store::open(&workspace).unwrap());
            let (path, before) = shaped(&workspace, shape, 60);
            let moving = Program::moving(&workspace, step);
            if step != "moved" {
                let mut older = Program::older(&path);
                let refused = older.run(&insert("too-late", 9_000));
                assert!(refused.contains("locked"), "{told}: {refused}");
                older.quit();
                assert!(beside_it(&path).is_empty(), "{told}");
            }
            moving.kill();
            match step {
                "held" | "read" | "copied" => nothing_changed(&workspace, &before),
                "committed" | "beside" => {
                    assert_eq!(
                        old_messages(&Connection::open(&path).unwrap()),
                        before,
                        "{told}"
                    );
                    assert!(backups(&workspace).is_empty(), "{told}");
                }
                _ => {
                    assert!(!path.exists(), "{told}");
                    assert_eq!(old_messages(&on_its_own(&backups(&workspace)[0])), before);
                }
            }
            drop(brought_in_whole(&workspace, &before));
            drop(brought_in_whole(&workspace, &before));
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[test]
fn a_move_stopped_after_its_copy_takes_what_an_older_program_wrote_before_the_next_try() {
    let (root, workspace) = folder("old-store-written-between");
    let (path, before) = shaped(&workspace, Shape::LogNotFoldedIn, 20);
    Program::moving(&workspace, "committed").kill();
    let mut older = Program::older(&path);
    assert_eq!(older.run(&insert("between", 9_000)), "done");
    older.quit();
    let conn = store::open(&workspace).unwrap();
    let kept = kept_messages(&conn);
    assert_eq!(kept.len(), before.len() + 1);
    let found = receipts(&conn);
    assert_eq!(found.last().unwrap().1, before.len() as i64 + 1);
    assert!(!path.exists());
    let files = backups(&workspace);
    assert_eq!(files.len(), 1);
    assert!(files[0].ends_with(&found.last().unwrap().3));
    assert_eq!(old_messages(&on_its_own(&files[0])).len(), before.len() + 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_an_older_program_has_open_is_left_until_it_quits_and_nothing_it_writes_is_lost() {
    for (shape, holds, then) in [
        (
            Shape::LogNotFoldedIn,
            "SELECT count(*) FROM learning_events",
            "",
        ),
        (
            Shape::LogNotFoldedIn,
            "BEGIN; SELECT count(*) FROM learning_events",
            "COMMIT",
        ),
        (Shape::LogNotFoldedIn, "BEGIN IMMEDIATE", "COMMIT"),
        (
            Shape::Plain,
            "BEGIN; SELECT count(*) FROM learning_events",
            "COMMIT",
        ),
        (Shape::Plain, "BEGIN IMMEDIATE", "COMMIT"),
    ] {
        let told = format!("{shape:?}, {holds}");
        let (root, workspace) = folder("old-store-open-elsewhere");
        let (path, before) = shaped(&workspace, shape, 20);
        let mut older = Program::older(&path);
        assert_eq!(older.run(holds), "done", "{told}");
        if holds.starts_with("BEGIN;") && shape == Shape::LogNotFoldedIn {
            let mut another = Program::older(&path);
            assert_eq!(another.run(&insert("while-read", 8_000)), "done", "{told}");
            another.quit();
        }
        let asked = Instant::now();
        let (conn, waiting) = store::open_and_say(&workspace).unwrap();
        assert_eq!(waiting.as_deref(), Some(IN_USE), "{told}");
        assert!(asked.elapsed() < Duration::from_secs(2), "{told}");
        assert!(kept_messages(&conn).is_empty(), "{told}");
        drop(conn);
        assert!(path.exists(), "{told}");
        assert!(backups(&workspace).is_empty(), "{told}");
        assert_eq!(older.run(then), "done", "{told}");
        assert_eq!(older.run(&insert("last-words", 9_000)), "done", "{told}");
        older.quit();
        let whole = old_messages(&Connection::open(&path).unwrap());
        assert!(whole.len() > before.len(), "{told}");
        assert_eq!(whole.last().unwrap()[0], Value::Text("last-words".into()));
        drop(brought_in_whole(&workspace, &whole));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn an_older_program_that_kept_the_moved_file_open_can_write_nothing_more_to_it() {
    let (root, workspace) = folder("old-store-idle");
    let (path, before) = shaped(&workspace, Shape::Plain, 20);
    let mut older = Program::older(&path);
    assert_eq!(older.run("SELECT count(*) FROM learning_events"), "done");
    drop(brought_in_whole(&workspace, &before));
    for sql in [&insert("too-late", 9_000), "PRAGMA journal_mode=WAL"] {
        let refused = older.run(sql);
        assert!(refused.contains("readonly"), "{refused}");
    }
    older.quit();
    drop(brought_in_whole(&workspace, &before));
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_file_put_in_the_olds_place_while_it_was_being_opened_is_read_itself() {
    let (root, workspace) = folder("old-store-swapped");
    let path = seed(&workspace, 5, 12);
    let away = workspace.root().join("away.sqlite");
    std::fs::rename(&path, &away).unwrap();
    seed(&workspace, 5, 3);
    let newer = workspace.root().join("newer.sqlite");
    std::fs::rename(&path, &newer).unwrap();
    std::fs::rename(&away, &path).unwrap();
    let before = old_messages(&Connection::open(&newer).unwrap());
    THEN.with(|then| {
        let (path, away, newer) = (path.clone(), away.clone(), newer.clone());
        *then.borrow_mut() = Some((
            "opened",
            Box::new(move || {
                std::fs::rename(&path, &away).unwrap();
                std::fs::rename(&newer, &path).unwrap();
            }),
        ));
    });
    drop(brought_in_whole(&workspace, &before));
    assert_eq!(old_messages(&Connection::open(&away).unwrap()).len(), 12);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_backups_folder_that_is_linked_or_in_the_way_leaves_everything_as_it_was() {
    for linked in [true, false] {
        let (root, workspace) = folder("old-store-no-room");
        let (_, before) = shaped(&workspace, Shape::LogNotFoldedIn, 12);
        let backups = workspace.control().join("backups");
        let outside = workspace.root().join("outside");
        std::fs::create_dir(&outside).unwrap();
        if linked {
            std::os::unix::fs::symlink(&outside, &backups).unwrap();
        } else {
            std::fs::write(&backups, b"in the way").unwrap();
        }
        let (conn, waiting) = store::open_and_say(&workspace).unwrap();
        drop(conn);
        assert!(
            waiting
                .as_deref()
                .is_some_and(|why| why.contains("cannot take it")),
            "{waiting:?}"
        );
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
        std::fs::remove_file(&backups).unwrap();
        nothing_changed(&workspace, &before);
        drop(brought_in_whole(&workspace, &before));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn a_full_disk_copies_nothing_leaves_the_file_and_is_tried_again() {
    let (root, workspace) = folder("old-store-full");
    let mut conn = store::open(&workspace).unwrap();
    let path = seed(&workspace, 5, 900);
    let before = old_messages(&Connection::open(&path).unwrap());
    let pages: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    conn.query_row(&format!("PRAGMA max_page_count = {}", pages + 8), [], |r| {
        r.get::<_, i64>(0)
    })
    .unwrap();
    let waiting = old_store::bring_in(&workspace, &mut conn, 1).unwrap();
    assert!(
        waiting.as_deref().is_some_and(|why| why.contains("full")),
        "{waiting:?}"
    );
    assert_eq!(kept_messages(&conn).len(), 0);
    assert!(receipts(&conn).is_empty());
    assert!(path.exists());
    drop(conn);
    drop(brought_in_whole(&workspace, &before));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_another_program_is_writing_waits_and_the_lesson_goes_on() {
    let (root, workspace) = folder("old-store-busy");
    let path = seed(&workspace, 5, 20);
    let before = old_messages(&Connection::open(&path).unwrap());
    let writing = Connection::open(&path).unwrap();
    writing.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
    assert_eq!(waiting.as_deref(), Some(IN_USE));
    drop(conn);
    let event = say(&workspace, "meanwhile", 9_000_000).unwrap();
    assert!(path.exists());
    writing.execute_batch("ROLLBACK").unwrap();
    drop(writing);
    let conn = store::open(&workspace).unwrap();
    let mut kept = kept_messages(&conn);
    assert_eq!(kept.pop().unwrap()[0], Value::Text(event));
    assert_eq!(kept, before);
    assert!(!path.exists());
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_opener_waits_while_another_program_is_first_to_make_the_record() {
    let (root, workspace) = folder("record-being-made");
    let path = store::path(&workspace);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let first = Connection::open(&path).unwrap();
    first
        .execute_batch("BEGIN IMMEDIATE; CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;")
        .unwrap();
    let opened = std::thread::scope(|scope| {
        let waits = scope.spawn(|| store::open(&workspace).map(drop));
        std::thread::sleep(std::time::Duration::from_millis(300));
        first.execute_batch("ROLLBACK").unwrap();
        waits.join().unwrap()
    });
    assert_eq!(opened, Ok(()));
    drop(first);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn many_opens_at_once_import_one_time_and_all_see_the_result() {
    let (root, workspace) = folder("old-store-at-once");
    let path = seed(&workspace, 5, 400);
    let before = old_messages(&Connection::open(&path).unwrap());
    let seen: Vec<(usize, Option<String>)> = std::thread::scope(|scope| {
        let opening: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
                    (kept_messages(&conn).len(), waiting)
                })
            })
            .collect();
        opening.into_iter().map(|o| o.join().unwrap()).collect()
    });
    assert!(
        seen.iter()
            .all(|(messages, waiting)| *messages == 400 || waiting.is_some()),
        "{seen:?}"
    );
    drop(brought_in_whole(&workspace, &before));
    std::fs::remove_dir_all(root).unwrap();
}

fn break_the_middle(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let pages = bytes.len() / 4096;
    for page in (pages / 2)..(pages / 2 + 3) {
        bytes[page * 4096..page * 4096 + 64].fill(0xFF);
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn a_damaged_store_gives_every_message_that_can_still_be_read_and_never_blocks_a_lesson() {
    let (root, workspace) = folder("old-store-damaged");
    let path = seed(&workspace, 5, 2_000);
    let before = old_messages(&Connection::open(&path).unwrap());
    break_the_middle(&path);
    let broken = std::fs::read(&path).unwrap();
    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
    assert_eq!(waiting, None);
    let kept = kept_messages(&conn);
    assert!(kept.len() > 1_000, "{} of 2000", kept.len());
    assert!(kept.len() < 2_000, "the damage was meant to reach messages");
    assert!(kept.iter().all(|row| before.contains(row)));
    let receipts = receipts(&conn);
    assert_eq!(receipts[0].0, "part");
    assert_eq!(receipts[0].1, kept.len() as i64);
    assert_eq!(std::fs::read(&backups(&workspace)[0]).unwrap(), broken);
    drop(conn);
    say(&workspace, "after", 9_000_000).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_damaged_file_and_its_log_are_kept_together_wherever_the_move_was_stopped() {
    let log = [9u8; 5_000];
    for main in [vec![7u8; 9_000], Vec::new()] {
        for step in ["read", "committed", "beside", "moved", "never"] {
            let told = format!("{} bytes, {step}", main.len());
            let (root, workspace) = folder("old-store-damaged-log");
            let path = old_store::path(&workspace);
            std::fs::write(&path, &main).unwrap();
            std::fs::write(beside(&path, "-wal"), log).unwrap();
            if step != "never" {
                Program::moving(&workspace, step).kill();
            }
            let (conn, waiting) = store::open_and_say(&workspace).unwrap();
            assert_eq!(waiting, None, "{told}");
            let found = receipts(&conn);
            assert_eq!(found.len(), 1, "{told}");
            assert_eq!(found[0].0, "nothing", "{told}");
            let kept = workspace.control().join("backups").join(&found[0].3);
            assert_eq!(
                backups(&workspace),
                [kept.clone(), beside(&kept, "-wal")],
                "{told}"
            );
            assert_eq!(std::fs::read(&kept).unwrap(), main, "{told}");
            assert_eq!(std::fs::read(beside(&kept, "-wal")).unwrap(), log);
            assert!(!path.exists(), "{told}");
            if step != "moved" {
                assert!(beside_it(&path).is_empty(), "{told}");
            }
            drop(conn);
            seed(&workspace, 5, 3);
            let conn = store::open(&workspace).unwrap();
            assert_eq!(kept_messages(&conn).len(), 3, "{told}");
            drop(conn);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[test]
fn one_message_whose_bytes_were_damaged_does_not_hold_back_the_others() {
    let (root, workspace) = folder("old-store-one-bad-row");
    let path = seed(&workspace, 5, 30);
    let before = old_messages(&Connection::open(&path).unwrap());
    let mut bytes = std::fs::read(&path).unwrap();
    for (row, damage) in [("message 11:", 0xFF), (r#"{"delivery":"observed"}"#, b'x')] {
        let at = bytes
            .windows(row.len())
            .enumerate()
            .rfind(|(_, found)| *found == row.as_bytes())
            .unwrap()
            .0;
        bytes[at] = damage;
    }
    std::fs::write(&path, &bytes).unwrap();
    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
    assert_eq!(waiting, None);
    let kept = kept_messages(&conn);
    assert_eq!(kept.len(), 28);
    assert!(kept.iter().all(|row| before.contains(row)));
    let (outcome, why): (String, String) = conn
        .query_row("SELECT outcome, why FROM earlier_stores", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(outcome, "part");
    assert!(why.contains("damaged were left out: 1"), "{why}");
    assert!(why.contains("1 earlier message or mark could not be brought in and is kept only in the set-aside file"), "{why}");
    assert_eq!(std::fs::read(&backups(&workspace)[0]).unwrap(), bytes);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

fn waits_in(conn: &Connection) -> Vec<String> {
    log::waiting(conn, &host()).unwrap()
}

#[test]
fn nothing_brought_in_from_the_old_file_waits_for_a_turn_even_after_a_second_move() {
    let (root, workspace) = folder("old-store-dealt-with");
    let path = seed(&workspace, 5, 200);
    let learner: i64 = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM learning_events WHERE speaker = 'learner' AND processing = 'pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(learner, 98);
    let conn = store::open(&workspace).unwrap();
    let (lessons, turns): (i64, i64) = conn
        .query_row(
            "SELECT (SELECT count(*) FROM earlier_lessons WHERE thread = 'claude:conv'),
                    (SELECT count(*) FROM turns)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((lessons, turns), (1, 0));
    assert!(waits_in(&conn).is_empty(), "{:?}", waits_in(&conn).len());
    drop(conn);
    let after = say(&workspace, "after", 50_000).unwrap();
    let conn = store::open(&workspace).unwrap();
    assert_eq!(waits_in(&conn), std::slice::from_ref(&after));
    drop(conn);
    super::super::turn::commit(
        &workspace,
        &host(),
        serde_json::from_value(serde_json::json!({"message": "talk"})).unwrap(),
        60_000,
    )
    .unwrap();
    let conn = store::open(&workspace).unwrap();
    let taken: String = conn
        .query_row(
            "SELECT learner_event FROM turns WHERE thread = 'claude:conv'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(taken, after);
    assert!(
        log::waiting_before(&conn, &host(), &after)
            .unwrap()
            .is_empty()
    );
    assert!(waits_in(&conn).is_empty());
    drop(conn);
    let again = seed(&workspace, 5, 0);
    Connection::open(&again)
        .unwrap()
        .execute_batch(&insert("late-1", 70_000))
        .unwrap();
    let conn = store::open(&workspace).unwrap();
    assert_eq!(receipts(&conn).len(), 2);
    assert!(waits_in(&conn).is_empty());
    drop(conn);
    let next = say(&workspace, "next", 80_000).unwrap();
    let conn = store::open(&workspace).unwrap();
    assert_eq!(waits_in(&conn), [next]);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_message_whose_mark_the_record_refuses_is_left_out_and_named_and_never_waits() {
    let (root, workspace) = folder("old-store-mark-refused");
    drop(store::open(&workspace).unwrap());
    Connection::open(store::path(&workspace))
        .unwrap()
        .execute_batch(
            "DROP TRIGGER earlier_handled_kept;
             DROP TRIGGER earlier_handled_written_once;
             DROP TABLE earlier_handled;
             CREATE TABLE earlier_handled(
               event_id TEXT PRIMARY KEY REFERENCES messages(event_id),
               outcome TEXT NOT NULL CHECK (outcome IN ('processed','no_change')),
               request TEXT
             ) STRICT;",
        )
        .unwrap();
    seed(&workspace, 5, 6);
    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
    assert_eq!(waiting, None);
    assert!(waits_in(&conn).is_empty(), "{:?}", waits_in(&conn));
    let kept: Vec<Value> = kept_messages(&conn)
        .into_iter()
        .map(|row| row[0].clone())
        .collect();
    assert_eq!(kept, [Value::Text("e-0".into()), Value::Text("e-2".into())]);
    let (outcome, why): (String, String) = conn
        .query_row("SELECT outcome, why FROM earlier_stores", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(outcome, "part");
    assert!(why.ends_with("4 earlier messages or marks could not be brought in and are kept only in the set-aside file: e-1, e-3, e-4, e-5"), "{why}");
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_row_the_record_refuses_is_left_out_and_named_and_the_rest_is_moved() {
    let (root, workspace) = folder("old-store-refused-row");
    let path = seed(&workspace, 5, 30);
    let old = Connection::open(&path).unwrap();
    old.execute_batch(
        "PRAGMA ignore_check_constraints = ON;
         UPDATE learning_events SET speaker = 'narrator' WHERE event_id = 'e-7';
         UPDATE attempts SET mark = 'excellent' WHERE attempt_id = 'a-1';",
    )
    .unwrap();
    let before = old_messages(&old);
    drop(old);
    let (conn, waiting) = store::open_and_say(&workspace).unwrap();
    assert_eq!(waiting, None);
    assert!(!path.exists());
    let kept = kept_messages(&conn);
    let refused = Value::Text("e-7".into());
    assert_eq!(
        kept,
        before
            .iter()
            .filter(|row| row[0] != refused)
            .cloned()
            .collect::<Vec<_>>()
    );
    let answers = table(&conn, "SELECT answer FROM earlier_answers ORDER BY answer");
    assert_eq!(
        answers,
        [["a-0"], ["a-2"]].map(|row| row.map(|v| Value::Text(v.into())).to_vec())
    );
    let (outcome, messages, answers, why): (String, i64, i64, String) = conn
        .query_row(
            "SELECT outcome, messages, answers, why FROM earlier_stores",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((outcome.as_str(), messages, answers), ("part", 29, 2));
    assert!(why.contains("e-7") && why.contains("a-1"), "{why}");
    assert_eq!(backups(&workspace).len(), 1);
    drop(conn);
    say(&workspace, "after", 9_000_000).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_with_nothing_to_read_is_set_aside_and_said() {
    type Make = fn(&Path);
    let cases: [(&str, Make, &str); 3] = [
        ("empty", |path| std::fs::write(path, b"").unwrap(), "empty"),
        (
            "not-a-database",
            |path| std::fs::write(path, vec![7u8; 9_000]).unwrap(),
            "damaged",
        ),
        (
            "before-version-2",
            |path| {
                Connection::open(path)
                    .unwrap()
                    .execute_batch(
                        "CREATE TABLE learner_records(id TEXT); INSERT INTO learner_records VALUES('x');",
                    )
                    .unwrap()
            },
            "not a store this version knows",
        ),
    ];
    for (name, make, why) in cases {
        let (root, workspace) = folder("old-store-nothing");
        let path = old_store::path(&workspace);
        make(&path);
        let bytes = std::fs::read(&path).unwrap();
        let (conn, waiting) = store::open_and_say(&workspace).unwrap();
        assert_eq!(waiting, None, "{name}");
        let said: (String, String) = conn
            .query_row("SELECT outcome, why FROM earlier_stores", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(said.0, "nothing", "{name}");
        assert!(said.1.contains(why), "{name}: {}", said.1);
        assert!(!path.exists(), "{name}");
        assert_eq!(
            std::fs::read(&backups(&workspace)[0]).unwrap(),
            bytes,
            "{name}"
        );
        drop(conn);
        say(&workspace, "after", 9).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn an_empty_store_an_older_build_made_later_is_set_aside_beside_the_first() {
    let (root, workspace) = folder("old-store-again");
    seed(&workspace, 5, 10);
    drop(store::open(&workspace).unwrap());
    seed(&workspace, 5, 0);
    let conn = store::open(&workspace).unwrap();
    assert_eq!(kept_messages(&conn).len(), 10);
    let found = receipts(&conn);
    assert_eq!(
        found
            .iter()
            .map(|r| (r.0.as_str(), r.1))
            .collect::<Vec<_>>(),
        [("whole", 10), ("whole", 0)]
    );
    assert_eq!(backups(&workspace).len(), 2);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_of_another_folder_is_refused_and_left_where_it_is() {
    let (root, workspace) = folder("old-store-owner");
    let path = seed(&workspace, 5, 5);
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE workspace_meta SET workspace_id = 'another'", [])
        .unwrap();
    let refused = store::open(&workspace).unwrap_err();
    assert!(refused.contains("workspace_mismatch"), "{refused}");
    assert!(path.exists());
    assert!(backups(&workspace).is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_linked_store_is_refused_and_nothing_outside_the_folder_is_touched() {
    use std::os::unix::fs::symlink;
    for suffix in ["", "-wal", "-journal"] {
        let (root, workspace) = folder("old-store-linked");
        let path = seed(&workspace, 5, 5);
        let outside = root.join("outside.sqlite");
        let linked = PathBuf::from(format!("{}{suffix}", path.display()));
        if suffix.is_empty() {
            std::fs::rename(&path, &outside).unwrap();
        } else {
            std::fs::write(&outside, b"someone else's").unwrap();
        }
        let before = std::fs::read(&outside).unwrap();
        symlink(&outside, &linked).unwrap();
        assert!(store::open(&workspace).is_err(), "{suffix:?}");
        assert!(store::open_read(&workspace).is_err(), "{suffix:?}");
        assert_eq!(std::fs::read(&outside).unwrap(), before);
        assert!(backups(&workspace).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_file_or_folder_that_cannot_be_written_loses_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let set = |path: &Path, mode: u32| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let (root, workspace) = folder("old-store-read-only");
    let path = seed(&workspace, 5, 30);
    let before = old_messages(&Connection::open(&path).unwrap());
    let bytes = std::fs::read(&path).unwrap();
    set(workspace.control(), 0o500);
    let writable = std::fs::write(workspace.control().join("probe"), b"").is_ok();
    if !writable {
        assert!(store::open(&workspace).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    set(workspace.control(), 0o700);
    set(&path, 0o400);
    drop(brought_in_whole(&workspace, &before));
    set(&backups(&workspace)[0], 0o600);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_was_brought_in_is_never_edited_or_deleted() {
    let (root, workspace) = folder("old-store-kept");
    seed(&workspace, 5, 4);
    let conn = store::open(&workspace).unwrap();
    for table in [
        "messages",
        "earlier_answers",
        "earlier_handled",
        "earlier_lessons",
        "earlier_stores",
    ] {
        conn.execute(&format!("DELETE FROM {table}"), [])
            .unwrap_err();
        conn.execute(&format!("UPDATE {table} SET rowid = rowid + 100"), [])
            .unwrap_err();
    }
    let again = log::capture(
        &conn,
        &host(),
        &NewMessage {
            key: "native:1".into(),
            speaker: Speaker::Tutor,
            kind: "delivery".into(),
            text: "changed".into(),
            metadata: Default::default(),
        },
        Origin::HostObserved,
        9,
    );
    assert!(again.unwrap_err().contains("event_key_conflict"));
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}
