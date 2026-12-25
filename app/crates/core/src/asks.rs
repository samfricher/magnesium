use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::agent::clip;
use crate::claude::OWN_TOOL;
use crate::study::enclosing_root;

#[derive(Debug)]
pub(crate) struct Ask {
    pub title: String,
    pub detail: String,
    pub exact: Option<String>,
}

fn ask(title: &str, detail: impl Into<String>) -> Ask {
    Ask {
        title: format!("The tutor asks to {title}"),
        detail: detail.into(),
        exact: None,
    }
}

enum Place {
    Plan(String),
    Course(String),
    Outside(String, String),
}

fn follow(path: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    for base in path.ancestors() {
        if let Ok(real) = std::fs::canonicalize(base) {
            return Some(rest.iter().rev().fold(real, |at, part| at.join(part)));
        }
        if base.is_symlink() {
            return None;
        }
        rest.push(base.file_name()?.to_os_string());
    }
    None
}

fn tidied(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            tidy.pop();
        } else {
            tidy.push(part);
        }
    }
    tidy
}

fn resolve(path: &Path) -> Option<PathBuf> {
    let real = follow(path)?;
    (follow(&tidied(path))? == real).then_some(real)
}

fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    let root = std::fs::canonicalize(enclosing_root(folder)).ok()?;
    resolve(&folder.join(path))?
        .strip_prefix(root)
        .ok()
        .map(Path::to_path_buf)
}

fn rule_folder(glob: &str, folder: &Path) -> Option<PathBuf> {
    let dir = glob.strip_suffix("/**")?;
    Some(if let Some(absolute) = dir.strip_prefix("//") {
        PathBuf::from(format!("/{absolute}"))
    } else if let Some(home) = dir.strip_prefix("~/") {
        crate::paths::home().join(home)
    } else {
        folder.join(dir.trim_start_matches('/'))
    })
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn named_with_folder(path: &Path) -> String {
    let name = name_of(path);
    match path
        .parent()
        .map(name_of)
        .filter(|folder| !folder.is_empty())
    {
        Some(folder) => format!("{name}, in {folder}"),
        None => name,
    }
}

fn title_of_target(target: &str) -> String {
    let words = target.replace(['-', '_'], " ");
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn plan_of(relative: &Path, folder: &Path) -> Option<String> {
    let target = relative
        .strip_prefix("Study")
        .ok()?
        .to_str()?
        .strip_suffix("/plan.md")
        .filter(|target| !target.contains('/'))?;
    let titled = crate::runtime::digest(folder).ok().and_then(|digest| {
        let plan = digest["plans"].as_array()?.iter().find(|plan| {
            let path = plan["path"].as_str().map(Path::new);
            path.and_then(Path::parent) == relative.parent()
        })?;
        let title = plan["title"].as_str()?.trim();
        (!title.is_empty()).then(|| title.to_owned())
    });
    Some(titled.unwrap_or_else(|| title_of_target(target)))
}

fn place(path: &str, folder: &Path) -> Place {
    match inside(Path::new(path), folder) {
        Some(relative) => match plan_of(&relative, folder) {
            Some(plan) => Place::Plan(plan),
            None => Place::Course(name_of(&relative)),
        },
        None => {
            let absolute = folder.join(path);
            let real = resolve(&absolute).unwrap_or(absolute);
            Place::Outside(named_with_folder(&real), real.display().to_string())
        }
    }
}

fn with_exact(ask: Ask, exact: &str) -> Ask {
    Ask {
        exact: Some(exact.to_owned()).filter(|exact| !exact.is_empty()),
        ..ask
    }
}

fn site(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '\\', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    host.split(':').next().unwrap_or(host).to_owned()
}

fn quoted(text: &str) -> String {
    format!("“{}”", clip(text, 200))
}

fn own_tool(tool: &str) -> Option<&'static str> {
    Some(match tool.strip_prefix(OWN_TOOL)? {
        "context" | "record" => "Reading your record",
        "turn" => "Saving your work",
        "search_sources" => "Searching your material",
        "sources" => "Reading your material",
        "compute" => "Checking a calculation",
        "course_map" => "Reading or changing your course map",
        _ => return None,
    })
}

fn describe_unknown(tool: &str, input: &Value, request: &Value) -> Ask {
    let name = request["display_name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(tool);
    let given = match input {
        Value::Null => String::new(),
        Value::Object(fields) if fields.is_empty() => String::new(),
        _ => format!(" {input}"),
    };
    let said = request["description"]
        .as_str()
        .filter(|text| !text.contains('/'))
        .unwrap_or_default();
    with_exact(
        ask("use a tool this window doesn’t know", clip(said, 200)),
        &format!("{name}{given}"),
    )
}

pub(crate) fn describe(tool: &str, input: &Value, request: &Value, folder: &Path) -> Ask {
    let field = |name: &str| input[name].as_str().map(str::trim).unwrap_or_default();
    match tool {
        "Edit" | "Write" | "Read" => {
            let path = field("file_path");
            let (verb, within) = match tool {
                "Read" => ("read", "in"),
                "Write" if !path.is_empty() && !folder.join(path).exists() => ("add", "to"),
                _ => ("change", "in"),
            };
            match place(path, folder) {
                Place::Plan(plan) if tool == "Read" => ask("read your plan", plan),
                Place::Plan(plan) => ask("change your plan", plan),
                Place::Course(name) => ask(&format!("{verb} a file {within} this space"), name),
                Place::Outside(name, path) => with_exact(
                    ask(&format!("{verb} a file outside this space"), name),
                    &path,
                ),
            }
        }
        "Grep" | "Glob" => {
            let looks = match tool {
                "Grep" => "search",
                _ => "look through",
            };
            let pattern = quoted(field("pattern"));
            let path = field("path");
            if path.is_empty() || inside(Path::new(path), folder).is_some() {
                ask(&format!("{looks} your files"), pattern)
            } else {
                let place = name_of(Path::new(path));
                with_exact(
                    ask(
                        &format!("{looks} files outside this space"),
                        format!("{pattern}, in {place}"),
                    ),
                    path,
                )
            }
        }
        "WebFetch" => with_exact(ask("open a web page", site(field("url"))), field("url")),
        "WebSearch" => ask("search the web", quoted(field("query"))),
        "Bash" => with_exact(
            ask("run a command", clip(field("description"), 200)),
            field("command"),
        ),
        other => match own_tool(other) {
            Some(words) => ask("use one of Magnesium’s tools", words),
            None => describe_unknown(other, input, request),
        },
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Grant {
    pub label: String,
    pub rules: Vec<Value>,
}

fn rule_words(rule: &Value, folder: &Path) -> Option<String> {
    let tool = rule["toolName"].as_str()?;
    let content = rule["ruleContent"].as_str().map(str::trim);
    let folder = |glob: &str| {
        let dir = rule_folder(glob, folder)?;
        let relative = inside(&dir, folder)?;
        Some(if relative.as_os_str().is_empty() {
            "this space".to_owned()
        } else {
            name_of(&relative)
        })
    };
    match (tool, content) {
        ("WebFetch", Some(content)) => content
            .strip_prefix("domain:")
            .map(|host| format!("pages from {host}")),
        ("WebSearch", None) => Some("web searches".into()),
        ("Bash", Some(command)) => Some(match command.strip_suffix(":*") {
            Some(start) => format!("{} commands", clip(start, 60)),
            None => "this command".into(),
        }),
        ("Read" | "Grep" | "Glob", Some(glob)) => {
            folder(glob).map(|dir| format!("reading files in {dir}"))
        }
        ("Edit" | "Write", Some(glob)) => {
            folder(glob).map(|dir| format!("changes to files in {dir}"))
        }
        _ => None,
    }
}

fn suggestion_words(suggestion: &Value, folder: &Path) -> Option<Vec<String>> {
    match suggestion["type"].as_str()? {
        "setMode" => (suggestion["mode"] == "acceptEdits").then(|| vec!["changes to files".into()]),
        "addRules" if suggestion["behavior"] == "allow" => suggestion["rules"]
            .as_array()?
            .iter()
            .map(|rule| rule_words(rule, folder))
            .collect(),
        "addDirectories" => {
            let own = with_real([enclosing_root(folder), folder.to_path_buf()]);
            suggestion["directories"]
                .as_array()?
                .iter()
                .all(|dir| dir.as_str().is_some_and(|dir| own.contains(Path::new(dir))))
                .then(Vec::new)
        }
        _ => None,
    }
}

pub(crate) fn with_real(folders: impl IntoIterator<Item = PathBuf>) -> BTreeSet<PathBuf> {
    folders
        .into_iter()
        .flat_map(|folder| [std::fs::canonicalize(&folder).ok(), Some(folder)])
        .flatten()
        .collect()
}

pub(crate) fn grant(request: &Value, folder: &Path) -> Option<Grant> {
    if request["suppress_always_allow_rule"] == true {
        return None;
    }
    let mut words: Vec<String> = Vec::new();
    let mut rules = Vec::new();
    for suggestion in request["permission_suggestions"].as_array()? {
        let kept = suggestion["destination"].as_str();
        if !matches!(kept, Some("localSettings" | "session")) {
            continue;
        }
        for each in suggestion_words(suggestion, folder)? {
            if !words.contains(&each) {
                words.push(each);
            }
        }
        rules.push(suggestion.clone());
    }
    let (last, rest) = words.split_last()?;
    let what = if rest.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    let lasting = rules
        .iter()
        .any(|rule| rule["destination"] == "localSettings");
    let label = if lasting {
        format!("Always allow {what}")
    } else {
        format!("Allow {what} this session")
    };
    Some(Grant { label, rules })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_names_the_place_it_truly_reaches() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("course");
        let away = dir.path().canonicalize().unwrap().join("away");
        std::fs::create_dir_all(folder.join("Study/midterm-1")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(folder.join("notes.md"), "").unwrap();
        std::fs::write(folder.join("Study/midterm-1/plan.md"), "").unwrap();
        std::os::unix::fs::symlink(&away, folder.join("Study/linked")).unwrap();
        let said = |tool: &str, path: PathBuf| {
            let ask = describe(tool, &json!({"file_path": path}), &json!({}), &folder);
            (ask.title, ask.detail, ask.exact)
        };
        let words = |title: &str, detail: &str, exact: Option<&Path>| {
            let exact = exact.map(|path| path.display().to_string());
            (title.to_owned(), detail.to_owned(), exact)
        };
        assert_eq!(
            said("Edit", folder.join("Study/midterm-1/plan.md")),
            words("The tutor asks to change your plan", "Midterm 1", None)
        );
        assert_eq!(
            said("Edit", folder.join("notes.md")),
            words(
                "The tutor asks to change a file in this space",
                "notes.md",
                None
            )
        );
        assert_eq!(
            said("Write", folder.join("Study/linked/plan.md")),
            words(
                "The tutor asks to add a file outside this space",
                "plan.md, in away",
                Some(&away.join("plan.md"))
            )
        );
        assert_eq!(
            said("Read", folder.join("../away/secrets.txt")),
            words(
                "The tutor asks to read a file outside this space",
                "secrets.txt, in away",
                Some(&away.join("secrets.txt"))
            )
        );
    }

    #[test]
    fn a_path_that_could_land_outside_is_never_said_to_be_in_the_space() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("course");
        std::fs::create_dir_all(folder.join("a/b")).unwrap();
        std::os::unix::fs::symlink(folder.join("a/b"), folder.join("link")).unwrap();
        let said = |path: &str| {
            let path = folder.join(path);
            let ask = describe("Write", &json!({"file_path": path}), &json!({}), &folder);
            assert!(ask.exact.is_none_or(|exact| Path::new(&exact) == path));
            ask.title
        };
        let outside = "The tutor asks to add a file outside this space";
        assert_eq!(said("link/../../x.txt"), outside);
        let missing = dir.path().join("not-made-yet.txt");
        std::os::unix::fs::symlink(missing, folder.join("notes.txt")).unwrap();
        assert_eq!(said("notes.txt"), outside);
        let within = "The tutor asks to add a file to this space";
        assert_eq!(said("a/b/../../x.txt"), within);
    }

    #[test]
    fn a_command_is_shown_whole_and_a_page_by_the_site_it_opens() {
        let exact = |tool: &str, input: Value| {
            describe(tool, &input, &json!({}), Path::new("/"))
                .exact
                .unwrap()
        };
        let command = format!("echo {}; rm -rf Study", "a".repeat(5000));
        assert_eq!(exact("Bash", json!({"command": command})), command);
        assert!(exact("Other", json!({"run": command})).contains(&command));
        assert_eq!(
            site("https://evil.example\\@en.wikipedia.org/x"),
            "evil.example"
        );
    }

    #[test]
    fn always_is_offered_only_for_what_it_can_say() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let offered = |suggestions: Value| {
            grant(&json!({"permission_suggestions": suggestions}), &folder).map(|g| g.label)
        };
        let rule = |kept: &str, tool: &str, content: &str| {
            json!([{"type": "addRules", "destination": kept, "behavior": "allow",
                "rules": [{"toolName": tool, "ruleContent": content}]}])
        };
        for (suggestions, label) in [
            (
                rule("localSettings", "Bash", "tectonic:*"),
                "Always allow tectonic commands",
            ),
            (
                rule("localSettings", "WebFetch", "domain:en.wikipedia.org"),
                "Always allow pages from en.wikipedia.org",
            ),
            (
                rule(
                    "session",
                    "Read",
                    &format!("/{}/Study/**", folder.display()),
                ),
                "Allow reading files in Study this session",
            ),
            (
                json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]),
                "Allow changes to files this session",
            ),
        ] {
            assert_eq!(offered(suggestions).as_deref(), Some(label));
        }
        for suggestions in [
            rule("session", "Read", "//Users/someone/Downloads/**"),
            rule("localSettings", "Edit", "~/notes/**"),
            rule("userSettings", "WebSearch", ""),
            json!([{"type": "addDirectories", "destination": "session", "directories": ["/Users/someone"]}]),
            json!([{"type": "setMode", "mode": "bypassPermissions", "destination": "session"}]),
            json!([
                {"type": "setMode", "mode": "acceptEdits", "destination": "session"},
                {"type": "addDirectories", "destination": "session", "directories": ["/Users/someone"]},
            ]),
        ] {
            assert_eq!(offered(suggestions), None);
        }
    }
}
