use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::agent::clip;
use crate::claude::OWN_TOOL;
use crate::paths::home;
use crate::stream::Asked;
use crate::study::{enclosing_root, named};

pub(crate) struct Ask {
    pub title: String,
    pub detail: String,
    pub exact: Option<String>,
}

impl Ask {
    fn with_exact(mut self, exact: &str) -> Self {
        self.exact = Some(exact.to_owned()).filter(|exact| !exact.is_empty());
        self
    }
}

fn ask(title: &str, detail: impl Into<String>) -> Ask {
    Ask {
        title: format!("The tutor asks to {title}"),
        detail: detail.into(),
        exact: None,
    }
}

fn follow(path: &Path) -> Option<PathBuf> {
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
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

pub(crate) fn inside(path: &Path, folder: &Path) -> Option<PathBuf> {
    let root = std::fs::canonicalize(enclosing_root(folder)).ok()?;
    let from_home = path.strip_prefix("~").map(|rest| home().join(rest));
    follow(&folder.join(from_home.as_deref().unwrap_or(path)))?
        .strip_prefix(root)
        .ok()
        .map(Path::to_path_buf)
}

fn rule_folder(glob: &str, folder: &Path) -> Option<PathBuf> {
    let dir = glob.strip_suffix("/**")?;
    Some(if let Some(absolute) = dir.strip_prefix("//") {
        PathBuf::from(format!("/{absolute}"))
    } else if let Some(rest) = dir.strip_prefix("~/") {
        home().join(rest)
    } else {
        folder.join(dir.trim_start_matches('/'))
    })
}

fn named_with_folder(path: &Path) -> String {
    let name = named(path);
    match path.parent().map(named) {
        Some(folder) => format!("{name}, in {folder}"),
        None => name,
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

pub(crate) fn own_tool(tool: &str) -> Option<&'static str> {
    Some(match tool.strip_prefix(OWN_TOOL)? {
        "context" | "record" => "Reading your record",
        "turn" => "Saving your work",
        "say" => "Answering you",
        "search_sources" => "Searching your material",
        "sources" => "Reading your material",
        "compute" => "Checking a calculation",
        "course_map" => "Reading or changing your course map",
        _ => return None,
    })
}

fn describe_unknown(asked: &Asked) -> Ask {
    let name = asked.display_name.as_ref().unwrap_or(&asked.tool);
    let said = asked.description.as_deref().unwrap_or_default();
    let said = if said.contains('/') { "" } else { said };
    ask("use a tool this window doesn’t know", clip(said, 200))
        .with_exact(&format!("{name} {}", asked.input))
}

pub(crate) fn describe(asked: &Asked, folder: &Path) -> Ask {
    let field = |name: &str| {
        asked.input[name]
            .as_str()
            .map(str::trim)
            .unwrap_or_default()
    };
    match &*asked.tool {
        tool @ ("Edit" | "Write" | "Read") => {
            let path = field("file_path");
            let (verb, within) = match tool {
                "Read" => ("read", "in"),
                "Write" if !folder.join(path).exists() => ("add", "to"),
                _ => ("change", "in"),
            };
            if let Some(relative) = inside(Path::new(path), folder) {
                let what = format!("{verb} a file {within} this space");
                return ask(&what, named(&relative));
            }
            let absolute = folder.join(path);
            let real = follow(&absolute).unwrap_or(absolute);
            ask(
                &format!("{verb} a file outside this space"),
                named_with_folder(&real),
            )
            .with_exact(&real.display().to_string())
        }
        tool @ ("Grep" | "Glob") => {
            let looks = if tool == "Grep" {
                "search"
            } else {
                "look through"
            };
            let pattern = quoted(field("pattern"));
            let path = Path::new(field("path"));
            if inside(path, folder).is_some() {
                return ask(&format!("{looks} your files"), pattern);
            }
            let place = format!("{pattern}, in {}", named(path));
            ask(&format!("{looks} files outside this space"), place).with_exact(field("path"))
        }
        "WebFetch" => ask("open a web page", site(field("url"))).with_exact(field("url")),
        "WebSearch" => ask("search the web", quoted(field("query"))),
        "Bash" => {
            ask("run a command", clip(field("description"), 200)).with_exact(field("command"))
        }
        tool => match own_tool(tool) {
            Some(words) => ask("use one of Magnesium’s tools", words),
            None => describe_unknown(asked),
        },
    }
}

pub(crate) struct Grant {
    pub label: String,
    pub rules: Vec<Value>,
    pub lasting: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Suggestion {
    SetMode {
        mode: String,
    },
    AddRules {
        behavior: String,
        rules: Vec<Rule>,
    },
    AddDirectories {
        directories: Vec<PathBuf>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    tool_name: String,
    rule_content: Option<String>,
}

impl Rule {
    fn words(&self, folder: &Path) -> Option<String> {
        let place = |glob: &str| {
            let relative = inside(&rule_folder(glob, folder)?, folder)?;
            let whole = relative.as_os_str().is_empty();
            Some(if whole {
                "this space".into()
            } else {
                named(&relative)
            })
        };
        let content = self.rule_content.as_deref().map(str::trim);
        Some(match (&*self.tool_name, content) {
            ("WebFetch", Some(content)) => {
                format!("pages from {}", content.strip_prefix("domain:")?)
            }
            ("WebSearch", None) => "web searches".into(),
            ("Bash", Some(command)) => match command.strip_suffix(":*") {
                Some(start) => format!("{} commands", clip(start, 60)),
                None => "this command".into(),
            },
            ("Read" | "Grep" | "Glob", Some(glob)) => format!("reading files in {}", place(glob)?),
            ("Edit" | "Write", Some(glob)) => format!("changes to files in {}", place(glob)?),
            _ => return None,
        })
    }
}

impl Grant {
    pub(crate) fn key(&self) -> String {
        Value::from(self.rules.clone()).to_string()
    }
}

impl Suggestion {
    fn words(&self, folder: &Path) -> Option<Vec<String>> {
        match self {
            Self::SetMode { mode } if mode == "acceptEdits" => {
                Some(vec!["changes to files".into()])
            }
            Self::AddRules { behavior, rules } if behavior == "allow" => {
                rules.iter().map(|rule| rule.words(folder)).collect()
            }
            Self::AddDirectories { directories } => {
                let own = with_real([enclosing_root(folder), folder.to_path_buf()]);
                let ours = directories.iter().all(|dir| own.contains(dir));
                ours.then(Vec::new)
            }
            _ => None,
        }
    }
}

pub(crate) fn with_real(folders: impl IntoIterator<Item = PathBuf>) -> BTreeSet<PathBuf> {
    let real = |folder: PathBuf| [std::fs::canonicalize(&folder).ok(), Some(folder)];
    folders.into_iter().flat_map(real).flatten().collect()
}

pub(crate) fn grant(asked: &Asked, folder: &Path) -> Option<Grant> {
    if asked.suppress_always_allow_rule == Some(true) {
        return None;
    }
    let mut words: Vec<String> = Vec::new();
    let mut rules = Vec::new();
    let mut lasting = false;
    for suggestion in asked.permission_suggestions.iter().flatten() {
        match suggestion["destination"].as_str() {
            Some("localSettings") => lasting = true,
            Some("session") => {}
            _ => continue,
        }
        for each in Suggestion::deserialize(suggestion).ok()?.words(folder)? {
            if !words.contains(&each) {
                words.push(each);
            }
        }
        rules.push(suggestion.clone());
    }
    let last = words.pop()?;
    let what = match &*words.join(", ") {
        "" => last,
        rest => format!("{rest} and {last}"),
    };
    let label = if lasting {
        format!("Always allow {what}")
    } else {
        format!("Allow {what} this session")
    };
    Some(Grant {
        label,
        rules,
        lasting,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asked(tool: &str, input: Value) -> Asked {
        Asked {
            tool: tool.to_owned(),
            input,
            ..Asked::default()
        }
    }

    #[test]
    fn a_request_names_the_place_it_truly_reaches() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("course");
        let away = dir.path().canonicalize().unwrap().join("away");
        std::fs::create_dir_all(folder.join("Study/midterm-1")).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(folder.join("Study/midterm-1/plan.md"), "").unwrap();
        std::os::unix::fs::symlink(&away, folder.join("Study/linked")).unwrap();
        let said = |tool: &str, path: PathBuf| {
            let ask = describe(&asked(tool, json!({"file_path": path})), &folder);
            (ask.title, ask.detail, ask.exact)
        };
        let words = |title: &str, detail: &str, exact: Option<&Path>| {
            let exact = exact.map(|path| path.display().to_string());
            (title.to_owned(), detail.to_owned(), exact)
        };
        assert_eq!(
            said("Edit", folder.join("Study/midterm-1/plan.md")),
            words(
                "The tutor asks to change a file in this space",
                "plan.md",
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
                Some(&folder.join("../away/secrets.txt"))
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
            let ask = describe(&asked("Write", json!({"file_path": path})), &folder);
            assert!(ask.exact.is_none_or(|exact| Path::new(&exact) == path));
            ask.title
        };
        let outside = "The tutor asks to add a file outside this space";
        assert_eq!(said("link/../../x.txt"), outside);
        let missing = dir.path().join("not-made-yet.txt");
        std::os::unix::fs::symlink(missing, folder.join("notes.txt")).unwrap();
        assert_eq!(said("notes.txt"), outside);
        for tool in ["Grep", "Glob"] {
            let looked = |path: &str| {
                let input = json!({"pattern": "x", "path": path});
                describe(&asked(tool, input), &folder).title
            };
            assert!(looked("~/Documents").contains("outside this space"));
            assert!(!looked("a").contains("outside this space"));
        }
    }

    #[test]
    fn a_command_is_shown_whole_and_a_page_by_the_site_it_opens() {
        let exact =
            |tool: &str, input: Value| describe(&asked(tool, input), Path::new("/")).exact.unwrap();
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
            let mut asked = asked("Read", json!({}));
            asked.permission_suggestions = suggestions.as_array().cloned();
            grant(&asked, &folder).map(|grant| grant.label)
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
