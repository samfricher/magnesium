use super::*;
#[test]
fn fresh_config_holds_only_its_schema_and_local_identity() {
    let root = std::env::temp_dir().join(format!(
        "magnesium-config-{}",
        crate::workspace::os_random_hex(16).unwrap()
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join("config.toml");
    let mut config = WorkspaceConfig::new(path.clone(), "workspace-a").unwrap();
    config.save().unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "schema_version = 1\nworkspace_id = \"workspace-a\"\n"
    );
    assert_eq!(
        WorkspaceConfig::load(&path).unwrap().workspace_id(),
        "workspace-a"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_tools_table_survives_load_and_save() {
    let root = std::env::temp_dir().join(format!(
        "magnesium-config-{}",
        crate::workspace::os_random_hex(16).unwrap()
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join("config.toml");
    fs::write(
        &path,
        "schema_version = 1\nworkspace_id = \"workspace-a\"\n\n[tools]\ntectonic = \"declined\"\n",
    )
    .unwrap();
    let mut config = WorkspaceConfig::load(&path).unwrap();
    assert_eq!(config.workspace_id(), "workspace-a");
    config.save().unwrap();
    let saved: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
    assert_eq!(saved["tools"]["tectonic"].as_str(), Some("declined"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_switch_of_an_earlier_version_is_left_alone() {
    let root = std::env::temp_dir().join(format!(
        "magnesium-config-{}",
        crate::workspace::os_random_hex(16).unwrap()
    ));
    fs::create_dir(&root).unwrap();
    let path = root.join("config.toml");
    let text = "schema_version = 1\nworkspace_id = \"workspace-a\"\ncore_rules = false\nopener = \"block\"\nrollover_hour = 5\n";
    fs::write(&path, text).unwrap();
    let mut config = WorkspaceConfig::load(&path).unwrap();
    config.save().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    fs::remove_dir_all(root).unwrap();
}
