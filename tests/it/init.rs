use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::support::{TestEnvironment, repo_root};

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
        "Skill(magnesium:checks)",
        "Skill(magnesium:help)",
        "Bash(magnesium digest)",
    ])
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            found.push(path);
        }
    }
    found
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
        "sessions: off until you type /magnesium:learn, /magnesium:papers or /magnesium:checks",
        "learner state: empty",
        "Claude Code plugin: allowed Magnesium's tools, plugin files and skills in .claude/settings.local.json\n",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
    let excluded = fs::read_to_string(&exclude).unwrap();
    for line in ["my-own-rule", ".magnesium/", ".claude/settings.local.json"] {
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
    let output = e
        .command_in(&e.root)
        .env("PATH", &e.root)
        .args(["init", "--json"])
        .arg(&nested)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let config = |folder: &Path| fs::read(folder.join(".magnesium/config.toml")).unwrap();
    assert_ne!(config(&nested), config(&e.workspace));
    assert!(!e.root.join(".magnesium").exists());
    let shared: Vec<_> = fs::read_dir(e.data_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(shared, ["claude-plugin"], "no learner state is shared");
}

#[test]
fn the_plugin_is_this_binarys_own_and_is_enabled_for_this_folder_only() {
    let e = new_folder();
    let local = folder_settings(&e);
    write(&local, r#"{"permissions":{"allow":["Read"]}}"#);
    let report = init(&e);
    assert_eq!(report["warnings"], json!([]), "{report}");
    assert_eq!(report["claude"]["enabled_everywhere"], false);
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
    let ask = json!(["mcp__plugin_magnesium_magnesium__record"]);
    let deny = json!(["mcp__plugin_magnesium_magnesium__*", "Read(//etc/**)"]);
    for (before, status, after) in [
        (json!({"enabledPlugins": on}), "enabled", None),
        (
            json!({"permissions": {"ask": ask, "deny": deny}}),
            "enabled",
            Some(json!({"ask": ask, "deny": deny})),
        ),
        (
            json!({"permissions": "allow everything"}),
            "enabled",
            Some(json!("allow everything")),
        ),
        (
            json!({"permissions": {"allow": "Read"}}),
            "enabled",
            Some(json!({"allow": "Read"})),
        ),
        (
            json!({"enabledPlugins": {"magnesium@magnesium": false}}),
            "disabled",
            None,
        ),
    ] {
        let e = new_folder();
        let local = folder_settings(&e);
        write(&local, &before.to_string());
        let report = init(&e);
        assert_eq!(report["claude"]["status"], status, "{report}");
        if status == "disabled" {
            assert_eq!(read_json(&local), before);
            continue;
        }
        let mut permissions = after.unwrap_or(json!({}));
        let another_shape = permissions.is_string() || permissions.get("allow").is_some();
        if !another_shape {
            permissions["allow"] = rules(&report);
        }
        assert_eq!(
            read_json(&local),
            json!({"permissions": permissions, "enabledPlugins": on})
        );
        let warned = report["warnings"]
            .to_string()
            .contains("Magnesium added no permission rules");
        assert_eq!(warned, another_shape, "{report}");
    }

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
    let before = fs::read(&index).unwrap();
    let said = e.refused(&["init"]);
    assert!(
        said.contains("Do not move or delete .magnesium/record.sqlite"),
        "{said}"
    );
    assert_eq!(fs::read(&index).unwrap(), before);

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
    for folder in ["", "index", "cache", "scratch", "backups"] {
        assert_eq!(mode(&e.control(folder)), 0o700, "{folder}");
    }
    for file in [
        "config.toml",
        "record.sqlite",
        "magnesiumignore",
        "index/source-search.sqlite",
    ] {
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
