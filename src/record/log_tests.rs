use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;

use super::{log, store};
use crate::message::{
    Confidence, HostContext, KEY_BYTES, MESSAGE, Metadata, NewMessage, Origin, Speaker, TEXT_BYTES,
    WindowSaid,
};
use crate::workspace::Workspace;

fn host(thread: &str) -> HostContext {
    HostContext {
        host_kind: "claude".into(),
        host_thread_id: thread.into(),
    }
}

fn said(key: &str, text: &str) -> NewMessage {
    NewMessage {
        key: key.into(),
        speaker: Speaker::Learner,
        kind: MESSAGE.into(),
        text: text.into(),
        metadata: Metadata::default(),
    }
}

fn count(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
        .unwrap()
}

fn in_a_lesson() -> (Connection, HostContext) {
    let conn = store::in_memory().unwrap();
    let host = host("lesson");
    log::open_lesson(&conn, &host, 1).unwrap();
    (conn, host)
}

pub(super) fn folder(name: &str) -> (std::path::PathBuf, Workspace) {
    let root = std::env::temp_dir().join(crate::ids::new_id(name).unwrap());
    std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    std::fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        format!("schema_version = 1\nworkspace_id = \"{name}\"\n"),
    )
    .unwrap();
    let workspace = Workspace::discover(&root).unwrap().unwrap();
    (root, workspace)
}

#[test]
fn the_same_message_twice_is_one_row_and_the_same_key_never_takes_another_text() {
    let (conn, host) = in_a_lesson();
    let keep = |message: &NewMessage, origin| log::capture(&conn, &host, message, origin, 5);
    let first = keep(&said("k1", "b is 7"), Origin::HostObserved).unwrap();
    assert_eq!(
        keep(&said("k1", "b is 7"), Origin::HostObserved).unwrap(),
        first
    );
    for (message, origin) in [
        (said("k1", "b is 8"), Origin::HostObserved),
        (said("k1", "b is 7"), Origin::ModelReported),
    ] {
        let refused = keep(&message, origin).unwrap_err();
        assert!(refused.contains("event_key_conflict"), "{refused}");
    }
    let again = keep(&said("k2", "b is 7"), Origin::HostObserved).unwrap();
    assert_ne!(again, first);
    let reply = NewMessage {
        speaker: Speaker::Tutor,
        kind: crate::message::DELIVERY.into(),
        ..said("k1", "Yes.")
    };
    assert_ne!(keep(&reply, Origin::HostObserved).unwrap(), first);
    assert_eq!(count(&conn), 3);
    assert_eq!(log::text(&conn, &first).as_deref(), Some("b is 7"));
}

#[test]
fn nothing_is_kept_while_no_lesson_is_open_in_the_conversation() {
    let (conn, _) = in_a_lesson();
    let elsewhere = host("coding");
    let refused = log::capture(
        &conn,
        &elsewhere,
        &said("k", "private"),
        Origin::HostObserved,
        5,
    )
    .unwrap_err();
    assert_eq!(refused, log::INACTIVE);
    assert_eq!(count(&conn), 0);
    assert!(!log::lesson_open(&conn, &elsewhere).unwrap());
}

#[test]
fn a_message_is_never_edited_or_deleted() {
    let (conn, host) = in_a_lesson();
    let event = log::capture(&conn, &host, &said("k", "b is 7"), Origin::HostObserved, 5).unwrap();
    for change in [
        "UPDATE messages SET text = 'b is 8'",
        "UPDATE messages SET origin = 'model_reported'",
        "UPDATE messages SET captured_ms = 6",
        "DELETE FROM messages",
        "INSERT OR REPLACE INTO messages(message_no, event_id, host_kind, host_thread_id, external_event_key,
                                         speaker, kind, origin, text, metadata, captured_ms)
         SELECT message_no, 'other', host_kind, host_thread_id, 'other', speaker, kind, origin, 'b is 8', metadata, 5
           FROM messages",
    ] {
        conn.execute(change, []).unwrap_err();
    }
    assert_eq!(log::text(&conn, &event).as_deref(), Some("b is 7"));
    assert_eq!(count(&conn), 1);
}

#[test]
fn a_reported_message_cannot_carry_what_only_the_host_can_see() {
    let (conn, host) = in_a_lesson();
    let chosen = NewMessage {
        metadata: Metadata {
            said: Some(WindowSaid {
                confidence: Some(Confidence::Sure),
                ..Default::default()
            }),
            ..Default::default()
        },
        ..said("k", "b is 7")
    };
    let refused = log::capture(&conn, &host, &chosen, Origin::ModelReported, 5).unwrap_err();
    assert!(refused.contains("invalid_message"), "{refused}");
    assert_eq!(count(&conn), 0);
    let event = log::capture(&conn, &host, &chosen, Origin::HostObserved, 5).unwrap();
    assert_eq!(log::metadata(&conn, &event), Some(chosen.metadata));
    assert!(!log::reported(&conn, &event).unwrap());
}

#[test]
fn a_message_over_its_size_limit_is_refused_whole() {
    let (conn, host) = in_a_lesson();
    let keep = |message: NewMessage| log::capture(&conn, &host, &message, Origin::HostObserved, 5);
    keep(said("k", &"x".repeat(TEXT_BYTES))).unwrap();
    for message in [
        said("long", &"x".repeat(TEXT_BYTES + 1)),
        said(&"k".repeat(KEY_BYTES + 1), "b"),
    ] {
        let refused = keep(message).unwrap_err();
        assert!(refused.contains("field_too_large"), "{refused}");
    }
    assert_eq!(count(&conn), 1);
}

#[test]
fn a_message_waits_until_a_turn_uses_it_or_a_later_one() {
    let (mut conn, host) = in_a_lesson();
    let other = self::host("other");
    log::open_lesson(&conn, &other, 1).unwrap();
    let keep = |conn: &Connection, host: &HostContext, key: &str| {
        log::capture(conn, host, &said(key, key), Origin::HostObserved, 5).unwrap()
    };
    let first = keep(&conn, &host, "k1");
    let second = keep(&conn, &host, "k2");
    let elsewhere = keep(&conn, &other, "k1");
    assert_eq!(log::waiting(&conn, &host).unwrap(), [second.clone(), first]);
    let request: super::TurnRequest = serde_json::from_value(json!({"message": "talk"})).unwrap();
    super::turn::write(
        &mut conn,
        "claude:lesson",
        &super::turn::checked(&request).unwrap(),
        super::turn::Row::New {
            id: &crate::ids::TurnId::parse("t1").unwrap(),
            target: None,
            learner_event: Some(&second),
            reported: false,
        },
        Default::default(),
        9,
    )
    .unwrap();
    assert!(log::waiting(&conn, &host).unwrap().is_empty());
    let third = keep(&conn, &host, "k3");
    assert_eq!(log::waiting(&conn, &host).unwrap(), [third]);
    assert_eq!(log::waiting(&conn, &other).unwrap(), [elsewhere]);
}

#[test]
fn a_message_sent_while_another_connection_writes_waits_for_it_and_is_kept() {
    let (root, workspace) = folder("log-busy");
    let host = host("lesson");
    super::open_lesson(&workspace, &host).unwrap();
    let writing = store::open(&workspace).unwrap();
    writing.execute_batch("BEGIN IMMEDIATE").unwrap();
    writing
        .execute(
            "INSERT INTO threads(thread, opened_ms) VALUES('claude:another', 1)",
            [],
        )
        .unwrap();
    let sent = std::thread::scope(|scope| {
        let capturing =
            scope.spawn(|| super::keep_prompt(&workspace, &host, &said("k", "sent meanwhile"), 5));
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !capturing.is_finished(),
            "the write lock was not waited for"
        );
        writing.execute_batch("COMMIT").unwrap();
        capturing.join().unwrap()
    });
    sent.unwrap();
    assert_eq!(count(&store::open(&workspace).unwrap()), 1);
    drop(writing);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_same_message_from_many_connections_at_once_is_one_row() {
    let (root, workspace) = folder("log-at-once");
    let host = host("lesson");
    super::open_lesson(&workspace, &host).unwrap();
    let kept: std::collections::BTreeSet<String> = std::thread::scope(|scope| {
        let sending: Vec<_> = (0..8)
            .map(|_| {
                scope
                    .spawn(|| super::keep_prompt(&workspace, &host, &said("k", "once"), 5).unwrap())
            })
            .collect();
        sending.into_iter().map(|s| s.join().unwrap()).collect()
    });
    assert_eq!(kept.len(), 1);
    assert_eq!(count(&store::open(&workspace).unwrap()), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_record_from_before_the_log_gains_it_and_keeps_every_row() {
    let conn = store::in_memory_as_made_before_the_log().unwrap();
    conn.execute_batch(
        "INSERT INTO turns(turn_id, thread, at_ms, day, message, learner_event, record_json)
         VALUES('t1', 'claude:lesson', 5, '2026-11-02', 'talk', 'e1', '{}');
         INSERT INTO standing(standing_no, turn_no, at_ms, text) VALUES(1, 1, 5, 'no hints');",
    )
    .unwrap();
    let conn = store::brought_up_to_date(conn).unwrap();
    let version: String = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(version, store::VERSION.to_string());
    let (event, words): (String, String) = conn
        .query_row(
            "SELECT t.learner_event, s.text FROM turns t JOIN standing s ON s.turn_no = t.turn_no",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((event.as_str(), words.as_str()), ("e1", "no hints"));
    assert_eq!(count(&conn), 0);
    let fresh = store::in_memory().unwrap();
    let shape = |conn: &Connection| -> Vec<(String, String)> {
        conn.prepare("SELECT name, sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, String>(1)?
                        .replace("IF NOT EXISTS ", "")
                        .split_whitespace()
                        .collect(),
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(shape(&conn), shape(&fresh));
}

fn recorded(workspace: &Workspace, request: serde_json::Value) -> serde_json::Value {
    super::search::handle(workspace, &serde_json::from_value(request).unwrap()).unwrap()
}

#[test]
fn a_message_of_eighty_thousand_characters_is_read_whole_by_the_calls_the_tool_names() {
    let (root, workspace) = folder("log-long");
    let conn = store::open(&workspace).unwrap();
    let host = host("lesson");
    let text: String = "∑ x² ≤ 9, so b is 7. "
        .chars()
        .cycle()
        .take(80_123)
        .collect();
    let event =
        log::capture_opening(&conn, &host, &said("k", &text), Origin::HostObserved, 5).unwrap();
    drop(conn);
    let read = recorded(&workspace, json!({"action": "read", "from": event}));
    let first = &read["messages"][0];
    let mut whole = first["text"].as_str().unwrap().to_owned();
    let cut = first["cut"].as_str().unwrap();
    assert!(cut.contains("of 80123 characters"), "{cut}");
    let named = cut.split_once("query: ").unwrap().1.to_owned();
    while whole.chars().count() < 80_123 {
        let next = format!("substr(text, {}, ", whole.chars().count() + 1);
        let sql = named.replace("substr(text, 4001, ", &next);
        assert!(sql.contains(&next), "{sql}");
        let part = recorded(&workspace, json!({"action": "query", "sql": sql}));
        assert!(part.get("cut").is_none(), "{part}");
        whole += part["rows"][0][0].as_str().unwrap();
    }
    assert!(whole == text);
    let all = recorded(
        &workspace,
        json!({"action": "query", "sql": "SELECT text FROM messages"}),
    );
    assert!(
        all["cut"]
            .as_str()
            .is_some_and(|said| said.contains("4001")),
        "{}",
        all["cut"]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_same_turn_from_another_conversation_is_a_turn_of_its_own() {
    let (root, workspace) = folder("log-replay");
    let turn = |thread: &str| {
        let conn = store::open(&workspace).unwrap();
        log::open_lesson(&conn, &host(thread), 1).unwrap();
        drop(conn);
        let request = json!({"message": "talk", "learner_text": "When is the quiz?"});
        super::turn::commit(
            &workspace,
            &host(thread),
            serde_json::from_value(request).unwrap(),
            5,
        )
        .unwrap()
    };
    let first = turn("one");
    assert_eq!(turn("one")["replayed"], super::turn::REPLAYED);
    let other = turn("two");
    assert!(other.get("replayed").is_none(), "{other}");
    assert_ne!(first["turn"], other["turn"]);
    let conn = store::open(&workspace).unwrap();
    assert_eq!(count(&conn), 2);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

fn at(conn: &Connection, thread: &str, number: i64, sent_ms: i64) -> String {
    let event = format!("{thread}-{sent_ms}");
    conn.execute(
        "INSERT INTO messages(message_no, event_id, host_kind, host_thread_id, external_event_key,
                speaker, kind, origin, text, metadata, captured_ms)
         VALUES(?1, ?2, 'claude', ?3, ?2, 'learner', 'message', 'host_observed', 'sent at ' || ?4, '{}', ?4)",
        rusqlite::params![number, event, thread, sent_ms],
    )
    .unwrap();
    event
}

fn marked(conn: &Connection, thread: &str, event: &str) {
    conn.execute(
        "INSERT INTO turns(turn_id, thread, at_ms, day, message, learner_event, record_json)
         VALUES('turn of ' || ?2, 'claude:' || ?1, 1, '2026-11-02', 'talk', ?2, '{}')",
        [thread, event],
    )
    .unwrap();
}

fn with_messages_that_arrived_late(conn: &Connection) {
    for (number, sent_ms) in [(1, 10), (2, 20), (3, 30), (4, 40)] {
        at(conn, "lesson", number, sent_ms);
    }
    for (number, sent_ms) in [(-3, 5), (-2, 25), (-1, 26), (0, 45)] {
        at(conn, "lesson", number, sent_ms);
    }
    at(conn, "lesson", -4, 27);
}

const AS_SENT: [i64; 9] = [5, 10, 20, 25, 26, 27, 30, 40, 45];

fn sent(events: impl IntoIterator<Item = String>) -> Vec<i64> {
    events
        .into_iter()
        .map(|event| event.rsplit('-').next().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn messages_that_arrived_late_are_read_in_the_place_they_were_sent() {
    let (root, workspace) = folder("log-late");
    let conn = store::open(&workspace).unwrap();
    with_messages_that_arrived_late(&conn);
    let spoken = |after: Option<&str>| {
        sent(
            log::spoken(&conn, &["claude:lesson"], after)
                .into_iter()
                .map(|spoken| spoken.event),
        )
    };
    assert_eq!(spoken(None), AS_SENT);
    for (at, sent_ms) in AS_SENT.iter().enumerate() {
        assert_eq!(
            spoken(Some(&format!("lesson-{sent_ms}"))),
            AS_SENT[at + 1..],
            "after {sent_ms}"
        );
    }
    let listed = |list: &str, request: serde_json::Value| {
        sent(
            recorded(&workspace, request)[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|message| message["event"].as_str().unwrap().to_owned()),
        )
    };
    assert_eq!(listed("messages", json!({"action": "read"})), AS_SENT[1..]);
    assert_eq!(
        listed(
            "messages",
            json!({"action": "read", "from": "lesson-20", "count": 5})
        ),
        AS_SENT[2..7]
    );
    assert_eq!(
        listed("messages", json!({"action": "read", "from": "lesson-27"})),
        AS_SENT[5..]
    );
    let found = listed(
        "hits",
        json!({"action": "search", "words": "sent at", "count": 3}),
    );
    assert_eq!(found, [45, 40, 30]);
    at(&conn, "another", 5, 50);
    assert_eq!(*spoken(None).last().unwrap(), 45);
    at(&conn, "lesson", 6, 60);
    assert_eq!(spoken(Some("lesson-40")), [45, 60]);
    drop(conn);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_message_that_arrived_late_waits_only_if_it_was_sent_after_what_was_marked() {
    let (conn, host) = in_a_lesson();
    with_messages_that_arrived_late(&conn);
    let waiting = || sent(log::waiting(&conn, &host).unwrap());
    let newest_first: Vec<i64> = AS_SENT.into_iter().rev().collect();
    assert_eq!(waiting(), newest_first);
    marked(&conn, "lesson", "lesson-26");
    assert_eq!(waiting(), [45, 40, 30, 27]);
    marked(&conn, "lesson", "lesson-10");
    assert_eq!(waiting(), [45, 40, 30, 27]);
    conn.execute(
        "INSERT INTO earlier_handled(event_id, outcome) VALUES('lesson-45', 'processed')",
        [],
    )
    .unwrap();
    marked(&conn, "lesson", "lesson-30");
    assert_eq!(waiting(), [40]);
    marked(&conn, "lesson", "lesson-45");
    assert!(waiting().is_empty());
}

#[test]
fn a_second_call_for_a_turn_covers_what_the_first_one_did_and_nothing_older() {
    let (conn, host) = in_a_lesson();
    let old = at(&conn, "lesson", 1, 10);
    marked(&conn, "lesson", &old);
    at(&conn, "lesson", 2, 20);
    at(&conn, "lesson", 3, 30);
    let newest = at(&conn, "lesson", 4, 40);
    let first = sent(log::waiting(&conn, &host).unwrap());
    assert_eq!(first, [40, 30, 20]);
    marked(&conn, "lesson", &newest);
    at(&conn, "lesson", 5, 50);
    let again = sent(log::waiting_before(&conn, &host, &newest).unwrap());
    assert_eq!(again, first[1..]);
    assert_eq!(sent(log::waiting(&conn, &host).unwrap()), [50]);
}

#[test]
fn a_clock_set_back_does_not_hide_a_message_that_is_still_waiting() {
    let (conn, host) = in_a_lesson();
    at(&conn, "lesson", 1, 900);
    marked(&conn, "lesson", "lesson-900");
    at(&conn, "lesson", 2, 100);
    assert_eq!(sent(log::waiting(&conn, &host).unwrap()), [100]);
}

#[test]
fn the_lesson_last_spoken_in_is_found_when_its_messages_arrived_late() {
    let (root, workspace) = folder("log-late-lesson");
    let conn = store::open(&workspace).unwrap();
    at(&conn, "first", 1, 10);
    at(&conn, "last", 0, 20);
    drop(conn);
    let lesson = super::lesson_value(&workspace, None).unwrap().unwrap();
    assert!(lesson.to_string().contains("claude:last"), "{lesson}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn what_waits_is_found_at_once_after_thousands_of_turns() {
    let (conn, host) = in_a_lesson();
    conn.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000)
         INSERT INTO messages(message_no, event_id, host_kind, host_thread_id, external_event_key,
                speaker, kind, origin, text, metadata, captured_ms)
         SELECT i, 'lesson-' || i, 'claude', 'lesson', i, iif(i % 2, 'learner', 'tutor'),
                iif(i % 2, 'message', 'delivery'), 'host_observed', 'words', '{}', i FROM n;
         INSERT INTO turns(turn_id, thread, at_ms, day, message, learner_event, record_json)
         SELECT event_id, thread, captured_ms, '2026-11-02', 'talk', event_id, '{}' FROM messages
          WHERE speaker = 'learner' AND message_no < 19990;",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let waiting = sent(log::waiting(&conn, &host).unwrap());
    let took = started.elapsed();
    assert_eq!(waiting, [19_999, 19_997, 19_995, 19_993, 19_991]);
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[test]
fn the_query_named_for_the_rest_of_a_long_key_runs_and_gives_it() {
    let (root, workspace) = folder("log-long-key");
    let conn = store::open(&workspace).unwrap();
    let event = at(&conn, "lesson", 1, 10);
    marked(&conn, "lesson", &event);
    let key = "x = 3, then check it. ".repeat(200);
    conn.execute(
        "INSERT INTO openings(turn_no, ref, items_json, text, key, at_ms)
         VALUES(1, 'task.d1', '[]', 'Solve it.', ?1, 10)",
        [&key],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tasks(turn_no, thread, ref, posed) VALUES(1, 'claude:lesson', 'task.d1', 'as_source')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO task_openings(task_no, opening_no) VALUES(1, 1)",
        [],
    )
    .unwrap();
    drop(conn);
    let said = super::carried(&workspace, &host("lesson"), 20, 2_000).unwrap();
    let sql = said
        .split_once("read it with record (query): ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let read = recorded(&workspace, json!({"action": "query", "sql": sql}));
    assert_eq!(read["rows"][0][0], "task.d1", "{read}");
    assert!(key.starts_with(read["rows"][0][1].as_str().unwrap().trim_end_matches('…')));
    std::fs::remove_dir_all(root).unwrap();
}
