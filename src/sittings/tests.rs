use super::*;

const HOUR: i64 = 60 * 60 * 1000;

fn fixture() -> (PathBuf, Workspace) {
    let root = std::env::temp_dir().join(crate::ids::new_id("sittings-test").unwrap());
    std::fs::create_dir_all(root.join(crate::workspace::CONTROL_DIR)).unwrap();
    std::fs::write(
        root.join(crate::workspace::CONTROL_DIR).join("config.toml"),
        "schema_version = 1\nworkspace_id = \"sittings-test\"\n",
    )
    .unwrap();
    let workspace = Workspace::discover(&root).unwrap().unwrap();
    (root, workspace)
}

#[test]
fn a_sitting_begins_after_three_hours_without_a_message() {
    let (root, workspace) = fixture();
    let mut s = Sittings::open(&workspace).unwrap();
    let start = now_ms();
    assert!(s.note_learner_message(start).unwrap());
    let first = s.now_state().unwrap().unwrap();
    assert_eq!((first.started_ms, first.ended_ms), (start, None));
    assert!(!s.note_learner_message(start + 2 * HOUR).unwrap());
    assert!(
        !s.note_learner_message(start + 4 * HOUR + HOUR / 2).unwrap(),
        "2.5 hours after the last message"
    );
    assert_eq!(s.now_state().unwrap().unwrap().id, first.id);
    assert!(s.note_learner_message(start + 8 * HOUR).unwrap());
    let second = s.now_state().unwrap().unwrap();
    assert_ne!(second.id, first.id);
    assert_eq!(second.started_ms, start + 8 * HOUR);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_an_earlier_version_made_goes_on_with_its_sittings_and_keeps_its_rows() {
    let (root, workspace) = fixture();
    let path = workspace.control().join(STORE_FILE);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta(singleton INTEGER PRIMARY KEY CHECK (singleton = 1), version INTEGER NOT NULL, last_learner_ms INTEGER);
             INSERT INTO meta VALUES(1,1,1000);
             CREATE TABLE items(item_id TEXT PRIMARY KEY, label TEXT NOT NULL);
             CREATE TABLE sittings(sitting_no INTEGER PRIMARY KEY, sitting_id TEXT NOT NULL UNIQUE, started_ms INTEGER NOT NULL, day TEXT NOT NULL,
               opener_delivered INTEGER NOT NULL DEFAULT 0, redos_json TEXT NOT NULL DEFAULT '[]', not_taken INTEGER NOT NULL DEFAULT 0);
             INSERT INTO items VALUES('check-1','sign of b');
             INSERT INTO sittings VALUES(1,'sitting-1',1000,'2026-11-02',1,'[]',0);",
        )
        .unwrap();
    }
    let mut s = Sittings::open_existing(&workspace).unwrap().unwrap();
    assert_eq!(s.now_state().unwrap().unwrap().id, "sitting-1");
    assert!(s.note_learner_message(now_ms()).unwrap());
    let (items, sittings): (i64, i64) = s
        .conn
        .query_row(
            "SELECT (SELECT count(*) FROM items), (SELECT count(*) FROM sittings)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((items, sittings), (1, 2));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_store_from_a_later_version_is_not_opened() {
    let (root, workspace) = fixture();
    drop(Sittings::open(&workspace).unwrap());
    Connection::open(workspace.control().join(STORE_FILE))
        .unwrap()
        .execute("UPDATE meta SET version = 3", [])
        .unwrap();
    assert!(
        Sittings::open(&workspace)
            .err()
            .is_some_and(|error| error.contains("store version 3 is not 2"))
    );
    std::fs::remove_dir_all(root).unwrap();
}
