use super::*;
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "magnesium-owner-{}",
            crate::workspace::os_random_hex(16)?
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn initialize(root: &Path, id: &str) {
    fs::create_dir_all(root.join(CONTROL_DIR)).unwrap();
    let mut config = WorkspaceConfig::new(root.join(CONTROL_DIR).join("config.toml"), id).unwrap();
    config.save().unwrap();
    crate::record::set_up(&Workspace::discover(root).unwrap().unwrap()).unwrap();
}
fn active(path: &Path) -> ResolvedWorkspace {
    let WorkspaceResolution::Active(value) = resolve_initialized(path).unwrap() else {
        panic!("workspace missing")
    };
    value
}
#[test]
fn subjects_share_parent_but_nested_workspace_is_independent() {
    let temp = TempDir::new().unwrap();
    initialize(temp.path(), "parent");
    fs::create_dir_all(temp.path().join("algebra/deep")).unwrap();
    fs::create_dir_all(temp.path().join("statistics")).unwrap();
    let algebra = active(&temp.path().join("algebra/deep"));
    let statistics = active(&temp.path().join("statistics"));
    assert_eq!(
        algebra.workspace().control(),
        statistics.workspace().control()
    );
    initialize(&temp.path().join("statistics"), "nested");
    let nested = active(&temp.path().join("statistics"));
    assert_eq!(nested.workspace_id(), "nested");
    assert_ne!(algebra.workspace().control(), nested.workspace().control());
}
#[test]
fn directory_move_preserves_local_identity_without_registry() {
    let temp = TempDir::new().unwrap();
    let original = temp.path().join("before");
    initialize(&original, "moving");
    let moved = temp.path().join("after");
    fs::rename(original, &moved).unwrap();
    let resolved = active(&moved);
    assert_eq!(resolved.workspace_id(), "moving");
    let canonical_moved = fs::canonicalize(&moved).unwrap();
    assert_eq!(
        resolved.workspace().control(),
        canonical_moved.join(CONTROL_DIR)
    );
}
#[test]
fn wrong_workspace_database_and_unknown_store_are_rejected_without_change() {
    let temp = TempDir::new().unwrap();
    initialize(temp.path(), "owner");
    let config_path = temp.path().join(CONTROL_DIR).join("config.toml");
    let mut config = WorkspaceConfig::new(config_path, "other").unwrap();
    config.save().unwrap();
    assert!(resolve_initialized(temp.path()).is_err());
    let record = temp.path().join(CONTROL_DIR).join("record.sqlite");
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(
            temp.path()
                .join(CONTROL_DIR)
                .join(format!("record.sqlite{suffix}")),
        );
    }
    fs::write(&record, b"unknown database").unwrap();
    assert!(resolve_initialized(temp.path()).is_err());
    assert_eq!(fs::read(record).unwrap(), b"unknown database");
}
#[cfg(unix)]
#[test]
fn managed_directory_cannot_follow_symlinks_or_parent_traversal() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new().unwrap();
    initialize(temp.path(), "owner");
    let outside = temp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, temp.path().join(CONTROL_DIR).join("cache")).unwrap();
    let resolved = active(temp.path());
    assert!(
        resolved
            .workspace()
            .private_dir(Path::new("cache/host-ordinals"))
            .is_err()
    );
    assert!(
        resolved
            .workspace()
            .private_dir(Path::new("../outside"))
            .is_err()
    );
    assert!(!outside.join("host-ordinals").exists());
}

#[cfg(unix)]
#[test]
fn rejects_control_and_database_symlinks() {
    use std::os::unix::fs::symlink;
    let temp = TempDir::new().unwrap();
    let target = temp.path().join("target");
    initialize(&target, "target");
    let alias = temp.path().join("alias");
    fs::create_dir(&alias).unwrap();
    symlink(target.join(CONTROL_DIR), alias.join(CONTROL_DIR)).unwrap();
    assert!(resolve_initialized(&alias).is_err());
    for name in ["record.sqlite", "state.sqlite"] {
        let store = target.join(CONTROL_DIR).join(name);
        let outside = temp.path().join(format!("outside-{name}"));
        if store.exists() {
            fs::rename(&store, &outside).unwrap();
        } else {
            fs::write(&outside, b"").unwrap();
        }
        symlink(&outside, &store).unwrap();
        assert!(resolve_initialized(&target).is_err(), "{name}");
        fs::remove_file(&store).unwrap();
    }
}
