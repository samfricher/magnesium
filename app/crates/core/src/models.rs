use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::{AgentError, AgentResult, Applied};

pub const EARLIER: &str = "claude-fable-5-2";
pub const EARLIER_NAME: &str = "Fable 5.2";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOption {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub current: bool,
}

impl ModelOption {
    pub fn id(&self) -> &str {
        self.resolved.as_deref().unwrap_or(&self.value)
    }

    fn is_alias(&self) -> bool {
        self.resolved.as_deref().is_some_and(|id| id != self.value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl Pick {
    pub fn earlier() -> Self {
        Self {
            model: EARLIER.into(),
            name: Some(EARLIER_NAME.into()),
            effort: None,
        }
    }
}

pub fn parse(reply: &Value) -> Option<Vec<ModelOption>> {
    let rows = reply["models"].as_array()?;
    let mut models: Vec<ModelOption> = rows
        .iter()
        .filter(|row| row["disabled"].as_bool() != Some(true))
        .filter_map(|row| {
            let value = row["value"].as_str().filter(|v| usable_model(v))?;
            let resolved = row["resolvedModel"]
                .as_str()
                .filter(|id| usable_model(id))
                .map(str::to_owned);
            let name = row["displayName"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(value);
            let efforts = if row["supportsEffort"].as_bool() == Some(true) {
                row["supportedEffortLevels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|level| usable_effort(level))
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            };
            Some(ModelOption {
                value: value.to_owned(),
                resolved,
                name: clip(name, 80),
                description: clip(row["description"].as_str().unwrap_or_default().trim(), 300),
                efforts,
                current: false,
            })
        })
        .collect();
    let split = models.iter().any(ModelOption::is_alias);
    let last_alias = models.iter().rposition(ModelOption::is_alias);
    let covered: Vec<String> = models
        .iter()
        .filter(|m| m.is_alias())
        .map(|m| m.id().to_owned())
        .collect();
    for (at, model) in models.iter_mut().enumerate() {
        model.current = !split
            || model.is_alias()
            || model.resolved.is_none()
            || last_alias.is_some_and(|last| at < last)
            || covered.iter().any(|id| id == model.id());
    }
    Some(models)
}

pub fn find<'a>(models: &'a [ModelOption], model: &str) -> Option<&'a ModelOption> {
    let matches = |m: &&ModelOption| m.id() == model || m.value == model;
    models
        .iter()
        .filter(matches)
        .find(|m| m.current && m.value != "default")
        .or_else(|| models.iter().filter(matches).find(|m| m.value == "default"))
        .or_else(|| models.iter().find(matches))
}

pub fn default_of(models: &[ModelOption]) -> Option<&ModelOption> {
    models.iter().find(|m| m.value == "default")
}

pub fn waiting_in(settings: &Value, models: &[ModelOption]) -> Vec<String> {
    if models.is_empty() {
        return Vec::new();
    }
    settings["additionalModelOptionsCache"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["disabled"].as_bool() == Some(true))
        .filter(|row| {
            row["description"]
                .as_str()
                .is_some_and(|why| why.trim_start().starts_with("Update to "))
        })
        .filter_map(|row| {
            let label = row["label"].as_str()?.trim();
            let name = label.strip_suffix("(disabled)").unwrap_or(label).trim();
            (!name.is_empty() && !models.iter().any(|m| m.name == name)).then(|| clip(name, 80))
        })
        .take(6)
        .collect()
}

pub fn waiting(models: &[ModelOption]) -> Vec<String> {
    std::fs::read(crate::paths::home().join(".claude.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .map(|settings| waiting_in(&settings, models))
        .unwrap_or_default()
}

pub fn usable_model(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-[]/@".contains(c))
}

pub fn usable_effort(level: &str) -> bool {
    (1..=16).contains(&level.len()) && level.chars().all(|c| c.is_ascii_lowercase())
}

const LIST_LIMIT: Duration = Duration::from_secs(20);
const LIST_ID: &str = "models_1";

pub(crate) fn list(mut command: Command) -> AgentResult<Option<Vec<ModelOption>>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AgentError(format!("The window could not start Claude Code: {e}.")))?;
    let (tell, answer) = channel();
    if let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) {
        let request = json!({
            "type": "control_request",
            "request_id": LIST_ID,
            "request": {"subtype": "initialize", "hooks": null},
        });
        thread::spawn(move || {
            if writeln!(stdin, "{request}")
                .and_then(|()| stdin.flush())
                .is_err()
            {
                return;
            }
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let response = &value["response"];
                if value["type"] == "control_response" && response["request_id"] == LIST_ID {
                    let _ = tell.send(response.clone());
                    break;
                }
            }
            drop(stdin);
        });
    }
    let response = answer.recv_timeout(LIST_LIMIT);
    let _ = child.kill();
    let _ = child.wait();
    match response {
        Ok(response) if response["subtype"] == "success" => Ok(parse(&response["response"])),
        Ok(response) => Err(AgentError(format!(
            "Claude Code did not list its models: {}.",
            response["error"]
                .as_str()
                .map_or_else(|| "it refused".to_owned(), |why| clip(why.trim(), 300))
        ))),
        Err(RecvTimeoutError::Timeout) => Err(AgentError(
            "Claude Code did not list its models in time.".into(),
        )),
        Err(RecvTimeoutError::Disconnected) => Err(AgentError(
            "Claude Code stopped before it listed its models.".into(),
        )),
    }
}

const ASK_LIMIT: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(crate) struct Asked(Mutex<HashMap<String, Sender<Result<Value, String>>>>);

impl Asked {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Sender<Result<Value, String>>>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn deliver(&self, value: &Value) -> bool {
        let response = &value["response"];
        let Some(id) = response["request_id"].as_str() else {
            return false;
        };
        let Some(waiting) = self.lock().remove(id) else {
            return false;
        };
        let answer = if response["subtype"] == "success" {
            Ok(response["response"].clone())
        } else {
            Err(response["error"]
                .as_str()
                .map_or_else(|| "it refused".to_owned(), |why| clip(why.trim(), 300)))
        };
        let _ = waiting.send(answer);
        true
    }

    pub(crate) fn drop_all(&self) {
        self.lock().clear();
    }

    pub(crate) fn ask(
        &self,
        id: String,
        request: Value,
        write: impl FnOnce(&Value) -> AgentResult<()>,
    ) -> Result<Value, String> {
        let (tell, answer): (_, Receiver<_>) = channel();
        self.lock().insert(id.clone(), tell);
        let line = json!({"type": "control_request", "request_id": id, "request": request});
        if let Err(why) = write(&line) {
            self.lock().remove(&id);
            return Err(why.0);
        }
        match answer.recv_timeout(ASK_LIMIT) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                self.lock().remove(&id);
                Err("it did not answer in time".into())
            }
            Err(RecvTimeoutError::Disconnected) => Err("it stopped before it answered".into()),
        }
    }
}

pub(crate) fn read_applied(settings: &Value) -> Option<Applied> {
    let applied = &settings["applied"];
    let model = applied["model"].as_str().filter(|m| usable_model(m))?;
    Some(Applied {
        model: model.to_owned(),
        effort: applied["effort"]
            .as_str()
            .filter(|e| usable_effort(e))
            .map(str::to_owned),
    })
}

pub(crate) fn applied(ask: impl Fn(Value) -> Result<Value, String>) -> AgentResult<Applied> {
    let settings = ask(json!({"subtype": "get_settings"})).map_err(|why| {
        AgentError(format!(
            "Claude Code did not say which model it runs on: {why}."
        ))
    })?;
    read_applied(&settings)
        .ok_or_else(|| AgentError("Claude Code did not say which model it runs on.".into()))
}

pub(crate) fn change(
    ask: impl Fn(Value) -> Result<Value, String>,
    model: &str,
    effort: Option<&str>,
) -> AgentResult<Applied> {
    if !usable_model(model) || effort.is_some_and(|e| !usable_effort(e)) {
        return Err(AgentError("That model cannot be picked.".into()));
    }
    ask(json!({"subtype": "set_model", "model": model}))
        .map_err(|why| AgentError(format!("Claude Code did not change the model: {why}.")))?;
    ask(json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": effort}}))
        .map_err(|why| AgentError(format!("Claude Code did not change the effort: {why}.")))?;
    let now = applied(&ask)?;
    if let Some(wanted) = effort
        && now.effort.as_deref() != Some(wanted)
    {
        return Err(AgentError(format!(
            "Claude Code runs this session at {}, not {wanted}.",
            now.effort.as_deref().unwrap_or("no effort level")
        )));
    }
    Ok(now)
}

fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    pub(crate) fn fourteen() -> Value {
        let row = |value: &str, resolved: &str, name: &str, efforts: Option<&[&str]>| {
            let mut row = json!({"value": value, "resolvedModel": resolved, "displayName": name, "description": format!("{name}, as the agent says it")});
            if let Some(levels) = efforts {
                row["supportsEffort"] = json!(true);
                row["supportedEffortLevels"] = json!(levels);
            }
            row
        };
        let all: &[&str] = &["low", "medium", "high", "xhigh", "max"];
        let no_xhigh: &[&str] = &["low", "medium", "high", "max"];
        json!({"commands": [], "models": [
            row("default", "claude-opus-5-5", "Default (recommended)", Some(all)),
            row("opus", "claude-opus-5-5", "Opus", Some(all)),
            row("fable", "claude-fable-5-2", "Fable", Some(all)),
            row("sonnet", "claude-sonnet-5-5", "Sonnet", Some(all)),
            row("haiku", "claude-haiku-5-5", "Haiku", Some(&["low", "medium", "high"][..])),
            row("claude-fable-5-1", "claude-fable-5-1", "Fable 5.1", Some(all)),
            row("claude-opus-5", "claude-opus-5", "Opus 5", Some(all)),
            row("claude-sonnet-5", "claude-sonnet-5", "Sonnet 5", Some(all)),
            row("claude-opus-4-8", "claude-opus-4-8", "Opus 4.8", Some(all)),
            row("claude-opus-4-7", "claude-opus-4-7", "Opus 4.7", Some(all)),
            row("claude-opus-4-6", "claude-opus-4-6", "Opus 4.6", Some(no_xhigh)),
            row("claude-sonnet-4-6", "claude-sonnet-4-6", "Sonnet 4.6", Some(no_xhigh)),
            row("claude-sonnet-4-5", "claude-sonnet-4-5", "Sonnet 4.5", Some(no_xhigh)),
            row("claude-haiku-4-5", "claude-haiku-4-5", "Haiku 4.5", None),
        ]})
    }

    #[test]
    fn the_aliases_are_current_and_the_full_ids_are_older_in_the_agents_order() {
        let models = parse(&fourteen()).unwrap();
        assert_eq!(models.len(), 14);
        let current: Vec<&str> = models
            .iter()
            .filter(|m| m.current)
            .map(|m| m.value.as_str())
            .collect();
        assert_eq!(current, ["default", "opus", "fable", "sonnet", "haiku"]);
        assert_eq!(models.iter().filter(|m| !m.current).count(), 9);
        assert_eq!(default_of(&models).unwrap().id(), "claude-opus-5-5");
    }

    #[test]
    fn each_model_keeps_the_effort_levels_it_reports_and_no_others() {
        let models = parse(&fourteen()).unwrap();
        let levels = |value: &str| {
            models
                .iter()
                .find(|m| m.value == value)
                .unwrap()
                .efforts
                .clone()
        };
        assert_eq!(levels("claude-opus-4-6"), ["low", "medium", "high", "max"]);
        assert_eq!(levels("haiku"), ["low", "medium", "high"]);
        assert!(levels("claude-haiku-4-5").is_empty());
    }

    #[test]
    fn a_pick_shows_as_the_current_row_that_stands_for_it() {
        let models = parse(&fourteen()).unwrap();
        assert_eq!(find(&models, "claude-opus-5-5").unwrap().value, "opus");
        assert_eq!(find(&models, EARLIER).unwrap().value, "fable");
        assert_eq!(
            find(&models, "claude-opus-4-6").unwrap().value,
            "claude-opus-4-6"
        );
        assert!(find(&models, "claude-fable-4").is_none());
    }

    #[test]
    fn a_model_that_needs_a_newer_claude_code_is_named_until_the_list_offers_it() {
        let settings = json!({"additionalModelOptionsCache": [
            {"value": "cc-update-required-1", "label": "Opus 5.6 (disabled)",
             "description": "Update to 2.1.354+ to use Opus 5.6", "disabled": true},
            {"value": "cc-update-required-2", "label": "Sonnet 5.6 (disabled)",
             "description": "Update to 2.1.354+ to use Sonnet 5.6", "disabled": true},
            {"value": "claude-other", "label": "Other", "description": "Off for your organization", "disabled": true},
            {"value": "claude-extra", "label": "Extra", "description": "Update to try it"},
        ]});
        let mut models = parse(&fourteen()).unwrap();
        assert_eq!(waiting_in(&settings, &models), ["Opus 5.6", "Sonnet 5.6"]);
        assert!(
            waiting_in(&settings, &[]).is_empty(),
            "with no list yet, nothing says these are missing from it"
        );
        models[1].name = "Opus 5.6".into();
        assert_eq!(waiting_in(&settings, &models), ["Sonnet 5.6"]);
        for other in [
            json!({}),
            json!({"additionalModelOptionsCache": "x"}),
            json!(null),
        ] {
            assert!(waiting_in(&other, &models).is_empty());
        }
    }

    #[test]
    fn a_full_id_in_place_of_an_alias_stays_current() {
        let mut reply = fourteen();
        reply["models"][2]["value"] = json!("claude-fable-5-2");
        reply["models"][2]["displayName"] = json!("Fable 5.2");
        let models = parse(&reply).unwrap();
        let current: Vec<&str> = models
            .iter()
            .filter(|m| m.current)
            .map(|m| m.value.as_str())
            .collect();
        assert_eq!(
            current,
            ["default", "opus", "claude-fable-5-2", "sonnet", "haiku"]
        );
        assert_eq!(models.iter().filter(|m| !m.current).count(), 9);
        assert_eq!(find(&models, EARLIER).unwrap().value, "claude-fable-5-2");
    }

    #[test]
    fn a_list_with_no_alias_is_not_split() {
        let models = parse(&json!({"models": [
            {"value": "qwen3:32b", "displayName": "Qwen3 32B", "description": ""},
            {"value": "llama4:scout", "resolvedModel": "llama4:scout", "displayName": "Llama 4 Scout"},
        ]}))
        .unwrap();
        assert!(models.iter().all(|m| m.current));
    }

    #[test]
    fn rows_that_could_be_read_as_flags_or_cannot_be_chosen_are_left_out() {
        let models = parse(&json!({"models": [
            {"value": "--dangerously-skip-permissions", "displayName": "x"},
            {"value": "two words", "displayName": "x"},
            {"value": "claude-opus-5-5", "displayName": "Opus", "disabled": true},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-5", "displayName": "", "supportsEffort": true, "supportedEffortLevels": ["low", "-x", "HIGH"]},
        ]}))
        .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "sonnet");
        assert_eq!(models[0].efforts, ["low"]);
        assert!(parse(&json!({"commands": []})).is_none());
    }
}
