use super::TestEnvironment;
use rusqlite::{Connection, params};
use std::path::PathBuf;

pub fn path(e: &TestEnvironment) -> PathBuf {
    e.workspace.join(".magnesium/state.sqlite")
}

pub fn kept(e: &TestEnvironment) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(e.workspace.join(".magnesium/backups"))
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().path())
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("state-"))
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

pub fn open(e: &TestEnvironment) -> Connection {
    let path = path(e);
    let new = !path.exists();
    let conn = Connection::open(path).unwrap();
    if new {
        conn.execute_batch(include_str!("../../fixtures/learner_model/schema-5.sql"))
            .unwrap();
        let config = std::fs::read_to_string(e.workspace.join(".magnesium/config.toml")).unwrap();
        let id = config
            .lines()
            .find_map(|line| line.strip_prefix("workspace_id = "))
            .unwrap()
            .trim_matches('"')
            .to_owned();
        conn.execute(
            "INSERT INTO workspace_meta(singleton, workspace_id, storage_family, schema_version, created_at_ms)
             VALUES(1, ?1, 'learner-model/v2', 5, 1000)",
            [id],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO learning_sessions VALUES('s-old', 'Learn coefficient roles', 'active', '{}', 1, 1000, 1000);
             INSERT INTO host_bindings VALUES('claude', 'magnesium-h1:claude:old', 's-old', 1, 1);
             INSERT INTO observations(observation_id, session_id, kind, description, source_refs_json, created_at_ms)
               VALUES('o-old', 's-old', 'learner_work', 'Answered.', '[]', 1000);
             INSERT INTO learner_memories(memory_id, title, scope, summary, state_text, current_basis_json, lifecycle,
                                          revision, created_at_ms, updated_at_ms)
               VALUES('m-old', 'Coefficient roles', 'Algebra', 'A note', 'Untested.', '[]', 'active', 1, 1000, 1000);",
        )
        .unwrap();
    }
    conn
}

pub fn message(e: &TestEnvironment, id: &str, speaker: &str, text: &str) {
    let kind = if speaker == "learner" {
        "message"
    } else {
        "delivery"
    };
    open(e)
        .execute(
            "INSERT INTO learning_events(event_id, session_id, host_kind, host_thread_id, external_event_key, speaker,
                                         kind, origin, text, metadata_json, occurred_at_ms, captured_at_ms, processing)
             SELECT 'e-' || ?1, 's-old', 'claude', 'magnesium-h1:claude:old', 'turn:' || ?1, ?2, ?3, 'host_observed',
                    ?4, '{}', NULL, ?5 + count(*), CASE ?2 WHEN 'learner' THEN 'processed' ELSE 'not_applicable' END
               FROM learning_events",
            params![id, speaker, kind, text, super::clock::study_days_ago(0)],
        )
        .unwrap();
}

pub fn answer(e: &TestEnvironment, id: &str, label: &str, question: &str, mark: &str, cold: bool) {
    message(e, id, "learner", "my answer");
    open(e)
        .execute(
            "INSERT INTO attempts(attempt_id, observation_id, response_event_id, session_id, question, label, label_key,
                                  mark, help, cold, answered_at_ms, created_at_ms)
             SELECT ?1, 'o-old', 'e-' || ?1, 's-old', ?2, ?3, ?3, ?4, 'none', ?5, ?6 + count(*), ?6 FROM attempts",
            params![id, question, label, mark, cold, super::clock::study_days_ago(0)],
        )
        .unwrap();
}
