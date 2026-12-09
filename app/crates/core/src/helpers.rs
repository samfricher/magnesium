use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agent::Payment;
use crate::host_client::HostClient;
use crate::{claude, paths};

const PLANNER: &str = include_str!("../../../../claude-plugin/agents/planner.md");
const SECOND: &str = include_str!("../../../../claude-plugin/agents/second-marker.md");
const PLAN_LIMIT: Duration = Duration::from_secs(60 * 60);
const SECOND_LIMIT: Duration = Duration::from_secs(180);
const PACKETS_AT_MOST: usize = 4;
const REASON_BYTES: usize = 560;
pub const PLANNER_FROM: &str = "magnesium:planner";
pub const SECOND_FROM: &str = "magnesium:second-marker";
const SECOND_FOUND: &str = "A second marker, given only the question, the key written before it was posed and the learner's own words, marked this again:";
const KEY_DISPUTED: &str = "Key disputed:";
const SECOND_ASKS: &str = "This message is from the second marker, not from the learner. Re-read the learner's working against the key. Where a finding says `Key disputed:`, the second marker worked the question itself and found your key wrong at the step it names: work that step yourself before you trust the key, and if the key was wrong, correct in this reply anything you told the learner from it. If your mark was wrong, tell the learner in this reply and send correct for it with the turn you record on their next message: none can be recorded on this one. If your mark stands, say why in a line. Tell the learner nothing of the second marker beyond what the working shows.";

pub fn body(agent: &str) -> &str {
    let Some(rest) = agent.strip_prefix("---") else {
        return agent.trim();
    };
    match rest.find("\n---") {
        Some(end) => rest[end + 4..].trim(),
        None => agent.trim(),
    }
}

fn from(sender: &str, report: &str) -> String {
    format!(
        "<agent-message from=\"{sender}\">\n{}\n</agent-message>",
        report.trim()
    )
}

pub fn from_planner(report: &str) -> String {
    from(PLANNER_FROM, report)
}

pub fn from_second(report: &str) -> String {
    from(SECOND_FROM, report)
}

pub fn sender(text: &str) -> Option<&'static str> {
    [PLANNER_FROM, SECOND_FROM].into_iter().find(|sender| {
        text.trim_start()
            .starts_with(&format!("<agent-message from=\"{sender}\">"))
    })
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
    pub planning: Arc<AtomicBool>,
    pub trace: Trace,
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
    push_picked(&mut args, helpers);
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
            "mcp__magnesium__compute",
        ]
        .iter()
        .map(|tool| (*tool).to_owned()),
    );
    helper_args(helpers, PLANNER, "Read,Edit,Write", &allowed)
}

pub fn second_args(helpers: &Helpers) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    push_picked(&mut args, helpers);
    args.extend(
        [
            "-p",
            "--output-format",
            "json",
            "--system-prompt",
            body(SECOND),
            "--setting-sources",
            "",
            "--settings",
            r#"{"disableAllHooks":true}"#,
            "--disable-slash-commands",
            "--tools",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--permission-prompts",
            "none",
        ]
        .iter()
        .map(|s| (*s).to_owned()),
    );
    args
}

pub fn second_verdicts(report: &str, packet: &Value) -> Vec<Value> {
    let asked: Vec<&str> = packet["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|question| question["answer"].as_str())
        .collect();
    let (Some(start), Some(end)) = (report.find('{'), report.rfind('}')) else {
        return Vec::new();
    };
    let Some(found) = report
        .get(start..=end)
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
    else {
        return Vec::new();
    };
    let mut kept: Vec<Value> = Vec::new();
    for entry in found["second"].as_array().into_iter().flatten() {
        let (Some(answer), Some(verdict), Some(reason)) = (
            entry["answer"].as_str().map(str::trim),
            entry["verdict"].as_str().map(str::trim),
            entry["reason"].as_str().map(str::trim),
        ) else {
            continue;
        };
        if !asked.contains(&answer)
            || !["right", "partly", "wrong", "unclear"].contains(&verdict)
            || reason.is_empty()
            || kept.iter().any(|k| k["answer"] == answer)
        {
            continue;
        }
        let mut short = String::new();
        for c in reason.chars() {
            if short.len() + c.len_utf8() > REASON_BYTES {
                break;
            }
            short.push(c);
        }
        kept.push(json!({"answer": answer, "verdict": verdict, "reason": short}));
    }
    kept
}

pub fn second_message(recorded: &Value) -> Option<String> {
    let found: Vec<&str> = recorded["second"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let disputed = found
        .iter()
        .any(|line| line.contains(&format!("({KEY_DISPUTED}")));
    if recorded["recheck"].as_str().is_none() && !disputed {
        return None;
    }
    let lines: Vec<String> = found.iter().map(|line| format!("- {line}")).collect();
    (!lines.is_empty()).then(|| {
        from_second(&format!(
            "{SECOND_FOUND}\n{}\n\n{SECOND_ASKS}",
            lines.join("\n")
        ))
    })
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
        Some(value) if value["is_error"] != true && value["subtype"] == "success" => {
            Ok(value["result"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned())
        }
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
            self.plan(target, brief.to_owned(), Arc::clone(&deliver));
        }
        if let Some(packets) = result["second_marker"]["packets"]
            .as_array()
            .filter(|packets| !packets.is_empty())
        {
            self.second(packets.clone(), deliver);
        }
    }

    fn second(&self, packets: Vec<Value>, deliver: Deliver) {
        let helpers = self.clone();
        thread::spawn(move || {
            let alone = std::env::temp_dir().join(format!(
                "magnesium-second-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or_default()
            ));
            if let Err(e) = std::fs::create_dir_all(&alone) {
                (helpers.trace)(&format!("second marker not started: {e}"));
                return;
            }
            let marker = Helpers {
                folder: alone.clone(),
                ..helpers.clone()
            };
            let mut verdicts = Vec::new();
            for packet in packets.iter().take(PACKETS_AT_MOST) {
                (helpers.trace)("second marker started");
                match run(
                    &marker,
                    second_args(&marker),
                    &packet.to_string(),
                    SECOND_LIMIT,
                ) {
                    Ok(report) => {
                        let found = second_verdicts(&report, packet);
                        (helpers.trace)(&format!(
                            "second marker ended with {} verdicts",
                            found.len()
                        ));
                        verdicts.extend(found);
                    }
                    Err(why) => (helpers.trace)(&format!("second marker failed: {why}")),
                }
            }
            let _ = std::fs::remove_dir_all(&alone);
            if verdicts.is_empty() {
                return;
            }
            let host = HostClient::new(
                helpers.runtime.clone(),
                helpers.folder.clone(),
                SECOND_FROM.to_owned(),
                helpers.version.clone(),
            );
            let recorded = host.call("turn", json!({"second": verdicts}));
            host.close();
            match recorded {
                Ok(recorded) => {
                    (helpers.trace)("second marker's verdicts recorded");
                    if let Some(message) = second_message(&recorded) {
                        deliver(message);
                    }
                }
                Err(why) => {
                    (helpers.trace)(&format!("second marker's verdicts not recorded: {why}"))
                }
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
            pick: picked(Some("sonnet".into()), Some("medium".into())),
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
    fn the_second_marker_is_given_no_tools_no_servers_and_no_folder() {
        let args = second_args(&helpers("/study", "/study/stats"));
        assert_eq!(after(&args, "--tools"), "");
        assert_eq!(after(&args, "--mcp-config"), r#"{"mcpServers":{}}"#);
        assert!(args.contains(&"--strict-mcp-config".to_owned()));
        assert_eq!(after(&args, "--setting-sources"), "");
        assert!(after(&args, "--system-prompt").starts_with("You are a second marker."));
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("/study") || arg.contains("mcp__") || arg == "--add-dir"),
            "{args:?}"
        );
    }

    #[test]
    fn only_verdicts_for_the_packets_own_answers_are_taken_from_the_second_markers_reply() {
        let packet = json!({"submission": "x", "questions": [{"answer": "a1"}, {"answer": "a2"}]});
        let long = "é".repeat(600);
        let report = format!(
            "Here you go.\n```json\n{}\n```",
            json!({"second": [
                {"answer": "a1", "verdict": "right", "reason": " agrees with the key "},
                {"answer": "a1", "verdict": "wrong", "reason": "said twice"},
                {"answer": "a2", "verdict": "partly", "reason": long},
                {"answer": "a9", "verdict": "right", "reason": "not asked"},
                {"answer": "a2", "verdict": "pass", "reason": "no such verdict"},
                {"answer": "a2", "verdict": "wrong"},
            ]})
        );
        let kept = second_verdicts(&report, &packet);
        assert_eq!(kept.len(), 2, "{kept:#?}");
        assert_eq!(
            kept[0],
            json!({"answer": "a1", "verdict": "right", "reason": "agrees with the key"})
        );
        assert_eq!(kept[1]["verdict"], "partly");
        assert!(kept[1]["reason"].as_str().unwrap().len() <= 560);
        for nothing in [
            "",
            "I cannot mark this.",
            "{not json}",
            "{\"second\": \"right\"}",
        ] {
            assert!(second_verdicts(nothing, &packet).is_empty(), "{nothing}");
        }
    }

    #[test]
    fn the_tutor_hears_from_the_second_marker_only_when_it_disagrees_with_the_mark_or_the_key() {
        let agreed = json!({"second": ["q1 (a1): the second marker also finds it wrong (sign)"]});
        assert_eq!(second_message(&agreed), None);
        let key = json!({"second": [
            "q1 (a1): the second marker also finds it wrong (sign)",
            "q2 (a2): the second marker also finds it wrong (Key disputed: the key drops the minus sign in step 2; the learner's 3 is also wrong)"]});
        let message = second_message(&key).unwrap();
        assert!(
            message.contains(
                "- q2 (a2): the second marker also finds it wrong (Key disputed: the key drops"
            ) && message.contains("- q1 (a1)")
                && message.contains("found your key wrong at the step it names"),
            "{message}"
        );
        let differs = json!({
            "second": ["q1 (a1): you marked wrong, the second marker finds it right (sign)"],
            "recheck": "q1 (a1): marked wrong, second marker right. Re-read."});
        let message = second_message(&differs).unwrap();
        assert_eq!(sender(&message), Some(SECOND_FROM));
        assert!(!is_from_planner(&message));
        assert!(
            message
                .contains("- q1 (a1): you marked wrong, the second marker finds it right (sign)")
                && message.contains("not from the learner")
                && message.contains("send correct"),
            "{message}"
        );
    }

    #[test]
    fn a_helper_run_is_refused_the_recording_tools_and_the_runtimes_own_files() {
        let args = planner_args(&helpers("/study", "/study/stats"), "test-2");
        let refused = after(&args, "--disallowedTools");
        for tool in crate::direct::REFUSED_TOOLS {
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
        for args in [planner_args(&lesson, "test-2"), second_args(&marker)] {
            assert_eq!(after(&args, "--model"), "opus", "{args:?}");
            assert_eq!(after(&args, "--effort"), "high", "{args:?}");
        }
        lesson.follow("haiku", None);
        let args = planner_args(&marker, "test-2");
        assert_eq!(after(&args, "--model"), "haiku");
        assert!(!args.contains(&"--effort".to_owned()), "{args:?}");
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
             mcp__magnesium__course_map,mcp__magnesium__record,mcp__magnesium__compute"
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
