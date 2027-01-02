use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{ChildStdout, Command};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agent::{Payment, clip, lock};
use crate::claude::{self, SURFACE, SURFACE_ENV};
use crate::models::Running;
use crate::process::Process;
use crate::provider::{Agent, Provider};
use crate::stream::{Ended, Line, MapWrites};
use crate::{paths, runtime};

const PLANNER: &str = include_str!("../../../../claude-plugin/agents/planner.md");
const LOOKUP: &str = include_str!("../../../../claude-plugin/agents/lookup.md");
const EXAMINER: &str = include_str!("../../../../claude-plugin/agents/examiner.md");
const MAP_TOOLS: &str = "mcp__magnesium__context,mcp__magnesium__search_sources,mcp__magnesium__sources,mcp__magnesium__course_map,mcp__magnesium__record,mcp__magnesium__compute";
const WEB_TOOLS: &str = "WebSearch,WebFetch";
const READING_TOOLS: &str = "Read,mcp__magnesium__search_sources,mcp__magnesium__sources";
const ON_ITS_OWN: [(&str, &str); 4] = [
    ("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS", "1"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
];

#[derive(Clone, Copy)]
pub(crate) struct Time {
    limit: Duration,
    warned_before: Duration,
}

pub(crate) const PLAN_TIME: Time = Time {
    limit: Duration::from_secs(60 * 60),
    warned_before: Duration::from_secs(10 * 60),
};

pub(crate) struct Run {
    pub agent: Agent,
    pub runtime: PathBuf,
    pub folder: PathBuf,
    pub root: PathBuf,
    pub payment: Payment,
    pub on: Running,
    pub target: String,
    pub asked: bool,
    pub time: Time,
}

struct Going {
    provider: Provider,
    asked: bool,
    process: Arc<Process>,
}

#[derive(Default)]
pub(crate) struct Planning {
    now: Mutex<Option<Going>>,
    pub(crate) unheard: Mutex<Vec<String>>,
}

fn agent(description: &str, file: &str, tools: &str) -> Value {
    let body = file.splitn(3, "---").last().unwrap_or(file).trim();
    let tools: Vec<&str> = tools.split(',').collect();
    json!({"description": description, "prompt": body, "tools": tools})
}

fn minutes(time: Duration) -> String {
    format!("{} minutes", time.as_secs() / 60)
}

impl Run {
    fn command(&self) -> Command {
        let (root, target) = (self.root.display(), &self.target);
        let changes = |path: &str| format!("Edit(/{root}/{path}),Write(/{root}/{path})");
        let drills = changes(&format!("Study/{target}/drills.md"));
        let key = changes(&format!("Study/{target}/drills-key.md"));
        let allowed = format!("Read(/{root}/**),{drills},{key},{MAP_TOOLS},{WEB_TOOLS}");
        let refused = format!("{},mcp__magnesium__turn", changes(".magnesium/**"));
        let mut planner = agent(
            "Builds the course map and the study plan",
            PLANNER,
            MAP_TOOLS,
        );
        if let Some(tools) = planner["tools"].as_array_mut() {
            let own = ["Read", "Edit", "Write", "Agent(lookup, examiner)"];
            tools.extend(own.map(Value::from));
        }
        let agents = json!({
            "planner": planner,
            "lookup": agent("Looks up on the web how a course is tested", LOOKUP, WEB_TOOLS),
            "examiner": agent("Lists the questions a second examiner would set from the same files", EXAMINER, READING_TOOLS),
        });
        let server = json!({"mcpServers": {"magnesium": {
            "command": self.runtime,
            "args": runtime::TOOL_SERVER,
            "env": {SURFACE_ENV: SURFACE},
        }}});
        if self.agent.provider == Provider::ChatGPT {
            return self.agent.codex(
                &self.runtime,
                &self.folder,
                &self.on,
                agents["planner"]["prompt"].as_str(),
            );
        }
        let mut command = claude::command(&self.agent.program, &self.folder, self.payment);
        command
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .envs(ON_ITS_OWN)
            .args(self.on.args())
            .args(["--strict-mcp-config", "--disable-slash-commands"])
            .args(["--agents", &agents.to_string()])
            .args(["--agent", "planner"])
            .args(["--setting-sources", ""])
            .args(["--settings", r#"{"disableAllHooks":true}"#])
            .args(["--tools", "Read,Edit,Write,Agent,WebSearch,WebFetch"])
            .args(["--mcp-config", &server.to_string()])
            .args(["--disallowedTools", &refused])
            .args(["--allowedTools", &allowed])
            .args(["--permission-prompts", "none"]);
        if self.root != self.folder {
            command.arg("--add-dir").arg(&self.root);
        }
        command
    }

    fn prompt(&self, brief: &str) -> String {
        let (limit, before) = (minutes(self.time.limit), minutes(self.time.warned_before));
        format!(
            "Target: {}\n\nTime: the window stops this run {limit} after it starts, and what is not saved by then is lost. {before} before then, it sends you a message saying time is nearly up. When that message comes, start nothing new: finish the write you are making, save what you have with course_map and in the drills files, and send your report at once, saying what is done and what is left for another planning run.\n\n{brief}",
            self.target
        )
    }

    fn watch(&self, process: &Arc<Process>) -> Sender<()> {
        let Time {
            limit,
            warned_before,
        } = self.time;
        let process = Arc::clone(process);
        let (running, ended) = channel::<()>();
        thread::spawn(move || {
            let outlasts = |time| ended.recv_timeout(time) == Err(RecvTimeoutError::Timeout);
            if !outlasts(limit.saturating_sub(warned_before)) {
                return;
            }
            let left = minutes(warned_before);
            let _ = process.say(&format!("Time is nearly up: the window stops this run in {left}. Start nothing new. Finish the write you are making, save what you have, and send your report now, saying what is done and what is left for another planning run."));
            if outlasts(warned_before) {
                process.kill();
            }
        });
        running
    }

    fn report(&self, process: &Process, out: ChildStdout, mapped: impl Fn()) -> String {
        let began = Instant::now();
        let mut map_writes = MapWrites::default();
        let lines = BufReader::new(out).split(b'\n').map_while(Result::ok);
        let mut lines = lines.filter_map(|line| serde_json::from_slice(&line).ok());
        let result: Option<Ended> = lines.find_map(|line| match line {
            Line::Result(ended) => Some(ended),
            Line::Assistant { message, .. } | Line::User { message } => {
                let blocks = message.blocks();
                let landed = blocks
                    .iter()
                    .filter(|block| map_writes.landed(block))
                    .count();
                if landed > 0 {
                    mapped();
                }
                None
            }
            _ => None,
        });
        let (status, complaints) = process.ended(Duration::from_secs(30));
        let (target, limit) = (&self.target, self.time.limit);
        let failed =
            |why: &str| format!("The planning run for {target} failed: {}.", clip(why, 300));
        let opening = match result {
            Some(ended) if ended.failed() => failed(&ended.words()),
            Some(ended) => match ended.words() {
                report if report.is_empty() => {
                    format!("The planning run for {target} ended with no report.")
                }
                report => return report,
            },
            None if began.elapsed() >= limit => format!(
                "The planning run for {target} was stopped at its limit of {} before it sent a report.",
                minutes(limit)
            ),
            None if status.is_some_and(|status| status.success()) => failed("it gave no result"),
            None => failed(paths::last_words(&complaints).unwrap_or("it failed")),
        };
        format!(
            "{opening} What it saved stays, on the course map and in Study/{target}/: read both before you go on. The plan is not finished: tell the learner, and start another planning run whose brief says what is still to do."
        )
    }
}

fn is_slug(target: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    (1..=64).contains(&target.len()) && target.chars().all(plain)
}

impl Planning {
    pub(crate) fn going(&self) -> bool {
        lock(&self.now).is_some()
    }

    pub(crate) fn stop_for(&self, provider: Provider) {
        if let Some(going) = &*lock(&self.now)
            && going.provider == provider
        {
            going.process.kill();
        }
    }

    pub(crate) fn stop(&self) {
        if let Some(going) = &*lock(&self.now) {
            going.process.kill();
        }
    }

    pub(crate) fn heard(&self, told: Option<&String>) {
        lock(&self.unheard).retain(|report| Some(report) != told);
    }

    fn hear(&self, report: &str) {
        let report =
            format!("<agent-message from=\"magnesium:planner\">\n{report}\n</agent-message>");
        lock(&self.unheard).push(report);
    }

    pub(crate) fn begin(
        self: &Arc<Self>,
        run: Run,
        brief: &str,
        mapped: impl Fn() + Send + 'static,
        tell: impl Fn() + Send + 'static,
    ) {
        if !is_slug(&run.target) {
            return;
        }
        let mut now = lock(&self.now);
        match &*now {
            Some(earlier) if run.asked && !earlier.asked => earlier.process.kill(),
            Some(_) if run.asked => {
                self.hear(&format!("A planning run for another request is still going, so this one for {} was not started. Send the brief again once its report arrives.", run.target));
                drop(now);
                return tell();
            }
            Some(_) => return,
            None => {}
        }
        let started = Process::start(run.command());
        let (process, out) = match started {
            Ok(started) => started,
            Err(error) => {
                *now = None;
                self.hear(&format!(
                    "The planning run for {} did not start: {error}.",
                    run.target
                ));
                drop(now);
                return tell();
            }
        };
        let _ = process.say(&run.prompt(brief));
        let running = run.watch(&process);
        *now = Some(Going {
            provider: run.agent.provider,
            asked: run.asked,
            process: Arc::clone(&process),
        });
        let planning = Arc::clone(self);
        thread::spawn(move || {
            let report = run.report(&process, out, mapped);
            drop(running);
            lock(&planning.now).take_if(|now| Arc::ptr_eq(&now.process, &process));
            if run.asked {
                planning.hear(&report);
                tell();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::sync::mpsc::channel;

    use super::*;

    const CLAUDE: &str = r#"#!/bin/sh
say() { echo "{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"$1\"}"; }
read -r asked
case $asked in *quick*) say 'Plan built.'; exit ;; esac
read -r warned
case $asked in *heeds*) case $warned in *'nearly up'*) say 'Half a plan.'; exit ;; esac ;; esac
exec sleep 60
"#;

    fn run(root: &Path, seconds: u64, asked: bool) -> Run {
        Run {
            agent: Agent {
                provider: Provider::Claude,
                program: root.join("claude"),
            },
            runtime: "/usr/bin/false".into(),
            folder: root.join("stats"),
            root: root.into(),
            payment: Payment::Plan,
            on: Running::default(),
            target: "test-1".into(),
            asked,
            time: Time {
                limit: Duration::from_secs(seconds),
                warned_before: Duration::from_secs(1),
            },
        }
    }

    #[test]
    fn a_planning_run_is_warned_stopped_at_its_limit_and_gives_way_to_the_learners() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        fs::create_dir(dir.path().join("stats")).unwrap();
        fs::write(&claude, CLAUDE).unwrap();
        fs::set_permissions(claude, PermissionsExt::from_mode(0o755)).unwrap();
        let planning = Arc::<Planning>::default();
        let (told, reports) = channel();
        let plan = |brief: &str, seconds: u64, asked: bool| {
            let told = told.clone();
            let tell = move || told.send(()).unwrap();
            planning.begin(run(dir.path(), seconds, asked), brief, || {}, tell);
        };
        let report = || {
            reports.recv_timeout(Duration::from_secs(10)).unwrap();
            lock(&planning.unheard).remove(0)
        };

        plan("unasked and slow", 60, false);
        assert!(planning.going());
        plan("quick", 60, true);
        assert!(report().contains("\nPlan built.\n"));
        plan("heeds the warning", 3, true);
        plan("another at once", 3, true);
        assert!(report().contains("this one for test-1 was not started"));
        assert!(report().contains("\nHalf a plan.\n"));

        plan("ignores the warning", 2, true);
        let stopped = report();
        assert!(stopped.contains("stopped at its limit"), "{stopped}");
        assert!(!planning.going());
        assert!(
            reports.try_recv().is_err(),
            "an unasked run reports nothing"
        );
    }

    #[test]
    fn a_planning_run_cannot_mark_and_what_reads_the_folder_cannot_reach_the_web() {
        let command = run(Path::new("/course"), 60, true).command();
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        let after = |flag: &str| args[args.iter().position(|arg| *arg == flag).unwrap() + 1];
        let refused = after("--disallowedTools");
        assert!(refused.contains("/.magnesium/**)") && refused.contains("mcp__magnesium__turn"));
        let allowed = after("--allowedTools").split(',');
        let writes: Vec<_> = allowed.filter(|rule| rule.starts_with("Write")).collect();
        let place = "Write(//course/Study/test-1/drills";
        assert_eq!(writes, [format!("{place}.md)"), format!("{place}-key.md)")]);
        assert_eq!(after("--setting-sources"), "");
        let agents: Value = serde_json::from_str(after("--agents")).unwrap();
        let web = |agent: &str| agents[agent]["tools"].to_string().contains("Web");
        assert!(
            web("lookup") && !web("planner") && !web("examiner"),
            "{agents}"
        );
    }
}
