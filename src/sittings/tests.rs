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
