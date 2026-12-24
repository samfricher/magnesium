use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::clip;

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
        self.id() != self.value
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

fn read_row(row: &Value) -> Option<ModelOption> {
    let value = row["value"].as_str().filter(|value| usable_model(value))?;
    let efforts = row["supportedEffortLevels"]
        .as_array()
        .filter(|_| row["supportsEffort"] == true)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|level| usable_effort(level))
        .map(str::to_owned)
        .collect();
    let name = row["displayName"].as_str().unwrap_or_default().trim();
    Some(ModelOption {
        value: value.to_owned(),
        resolved: row["resolvedModel"]
            .as_str()
            .filter(|id| usable_model(id))
            .map(str::to_owned),
        name: clip(if name.is_empty() { value } else { name }, 80),
        description: clip(row["description"].as_str().unwrap_or_default(), 300),
        efforts,
        current: false,
    })
}

pub fn parse(reply: &Value) -> Option<Vec<ModelOption>> {
    let mut models: Vec<ModelOption> = reply["models"]
        .as_array()?
        .iter()
        .filter(|row| row["disabled"] != true)
        .filter_map(read_row)
        .collect();
    let last_alias = models.iter().rposition(ModelOption::is_alias);
    let covered: Vec<String> = models
        .iter()
        .filter(|model| model.is_alias())
        .map(|model| model.id().to_owned())
        .collect();
    for (at, model) in models.iter_mut().enumerate() {
        model.current = last_alias.is_none_or(|last| at <= last)
            || model.resolved.is_none()
            || covered.iter().any(|id| id == model.id());
    }
    Some(models)
}

pub fn find<'a>(models: &'a [ModelOption], model: &str) -> Option<&'a ModelOption> {
    models
        .iter()
        .filter(|row| row.id() == model || row.value == model)
        .min_by_key(|row| match row.value.as_str() {
            "default" => 1,
            _ if row.current => 0,
            _ => 2,
        })
}

pub fn default_of(models: &[ModelOption]) -> Option<&ModelOption> {
    models.iter().find(|model| model.value == "default")
}

fn waiting_in(settings: &Value, models: &[ModelOption]) -> Vec<String> {
    settings["additionalModelOptionsCache"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            let why = row["description"].as_str().unwrap_or_default();
            row["disabled"] == true && why.trim_start().starts_with("Update to ")
        })
        .filter_map(|row| {
            let label = row["label"].as_str()?.trim();
            let name = label.strip_suffix("(disabled)").unwrap_or(label).trim();
            (!name.is_empty() && !models.iter().any(|model| model.name == name))
                .then(|| clip(name, 80))
        })
        .take(6)
        .collect()
}

pub fn waiting(models: &[ModelOption]) -> Vec<String> {
    if models.is_empty() {
        return Vec::new();
    }
    std::fs::read(crate::paths::home().join(".claude.json"))
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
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
        assert_eq!(find(&models, "claude-fable-5-2").unwrap().value, "fable");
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
        assert_eq!(
            find(&models, "claude-fable-5-2").unwrap().value,
            "claude-fable-5-2"
        );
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
