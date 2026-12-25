use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::support::{TestEnvironment, files_under, repo_root};

fn new_folder() -> TestEnvironment {
    TestEnvironment::from_fixture("basic").unwrap()
}

fn init(e: &TestEnvironment) -> Value {
    e.json(&["init", "--json"])
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn folder_settings(e: &TestEnvironment) -> PathBuf {
    e.workspace.join(".claude/settings.local.json")
}

fn user_settings(report: &Value) -> PathBuf {
    PathBuf::from(report["claude"]["user_settings"].as_str().unwrap())
}

fn plugin_dir(report: &Value) -> PathBuf {
    let settings = read_json(&user_settings(report));
    let source = &settings["extraKnownMarketplaces"]["magnesium"]["source"];
    assert_eq!(source["source"], "directory");
    PathBuf::from(source["path"].as_str().unwrap())
}

fn rules(report: &Value) -> Value {
    let folder = plugin_dir(report).to_str().unwrap().replace('\\', "/");
    let folder = match folder.split_once(':') {
        Some((drive, rest)) if cfg!(windows) => format!("/{}{rest}", drive.to_ascii_lowercase()),
        _ => folder,
    };
    json!([
        "mcp__plugin_magnesium_magnesium__*",
        format!("Read(/{folder}/**)"),
        "Skill(magnesium:learn)",
        "Skill(magnesium:papers)",
        "Skill(magnesium:help)",
        "Bash(magnesium digest)",
    ])
}

#[test]
fn init_makes_an_empty_study_folder_once_and_leaves_the_learners_files_alone() {
    let e = new_folder();
    let git = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&e.workspace)
        .status();
    assert!(git.unwrap().success());
    let exclude = e.workspace.join(".git/info/exclude");
    write(&exclude, "my-own-rule");
    write(&e.workspace.join("AGENTS.md"), "the learner's own");

    let output = e.run(&["init"]);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    for line in [
        "sessions: off until you type /magnesium:learn or /magnesium:papers",
        "learner state: empty",
        "Claude Code plugin: allowed Magnesium's tools, plugin files and skills in .claude/settings.local.json\n",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
    let excluded = fs::read_to_string(&exclude).unwrap();
    for line in [
        "my-own-rule",
        ".magnesium/",
        "**/.claude/settings.local.json",
    ] {
        let times = excluded.lines().filter(|kept| *kept == line).count();
        assert_eq!(times, 1, "{line}: {excluded}");
    }
    let info = e.json(&["info", "--json"]);
    assert_eq!(info["record"]["messages"], 0, "{info}");

    let kept = [e.control("config.toml"), exclude, folder_settings(&e)];
    let before = kept.each_ref().map(|path| fs::read(path).unwrap());
    let report = init(&e);
    assert_eq!(report["ok"], true);
    assert_eq!(report["learner_state"], "preserved");
    assert_eq!(report["claude"]["status"], "enabled");
    assert_eq!(report["claude"]["added_rules"], json!([]));
    assert_eq!(before, kept.each_ref().map(|path| fs::read(path).unwrap()));
    let own = fs::read_to_string(e.workspace.join("AGENTS.md")).unwrap();
    assert_eq!(own, "the learner's own");

    let nested = e.workspace.join("statistics");
    fs::create_dir(&nested).unwrap();
    let mut command = e.command_in(&e.root);
    if cfg!(windows) {
        command.env_remove("HOME");
    }
    let output = command
        .env("PATH", &e.root)
        .args(["init", "--json"])
        .arg(&nested)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["claude"]["status"], "enabled", "{report}");
    let config = |folder: &Path| fs::read(folder.join(".magnesium/config.toml")).unwrap();
    assert_ne!(config(&nested), config(&e.workspace));
    assert!(!e.root.join(".magnesium").exists());
    let shared: Vec<_> = fs::read_dir(e.data_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(shared, ["claude-plugin"], "no learner state is shared");
}

#[cfg(unix)]
#[test]
fn init_does_not_write_through_a_link_in_place_of_the_git_exclude_file() {
    let e = new_folder();
    let outside = e.root.join("shared-ignore");
    write(&outside, "their own\n");
    let info = e.workspace.join(".git/info");
    fs::create_dir_all(&info).unwrap();
    for (file, text) in [
        ("HEAD", "ref: refs/heads/main\n"),
        ("config", "[core]\n\trepositoryformatversion = 0\n"),
    ] {
        write(&e.workspace.join(".git").join(file), text);
    }
    for folder in ["objects", "refs"] {
        fs::create_dir(e.workspace.join(".git").join(folder)).unwrap();
    }
    std::os::unix::fs::symlink(&outside, info.join("exclude")).unwrap();
    let said = e.refused(&["init"]);
    assert!(said.contains("is a symbolic link"), "{said}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "their own\n");
}

#[test]
fn the_plugin_is_this_binarys_own_and_is_enabled_for_this_folder_only() {
    let e = new_folder();
    let local = folder_settings(&e);
    write(&local, r#"{"permissions":{"allow":["Read"]}}"#);
    let report = init(&e);
    assert_eq!(report["warnings"], json!([]), "{report}");
    assert_eq!(report["claude"]["added_rules"], rules(&report));
    let settings = read_json(&user_settings(&report));
    assert_eq!(settings.as_object().unwrap().len(), 1, "{settings}");
    let mut allow = vec![json!("Read")];
    allow.extend(rules(&report).as_array().unwrap().clone());
    assert_eq!(
        read_json(&local),
        json!({"permissions": {"allow": allow}, "enabledPlugins": {"magnesium@magnesium": true}})
    );

    let (ours, theirs) = (repo_root().join("claude-plugin"), plugin_dir(&report));
    write(&theirs.join("skills/checks/SKILL.md"), "no longer shipped");
    write(&theirs.join("skills/learn/plan.md"), "no longer shipped");
    assert_eq!(init(&e)["claude"]["status"], "enabled");
    assert!(!theirs.join("skills/checks").exists());
    let mut wanted: Vec<_> = files_under(&ours)
        .into_iter()
        .map(|path| {
            let bytes = fs::read(&path).unwrap();
            (path.strip_prefix(&ours).unwrap().to_owned(), bytes)
        })
        .collect();
    let guide = fs::read(repo_root().join("docs/user-guide.md")).unwrap();
    wanted.push((PathBuf::from("skills/help/user-guide.md"), guide));
    assert_eq!(files_under(&theirs).len(), wanted.len());
    for (relative, bytes) in wanted {
        let copied = fs::read(theirs.join(&relative)).unwrap();
        assert!(copied == bytes, "{} is not ours", relative.display());
    }
    let manifest = read_json(&theirs.join(".claude-plugin/plugin.json"));
    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn what_the_learner_chose_in_claude_code_stays() {
    let on = json!({"magnesium@magnesium": true});
    let ask =
        json!({"ask": ["mcp__plugin_magnesium_magnesium__record"], "deny": ["Read(//etc/**)"]});
    for (before, permissions, has_a_list) in [
        (json!({"enabledPlugins": on}), json!({}), true),
        (json!({"permissions": ask}), ask.clone(), true),
        (json!({"permissions": "all"}), json!("all"), false),
        (
            json!({"permissions": {"allow": "Read"}}),
            json!({"allow": "Read"}),
            false,
        ),
    ] {
        let e = new_folder();
        write(&folder_settings(&e), &before.to_string());
        let report = init(&e);
        assert_eq!(report["claude"]["status"], "enabled", "{report}");
        let mut wanted = json!({"permissions": permissions, "enabledPlugins": on});
        if has_a_list {
            wanted["permissions"]["allow"] = rules(&report);
        }
        assert_eq!(read_json(&folder_settings(&e)), wanted);
        let warnings = report["warnings"].to_string();
        assert_eq!(warnings.contains("added no permission rules"), !has_a_list);
    }

    let e = new_folder();
    let off = json!({"enabledPlugins": {"magnesium@magnesium": false}});
    write(&folder_settings(&e), &off.to_string());
    assert_eq!(init(&e)["claude"]["status"], "disabled");
    assert_eq!(read_json(&folder_settings(&e)), off);

    let e = new_folder();
    let user = user_settings(&init(&e));
    let foreign = r#"{"extraKnownMarketplaces":{"magnesium":{"source":{"source":"github","repo":"someone/magnesium"}}}}"#;
    fs::write(&user, foreign).unwrap();
    let rejected = init(&e);
    assert_eq!(rejected["claude"]["status"], "rejected", "{rejected}");
    assert!(
        rejected["claude"]["reason"]
            .to_string()
            .contains("different `magnesium` plugin source"),
        "{rejected}"
    );
    assert_eq!(fs::read_to_string(&user).unwrap(), foreign);
}

#[test]
fn a_store_init_cannot_use_is_refused_and_left_as_it_is() {
    let e = TestEnvironment::study();
    let refused_whole = |name: &str, bytes: &[u8], why: &str| {
        let path = e.control(name);
        let good = fs::read(&path).unwrap();
        fs::write(&path, bytes).unwrap();
        let said = e.refused(&["init"]);
        assert!(said.contains(why), "{name}: {said}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name} was changed");
        fs::write(&path, good).unwrap();
    };
    refused_whole(
        "config.toml",
        b"workspace_id = [not valid TOML\n",
        "rerun `magnesium init` to resume",
    );
    refused_whole("record.sqlite", b"some other database", "record");

    let index = e.control("index/source-search.sqlite");
    let conn = Connection::open(&index).unwrap();
    conn.pragma_update(None, "user_version", 7).unwrap();
    drop(conn);
    e.run(&["init"]);
    let version: i64 = Connection::open(&index)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 12);

    let other = TestEnvironment::study();
    let copied = other.control("record.sqlite");
    fs::copy(e.control("record.sqlite"), &copied).unwrap();
    let before = fs::read(&copied).unwrap();
    let said = other.refused(&["info", "--json"]);
    assert!(said.contains("workspace_mismatch"), "{said}");
    assert_eq!(fs::read(&copied).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn what_init_makes_is_private_and_never_written_through_a_link() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

    let e = new_folder();
    let report = init(&e);
    for folder in ["", "index"] {
        assert_eq!(mode(&e.control(folder)), 0o700, "{folder}");
    }
    for file in ["config.toml", "record.sqlite", "index/source-search.sqlite"] {
        assert_eq!(mode(&e.control(file)), 0o600, "{file}");
    }
    let ordinary = e.workspace.join("ordinary.txt");
    fs::write(&ordinary, "").unwrap();
    assert_eq!(mode(&folder_settings(&e)), mode(&ordinary));

    let outside = e.root.join("outside");
    write(&outside.join("plugin.json"), "unrelated");
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
    let untouched = || {
        assert_eq!(files_under(&outside), [outside.join("plugin.json")]);
        let text = fs::read_to_string(outside.join("plugin.json")).unwrap();
        assert_eq!((text.as_str(), mode(&outside)), ("unrelated", 0o755));
    };
    let dropped = plugin_dir(&report).join("skills/dropped");
    symlink(&outside, &dropped).unwrap();
    init(&e);
    assert!(!dropped.is_symlink());
    untouched();
    let managed = plugin_dir(&report).join(".claude-plugin");
    fs::remove_dir_all(&managed).unwrap();
    symlink(&outside, &managed).unwrap();
    let second = init(&e);
    assert_eq!(second["claude"]["status"], "rejected", "{second}");
    assert!(
        second["claude"]["reason"]
            .to_string()
            .contains(".claude-plugin"),
        "{second}"
    );
    untouched();

    let linked = new_folder();
    symlink(&outside, linked.workspace.join(".magnesium")).unwrap();
    let said = linked.refused(&["init"]);
    assert!(said.contains("symbolic link"), "{said}");
    untouched();
}
