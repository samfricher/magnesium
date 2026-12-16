use crate::support::{TestEnvironment, v2};
use serde_json::{Value, json};
use std::fs;
fn info(e: &TestEnvironment) -> Value {
    let o = e.command().args(["info", "--json"]).output().unwrap();
    assert!(o.status.success(), "{o:?}");
    serde_json::from_slice(&o.stdout).unwrap()
}
#[test]
fn inactive_info_does_not_initialize() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let report = info(&e);
    assert_eq!(report["active"], false);
    assert_eq!(report["reason"], "workspace_not_initialized");
    assert!(!e.workspace.join(crate::support::CONTROL_DIR).exists());
}
#[test]
fn info_reports_the_records_counts_and_instruction_identity_without_writes() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let path = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("record.sqlite");
    let before = fs::read(&path).unwrap();
    let report = info(&e);
    assert_eq!(report["schema"], "magnesium-record/1");
    assert_eq!(report["runtime_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        report["record"],
        json!({"version": 10, "messages": 0, "turns": 0, "answers": 0, "earlier_answers": 0,
               "earlier_stores": [], "earlier_store_waits": null})
    );
    assert_eq!(fs::read(path).unwrap(), before);
}
#[test]
fn a_kept_message_is_counted_and_its_words_are_not_shown() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    v2::start(&e, "claude", "monday");
    let o = v2::prompt(&e, "claude", "monday", Some("1"), "What does b mean?");
    assert!(o.status.success());
    let report = info(&e);
    assert_eq!(report["record"]["messages"], 2);
    assert!(!report.to_string().contains("What does b mean?"));
}
#[test]
fn a_file_that_is_not_a_record_and_a_record_from_a_later_version_are_refused_and_left_as_they_are()
{
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let path = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("record.sqlite");
    let settle = "PRAGMA wal_checkpoint(TRUNCATE);";
    v2::record(&e)
        .execute_batch(&format!(
            "UPDATE meta SET value = '99' WHERE key = 'version'; {settle}"
        ))
        .unwrap();
    let before = fs::read(&path).unwrap();
    let o = e.command().args(["info", "--json"]).output().unwrap();
    assert!(!o.status.success(), "{o:?}");
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(
        said.contains("written by a newer Magnesium (record version 99"),
        "{said}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    v2::record(&e)
        .execute_batch(&format!("DROP TABLE meta; {settle}"))
        .unwrap();
    let before = fs::read(&path).unwrap();
    let o = e.command().args(["info", "--json"]).output().unwrap();
    assert!(!o.status.success(), "{o:?}");
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(said.contains("not a Magnesium record"), "{said}");
    assert_eq!(fs::read(path).unwrap(), before);
}
#[test]
fn info_observes_live_wal_commits() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let c = v2::record(&e);
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
         INSERT INTO turns(turn_id, thread, at_ms, day, message, record_json)
         VALUES('t', 'claude:x', 1, '2026-01-01', 'talk', '{}');",
    )
    .unwrap();
    assert_eq!(info(&e)["record"]["turns"], 1);
}
#[test]
fn source_and_failure_text_cannot_impersonate_diagnostics() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    v2::init(&e);
    let p = e
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("diagnostics/latest-hook-error.json");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(
        p,
        r#"{"event":"hook","failure":"secret transcript body","at_ms":1}"#,
    )
    .unwrap();
    let report = info(&e);
    assert_eq!(report["last_hook_error"], Value::Null);
    assert!(!report.to_string().contains("secret transcript"));
}
