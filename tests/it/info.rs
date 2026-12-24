use std::fs;

use chrono::Local;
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
fn the_study_day_begins_at_the_hour_the_folders_config_names() {
    let e = TestEnvironment::study();
    let now = Local::now();
    let eight = now.date_naive().and_hms_opt(8, 0, 0).unwrap();
    let ahead = eight.and_local_timezone(Local).unwrap() - now;
    let clock = e.root.join("clock");
    fs::write(&clock, ahead.num_milliseconds().to_string()).unwrap();
    let config = fs::read_to_string(e.control("config.toml")).unwrap();
    let mut days = Vec::new();
    for line in ["", "rollover_hour = 12\n", "rollover_hour = 13\n"] {
        fs::write(e.control("config.toml"), format!("{config}{line}")).unwrap();
        let mut command = e.command();
        command.env("MAGNESIUM_TEST_AHEAD", &clock);
        let shown = command.args(["closing", "--json"]).output().unwrap();
        let shown: Value = serde_json::from_slice(&shown.stdout).unwrap_or_default();
        days.push(shown["today"].as_str().unwrap_or("refused").to_owned());
    }
    let today = now.date_naive();
    assert_eq!(days[0], today.to_string());
    assert_eq!(days[1], today.pred_opt().unwrap().to_string());
    assert!(e.refused(&["info"]).contains("`rollover_hour` is the hour"));
}

#[test]
fn the_program_says_the_version_and_the_commit_it_was_built_from() {
    let e = TestEnvironment::from_fixture("basic").unwrap();
    let commit = option_env!("MAGNESIUM_BUILD_COMMIT").map_or("", str::trim);
    let plus = if commit.is_empty() { "" } else { "+" };
    let version = format!("magnesium {}{plus}{commit}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(e.run(&["--version"]).stdout, version.as_bytes());
}
