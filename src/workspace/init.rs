use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Map, Value, json};

use super::{
    CONTROL_DIR, GlobalPaths, UNFINISHED_WRITE, Workspace, config, create_private_dir_all,
    reject_symlink_components, sync_to_disk, write_private_atomic, write_user_owned_atomic,
};

const LOCAL_SETTINGS: &str = ".claude/settings.local.json";
const PLUGIN_ID: &str = "magnesium@magnesium";
const TOOLS_RULE: &str = "mcp__plugin_magnesium_magnesium__*";

macro_rules! plugin_files {
    ($($path:literal),* $(,)?) => {
        [$(($path, include_str!(concat!("../../claude-plugin/", $path)))),*]
    };
}

const PLUGIN_FILES: [(&str, &str); 15] = plugin_files![
    ".claude-plugin/marketplace.json",
    ".claude-plugin/plugin.json",
    ".mcp.json",
    "hooks/hooks.json",
    "skills/learn/SKILL.md",
    "skills/papers/SKILL.md",
    "skills/papers/templates/drills.md",
    "skills/papers/templates/past-papers-README.md",
    "skills/papers/templates/preamble.tex",
    "skills/papers/templates/build.sh",
    "skills/papers/templates/paper.md",
    "skills/help/SKILL.md",
    "agents/planner.md",
    "agents/lookup.md",
    "agents/examiner.md",
];
const USER_GUIDE: (&str, &str) = (
    "skills/help/user-guide.md",
    include_str!("../../docs/user-guide.md"),
);

trait Told<T> {
    fn told(self, action: &str, path: &Path) -> Result<T, String>;
}

impl<T> Told<T> for io::Result<T> {
    fn told(self, action: &str, path: &Path) -> Result<T, String> {
        self.map_err(|error| format!("cannot {action} {}: {error}", path.display()))
    }
}

pub(crate) fn run_init(path: Option<&PathBuf>, as_json: bool) -> ExitCode {
    match initialize(path.map_or(Path::new("."), PathBuf::as_path)) {
        Ok(mut report) => {
            let root = PathBuf::from(report["root"].as_str().unwrap_or_default());
            let indexing = crate::retrieval::start_background_index(&root);
            if as_json {
                report["ok"] = json!(true);
                report["indexing"] = json!(indexing);
                println!("{report}");
            } else {
                print_report(&report);
                if indexing == "started" {
                    println!("Search: indexing this folder's files in the background");
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": error}));
            }
            eprintln!("magnesium init failed: {error}");
            if !as_json {
                eprintln!("Fix the reported path and rerun `magnesium init` to resume.");
            }
            ExitCode::FAILURE
        }
    }
}

#[derive(Default)]
struct Paths(Vec<(&'static str, PathBuf)>);

impl Paths {
    fn add(&mut self, change: &'static str, path: PathBuf) {
        if !self.0.contains(&(change, path.clone())) {
            self.0.push((change, path));
        }
    }

    fn add_file(
        &mut self,
        path: io::Result<PathBuf>,
        make: impl FnOnce(&Path, bool) -> Result<(), String>,
    ) -> Result<bool, String> {
        let path = path.map_err(|error| {
            format!("{error}; replace it with a real file or directory and rerun initialization")
        })?;
        let existed = path.exists();
        make(&path, existed)?;
        self.add(if existed { "verified" } else { "created" }, path);
        Ok(existed)
    }

    fn list(&self, change: &str) -> Vec<String> {
        let changed = self.0.iter().filter(|(kind, _)| *kind == change);
        changed
            .map(|(_, path)| path.display().to_string())
            .collect()
    }
}

fn initialize(folder: &Path) -> Result<Value, String> {
    let root = fs::canonicalize(folder).told("resolve workspace path", folder)?;
    if !root.is_dir() {
        return Err(format!(
            "workspace path {} is not a directory",
            root.display()
        ));
    }
    let workspace = Workspace::at(root.clone());
    let global = GlobalPaths::resolve().told("resolve platform data directory", &root)?;
    let mut paths = Paths::default();
    let mut warnings = Vec::new();

    for folder in ["", "index", "backups"] {
        paths.add_file(workspace.private_file(folder), |path, _| {
            create_private_dir_all(path).told("create private directory", path)
        })?;
    }
    paths.add_file(workspace.private_file("config.toml"), |path, existed| {
        if existed {
            config::load(path).map(|_| ())
        } else {
            config::create(path).told("create Magnesium config", path)
        }
    })?;
    let had_record = paths.add_file(workspace.private_file("record.sqlite"), |_, _| {
        crate::record::any_lesson(&workspace).map(|_| ())
    })?;
    paths.add_file(
        workspace.private_file("index/source-search.sqlite"),
        |path, _| crate::retrieval::Index::initialize(path).map_err(|error| error.to_string()),
    )?;
    paths.add_file(
        workspace.private_file("magnesiumignore"),
        |path, existed| {
            if existed {
                return Ok(());
            }
            write_private_atomic(path, b"").told("create magnesiumignore", path)
        },
    )?;

    exclude_from_git(&root, &format!("{CONTROL_DIR}/"), &mut paths)?;
    let claude = set_up_plugin(&root, &global.claude_plugin(), &mut warnings)
        .unwrap_or_else(|reason| json!({"status": "rejected", "reason": reason}));
    if claude["status"] == "enabled"
        && let Err(error) = exclude_from_git(&root, LOCAL_SETTINGS, &mut paths)
    {
        warnings.push(format!(
            "warning: could not keep {LOCAL_SETTINGS} out of Git: {error}"
        ));
    }
    Ok(json!({
        "root": root.display().to_string(),
        "warnings": warnings,
        "created": paths.list("created"),
        "modified": paths.list("modified"),
        "verified": paths.list("verified"),
        "sessions": "off_until_a_study_command",
        "learner_state": if had_record { "preserved" } else { "empty" },
        "claude": claude,
    }))
}

fn exclude_from_git(root: &Path, managed: &str, paths: &mut Paths) -> Result<(), String> {
    let Some((prefix, exclude)) = git_exclude_file(root)? else {
        return Ok(());
    };
    let pattern = if prefix.is_empty() {
        managed.to_owned()
    } else {
        format!("/{}{managed}", escaped_for_git(&prefix))
    };
    if exclude.is_symlink() {
        return Err(format!(
            "Git private exclude {} is a symbolic link; replace it with a regular file before rerunning initialization",
            exclude.display()
        ));
    }
    let existed = exclude.exists();
    let current = match existed {
        true => fs::read(&exclude).told("read Git private exclude", &exclude)?,
        false => Vec::new(),
    };
    if current
        .split(|byte| *byte == b'\n')
        .any(|line| line.trim_ascii_end() == pattern.as_bytes())
    {
        paths.add("verified", exclude);
        return Ok(());
    }
    let separator = match current.last() {
        None | Some(b'\n') => "",
        Some(_) => "\n",
    };
    fs::create_dir_all(exclude.parent().unwrap_or(root))
        .and_then(|()| {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&exclude)?;
            file.write_all(format!("{separator}{pattern}\n").as_bytes())?;
            sync_to_disk(&file)
        })
        .told("write Git private exclude", &exclude)?;
    paths.add(if existed { "modified" } else { "created" }, exclude);
    Ok(())
}

fn git_exclude_file(root: &Path) -> Result<Option<(String, PathBuf)>, String> {
    let may_be_in_a_repository = set_in_environment("GIT_DIR").is_some()
        || root
            .ancestors()
            .any(|folder| folder.join(".git").symlink_metadata().is_ok());
    if !may_be_in_a_repository {
        return Ok(None);
    }
    let output = match Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--show-prefix", "--git-path", "info/exclude"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        output => output.told("run Git in", root)?,
    };
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8(output.stdout).map_err(|_| "Git returned a non-UTF-8 path")?;
    let mut lines = text.lines();
    match (lines.next(), lines.next()) {
        (Some(prefix), Some(exclude)) => Ok(Some((prefix.to_owned(), root.join(exclude)))),
        _ => Err("Git did not report an info/exclude path".to_owned()),
    }
}

fn escaped_for_git(path: &str) -> String {
    let mut escaped = String::new();
    for letter in path.chars() {
        if matches!(letter, '\\' | '[' | '*' | '?') {
            escaped.push('\\');
        }
        escaped.push(letter);
    }
    escaped
}

fn set_in_environment(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn set_up_plugin(root: &Path, plugin: &Path, warnings: &mut Vec<String>) -> Result<Value, String> {
    write_plugin_files(plugin)?;
    let user_settings = set_in_environment("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let home = set_in_environment("HOME")
                .or_else(|| set_in_environment("USERPROFILE").filter(|_| cfg!(windows)))?;
            Some(Path::new(&home).join(".claude"))
        })
        .ok_or(if cfg!(windows) {
            "no Claude Code settings directory (set HOME, USERPROFILE or CLAUDE_CONFIG_DIR)"
        } else {
            "no Claude Code settings directory (set HOME or CLAUDE_CONFIG_DIR)"
        })?
        .join("settings.json");
    let enabled_everywhere = declare_marketplace(&user_settings, plugin)?;
    let local = root.join(LOCAL_SETTINGS);
    let added = enable_here(root, &local, &permission_rules(plugin), warnings)?;
    Ok(match added {
        Some(added_rules) => json!({
            "status": "enabled",
            "plugin": PLUGIN_ID,
            "user_settings": user_settings,
            "folder_settings": local,
            "enabled_everywhere": enabled_everywhere,
            "added_rules": added_rules,
        }),
        None => json!({"status": "disabled", "plugin": PLUGIN_ID, "folder_settings": local}),
    })
}

fn shipped_files() -> impl Iterator<Item = (&'static str, &'static str)> {
    PLUGIN_FILES.into_iter().chain([USER_GUIDE])
}

fn write_plugin_files(plugin: &Path) -> Result<(), String> {
    for (relative, content) in shipped_files() {
        let path = plugin.join(relative);
        reject_symlink_components(&path, plugin).map_err(|error| {
            format!(
                "the managed Claude plugin path {} is unsafe ({error}); replace it with a real directory or file, then rerun magnesium init",
                path.display()
            )
        })?;
        if fs::read(&path).ok().as_deref() != Some(content.as_bytes()) {
            write_private_atomic(&path, content.as_bytes())
                .map_err(|error| format!("could not write {}: {error}", path.display()))?;
        }
    }
    remove_files_no_longer_shipped(plugin, plugin)
}

fn remove_files_no_longer_shipped(folder: &Path, plugin: &Path) -> Result<(), String> {
    for entry in fs::read_dir(folder).told("read", folder)? {
        let entry = entry.told("read", folder)?;
        let path = entry.path();
        let is_folder = entry.file_type().told("read", &path)?.is_dir();
        if shipped_files().any(|(file, _)| plugin.join(file).starts_with(&path)) {
            if is_folder {
                remove_files_no_longer_shipped(&path, plugin)?;
            }
            continue;
        }
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(UNFINISHED_WRITE) {
            continue;
        }
        let removed = match is_folder {
            true => fs::remove_dir_all(&path),
            false => fs::remove_file(&path),
        };
        match removed {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            removed => removed.told("remove", &path)?,
        }
    }
    Ok(())
}

fn read_settings(path: &Path) -> Result<Map<String, Value>, String> {
    if path.is_symlink() {
        return Err(format!(
            "{} is a symbolic link; Magnesium does not edit it",
            path.display()
        ));
    }
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
            format!(
                "{} is not a JSON object; Magnesium did not change it",
                path.display()
            )
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
    }
}

fn write_settings(path: &Path, settings: Map<String, Value>) -> Result<(), String> {
    fs::create_dir_all(path.parent().unwrap_or(path))
        .and_then(|()| {
            write_user_owned_atomic(path, format!("{:#}\n", Value::Object(settings)).as_bytes())
        })
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn object_in<'a>(
    settings: &'a mut Map<String, Value>,
    key: &str,
    path: &Path,
) -> Result<&'a mut Map<String, Value>, String> {
    settings
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: {key} is not an object", path.display()))
}

fn declare_marketplace(settings_path: &Path, plugin: &Path) -> Result<bool, String> {
    let mut settings = read_settings(settings_path)?;
    let enabled_everywhere = settings
        .get("enabledPlugins")
        .is_some_and(|plugins| plugins[PLUGIN_ID] == true);
    let marketplaces = object_in(&mut settings, "extraKnownMarketplaces", settings_path)?;
    let Some(declared) = marketplaces.get("magnesium") else {
        marketplaces.insert(
            "magnesium".to_owned(),
            json!({"source": {"source": "directory", "path": plugin}}),
        );
        write_settings(settings_path, settings)?;
        return Ok(enabled_everywhere);
    };
    let source = &declared["source"];
    let ours = source["source"] == "directory"
        && source["path"].as_str().is_some_and(|path| {
            let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            real(Path::new(path)) == real(plugin)
        });
    if ours {
        Ok(enabled_everywhere)
    } else {
        Err(format!(
            "{} already declares a different `magnesium` plugin source ({declared}); it was kept, so point it at {} to use this Magnesium",
            settings_path.display(),
            plugin.display()
        ))
    }
}

fn permission_rules(plugin: &Path) -> Vec<String> {
    let skills = PLUGIN_FILES
        .iter()
        .filter_map(|(path, _)| path.strip_prefix("skills/")?.strip_suffix("/SKILL.md"))
        .map(|skill| format!("Skill(magnesium:{skill})"));
    [
        TOOLS_RULE.to_owned(),
        format!("Read({}/**)", absolute_for_claude(plugin)),
    ]
    .into_iter()
    .chain(skills)
    .chain(["Bash(magnesium digest)".to_owned()])
    .collect()
}

fn absolute_for_claude(path: &Path) -> String {
    let path = path.to_string_lossy();
    if !cfg!(windows) {
        return format!("/{path}");
    }
    let path = path.replace('\\', "/");
    let path = path.trim_start_matches("//?/");
    match path.split_once(':') {
        Some((drive, rest)) => format!("//{}{rest}", drive.to_ascii_lowercase()),
        None => format!("/{path}"),
    }
}

fn enable_here(
    root: &Path,
    local: &Path,
    rules: &[String],
    warnings: &mut Vec<String>,
) -> Result<Option<Vec<String>>, String> {
    reject_symlink_components(local, root)
        .map_err(|error| format!("{}: {error}", local.display()))?;
    let mut settings = read_settings(local)?;
    let plugins = object_in(&mut settings, "enabledPlugins", local)?;
    if plugins.get(PLUGIN_ID) == Some(&json!(false)) {
        return Ok(None);
    }
    let enabled_before = plugins.insert(PLUGIN_ID.to_owned(), json!(true)) == Some(json!(true));
    let allow = settings
        .entry("permissions")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .map(|permissions| permissions.entry("allow").or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut);
    let mut added = Vec::new();
    match allow {
        Some(allow) => {
            added.extend(rules.iter().filter(|rule| !allow.contains(&json!(rule))).cloned());
            allow.extend(added.iter().map(|rule| json!(rule)));
        }
        None => warnings.push(format!(
            "warning: {}: permissions is not an object with an allow list, so Magnesium added no permission rules there; Claude Code will ask before Magnesium's tools run",
            local.display()
        )),
    }
    if !enabled_before || !added.is_empty() {
        write_settings(local, settings)?;
    }
    Ok(Some(added))
}

fn print_report(report: &Value) {
    let texts = |value: &Value| -> Vec<String> {
        let texts = value.as_array().into_iter().flatten();
        texts.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    for warning in texts(&report["warnings"]) {
        eprintln!("{warning}");
    }
    println!("Magnesium initialized at {}", text(&report["root"]));
    for change in ["created", "modified", "verified"] {
        for path in texts(&report[change]) {
            println!("{change}: {path}");
        }
    }
    let claude = &report["claude"];
    let folder_settings = text(&claude["folder_settings"]);
    match claude["status"].as_str() {
        Some("enabled") => {
            println!(
                "Claude Code plugin: enabled for this folder ({folder_settings}); start a new Claude Code session here"
            );
            if !texts(&claude["added_rules"]).is_empty() {
                println!(
                    "Claude Code plugin: allowed Magnesium's tools, plugin files and skills in {LOCAL_SETTINGS}"
                );
            }
            if claude["enabled_everywhere"] == true {
                println!(
                    "Claude Code plugin: your user settings also enable Magnesium in every folder; remove enabledPlugins.\"{PLUGIN_ID}\" there to limit it to Magnesium folders"
                );
            }
        }
        Some("disabled") => println!(
            "Claude Code plugin: disabled for this folder by {folder_settings}; that choice was kept"
        ),
        _ => println!(
            "Claude Code plugin: not enabled; {}",
            text(&claude["reason"])
        ),
    }
    println!("sessions: off until you type /magnesium:learn or /magnesium:papers");
    println!("learner state: {}", text(&report["learner_state"]));
}
