use std::fs;

use crate::support::TestEnvironment;

#[test]
fn a_damaged_config_is_reported_without_its_text() {
    let e = TestEnvironment::study();
    let damaged = include_bytes!("../fixtures/security/malformed-config.toml");
    fs::write(e.control("config.toml"), damaged).unwrap();
    let said = e.refused(&["info", "--json"]);
    assert!(said.contains("invalid TOML"), "{said}");
    assert!(!said.contains("SECURITY_CONFIG_SENTINEL_7f3c"), "{said}");
}

#[cfg(unix)]
#[test]
fn a_store_that_is_a_link_is_refused_and_what_it_points_at_is_left_alone() {
    use crate::support::v2;
    use serde_json::json;

    for name in [
        "record.sqlite",
        "record.sqlite-wal",
        "record.sqlite-shm",
        "index/source-search.sqlite",
    ] {
        let e = TestEnvironment::study();
        let outside = e.root.join("outside");
        fs::write(&outside, "PRIVATE_OUTSIDE").unwrap();
        let _ = fs::remove_file(e.control(name));
        std::os::unix::fs::symlink(&outside, e.control(name)).unwrap();
        let search = json!({"query": "lesson"});
        let refused = match name.starts_with("index") {
            true => v2::tool_output(&e, "claude", "s", "search_sources", search),
            false => e.run(&["info", "--json"]),
        };
        assert!(!refused.status.success(), "{name}: {refused:?}");
        let said = [refused.stdout, refused.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(said.contains("symbolic link"), "{name}: {said}");
        assert!(!said.contains("PRIVATE_OUTSIDE"), "{name}");
        assert_eq!(fs::read(&outside).unwrap(), b"PRIVATE_OUTSIDE", "{name}");
        assert!(e.control(name).is_symlink(), "{name}");
    }
}
