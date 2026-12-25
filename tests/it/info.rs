use std::fs;

use serde_json::{Value, json};

use crate::support::{TestEnvironment, lesson::Lesson, v2};

#[test]
fn info_counts_what_is_kept_shows_none_of_it_and_makes_nothing() {
    let e = TestEnvironment::new();
    let outside = e.json(&["info", "--json"]);
    assert_eq!(outside["active"], false);
    assert_eq!(outside["reason"], "workspace_not_initialized");
    assert!(!e.control("").exists());
    v2::init(&e);
    v2::start(&e, "monday");
    v2::prompt(&e, "monday", Some("1"), "What does b mean?");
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
fn a_record_of_another_kind_is_refused_and_left_as_it_is() {
    let e = TestEnvironment::study();
    let settled = "DROP TABLE meta; PRAGMA journal_mode=DELETE;";
    v2::record(&e).execute_batch(settled).unwrap();
    let before = fs::read(e.control("record.sqlite")).unwrap();
    let said = e.refused(&["info", "--json"]);
    assert!(said.contains("not a Magnesium record"), "{said}");
    assert_eq!(fs::read(e.control("record.sqlite")).unwrap(), before);
}

#[test]
fn the_study_day_begins_at_the_hour_the_folders_config_names() {
    let l = Lesson::new();
    l.wait(-4 * 60);
    let config = fs::read_to_string(l.e.control("config.toml")).unwrap();
    let set =
        |line: &str| fs::write(l.e.control("config.toml"), format!("{config}{line}")).unwrap();
    let digest = || serde_json::from_str::<Value>(&l.prints(&["digest"])).unwrap();
    let today = || [&l.read(&["closing"]), &digest()].map(|shown| shown["today"].clone());
    assert_eq!(today(), ["2027-01-11", "2027-01-11"]);
    set("rollover_hour = 12\n");
    assert_eq!(today(), ["2027-01-10", "2027-01-10"]);
    set("rollover_hour = 13\n");
    for refused in ["info", "closing", "map"] {
        let said = l.e.refused(&[refused]);
        assert!(said.contains("`rollover_hour` is the hour"), "{said}");
    }
}

#[test]
fn the_program_says_the_version_and_the_commit_it_was_built_from() {
    let e = TestEnvironment::new();
    let commit = option_env!("MAGNESIUM_BUILD_COMMIT").map_or("", str::trim);
    let plus = if commit.is_empty() { "" } else { "+" };
    let version = format!("magnesium {}{plus}{commit}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(e.run(&["--version"]).stdout, version.as_bytes());
}
