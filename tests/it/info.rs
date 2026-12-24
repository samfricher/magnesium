use std::fs;

use serde_json::{Value, json};

use crate::support::{TestEnvironment, v2};

#[test]
fn info_counts_what_is_kept_shows_none_of_it_and_makes_nothing() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let outside = e.json(&["info", "--json"]);
    assert_eq!(outside["active"], false);
    assert_eq!(outside["reason"], "workspace_not_initialized");
    assert!(!e.control("").exists());
    v2::init(&e);
    v2::start(&e, "claude", "monday");
    let kept = v2::record(&e);
    kept.execute_batch("PRAGMA wal_autocheckpoint=0").unwrap();
    v2::prompt(&e, "claude", "monday", Some("1"), "What does b mean?");
    let report = e.json(&["info", "--json"]);
    assert_eq!(report["active"], true);
    assert_eq!(report["last_hook_error"], Value::Null);
    assert_eq!(report["runtime_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        report["record"],
        json!({"version": 10, "messages": 2, "turns": 0, "answers": 0})
    );
    assert!(!report.to_string().contains("What does b mean?"));
}

#[test]
fn a_record_from_a_later_version_or_of_another_kind_is_refused_and_left_as_it_is() {
    let e = TestEnvironment::study();
    for (change, why) in [
        (
            "UPDATE meta SET value = '99' WHERE key = 'version'",
            "written by a newer Magnesium (record version 99",
        ),
        ("DROP TABLE meta", "not a Magnesium record"),
    ] {
        let settled = format!("{change}; PRAGMA wal_checkpoint(TRUNCATE);");
        v2::record(&e).execute_batch(&settled).unwrap();
        let before = fs::read(e.control("record.sqlite")).unwrap();
        let said = e.refused(&["info", "--json"]);
        assert!(said.contains(why), "{said}");
        assert_eq!(fs::read(e.control("record.sqlite")).unwrap(), before);
    }
}

#[test]
fn the_program_says_its_version_and_names_only_the_commands_meant_for_people() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let said = |argument: &str| String::from_utf8(e.run(&[argument]).stdout).unwrap();
    let commit = option_env!("MAGNESIUM_BUILD_COMMIT").map_or("", str::trim);
    let plus = if commit.is_empty() { "" } else { "+" };
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        said("--version"),
        format!("magnesium {version}{plus}{commit}\n")
    );
    let help = said("--help");
    for command in ["init", "info", "digest", "searchable"] {
        assert!(help.contains(command), "{command}: {help}");
    }
    assert!(!help.contains("_internal"), "{help}");
}
