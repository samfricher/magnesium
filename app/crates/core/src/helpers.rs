use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

use crate::agent::{Payment, clip, lock};
use crate::{claude, paths, runtime};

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
const PLANNER_TOOLS: [&str; 4] = ["Read", "Edit", "Write", "Agent(lookup, examiner)"];
const WEB_TOOLS: [&str; 2] = ["WebSearch", "WebFetch"];
const READING_TOOLS: [&str; 3] = [
    "Read",
    "mcp__magnesium__search_sources",
    "mcp__magnesium__sources",
];
const REFUSED_TOOL: &str = "mcp__magnesium__turn";
const DRILLS: [&str; 2] = ["drills.md", "drills-key.md"];
const ON_ITS_OWN: [(&str, &str); 5] = [
    ("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS", "1"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    (claude::CONNECTORS_ENV, "false"),
];
const AFTER_RESULT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Time {
    limit: Duration,
    warned_before: Duration,
}

const PLAN_TIME: Time = Time {
    limit: Duration::from_secs(60 * 60),
    warned_before: Duration::from_secs(10 * 60),
};

fn body(agent: &str) -> &str {
    agent
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---"))
        .map_or(agent, |(_, body)| body)
        .trim()
}

fn from_planner(report: &str) -> String {
    format!(
        "<agent-message from=\"magnesium:planner\">\n{}\n</agent-message>",
        report.trim()
    )
}

fn is_slug(target: &str) -> bool {
    (1..=64).contains(&target.len())
        && target
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
}

#[derive(Clone, Default)]
pub(crate) struct Picked {
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub(crate) struct Going {
    asked: bool,
    give_way: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Planning {
    going: Mutex<Option<Going>>,
    pub(crate) unheard: Mutex<Vec<String>>,
}

#[derive(Clone)]
pub(crate) struct Helpers {
    pub claude: PathBuf,
    pub runtime: PathBuf,
    pub folder: PathBuf,
    pub root: PathBuf,
    pub payment: Payment,
    pub pick: Arc<Mutex<Picked>>,
    pub course: Arc<Planning>,
}

fn planner_args(helpers: &Helpers, target: &str) -> Vec<String> {
    let root = helpers.root.display();
    let changes = |path: &str| ["Edit", "Write"].map(|tool| format!("{tool}(/{root}/{path})"));
    let own = |tools: &[&str]| {
        tools
            .iter()
            .map(|tool| (*tool).to_owned())
            .collect::<Vec<_>>()
    };
    let allowed = [
        vec![format!("Read(/{root}/**)")],
        changes(&format!("Study/{target}/drills.md")).to_vec(),
        changes(&format!("Study/{target}/drills-key.md")).to_vec(),
        own(&MAP_TOOLS),
        own(&WEB_TOOLS),
    ]
    .concat();
    let refused = [&changes(".magnesium/**")[..], &[REFUSED_TOOL.to_owned()]].concat();
    let planner_tools = [&PLANNER_TOOLS[..], &MAP_TOOLS].concat();
    let agents = json!({
        "planner": {
            "description": "Builds the course map and the study plan",
            "prompt": body(PLANNER),
            "tools": planner_tools,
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
    let server = json!({"mcpServers": {"magnesium": {
        "command": helpers.runtime,
        "args": runtime::TOOL_SERVER,
        "env": {
            runtime::SESSION_ON_ENV: runtime::SESSION_ON,
            claude::SURFACE_ENV: claude::SURFACE,
        },
    }}});
    let pick = lock(&helpers.pick).clone();
    let mut args = claude::pick_args(pick.model.as_deref(), pick.effort.as_deref());
    args.extend(claude::STREAMED.map(str::to_owned));
    args.extend(["--strict-mcp-config", "--disable-slash-commands"].map(str::to_owned));
    for (flag, value) in [
        ("--agents", agents.to_string()),
        ("--agent", "planner".into()),
        ("--setting-sources", String::new()),
        ("--settings", r#"{"disableAllHooks":true}"#.into()),
        ("--tools", "Read,Edit,Write,Agent,WebSearch,WebFetch".into()),
        ("--mcp-config", server.to_string()),
        ("--disallowedTools", refused.join(",")),
        ("--allowedTools", allowed.join(",")),
        ("--permission-prompts", "none".into()),
    ] {
        args.extend([flag.to_owned(), value]);
    }
    if helpers.root != helpers.folder {
        args.extend(["--add-dir".to_owned(), root.to_string()]);
    }
    args
}

fn run(
    helpers: &Helpers,
    target: &str,
    brief: &str,
    time: Time,
    give_way: &AtomicBool,
) -> Result<String, String> {
    let failed = |why: &str| format!("The planning run for {target} failed: {}.", clip(why, 300));
    let mut command = paths::command(&helpers.claude);
    claude::apply_payment(&mut command, helpers.payment);
    let mut child = command
        .current_dir(&helpers.folder)
        .env("PWD", &helpers.folder)
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env(runtime::SESSION_ON_ENV, runtime::SESSION_ON)
        .envs(ON_ITS_OWN)
        .args(planner_args(helpers, target))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(&format!("it did not start: {e}")))?;
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(failed("it gave no pipes"));
    };
    let mut tell = move |text: &str| {
        let _ = writeln!(stdin, "{}", claude::user_message(text));
    };
    tell(&planner_prompt(target, brief, time));
    let (found, results) = channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
            match serde_json::from_slice::<Value>(&line) {
                Ok(value) if value["type"] == "result" => {
                    let _ = found.send(value);
                }
                _ => {}
            }
        }
    });
    let complaint = thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let started = Instant::now();
    let mut warn_at = Some(time.limit.saturating_sub(time.warned_before));
    let result = loop {
        match results.recv_timeout(Duration::from_millis(200)) {
            Ok(value) => break Some(value),
            Err(RecvTimeoutError::Disconnected) => break None,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if give_way.load(Ordering::SeqCst) || started.elapsed() > time.limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "The planning run for {target} was stopped at its limit of {} before it sent a report.",
                span(time.limit)
            ));
        }
        if warn_at.take_if(|at| started.elapsed() >= *at).is_some() {
            tell(&time_is_nearly_up(time));
        }
    };
    drop(tell);
    let status = claude::wait_or_kill(&mut child, AFTER_RESULT);
    match result {
        Some(value) if value["is_error"] != true && value["subtype"] == "success" => {
            Ok(value["result"].as_str().unwrap_or_default().trim().into())
        }
        Some(value) => Err(failed(&claude::what_went_wrong(&value))),
        None if status.is_some_and(|status| status.success()) => Err(failed("it gave no result")),
        None => {
            let text = complaint.join().unwrap_or_default();
            let last = text.lines().rfind(|line| !line.trim().is_empty());
            Err(failed(last.unwrap_or("it failed")))
        }
    }
}

fn planner_prompt(target: &str, brief: &str, time: Time) -> String {
    format!(
        "Target: {target}\n\nTime: the window stops this run {} after it starts, and what is not saved by then is lost. {} before then, it sends you a message saying time is nearly up. When that message comes, start nothing new: finish the write you are making, save what you have with course_map and in the drills files, and send your report at once, saying what is done and what is left for another planning run.\n\n{brief}",
        span(time.limit),
        span(time.warned_before)
    )
}

fn time_is_nearly_up(time: Time) -> String {
    format!(
        "Time is nearly up: the window stops this run in {}. Start nothing new. Finish the write you are making, save what you have, and send your report now, saying what is done and what is left for another planning run.",
        span(time.warned_before)
    )
}

fn span(time: Duration) -> String {
    match time.as_secs() {
        seconds if seconds >= 120 && seconds.is_multiple_of(60) => {
            format!("{} minutes", seconds / 60)
        }
        seconds => format!("{seconds} seconds"),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct MapNow {
    revision: i64,
    items: u64,
    links: u64,
    files: u64,
    scope: Option<u64>,
    blocks: usize,
    tasks: usize,
    no_task: u64,
}

struct Written {
    map: Option<MapNow>,
    drills: [Option<(u64, SystemTime)>; 2],
}

fn map_now(helpers: &Helpers, target: &str) -> Option<MapNow> {
    let read = |args: &[&str]| -> Option<Value> {
        let mut command = runtime::command(&helpers.runtime);
        command.current_dir(&helpers.folder).args(args);
        let out = paths::run(command, Duration::from_secs(20)).ok()?;
        serde_json::from_str(&out).ok()
    };
    let map = read(&["map", "--json"])?;
    if map["map"] == "none" {
        return Some(MapNow::default());
    }
    let view = read(&["map", "--json", "--target", target])?;
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let blocks = view["schedule"].as_array().cloned().unwrap_or_default();
    Some(MapNow {
        revision: map["revision"].as_i64().unwrap_or_default(),
        items: count(&map["items"]),
        links: count(&map["links"]),
        files: count(&map["files_on_map"]),
        scope: view["coverage"]["items"].as_u64(),
        blocks: blocks.len(),
        tasks: blocks
            .iter()
            .filter_map(|block| block["tasks"].as_array())
            .map(Vec::len)
            .sum(),
        no_task: count(&view["coverage"]["asked_by_no_planned_task"]),
    })
}

fn written_now(helpers: &Helpers, target: &str) -> Written {
    let folder = helpers.root.join("Study").join(target);
    Written {
        map: map_now(helpers, target),
        drills: DRILLS.map(|name| {
            let file = std::fs::metadata(folder.join(name)).ok()?;
            Some((file.len(), file.modified().ok()?))
        }),
    }
}

fn moved(after: u64, before: u64, what: &str) -> String {
    let how = match after.cmp(&before) {
        std::cmp::Ordering::Greater => format!("up from {before}"),
        std::cmp::Ordering::Less => format!("down from {before}"),
        std::cmp::Ordering::Equal => "as before".to_owned(),
    };
    format!("{after} {what} ({how})")
}

fn what_was_written(target: &str, before: &Written, after: &Written) -> String {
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
                    now.blocks, now.tasks, now.no_task
                ),
                None => format!("{target} is not on the course map yet."),
            });
        }
        (Some(_), Some(_)) => {}
        _ => said.push(
            "The course map could not be read, so what it wrote there is not known.".to_owned(),
        ),
    }
    let files: Vec<String> = (0..DRILLS.len())
        .filter(|&at| after.drills[at].is_some() && after.drills[at] != before.drills[at])
        .map(|at| format!("Study/{target}/{}", DRILLS[at]))
        .collect();
    if !files.is_empty() {
        wrote = true;
        said.push(format!("It wrote {}.", files.join(" and ")));
    }
    if wrote {
        said.insert(0, "What it wrote before it ended stays.".to_owned());
    } else if said.is_empty() {
        said.push("It wrote nothing to the course map or to the drills files.".to_owned());
    }
    said.join(" ")
}

fn planned(
    helpers: &Helpers,
    target: &str,
    brief: &str,
    time: Time,
    give_way: &AtomicBool,
) -> String {
    let before = written_now(helpers, target);
    let opening = match run(helpers, target, brief, time, give_way) {
        Ok(report) if !report.is_empty() => return report,
        Ok(_) => format!("The planning run for {target} ended with no report."),
        Err(why) => why,
    };
    let written = what_was_written(target, &before, &written_now(helpers, target));
    format!(
        "{opening} {written} The plan is not finished: tell the learner, and start another planning run whose brief says what is still to do."
    )
}

impl Helpers {
    pub(crate) fn planning(&self) -> bool {
        lock(&self.course.going).is_some()
    }

    fn begin(&self, asked: bool) -> Option<Arc<AtomicBool>> {
        let mut going = lock(&self.course.going);
        if let Some(earlier) = going.as_ref() {
            if earlier.asked || !asked {
                return None;
            }
            earlier.give_way.store(true, Ordering::SeqCst);
        }
        let give_way = Arc::default();
        *going = Some(Going {
            asked,
            give_way: Arc::clone(&give_way),
        });
        Some(give_way)
    }

    pub(crate) fn after_turn(
        &self,
        result: &Value,
        deliver: impl FnOnce(String) -> Result<(), String> + Send + 'static,
    ) {
        let planning = &result["planning"];
        if let (Some(target), Some(brief)) =
            (planning["target"].as_str(), planning["brief"].as_str())
        {
            let asked = planning["by"] != "runtime";
            self.plan(target.trim(), brief, PLAN_TIME, asked, deliver);
        }
    }

    fn plan(
        &self,
        target: &str,
        brief: &str,
        time: Time,
        asked: bool,
        deliver: impl FnOnce(String) -> Result<(), String> + Send + 'static,
    ) {
        if !is_slug(target) {
            return;
        }
        let Some(give_way) = self.begin(asked) else {
            if asked {
                let _ = deliver(from_planner(&format!(
                    "A planning run for another request is still going, so this one for {target} was not started. Send the brief again once its report arrives."
                )));
            }
            return;
        };
        let helpers = self.clone();
        let (target, brief) = (target.to_owned(), brief.to_owned());
        thread::spawn(move || {
            let report = planned(&helpers, &target, &brief, time, &give_way);
            {
                let mut going = lock(&helpers.course.going);
                if !give_way.load(Ordering::SeqCst) {
                    *going = None;
                }
            }
            if asked && let Err(report) = deliver(from_planner(&report)) {
                lock(&helpers.course.unheard).push(report);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const CLAUDE: &str = r#"#!/bin/sh
say() { echo "{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"$1\"}"; }
read -r asked
case $asked in *quick*) say 'Plan built.'; exit ;; esac
read -r warned
case $asked in *heeds*) case $warned in *'nearly up'*) say 'Half a plan.'; exit ;; esac ;; esac
exec sleep 60
"#;

    fn helpers(folder: &std::path::Path) -> Helpers {
        let claude = folder.join("claude");
        std::fs::write(&claude, CLAUDE).unwrap();
        std::fs::set_permissions(&claude, PermissionsExt::from_mode(0o755)).unwrap();
        Helpers {
            claude,
            runtime: "/usr/bin/false".into(),
            folder: folder.join("stats"),
            root: folder.into(),
            payment: Payment::Plan,
            pick: Arc::default(),
            course: Arc::default(),
        }
    }

    #[test]
    fn a_planning_run_is_warned_stopped_at_its_limit_and_gives_way_to_the_learners() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        std::fs::create_dir_all(&helpers.folder).unwrap();
        let (tell, reports) = channel();
        let plan = |brief: &str, seconds: u64, asked: bool| {
            let tell = tell.clone();
            let time = Time {
                limit: Duration::from_secs(seconds),
                warned_before: Duration::from_secs(1),
            };
            helpers.plan("test-1", brief, time, asked, move |report| {
                tell.send(report).map_err(|unsent| unsent.0)
            });
        };
        let report = || reports.recv_timeout(Duration::from_secs(10)).unwrap();

        plan("unasked and slow", 60, false);
        assert!(helpers.planning());
        plan("quick", 60, true);
        assert!(report().contains("\nPlan built.\n"));
        plan("heeds the warning", 3, true);
        plan("another at once", 3, true);
        assert!(report().contains("this one for test-1 was not started"));
        assert!(report().contains("\nHalf a plan.\n"));

        let drills = dir.path().join("Study/test-1");
        std::fs::create_dir_all(&drills).unwrap();
        plan("ignores the warning", 2, true);
        thread::sleep(Duration::from_secs(1));
        std::fs::write(drills.join("drills.md"), "1.").unwrap();
        let stopped = report();
        assert!(
            stopped.contains("stopped at its limit of 2 seconds"),
            "{stopped}"
        );
        assert!(
            stopped.contains("It wrote Study/test-1/drills.md."),
            "{stopped}"
        );
        assert!(!helpers.planning());
        assert!(
            reports.try_recv().is_err(),
            "an unasked run reports nothing"
        );
    }

    #[test]
    fn a_planning_run_cannot_mark_and_what_reads_the_folder_cannot_reach_the_web() {
        let args = planner_args(&helpers(tempfile::tempdir().unwrap().path()), "test-1");
        let after = |flag: &str| {
            let at = args.iter().position(|arg| arg == flag).unwrap();
            args[at + 1].as_str()
        };
        let refused = after("--disallowedTools");
        assert!(refused.contains("/.magnesium/**)") && refused.contains("mcp__magnesium__turn"));
        let writes: Vec<_> = after("--allowedTools")
            .split(',')
            .filter(|rule| rule.starts_with("Write"))
            .collect();
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert!(
            writes
                .iter()
                .all(|rule| rule.contains("/Study/test-1/drills"))
        );
        assert_eq!(after("--setting-sources"), "");
        let agents: Value = serde_json::from_str(after("--agents")).unwrap();
        let web = |agent: &str| agents[agent]["tools"].to_string().contains("Web");
        assert!(!web("planner") && !web("examiner"), "{agents}");
        assert_eq!(agents["lookup"]["tools"], json!(WEB_TOOLS));
    }
}
