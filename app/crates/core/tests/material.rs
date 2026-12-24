#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use mg_core::{material, paths, runtime};
use serde_json::{Value, json};

fn built_program() -> PathBuf {
    if let Some(binary) = std::env::var_os("MAGNESIUM_TEST_BINARY").filter(|v| !v.is_empty()) {
        return PathBuf::from(binary);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let status = Command::new("cargo")
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .args(["build", "--release", "--locked", "--bin", "magnesium"])
        .status()
        .expect("cargo runs");
    assert!(status.success(), "the runtime did not build");
    root.join("target/release/magnesium")
}

fn found_by_the_tutor(program: &Path, folder: &Path, query: &str) -> Vec<String> {
    let asked = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "search_sources", "arguments": {"query": query, "limit": 5}}}),
    ]
    .map(|line| format!("{line}\n"))
    .concat();
    let mut command = runtime::command(program);
    command.current_dir(folder).args(runtime::TOOL_SERVER);
    let said = paths::run_with(command, &asked, Duration::from_secs(60)).unwrap();
    let answer: Value = serde_json::from_str(said.lines().last().unwrap()).unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let found: Value = serde_json::from_str(text).unwrap();
    let hits = found["hits"].as_array().unwrap().iter();
    hits.map(|hit| hit["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn what_is_dropped_on_a_course_is_found_by_the_tutors_search_or_said_not_to_be() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, folder, dropped) = (root.join("home"), root.join("Course"), root.join("dropped"));
    for made in [&home, &folder, &dropped] {
        fs::create_dir_all(made).unwrap();
    }
    let program = root.join("magnesium");
    let script = format!(
        "#!/bin/sh\nexec env -i PATH=/usr/bin:/bin HOME='{}' MAGNESIUM_SESSION=on CLAUDE_CODE_SESSION_ID=material '{}' \"$@\"\n",
        home.display(),
        built_program().display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    unsafe { std::env::set_var(runtime::PROGRAM_ENV, &program) };
    runtime::init(&folder).unwrap();

    let sources = [
        "Week 4.md",
        "api tokens.md",
        "Week 4 deck.pptx",
        "Midterm answer key.md",
    ]
    .map(|name| dropped.join(name));
    for source in &sources {
        fs::write(source, "The posterior is proportional to the prior.").unwrap();
    }
    let added = material::add(&folder, &sources);

    assert_eq!(
        added.lines,
        [
            "Added 3 files to Study/materials.",
            "1 file looks like an answer key. It is added, and this window keeps it closed.",
            "Search leaves out \"api tokens.md\" because its name has the word \"tokens\". Rename it and add it again.",
            "Search does not read .pptx files, so \"Week 4 deck.pptx\" cannot be searched. A PDF of it can be.",
        ]
    );
    let found = found_by_the_tutor(&program, &folder, "posterior prior");
    assert!(found.contains(&"Study/materials/Week 4.md".to_owned()));
    assert!(!found.concat().contains("tokens"), "{found:?}");
}
