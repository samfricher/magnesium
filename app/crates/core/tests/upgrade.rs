#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use mg_core::claude::ClaudeCode;
use mg_core::study::HomeState;
use mg_core::{Manager, Store, runtime};
use sha2::{Digest, Sha256};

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

fn record_copies(folder: &Path) -> usize {
    fs::read_dir(folder.join(".magnesium/backups"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().starts_with("state-"))
                .count()
        })
        .unwrap_or(0)
}

fn use_an_earlier_bundle(control: &Path) {
    let pointer = control.join("instructions/active.json");
    let active: serde_json::Value = serde_json::from_slice(&fs::read(&pointer).unwrap()).unwrap();
    let version = active["bundle_version"].as_u64().unwrap();
    let bundles = control.join(format!("instructions/v{version}"));
    let current = bundles.join(active["bundle_hash"].as_str().unwrap());
    let mut manifest = fs::read(current.join("manifest.json")).unwrap();
    manifest.push(b'\n');
    let mut digest = Sha256::new();
    digest.update(b"magnesium-instruction-bundle\0");
    digest.update(version.to_be_bytes());
    digest.update(&manifest);
    let listed: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    for file in listed["files"].as_array().unwrap() {
        for part in [&file["path"], &file["sha256"]] {
            digest.update(part.as_str().unwrap());
            digest.update([0]);
        }
    }
    let hash: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let earlier = bundles.join(&hash);
    fs::rename(&current, &earlier).unwrap();
    fs::write(earlier.join("manifest.json"), manifest).unwrap();
    fs::write(
        pointer,
        format!("{{\"bundle_version\":{version},\"bundle_hash\":\"{hash}\"}}"),
    )
    .unwrap();
}

#[test]
fn a_folder_an_earlier_version_set_up_is_upgraded_only_after_a_yes() {
    let binary = runtime_binary();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for name in ["home", "data", "config", "tmp", "window", "Course"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    let folder = root.join("Course");
    let at = |name: &str| root.join(name).display().to_string();
    let wrapper = root.join("magnesium");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nexec env -i PATH=/usr/bin:/bin HOME='{}' XDG_DATA_HOME='{}' XDG_CONFIG_HOME='{}' TMPDIR='{}' '{}' \"$@\"\n",
            at("home"),
            at("data"),
            at("config"),
            at("tmp"),
            binary.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    unsafe { std::env::set_var(runtime::PROGRAM_ENV, &wrapper) };

    runtime::init(&folder).unwrap();
    let control = folder.join(".magnesium");
    let config = fs::read_to_string(control.join("config.toml")).unwrap();
    let id = config
        .lines()
        .find_map(|line| line.strip_prefix("workspace_id = "))
        .unwrap()
        .trim_matches('"');
    use_an_earlier_bundle(&control);
    fs::remove_file(control.join("record.sqlite")).unwrap();
    let store_path = control.join("state.sqlite");
    let old = rusqlite::Connection::open(&store_path).unwrap();
    old.execute_batch(
        &fs::read_to_string(repo_root().join("tests/fixtures/learner_model/schema-2.sql")).unwrap(),
    )
    .unwrap();
    old.execute(
        "INSERT INTO workspace_meta(singleton,workspace_id,storage_family,schema_version,created_at_ms)
           VALUES(1,?1,'learner-model/v2',2,1000)",
        [id],
    )
    .unwrap();
    drop(old);
    let before = fs::read(&store_path).unwrap();

    let manager = Manager::new(
        Arc::new(Store::at(root.join("window"))),
        Arc::new(ClaudeCode::with_program(root.join("no-agent-needed"))),
        Arc::new(|_| {}),
    );
    let home = manager.open_folder(&folder).unwrap();
    assert_eq!(home.state, HomeState::NeedsUpgrade, "{home:?}");
    assert!(home.message.unwrap().contains("Your whole record is kept"));
    let refused = manager.open_session(false).unwrap_err().to_string();
    assert!(refused.contains("Upgrade it"), "{refused}");
    let cards = manager.library();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0].state, HomeState::NeedsUpgrade);
    assert_eq!(
        fs::read(&store_path).unwrap(),
        before,
        "the record is as it was"
    );
    assert_eq!(record_copies(&folder), 0);

    let home = manager.upgrade_folder().unwrap();
    assert_eq!(home.state, HomeState::Empty, "{home:?}");
    assert_eq!(record_copies(&folder), 1);
}
