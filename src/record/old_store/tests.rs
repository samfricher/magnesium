use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::types::Value;

use super::super::log_tests::folder;
use super::super::{log, old_store, store};
use super::{Trouble, keep, read};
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

fn brought_in_whole(workspace: &Workspace, before: &[Vec<Value>]) -> Connection {
    let conn = store::open(workspace).unwrap();
    assert!(!old_store::path(workspace).exists());
    let receipts = receipts(&conn);
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert_eq!(receipts[0].0, "whole");
    assert_eq!(receipts[0].1, before.len() as i64);
    let kept = backups(workspace);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].ends_with(&receipts[0].3));
    assert_eq!(kept_messages(&conn), before);
    assert_eq!(old_messages(&Connection::open(&kept[0]).unwrap()), before);
    conn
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
                "SELECT event_id, outcome FROM earlier_handled ORDER BY event_id"
            ),
            [
                ["e-0", "processed"].map(|v| Value::Text(v.into())).to_vec(),
                [&format!("e-{HANDLED}"), "no_change"]
                    .map(|v| Value::Text(v.into()))
                    .to_vec()
            ]
        );
        let waiting = log::waiting(&conn, &host()).unwrap();
        assert_eq!(waiting.len(), 148);
        assert_eq!(waiting[0], "e-298");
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

#[test]
fn an_import_stopped_after_the_copy_or_in_the_middle_of_the_move_ends_the_same() {
    for (step, moved) in [("copied", false), ("moving", true)] {
        let (root, workspace) = folder("old-store-stopped");
        let path = seed(&workspace, 5, 60);
        let before = old_messages(&Connection::open(&path).unwrap());
        let blocked = workspace.control().join("backups");
        std::fs::write(&blocked, b"in the way").unwrap();
        let (conn, waiting) = store::open_and_say(&workspace).unwrap();
        assert!(waiting.is_some(), "{step}");
        assert!(path.exists());
        assert_eq!(kept_messages(&conn), before, "the copy is already there");
        let kept_as = receipts(&conn)[0].3.clone();
        drop(conn);
        std::fs::remove_file(&blocked).unwrap();
        if moved {
            std::fs::create_dir(&blocked).unwrap();
            std::fs::write(blocked.join(format!("{kept_as}-wal")), b"").unwrap();
        }
        let conn = store::open(&workspace).unwrap();
        assert_eq!(kept_messages(&conn), before);
        assert_eq!(receipts(&conn).len(), 1);
        assert!(!path.exists());
        assert!(blocked.join(&kept_as).is_file());
        drop(conn);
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
    assert!(
        waiting.as_deref().is_some_and(|why| why.contains("locked")),
        "{waiting:?}"
    );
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

#[test]
fn an_opener_that_read_the_file_before_another_moved_it_writes_nothing() {
    for messages in [0, 12] {
        let (root, workspace) = folder("old-store-late");
        let path = seed(&workspace, 5, messages);
        let before = old_messages(&Connection::open(&path).unwrap());
        let late = Connection::open(&path).unwrap();
        let source = read(&workspace, Some(&late)).unwrap();
        drop(brought_in_whole(&workspace, &before));
        let mut conn = store::open(&workspace).unwrap();
        let written = keep(&mut conn, &workspace, &source, 9);
        assert!(matches!(written, Err(Trouble::Waiting(_))), "{written:?}");
        drop((late, conn));
        drop(brought_in_whole(&workspace, &before));
        std::fs::remove_dir_all(root).unwrap();
    }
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
