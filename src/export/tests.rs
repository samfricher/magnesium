use super::*;
struct Fixture {
    root: PathBuf,
    workspace: Workspace,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "export-test-{}",
            crate::workspace::os_random_hex(16).unwrap()
        ));
        fs::create_dir_all(root.join("workspace").join(crate::workspace::CONTROL_DIR)).unwrap();
        fs::write(
            root.join("workspace")
                .join(crate::workspace::CONTROL_DIR)
                .join("config.toml"),
            "schema_version=1\nworkspace_id='consumer-test'\n",
        )
        .unwrap();
        let workspace = workspace(&root.join("workspace")).unwrap();
        let conn = crate::record::store::open(&workspace).unwrap();
        conn.execute_batch(
            "INSERT INTO turns(turn_id, thread, at_ms, day, message, record_json)
             VALUES('t1', 'test:monday', 100, '2026-11-02', 'answer', '{}');
             INSERT INTO messages(event_id, host_kind, host_thread_id, external_event_key, speaker, kind, origin, text, metadata, captured_ms)
             VALUES('e1', 'test', 'monday', 'k1', 'learner', 'message', 'host_observed', 'b is the unknown', '{}', 100);
             INSERT INTO answers(answer_id, turn_no, kind, posed, help, at_ms, day)
             VALUES('a1', 1, 'practice', 'as_source', 'none', 100, '2026-11-02');
             INSERT INTO answer_items(answer_no, item, mark, outcome, why)
             VALUES(1, 'idea.b', 'right', 'pass', 'a first pass');",
        )
        .unwrap();
        Self { root, workspace }
    }
    fn name_sources(&self, files: &[(&str, Option<&str>)]) {
        crate::course_map::name_files(&self.workspace, files).unwrap();
    }
    fn export(&self, name: &str, copies: bool, overwrite: bool) -> Result<Value, String> {
        export_learner_data(
            self.workspace.root(),
            &ExportOptions {
                destination: self.root.join(name),
                format: ExportFormat::Dir,
                include_source_copies: copies,
                overwrite,
            },
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn export_holds_every_row_of_the_record_and_the_map_and_says_what_it_leaves_out() {
    let f = Fixture::new();
    f.name_sources(&[("notes.txt", None)]);
    f.export("export", false, false).unwrap();
    let destination = f.root.join("export");
    let data: Value =
        serde_json::from_slice(&fs::read(destination.join("learner.json")).unwrap()).unwrap();
    assert_eq!(
        data.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["map", "record"]
    );
    assert_eq!(data["record"]["turns"][0]["turn_id"], "t1");
    assert_eq!(data["record"]["answers"][0]["answer_id"], "a1");
    assert_eq!(data["record"]["answer_items"][0]["outcome"], "pass");
    assert_eq!(data["record"]["earlier_answers"], json!([]));
    assert_eq!(data["map"]["files"][0]["path"], "notes.txt");
    assert_eq!(data["record"]["observations"], json!([]));
    assert_eq!(data["record"]["standing"], json!([]));
    assert_eq!(data["record"]["messages"][0]["text"], "b is the unknown");
    for older in ["learner_memories", "review_items", "attempts"] {
        assert!(data.get(older).is_none() && data["record"].get(older).is_none());
    }
    assert!(data.get("observations").is_none());
    let manifest: Value =
        serde_json::from_slice(&fs::read(destination.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["schema"], crate::record::SCHEMA);
    assert_eq!(manifest["serializer"], SERIALIZER);
    assert!(
        manifest["tables"]["record"]
            .as_array()
            .unwrap()
            .contains(&json!("earlier_answers"))
    );
    assert!(
        manifest["tables"]["map"]
            .as_array()
            .unwrap()
            .contains(&json!("earlier_placements"))
    );
    let readme = fs::read_to_string(destination.join("README.md")).unwrap();
    assert!(
        readme.contains("1 answers marked on the record"),
        "{readme}"
    );
    assert!(
        readme.contains("The ones for every study folder are kept once"),
        "{readme}"
    );
    assert!(readme.contains("1 messages and replies"), "{readme}");
    assert!(
        !readme.contains("An earlier version of Magnesium"),
        "{readme}"
    );
    assert!(!destination.join("sittings.json").exists());
}
#[test]
fn an_export_made_by_an_earlier_version_can_be_replaced() {
    let f = Fixture::new();
    f.export("replace", false, false).unwrap();
    let manifest = f.root.join("replace/manifest.json");
    let made_by = |schema: &str, serializer: &str| {
        fs::write(
            &manifest,
            serde_json::to_vec(&json!({"schema": schema, "serializer": serializer})).unwrap(),
        )
        .unwrap();
    };
    for (schema, serializer) in READABLE {
        made_by(schema, serializer);
        f.export("replace", false, true).unwrap();
    }
    made_by("learner-model/v2", SERIALIZER);
    assert!(
        f.export("replace", false, true)
            .unwrap_err()
            .contains("Magnesium export")
    );
}
#[test]
fn zip_and_existing_destination_are_safe() {
    let f = Fixture::new();
    let destination = f.root.join("export.zip");
    let options = ExportOptions {
        destination: destination.clone(),
        format: ExportFormat::Zip,
        include_source_copies: false,
        overwrite: false,
    };
    export_learner_data(f.workspace.root(), &options).unwrap();
    let bytes = fs::read(&destination).unwrap();
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    assert!(export_learner_data(f.workspace.root(), &options).is_err());
    assert_eq!(fs::read(&destination).unwrap(), bytes);
}

#[test]
fn cancelled_copy_read_staging_and_publication_preserve_previous_export() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    for checkpoint in [
        "export_before_source_copy",
        "sources_current_read_chunk",
        "export_before_stage_write",
        "export_before_publication",
    ] {
        let f = Fixture::new();
        fs::write(
            f.workspace.root().join("allowed.txt"),
            "coefficient explanation",
        )
        .unwrap();
        f.name_sources(&[("allowed.txt", None)]);
        f.export("replace", false, false).unwrap();
        fs::write(f.root.join("replace/user-note.txt"), "keep user addition").unwrap();
        let before = fs::read(f.root.join("replace/learner.json")).unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let flag_hook = flag.clone();
        let token = crate::retrieval::OperationCancellation::with_flag(flag.clone())
            .with_test_hook(Arc::new(move |observed| {
                if observed == checkpoint {
                    flag_hook.store(true, Ordering::Relaxed);
                }
            }));
        let result = {
            let _scope = crate::request::enter_request_cancellation(&token);
            f.export("replace", true, true)
        };
        assert!(
            flag.load(Ordering::Relaxed),
            "checkpoint was reached: {checkpoint}"
        );
        assert!(
            result.unwrap_err().contains("source_operation_cancelled"),
            "{checkpoint}"
        );
        assert_eq!(
            fs::read(f.root.join("replace/learner.json")).unwrap(),
            before
        );
        assert_eq!(
            fs::read_to_string(f.root.join("replace/user-note.txt")).unwrap(),
            "keep user addition"
        );
        assert!(!f.root.join("replace/sources/allowed.txt").exists());
        assert!(!fs::read_dir(&f.root).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".magnesium-export-stage")
        }));
    }
}

#[test]
fn optional_pdf_copy_propagates_cache_failure_and_halts_later_optional_work() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let f = Fixture::new();
    let pdf = include_bytes!("../../tests/fixtures/interaction/statistics/source-pages.pdf");
    fs::write(f.workspace.root().join("b-source.pdf"), pdf).unwrap();
    fs::write(
        f.workspace.root().join("c-later.txt"),
        "later optional source",
    )
    .unwrap();
    f.name_sources(&[
        ("a-missing.txt", None),
        ("b-source.pdf", None),
        ("c-later.txt", None),
    ]);
    let index = f
        .workspace
        .root()
        .join(crate::workspace::CONTROL_DIR)
        .join("index/source-search.sqlite");
    fs::create_dir_all(index.parent().unwrap()).unwrap();
    Connection::open(&index)
        .unwrap()
        .execute_batch(
            "CREATE TABLE foreign_data(value TEXT); INSERT INTO foreign_data VALUES ('preserve');",
        )
        .unwrap();
    let cache = fs::read(&index).unwrap();
    f.export("replace", false, false).unwrap();
    let previous = fs::read(f.root.join("replace/learner.json")).unwrap();
    let observed = Arc::new(AtomicUsize::new(0));
    let observed_hook = observed.clone();
    let token = crate::retrieval::OperationCancellation::none().with_test_hook(Arc::new(
        move |checkpoint| {
            if checkpoint == "export_before_source_copy" {
                observed_hook.fetch_add(1, Ordering::Relaxed);
            }
        },
    ));
    let result = {
        let _scope = crate::request::enter_request_cancellation(&token);
        f.export("replace", true, true)
    };
    assert!(result.unwrap_err().contains("source-search.sqlite"));
    assert_eq!(observed.load(Ordering::Relaxed), 2);
    assert_eq!(fs::read(&index).unwrap(), cache);
    assert_eq!(
        fs::read(f.root.join("replace/learner.json")).unwrap(),
        previous
    );
    assert!(!f.root.join("replace/sources/c-later.txt").exists());
}

#[test]
fn the_maps_course_files_obey_exclusions_versions_and_copy_opt_in() {
    let f = Fixture::new();
    let root = f.workspace.root();
    fs::write(root.join("allowed.txt"), "coefficient explanation").unwrap();
    fs::write(root.join("ignored.txt"), "private lesson").unwrap();
    fs::write(
        root.join(crate::workspace::CONTROL_DIR)
            .join("magnesiumignore"),
        "ignored.txt\n",
    )
    .unwrap();
    fs::write(root.join(".env"), "TOKEN=private-value").unwrap();
    fs::write(
        root.join("secret.txt"),
        "-----BEGIN PRIVATE KEY-----\nprivate\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("nested").join(crate::workspace::CONTROL_DIR)).unwrap();
    fs::write(
        root.join("nested")
            .join(crate::workspace::CONTROL_DIR)
            .join("config.toml"),
        "schema_version=1\nworkspace_id='nested'",
    )
    .unwrap();
    fs::write(
        root.join("nested/private.txt"),
        "nested workspace private data",
    )
    .unwrap();
    fs::write(root.join("changed.txt"), "rewritten since the map read it").unwrap();
    let never = "0".repeat(64);
    let mut refs = vec![
        ("allowed.txt", None),
        ("ignored.txt", None),
        (".env", None),
        ("secret.txt", None),
        ("nested/private.txt", None),
        ("missing.txt", None),
        ("changed.txt", Some(never.as_str())),
        ("../outside.txt", None),
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("allowed.txt"), root.join("alias.txt")).unwrap();
        refs.push(("alias.txt", None));
    }
    f.name_sources(&refs);
    f.export("no-copies", false, false).unwrap();
    assert!(!f.root.join("no-copies/sources").exists());
    f.export("with-copies", true, false).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("with-copies/sources/allowed.txt")).unwrap(),
        "coefficient explanation"
    );
    for path in [
        "ignored.txt",
        ".env",
        "secret.txt",
        "nested/private.txt",
        "missing.txt",
        "changed.txt",
        "alias.txt",
    ] {
        assert!(
            !f.root.join("with-copies/sources").join(path).exists(),
            "copied excluded {path}"
        );
    }
    let manifest: Value =
        serde_json::from_slice(&fs::read(f.root.join("with-copies/manifest.json")).unwrap())
            .unwrap();
    assert!(
        manifest["source_coverage"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "changed.txt" && entry["reason"] == "source_changed")
    );
    assert!(
        manifest["source_coverage"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "../outside.txt" && entry["status"] == "invalid_path")
    );
    assert_eq!(
        fs::read_dir(f.root.join("with-copies/sources"))
            .unwrap()
            .count(),
        1,
        "only the one allowed file is copied"
    );
}
#[test]
fn overwrite_preserves_old_artifact_and_user_additions_and_rejects_workspace_roots() {
    let f = Fixture::new();
    f.export("replace", false, false).unwrap();
    fs::write(f.root.join("replace/my-note.txt"), "keep my addition").unwrap();
    let updated = f.export("replace", false, true).unwrap();
    let backup = PathBuf::from(updated["previous_export_backup"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(backup.join("my-note.txt")).unwrap(),
        "keep my addition"
    );
    assert!(!f.root.join("replace/my-note.txt").exists());
    assert!(
        f.export("workspace", false, true)
            .unwrap_err()
            .contains("workspace root")
    );
    fs::create_dir(f.root.join("unrelated")).unwrap();
    assert!(
        f.export("unrelated", false, true)
            .unwrap_err()
            .contains("Magnesium export")
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(f.root.join("replace"), f.root.join("alias")).unwrap();
        assert!(
            f.export("alias", false, true)
                .unwrap_err()
                .contains("symlink")
        );
    }
}
