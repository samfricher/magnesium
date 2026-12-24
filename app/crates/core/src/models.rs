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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_keeps_what_can_be_chosen_and_nothing_that_reads_as_a_flag() {
        let models = parse(&json!({"models": [
            {"value": "--dangerously-skip-permissions", "displayName": "x"},
            {"value": "claude-opus-5", "displayName": "Opus 5", "disabled": true},
            {"value": "default", "resolvedModel": "claude-opus-5-5", "displayName": "Default"},
            {"value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus 5.5",
             "supportsEffort": true, "supportedEffortLevels": ["low", "-x", "max"]},
            {"value": "claude-opus-4-6", "resolvedModel": "claude-opus-4-6", "displayName": "Opus 4.6"},
        ]}))
        .unwrap();
        let rows: Vec<_> = models
            .iter()
            .map(|m| (m.value.as_str(), m.current))
            .collect();
        assert_eq!(
            rows,
            [
                ("default", true),
                ("opus", true),
                ("claude-opus-4-6", false)
            ]
        );
        assert_eq!(models[1].efforts, ["low", "max"]);
        assert_eq!(find(&models, "claude-opus-5-5").unwrap().value, "opus");
        assert_eq!(default_of(&models).unwrap().id(), "claude-opus-5-5");
    }
}
