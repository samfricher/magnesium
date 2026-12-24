use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agent::Payment;
use crate::{claude, paths};

const PLANNER: &str = include_str!("../../../../claude-plugin/agents/planner.md");
const LOOKUP: &str = include_str!("../../../../claude-plugin/agents/lookup.md");
const EXAMINER: &str = include_str!("../../../../claude-plugin/agents/examiner.md");
const MAP_TOOLS: [&str; 6] = [
    "mcp__magnesium__context",
    "mcp__magnesium__search_sources",
    "mcp__magnesium__sources",
    "mcp__magnesium__course_map",
    "mcp__magnesium__record",
    "mcp__magnesium__compute",
];
const WEB_TOOLS: [&str; 2] = ["WebSearch", "WebFetch"];
const READING_TOOLS: [&str; 3] = [
    "Read",
    "mcp__magnesium__search_sources",
    "mcp__magnesium__sources",
];
const ONLY_OUR_AGENTS: [(&str, &str); 2] = [
    ("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS", "1"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
];
const ISOLATION: [(&str, &str); 3] = [
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    (claude::CONNECTORS_ENV, "false"),
];
const REFUSED_TOOL: &str = "mcp__magnesium__turn";
const PLAN_LIMIT: Duration = Duration::from_secs(60 * 60);
const PLAN_WARN_BEFORE: Duration = Duration::from_secs(10 * 60);
const AFTER_RESULT: Duration = Duration::from_secs(30);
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

pub fn sender(text: &str) -> Option<&'static str> {
    text.trim_start()
        .starts_with(&format!("<agent-message from=\"{PLANNER_FROM}\">"))
        .then_some(PLANNER_FROM)
}

pub fn is_from_planner(text: &str) -> bool {
    sender(text) == Some(PLANNER_FROM)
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
    pub pick: Arc<Mutex<Picked>>,
    pub planning: Arc<Planning>,
    pub trace: Trace,
}

#[derive(Clone, Debug, Default)]
enum Going {
    #[default]
    Nothing,
    Asked,
    Unasked(Arc<AtomicBool>),
}

#[derive(Debug, Default)]
pub struct Planning(Mutex<Going>);

impl Planning {
    fn begin(&self, asked: bool) -> Option<Arc<AtomicBool>> {
        let mut going = held(&self.0);
        match &*going {
            Going::Asked => return None,
            Going::Unasked(_) if !asked => return None,
            Going::Unasked(give_way) => give_way.store(true, Ordering::SeqCst),
            Going::Nothing => {}
        }
        let mine = Arc::new(AtomicBool::new(false));
        *going = if asked {
            Going::Asked
        } else {
            Going::Unasked(Arc::clone(&mine))
        };
        Some(mine)
    }

    pub fn going(&self) -> bool {
        !matches!(*held(&self.0), Going::Nothing)
    }

    fn end(&self, gave_way: &AtomicBool) {
        if !gave_way.load(Ordering::SeqCst) {
            *held(&self.0) = Going::Nothing;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub fn picked(model: Option<String>, effort: Option<String>) -> Arc<Mutex<Picked>> {
    Arc::new(Mutex::new(Picked { model, effort }))
}

fn push_picked(args: &mut Vec<String>, helpers: &Helpers) {
    let now = helpers.picked();
    claude::push_pick(args, now.model.as_deref(), now.effort.as_deref());
}

pub fn helper_args(
    helpers: &Helpers,
    agents: &Value,
    agent: &str,
    tools: &str,
    allowed: &[String],
) -> Vec<String> {
    let agents = agents.to_string();
    let server = json!({"mcpServers": {"magnesium": {
        "command": helpers.runtime,
        "args": crate::runtime::tool_server_args(&helpers.version),
        "env": {
            crate::runtime::SESSION_ON_ENV: crate::runtime::SESSION_ON,
            claude::SURFACE_ENV: claude::SURFACE,
        },
    }}});
    let mut args: Vec<String> = Vec::new();
    push_picked(&mut args, helpers);
    let deny = ["Edit", "Write"]
        .iter()
        .map(|tool| format!("{tool}(/{}/.magnesium/**)", helpers.root.display()))
        .chain([REFUSED_TOOL.to_owned()])
        .collect::<Vec<_>>()
        .join(",");
    args.extend(
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--agents",
            &agents,
            "--agent",
            agent,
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

pub fn planner_args(helpers: &Helpers, target: &str) -> Vec<String> {
    let root = helpers.root.display();
    let mut allowed = vec![format!("Read(/{root}/**)")];
    for file in ["drills.md", "drills-key.md"] {
        for tool in ["Edit", "Write"] {
            allowed.push(format!("{tool}(/{root}/Study/{target}/{file})"));
        }
    }
    allowed.extend(
        MAP_TOOLS
            .iter()
            .chain(&WEB_TOOLS)
            .map(|tool| (*tool).to_owned()),
    );
    let own = ["Read", "Edit", "Write", "Agent(lookup, examiner)"]
        .iter()
        .chain(&MAP_TOOLS)
        .collect::<Vec<_>>();
    let agents = json!({
        "planner": {
            "description": "Builds the course map and the study plan",
            "prompt": body(PLANNER),
            "tools": own,
        },
        "lookup": {
            "description": "Looks up on the web how a course is tested",
            "prompt": body(LOOKUP),
            "tools": WEB_TOOLS,
        },
        "examiner": {
            "description": "Lists the questions a second examiner would set from the same files",
            "prompt": body(EXAMINER),
            "tools": READING_TOOLS,
        },
    });
    helper_args(
        helpers,
        &agents,
        "planner",
        "Read,Edit,Write,Agent,WebSearch,WebFetch",
        &allowed,
    )
}

struct Warning {
    at: Duration,
    text: String,
}

fn user_line(text: &str) -> String {
    format!(
        "{}\n",
        json!({"type": "user", "message": {"role": "user", "content": text},
               "parent_tool_use_id": null, "session_id": "default"})
    )
}

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn run(
    helpers: &Helpers,
    args: Vec<String>,
    prompt: &str,
    limit: Duration,
    warning: Option<Warning>,
    give_way: &AtomicBool,
) -> Result<String, Ended> {
    let streamed = warning.is_some();
    let mut command = paths::command(&helpers.claude);
    claude::apply_payment(&mut command, helpers.payment);
    command
        .current_dir(&helpers.folder)
        .env("PWD", &helpers.folder)
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env(crate::runtime::SESSION_ON_ENV, crate::runtime::SESSION_ON)
        .envs(ISOLATION)
        .envs(ONLY_OUR_AGENTS)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| Ended::Failed(format!("it did not start: {e}")))?;
    let stdin = Arc::new(Mutex::new(child.stdin.take()));
    {
        let stdin = Arc::clone(&stdin);
        let first = if streamed {
            user_line(prompt)
        } else {
            prompt.to_owned()
        };
        thread::spawn(move || {
            let mut pipe = held(&stdin);
            if let Some(open) = pipe.as_mut() {
                let _ = open.write_all(first.as_bytes());
                let _ = open.flush();
            }
            if !streamed {
                *pipe = None;
            }
        });
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Ended::Failed("it gave no output pipe".into()))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| Ended::Failed("it gave no error pipe".into()))?;
    let (sender, values) = mpsc::channel::<Value>();
    let out = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
                let _ = sender.send(value);
            }
        }
    });
    let err = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let mut warning = warning;
    let mut result: Option<Value> = None;
    let mut since: Option<Instant> = None;
    let take = |result: &mut Option<Value>, since: &mut Option<Instant>| {
        while let Ok(value) = values.try_recv() {
            if result.is_none() && (!streamed || value["type"] == "result") {
                *result = Some(value);
                *since = Some(Instant::now());
                *held(&stdin) = None;
            }
        }
    };
    let status = loop {
        take(&mut result, &mut since);
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(e) => return Err(Ended::Failed(e.to_string())),
        }
        if since.is_some_and(|at| at.elapsed() > AFTER_RESULT) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        let ended = if give_way.load(Ordering::SeqCst) {
            Some(Ended::GaveWay)
        } else if result.is_none() && started.elapsed() > limit {
            Some(Ended::OutOfTime)
        } else {
            None
        };
        if let Some(ended) = ended {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ended);
        }
        if result.is_none()
            && let Some(due) = warning.take_if(|due| started.elapsed() >= due.at)
        {
            if let Some(open) = held(&stdin).as_mut() {
                let _ = open.write_all(user_line(&due.text).as_bytes());
                let _ = open.flush();
            }
            (helpers.trace)("the helper was told its time is nearly up");
        }
        thread::sleep(Duration::from_millis(200));
    };
    let _ = out.join();
    take(&mut result, &mut since);
    let err = err.join().unwrap_or_default();
    match result {
        Some(value) if value["is_error"] != true && value["subtype"] == "success" => {
            Ok(value["result"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned())
        }
        Some(value) => Err(Ended::Failed(claude::clip(
            &claude::what_went_wrong(&value),
            300,
        ))),
        None if status.is_some_and(|status| status.success()) => {
            Err(Ended::Failed("it gave no result".into()))
        }
        None => Err(Ended::Failed(claude::clip(
            err.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("it failed"),
            300,
        ))),
    }
}

#[derive(Debug)]
enum Ended {
    OutOfTime,
    GaveWay,
    Failed(String),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ended::OutOfTime => f.write_str("it ran out of time"),
            Ended::GaveWay => f.write_str("the learner asked for a plan of their own"),
            Ended::Failed(why) => f.write_str(why),
        }
    }
}

pub fn planner_prompt(target: &str, brief: &str, limit: Duration, warn_before: Duration) -> String {
    format!(
        "Target: {target}\n\nTime: the window stops this run {} after it starts, and what is not saved by then is lost. {} before then, it sends you a message saying time is nearly up. When that message comes, start nothing new: finish the write you are making, save what you have with course_map and in the drills files, and send your report at once, saying what is done and what is left for another planning run.\n\n{brief}",
        span(limit),
        span(warn_before)
    )
}

pub fn time_is_nearly_up(warn_before: Duration) -> String {
    format!(
        "Time is nearly up: the window stops this run in {}. Start nothing new. Finish the write you are making, save what you have, and send your report now, saying what is done and what is left for another planning run.",
        span(warn_before)
    )
}

fn span(limit: Duration) -> String {
    let seconds = limit.as_secs();
    if seconds >= 120 && seconds.is_multiple_of(60) {
        format!("{} minutes", seconds / 60)
    } else {
        format!("{seconds} seconds")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapNow {
    pub revision: i64,
    pub items: u64,
    pub links: u64,
    pub files: u64,
    pub scope: Option<u64>,
    pub blocks: usize,
    pub tasks: usize,
    pub no_task: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    pub map: Option<MapNow>,
    pub drills: Vec<(String, Option<(u64, std::time::SystemTime)>)>,
}

const DRILLS: [&str; 2] = ["drills.md", "drills-key.md"];

fn map_json(helpers: &Helpers, target: Option<&str>) -> Option<Value> {
    let mut command = crate::runtime::command(&helpers.runtime);
    command.current_dir(&helpers.folder).args(["map", "--json"]);
    if let Some(target) = target {
        command.args(["--target", target]);
    }
    let out = paths::run(command, Duration::from_secs(20)).ok()?;
    serde_json::from_str(&out).ok()
}

pub fn map_from(overview: &Value, view: &Value) -> MapNow {
    if overview["map"] == "none" {
        return MapNow::default();
    }
    let schedule = view["schedule"].as_array();
    MapNow {
        revision: overview["revision"].as_i64().unwrap_or_default(),
        items: overview["items"].as_u64().unwrap_or_default(),
        links: overview["links"].as_u64().unwrap_or_default(),
        files: overview["files_on_map"].as_u64().unwrap_or_default(),
        scope: view["coverage"]["items"].as_u64(),
        blocks: schedule.map_or(0, Vec::len),
        tasks: schedule
            .into_iter()
            .flatten()
            .filter_map(|block| block["tasks"].as_array())
            .map(Vec::len)
            .sum(),
        no_task: view["coverage"]["asked_by_no_planned_task"].as_u64(),
    }
}

fn written_now(helpers: &Helpers, target: &str) -> Written {
    let map = map_json(helpers, None).and_then(|overview| {
        if overview["map"] == "none" {
            return Some(MapNow::default());
        }
        Some(map_from(&overview, &map_json(helpers, Some(target))?))
    });
    let drills = DRILLS
        .iter()
        .map(|name| {
            let path = helpers.root.join("Study").join(target).join(name);
            let found = std::fs::metadata(&path)
                .ok()
                .map(|meta| (meta.len(), meta.modified().unwrap_or(std::time::UNIX_EPOCH)));
            ((*name).to_owned(), found)
        })
        .collect();
    Written { map, drills }
}

fn moved(after: u64, before: u64, what: &str) -> String {
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => format!("{after} {what} (up from {before})"),
        std::cmp::Ordering::Less => format!("{after} {what} (down from {before})"),
        std::cmp::Ordering::Equal => format!("{after} {what} (as before)"),
    }
}

pub fn what_was_written(target: &str, before: &Written, after: &Written) -> (bool, String) {
    let mut said = Vec::new();
    let mut wrote = false;
    match (&before.map, &after.map) {
        (Some(was), Some(now)) if was != now => {
            wrote = true;
            said.push(format!(
                "The course map was changed: it now has {}, {} and {}.",
                moved(now.items, was.items, "items"),
                moved(now.links, was.links, "use links"),
                moved(now.files, was.files, "files")
            ));
            said.push(match now.scope {
                Some(scope) => format!(
                    "{target} has {scope} items in scope and a schedule of {} blocks with {} tasks; {} items in scope are asked by no planned task.",
                    now.blocks,
                    now.tasks,
                    now.no_task.unwrap_or_default()
                ),
                None => format!("{target} is not on the course map yet."),
            });
        }
        (Some(_), Some(_)) => {}
        _ => said.push(
            "The course map could not be read, so what it wrote there is not known.".to_owned(),
        ),
    }
    let files: Vec<String> = after
        .drills
        .iter()
        .filter(|(name, now)| {
            now.is_some()
                && before
                    .drills
                    .iter()
                    .find(|(was, _)| was == name)
                    .is_none_or(|(_, was)| was != now)
        })
        .map(|(name, _)| format!("Study/{target}/{name}"))
        .collect();
    if !files.is_empty() {
        wrote = true;
        said.push(format!("It wrote {}.", files.join(" and ")));
    }
    if said.is_empty() {
        said.push("It wrote nothing to the course map or to the drills files.".to_owned());
    }
    (wrote, said.join(" "))
}

fn planner_report(
    target: &str,
    outcome: Result<String, Ended>,
    limit: Duration,
    before: impl FnOnce() -> Written,
    after: impl FnOnce() -> Written,
) -> String {
    let opening = match outcome {
        Ok(report) if !report.is_empty() => return report,
        Ok(_) => format!("The planning run for {target} ended with no report."),
        Err(Ended::OutOfTime) => format!(
            "The planning run for {target} was stopped at its limit of {} before it sent a report.",
            span(limit)
        ),
        Err(why) => format!("The planning run for {target} failed: {why}."),
    };
    let (wrote, written) = what_was_written(target, &before(), &after());
    let stays = if wrote {
        " What it wrote before it ended stays."
    } else {
        ""
    };
    format!(
        "{opening}{stays} {written} The plan is not finished: tell the learner, and start another planning run whose brief says what is still to do."
    )
}

impl Helpers {
    pub fn picked(&self) -> Picked {
        self.pick
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn follow(&self, model: &str, effort: Option<&str>) {
        *self
            .pick
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Picked {
            model: Some(model.to_owned()),
            effort: effort.map(str::to_owned),
        };
    }

    pub fn after_turn(&self, result: &Value, deliver: Deliver) {
        let planning = &result["planning"];
        if let (Some(target), Some(brief)) =
            (planning["target"].as_str(), planning["brief"].as_str())
        {
            let asked = (planning["by"] != "runtime").then_some(deliver);
            self.start(
                target,
                brief.to_owned(),
                PLAN_LIMIT,
                PLAN_WARN_BEFORE,
                asked,
            );
        }
    }

    pub fn plan_for(
        &self,
        target: &str,
        brief: String,
        limit: Duration,
        warn_before: Duration,
        deliver: Deliver,
    ) {
        self.start(target, brief, limit, warn_before, Some(deliver));
    }

    fn start(
        &self,
        target: &str,
        brief: String,
        limit: Duration,
        warn_before: Duration,
        asked: Option<Deliver>,
    ) {
        let Some(target) = slug(target).map(str::to_owned) else {
            (self.trace)("a planning run was asked for with a target that is not a slug");
            return;
        };
        let Some(give_way) = self.planning.begin(asked.is_some()) else {
            (self.trace)("a planning run is already going: this one is not started");
            if let Some(deliver) = asked {
                deliver(from_planner(&format!(
                    "A planning run for another request is still going, so this one for {target} was not started. Send the brief again once its report arrives."
                )));
            }
            return;
        };
        let helpers = self.clone();
        thread::spawn(move || {
            (helpers.trace)(&format!("planning run for {target} started"));
            let prompt = planner_prompt(&target, &brief, limit, warn_before);
            let before = written_now(&helpers, &target);
            let outcome = run(
                &helpers,
                planner_args(&helpers, &target),
                &prompt,
                limit,
                Some(Warning {
                    at: limit.saturating_sub(warn_before),
                    text: time_is_nearly_up(warn_before),
                }),
                &give_way,
            );
            if let Err(why) = &outcome {
                (helpers.trace)(&format!("planning run for {target} ended early: {why}"));
            }
            let report = asked.map(|deliver| {
                let report = planner_report(
                    &target,
                    outcome,
                    limit,
                    || before,
                    || written_now(&helpers, &target),
                );
                (deliver, from_planner(&report))
            });
            helpers.planning.end(&give_way);
            (helpers.trace)(&format!("planning run for {target} ended"));
            if let Some((deliver, report)) = report {
                deliver(report);
            }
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
            pick: picked(Some("sonnet".into()), Some("medium".into())),
            planning: Arc::default(),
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
    fn a_helper_run_is_refused_the_recording_tools_and_the_runtimes_own_files() {
        let args = planner_args(&helpers("/study", "/study/stats"), "test-2");
        let refused = after(&args, "--disallowedTools");
        for tool in [REFUSED_TOOL] {
            assert!(refused.contains(tool), "{tool}: {refused}");
        }
        assert!(refused.contains("Write(//study/.magnesium/**)"));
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
    }

    #[test]
    fn helpers_started_after_a_model_change_run_on_the_new_model_and_effort() {
        let lesson = helpers("/study", "/study");
        let marker = Helpers {
            folder: PathBuf::from("/tmp/alone"),
            ..lesson.clone()
        };
        lesson.follow("opus", Some("high"));
        for helper in [&lesson, &marker] {
            let args = planner_args(helper, "test-2");
            assert_eq!(after(&args, "--model"), "opus", "{args:?}");
            assert_eq!(after(&args, "--effort"), "high", "{args:?}");
        }
        lesson.follow("haiku", None);
        let args = planner_args(&marker, "test-2");
        assert_eq!(after(&args, "--model"), "haiku");
        assert!(!args.contains(&"--effort".to_owned()), "{args:?}");
    }

    #[test]
    fn a_planner_stopped_at_its_limit_is_reported_with_what_it_wrote_before_then() {
        let at = std::time::UNIX_EPOCH + Duration::from_secs(1_000);
        let empty = Written {
            map: Some(MapNow::default()),
            drills: vec![("drills.md".into(), None), ("drills-key.md".into(), None)],
        };
        let part = Written {
            map: Some(MapNow {
                revision: 7,
                items: 34,
                links: 52,
                files: 9,
                scope: Some(30),
                blocks: 2,
                tasks: 6,
                no_task: Some(21),
            }),
            drills: vec![
                ("drills.md".into(), Some((120, at))),
                ("drills-key.md".into(), None),
            ],
        };
        let hour = Duration::from_secs(3600);
        let report = planner_report(
            "test-1",
            Err(Ended::OutOfTime),
            hour,
            || empty.clone(),
            || part.clone(),
        );
        assert_eq!(
            report,
            "The planning run for test-1 was stopped at its limit of 60 minutes before it sent a report. \
             What it wrote before it ended stays. \
             The course map was changed: it now has 34 items (up from 0), 52 use links (up from 0) and 9 files (up from 0). \
             test-1 has 30 items in scope and a schedule of 2 blocks with 6 tasks; 21 items in scope are asked by no planned task. \
             It wrote Study/test-1/drills.md. \
             The plan is not finished: tell the learner, and start another planning run whose brief says what is still to do."
        );
        assert!(!report.contains("Nothing was planned"));
        let nothing = planner_report(
            "test-1",
            Err(Ended::Failed("it did not start".into())),
            hour,
            || empty.clone(),
            || empty.clone(),
        );
        assert!(
            nothing.starts_with("The planning run for test-1 failed: it did not start. It wrote nothing to the course map or to the drills files."),
            "{nothing}"
        );
        let unread = planner_report(
            "test-1",
            Err(Ended::OutOfTime),
            Duration::from_secs(150),
            || empty.clone(),
            || Written {
                map: None,
                ..empty.clone()
            },
        );
        assert!(
            unread.contains("limit of 150 seconds")
                && unread.contains(
                    "The course map could not be read, so what it wrote there is not known."
                ),
            "{unread}"
        );
        assert_eq!(
            planner_report(
                "test-1",
                Ok("Plan built.".into()),
                hour,
                || panic!(),
                || panic!()
            ),
            "Plan built."
        );
    }

    #[test]
    fn the_planner_writes_only_its_targets_drills_and_may_look_up_how_the_course_is_tested() {
        let args = planner_args(&helpers("/study", "/study"), "test-2");
        assert_eq!(
            after(&args, "--tools"),
            "Read,Edit,Write,Agent,WebSearch,WebFetch"
        );
        assert_eq!(
            after(&args, "--allowedTools"),
            "Read(//study/**),\
             Edit(//study/Study/test-2/drills.md),Write(//study/Study/test-2/drills.md),\
             Edit(//study/Study/test-2/drills-key.md),Write(//study/Study/test-2/drills-key.md),\
             mcp__magnesium__context,mcp__magnesium__search_sources,mcp__magnesium__sources,\
             mcp__magnesium__course_map,mcp__magnesium__record,mcp__magnesium__compute,\
             WebSearch,WebFetch"
        );
        assert_eq!(after(&args, "--agent"), "planner");
        let agents: Value = serde_json::from_str(&after(&args, "--agents")).unwrap();
        assert!(
            agents["planner"]["prompt"]
                .as_str()
                .unwrap()
                .starts_with("You are Magnesium's planning run.")
        );
        let tools = |agent: &str| -> Vec<String> {
            serde_json::from_value(agents[agent]["tools"].clone()).unwrap()
        };
        assert!(
            tools("planner").contains(&"Agent(lookup, examiner)".to_owned())
                && !tools("planner").iter().any(|tool| tool.starts_with("Web")),
            "what reads the folder and the record cannot reach the web: {agents}"
        );
        assert_eq!(
            tools("lookup"),
            ["WebSearch", "WebFetch"],
            "what reaches the web cannot read the folder or the record"
        );
        assert!(
            tools("examiner")
                .iter()
                .all(|tool| !tool.starts_with("Web") && !tool.starts_with("Agent")),
            "the second examiner reads the files and nothing else: {agents}"
        );
        assert_eq!(after(&args, "--input-format"), "stream-json");
        assert_eq!(after(&args, "--output-format"), "stream-json");
        assert!(args.contains(&"--verbose".to_owned()));
        let prompt = planner_prompt("test-2", "Midterm on Monday.", PLAN_LIMIT, PLAN_WARN_BEFORE);
        assert!(
            prompt.contains("stops this run 60 minutes after it starts")
                && prompt.contains("10 minutes before then"),
            "{prompt}"
        );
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
