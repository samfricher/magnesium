use std::fs;
use std::path::Path;

use rusqlite::Connection;
use serde_json::json;

use crate::support::{TestEnvironment, repo_root, sources, v2};

fn holds(bytes: &[u8], secret: &str) -> bool {
    bytes
        .windows(secret.len())
        .any(|window| window == secret.as_bytes())
}

fn assert_nowhere(folder: &Path, secret: &str) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_nowhere(&path, secret);
        } else {
            let found = holds(&fs::read(&path).unwrap(), secret);
            assert!(!found, "the secret is in {}", path.display());
        }
    }
}

#[test]
fn a_file_with_a_secret_in_it_is_never_indexed_or_shown() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let secret = repo_root().join("tests/fixtures/security/secret-content.md");
    fs::copy(secret, e.workspace.join("lesson.md")).unwrap();
    fs::write(e.workspace.join("normal.md"), "ordinary phrase").unwrap();
    v2::init(&e);
    sources::prepare_text_fixture_separately(&e, "normal.md", "ordinary phrase");
    let found = v2::tool(
        &e,
        "claude",
        "s",
        "search_sources",
        json!({"query": "ordinary phrase secret"}),
    );
    let hits = found["hits"].as_array().unwrap();
    assert!(
        !hits.is_empty() && hits.iter().all(|hit| hit["path"] == "normal.md"),
        "{found}"
    );
    let kept: (Option<String>, i64) = Connection::open(e.control("index/source-search.sqlite"))
        .unwrap()
        .query_row(
            "SELECT content_sha256, (SELECT count(*) FROM source_candidates c WHERE c.manifest_id = m.manifest_id)
             FROM source_manifest m WHERE display_path = 'lesson.md'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept, (None, 0));
    assert_nowhere(&e.control(""), "fixture-only-not-a-real-secret");
}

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
        assert!(!holds(&said, "PRIVATE_OUTSIDE"), "{name}");
        assert_eq!(fs::read(&outside).unwrap(), b"PRIVATE_OUTSIDE", "{name}");
        assert!(e.control(name).is_symlink(), "{name}");
    }
}
