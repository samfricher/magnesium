use crate::support::TestEnvironment;
use rusqlite::Connection;
use std::fs;

#[test]
fn independent_local_stores_keep_learner_state_out_of_global_data() {
    let env = TestEnvironment::from_fixture("basic").unwrap();
    let nested = env.workspace.join("statistics");
    fs::create_dir(&nested).unwrap();
    for root in [&env.workspace, &nested] {
        let output = env.command_in(root).arg("init").output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let id = |root: &std::path::Path| -> String {
        Connection::open(root.join(crate::support::CONTROL_DIR).join("record.sqlite"))
            .unwrap()
            .query_row(
                "SELECT value FROM meta WHERE key = 'workspace_id'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_ne!(id(&env.workspace), id(&nested));
    assert_eq!(env.unmanaged_data_entries(), Vec::<String>::new());
}

#[test]
fn a_record_that_is_not_one_is_refused_and_left_as_it_is() {
    let env = TestEnvironment::from_fixture("basic").unwrap();
    assert!(env.command().arg("init").output().unwrap().status.success());
    let path = env
        .workspace
        .join(crate::support::CONTROL_DIR)
        .join("record.sqlite");
    fs::write(&path, b"old learner database sentinel").unwrap();
    let output = env.command().arg("init").output().unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read(&path).unwrap(), b"old learner database sentinel");
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("record"), "{message}");
}

#[test]
fn a_record_copied_from_another_study_folder_is_refused() {
    let env = TestEnvironment::from_fixture("basic").unwrap();
    let nested = env.workspace.join("statistics");
    fs::create_dir(&nested).unwrap();
    for root in [&env.workspace, &nested] {
        assert!(
            env.command_in(root)
                .arg("init")
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let record =
        |root: &std::path::Path| root.join(crate::support::CONTROL_DIR).join("record.sqlite");
    fs::copy(record(&env.workspace), record(&nested)).unwrap();
    let before = fs::read(record(&nested)).unwrap();
    let refused = env
        .command_in(&nested)
        .args(["info", "--json"])
        .output()
        .unwrap();
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("workspace_mismatch"),
        "{refused:?}"
    );
    assert_eq!(fs::read(record(&nested)).unwrap(), before);
}
