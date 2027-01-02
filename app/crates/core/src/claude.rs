use std::env;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{Value, json};

use crate::account::paid_by;
use crate::agent::{Payment, Permissions};
use crate::asks::with_real;
use crate::models::{self, ModelOption, Running};
use crate::paths;
use crate::stream::{Answered, Line};
use crate::study::enclosing_root;

pub const PROGRAM_ENV: &str = "MAGNESIUM_APP_AGENT";
pub(crate) const SURFACE_ENV: &str = "MAGNESIUM_SURFACE";
pub(crate) const SURFACE: &str = "window";
pub(crate) const LESSON_ENV: &str = "MAGNESIUM_LESSON";
const GUIDANCE_ENV: &str = "MAGNESIUM_GUIDANCE";
const DRAWS: &str = include_str!("draws.txt");
const TOOLS: &str = "Read,Write,Edit,Glob,Grep,AskUserQuestion,WebSearch,WebFetch,Bash";
pub(crate) const OWN_TOOL: &str = "mcp__plugin_magnesium_magnesium__";

pub(crate) fn command(claude: &Path, folder: &Path, payment: Payment) -> Command {
    let mut command = paid_by(payment, paths::full_command(claude));
    command
        .current_dir(folder)
        .env("PWD", folder)
        .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
        .args(["-p", "--verbose"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"]);
    command
}

fn lesson_settings(folder: &Path) -> Value {
    let folders = with_real([folder.to_path_buf(), enclosing_root(folder)]);
    let closed = folders.iter().flat_map(|folder| {
        let record = format!("(/{}/.magnesium/**)", folder.display());
        ["Edit", "Write"].map(|tool| format!("{tool}{record}"))
    });
    json!({
        "sandbox": {
            "enabled": true,
            "autoAllowBashIfSandboxed": false,
            "allowUnsandboxedCommands": false,
        },
        "permissions": {"deny": closed.collect::<Vec<_>>()},
        "enableAllProjectMcpServers": false,
        "autoCompactWindow": 600_000,
    })
}

pub(crate) struct Start<'a> {
    pub folder: &'a Path,
    pub lesson: Option<&'a String>,
    pub resume: Option<&'a String>,
    pub guidance: Option<String>,
    pub payment: Payment,
    pub permissions: Permissions,
    pub on: &'a Running,
}

pub(crate) fn lesson(claude: &Path, start: &Start) -> Command {
    let mut command = command(claude, start.folder, start.payment);
    command
        .env(SURFACE_ENV, SURFACE)
        .env("ZDOTDIR", "/var/empty")
        .env("CLAUDE_CODE_ENABLE_FINE_GRAINED_TOOL_STREAMING", "1")
        .env_remove(LESSON_ENV)
        .envs(start.lesson.map(|lesson| (LESSON_ENV, lesson)))
        .env_remove(GUIDANCE_ENV)
        .envs(start.guidance.as_ref().map(|_| (GUIDANCE_ENV, "system")))
        .arg("--include-partial-messages")
        .args(["--permission-prompt-tool", "stdio"])
        .args(["--setting-sources", "project,local"])
        .args(["--tools", TOOLS])
        .args(["--settings", &lesson_settings(start.folder).to_string()])
        .args(start.on.args());
    let guidance = start.guidance.as_deref().unwrap_or_default();
    let told = format!("{DRAWS}\n\n{guidance}");
    command.args(["--append-system-prompt", told.trim()]);
    if start.permissions == Permissions::Auto {
        command.args(["--permission-mode", "auto"]);
    }
    let plugin = paths::home().join("Library/Application Support/magnesium/claude-plugin");
    if plugin.join(".claude-plugin/plugin.json").is_file() {
        command.arg("--plugin-dir").arg(plugin);
    }
    command.args(start.resume.map(|id| format!("--resume={id}")));
    command
}

pub(crate) fn models(claude: &Path, payment: Payment) -> Option<Vec<ModelOption>> {
    let mut command = command(claude, &env::temp_dir(), payment);
    command.args(["--setting-sources", "project,local"]);
    command.arg("--no-session-persistence");
    let asked = json!({"type": "control_request", "request_id": "models", "request": {"subtype": "initialize", "hooks": null}});
    let told = paths::run(command, &format!("{asked}\n"), Duration::from_secs(20)).ok()?;
    told.out
        .lines()
        .find_map(|line| match serde_json::from_str(line) {
            Ok(Line::ControlResponse {
                response: Answered::Success { response, .. },
            }) => models::parse(&response),
            _ => None,
        })
}
