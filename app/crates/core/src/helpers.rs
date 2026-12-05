use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent::Payment;
use crate::{claude, paths};

const MARKER: &str = include_str!("../../../../claude-plugin/agents/marker.md");
const PLANNER: &str = include_str!("../../../../claude-plugin/agents/planner.md");
const MARK_LIMIT: Duration = Duration::from_secs(10 * 60);
const PLAN_LIMIT: Duration = Duration::from_secs(60 * 60);
pub const PLANNER_FROM: &str = "magnesium:planner";

pub fn body(agent: &str) -> &str {
    let Some(rest) = agent.strip_prefix("---") else {
        return agent.trim();
    };
    match rest.find("\n---") {
        Some(end) => rest[end + 4..].trim(),
        None => agent.trim(),
    }
}

pub fn from_planner(report: &str) -> String {
    format!(
        "<agent-message from=\"{PLANNER_FROM}\">\n{}\n</agent-message>",
        report.trim()
    )
}

pub fn is_from_planner(text: &str) -> bool {
    text.trim_start()
        .starts_with(&format!("<agent-message from=\"{PLANNER_FROM}\">"))
}

fn slug(target: &str) -> Option<&str> {
    let target = target.trim();
    (!target.is_empty()
        && target.len() <= 64
        && target
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'))
    .then_some(target)
}

pub type Deliver = Arc<dyn Fn(String) + Send + Sync>;
pub type Trace = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct Helpers {
    pub claude: PathBuf,
    pub runtime: PathBuf,
    pub version: String,
    pub folder: PathBuf,
    pub root: PathBuf,
    pub payment: Payment,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub planning: Arc<AtomicBool>,
    pub trace: Trace,
}

pub fn helper_args(helpers: &Helpers, agent: &str, tools: &str, allowed: &[String]) -> Vec<String> {
    let server = json!({"mcpServers": {"magnesium": {
        "command": helpers.runtime,
        "args": ["_internal", "mcp-server", "--plugin-version", helpers.version,
                 "--adapter-protocol-version", "2", "--host-kind", "claude"],
        "env": {
            crate::runtime::SESSION_ON_ENV: crate::runtime::SESSION_ON,
            claude::SURFACE_ENV: claude::SURFACE,
        },
    }}});
    let mut args: Vec<String> = Vec::new();
    claude::push_pick(
        &mut args,
        helpers.model.as_deref(),
        helpers.effort.as_deref(),
    );
    let deny = ["Edit", "Write"]
        .iter()
        .map(|tool| format!("{tool}(/{}/.magnesium/**)", helpers.root.display()))
        .chain(
            crate::direct::REFUSED_TOOLS
                .iter()
                .map(|tool| (*tool).to_owned()),
        )
        .collect::<Vec<_>>()
        .join(",");
    args.extend(
        [
            "-p",
            "--output-format",
            "json",
            "--system-prompt",
            body(agent),
            "--setting-sources",
            "",
            "--settings",
            r#"{"disableAllHooks":true}"#,
            "--disable-slash-commands",
            "--tools",
            tools,
            "--strict-mcp-config",
            "--mcp-config",
        ]
        .iter()
        .map(|s| (*s).to_owned()),
    );
    args.push(server.to_string());
    args.push("--disallowedTools".into());
    args.push(deny);
    args.push("--allowedTools".into());
    args.push(allowed.join(","));
    args.push("--permission-prompts".into());
    args.push("none".into());
    if helpers.root != helpers.folder {
        args.push("--add-dir".into());
        args.push(helpers.root.display().to_string());
    }
    args
}

pub fn marker_args(helpers: &Helpers) -> Vec<String> {
    helper_args(
        helpers,
        MARKER,
        "",
        &[
            "mcp__magnesium__turn".to_owned(),
            "mcp__magnesium__search_sources".to_owned(),
            "mcp__magnesium__sources".to_owned(),
            "mcp__magnesium__course_map".to_owned(),
        ],
    )
}

pub fn planner_args(helpers: &Helpers, target: &str) -> Vec<String> {
    let root = helpers.root.display();
    let mut allowed = vec![format!("Read(/{root}/**)")];
    for file in ["drills.md", "drills-key.md"] {
        for tool in ["Edit", "Write"] {
            allowed.push(format!("{tool}(/{root}/Study/{target}/{file})"));
        }
    }
    allowed.extend(
        [
            "mcp__magnesium__context",
            "mcp__magnesium__search_sources",
            "mcp__magnesium__sources",
            "mcp__magnesium__course_map",
            "mcp__magnesium__record",
        ]
        .iter()
        .map(|tool| (*tool).to_owned()),
    );
    helper_args(helpers, PLANNER, "Read,Edit,Write", &allowed)
}

fn run(
    helpers: &Helpers,
    args: Vec<String>,
    prompt: &str,
    limit: Duration,
) -> Result<String, String> {
    let mut command = paths::command(&helpers.claude);
    claude::apply_payment(&mut command, helpers.payment);
    command
        .current_dir(&helpers.folder)
        .env("PWD", &helpers.folder)
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env(crate::runtime::SESSION_ON_ENV, crate::runtime::SESSION_ON)
        .envs(crate::direct::ISOLATION)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("it did not start: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = prompt.to_owned();
        thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    let mut stdout = child.stdout.take().ok_or("it gave no output pipe")?;
    let mut stderr = child.stderr.take().ok_or("it gave no error pipe")?;
    let out = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let err = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it ran out of time".into());
            }
            Ok(None) => thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    let last = out
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok());
    match last {
        Some(value) if value["is_error"] != true && value["subtype"] == "success" => Ok(value
            ["result"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned()),
        Some(value) => Err(claude::clip(&claude::what_went_wrong(&value), 300)),
        None if status.success() => Err("it gave no result".into()),
        None => Err(claude::clip(
            err.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("it failed"),
            300,
        )),
    }
}

impl Helpers {
    pub fn after_turn(&self, result: &Value, deliver: Deliver) {
        if let Some(answer) = result["second_marking"]["answer"].as_str() {
            self.mark(answer.to_owned());
        }
        let planning = &result["planning"];
        if let (Some(target), Some(brief)) =
            (planning["target"].as_str(), planning["brief"].as_str())
        {
            self.plan(target, brief.to_owned(), deliver);
        }
    }

    fn mark(&self, answer: String) {
        let helpers = self.clone();
        thread::spawn(move || {
            (helpers.trace)(&format!("second marking of {answer} started"));
            let outcome = run(&helpers, marker_args(&helpers), &answer, MARK_LIMIT);
            match outcome {
                Ok(_) => (helpers.trace)(&format!("second marking of {answer} ended")),
                Err(why) => (helpers.trace)(&format!("second marking of {answer} failed: {why}")),
            }
        });
    }

    fn plan(&self, target: &str, brief: String, deliver: Deliver) {
        let Some(target) = slug(target).map(str::to_owned) else {
            (self.trace)("a planning run was asked for with a target that is not a slug");
            return;
        };
        if self.planning.swap(true, Ordering::SeqCst) {
            (self.trace)("a planning run is already going: this one is not started");
            deliver(from_planner(&format!(
                "A planning run for another request is still going, so this one for {target} was not started. Send the brief again once its report arrives."
            )));
            return;
        }
        let helpers = self.clone();
        thread::spawn(move || {
            (helpers.trace)(&format!("planning run for {target} started"));
            let prompt = format!("Target: {target}\n\n{brief}");
            let outcome = run(
                &helpers,
                planner_args(&helpers, &target),
                &prompt,
                PLAN_LIMIT,
            );
            helpers.planning.store(false, Ordering::SeqCst);
            let report = match outcome {
                Ok(report) if !report.is_empty() => report,
                Ok(_) => format!("The planning run for {target} ended with no report."),
                Err(why) => format!(
                    "The planning run for {target} failed: {why}. Nothing was planned by it."
                ),
            };
            (helpers.trace)(&format!("planning run for {target} ended"));
            deliver(from_planner(&report));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn helpers(root: &str, folder: &str) -> Helpers {
        Helpers {
            claude: PathBuf::from("/bin/claude"),
            runtime: PathBuf::from("/bin/magnesium"),
            version: "0.2.0".into(),
            folder: PathBuf::from(folder),
            root: PathBuf::from(root),
            payment: Payment::Plan,
            model: Some("sonnet".into()),
            effort: Some("medium".into()),
            planning: Arc::new(AtomicBool::new(false)),
            trace: Arc::new(|_| {}),
        }
    }

    fn after(args: &[String], flag: &str) -> String {
        args.iter()
            .position(|arg| arg == flag)
            .map(|at| args[at + 1].clone())
            .unwrap_or_else(|| panic!("{flag} is missing: {args:?}"))
    }

    #[test]
    fn the_second_marker_runs_with_turn_and_the_course_lookups_only() {
        let args = marker_args(&helpers("/study", "/study/stats"));
        assert_eq!(after(&args, "--tools"), "");
        assert_eq!(
            after(&args, "--allowedTools"),
            "mcp__magnesium__turn,mcp__magnesium__search_sources,mcp__magnesium__sources,mcp__magnesium__course_map"
        );
        assert!(after(&args, "--system-prompt").starts_with("You are Magnesium's second marker."));
        assert_eq!(after(&args, "--setting-sources"), "");
        assert_eq!(after(&args, "--model"), "sonnet");
        assert_eq!(after(&args, "--effort"), "medium");
        assert_eq!(after(&args, "--add-dir"), "/study");
        let server: Value = serde_json::from_str(&after(&args, "--mcp-config")).unwrap();
        assert_eq!(
            server["mcpServers"]["magnesium"]["env"]["MAGNESIUM_SURFACE"],
            "window"
        );
        assert_eq!(
            server["mcpServers"]["magnesium"]["env"]["MAGNESIUM_SESSION"],
            "on"
        );
        assert!(after(&args, "--disallowedTools").contains("Write(//study/.magnesium/**)"));
    }

    #[test]
    fn the_planner_writes_only_its_targets_drills() {
        let args = planner_args(&helpers("/study", "/study"), "test-2");
        assert_eq!(after(&args, "--tools"), "Read,Edit,Write");
        assert_eq!(
            after(&args, "--allowedTools"),
            "Read(//study/**),\
             Edit(//study/Study/test-2/drills.md),Write(//study/Study/test-2/drills.md),\
             Edit(//study/Study/test-2/drills-key.md),Write(//study/Study/test-2/drills-key.md),\
             mcp__magnesium__context,mcp__magnesium__search_sources,mcp__magnesium__sources,\
             mcp__magnesium__course_map,mcp__magnesium__record"
        );
        assert!(after(&args, "--system-prompt").starts_with("You are Magnesium's planning run."));
        assert!(!args.contains(&"--add-dir".to_owned()));
    }

    #[test]
    fn a_target_that_is_not_a_slug_starts_no_planning_run() {
        for bad in ["", "../x", "Test 2", "a/b", "x*", &"a".repeat(65)] {
            assert_eq!(slug(bad), None, "{bad}");
        }
        assert_eq!(slug("midterm-1"), Some("midterm-1"));
    }

    #[test]
    fn the_planners_report_reaches_the_tutor_as_a_message_from_the_planner() {
        let message = from_planner("Plan built. Ask: how many hours a day?");
        assert_eq!(
            message,
            "<agent-message from=\"magnesium:planner\">\nPlan built. Ask: how many hours a day?\n</agent-message>"
        );
        assert!(is_from_planner(&message));
        assert!(!is_from_planner(
            "x <agent-message from=\"magnesium:planner\">"
        ));
    }
}
