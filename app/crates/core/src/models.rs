use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{clip, lock};
use crate::claude;
use crate::clock::now_ms;
use crate::manager::{Desk, Manager};
use crate::paths::home;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOption {
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    pub current: bool,
}

impl ModelOption {
    pub fn id(&self) -> &str {
        self.resolved.as_deref().unwrap_or(&self.value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Running {
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Running {
    pub(crate) fn args(&self) -> impl Iterator<Item = &str> {
        let model = self.model.iter().flat_map(|model| ["--model", model]);
        let effort = self.effort.iter().flat_map(|effort| ["--effort", effort]);
        model.chain(effort)
    }
}

#[derive(Serialize)]
pub struct ModelChoice {
    pub models: Vec<ModelOption>,
    pub failed: bool,
    pub pick: Option<Pick>,
    pub not_offered: bool,
    pub waiting: Vec<String>,
    pub on: Option<On>,
}

#[derive(Serialize)]
pub struct On {
    pub model: String,
    pub effort: Option<String>,
    pub live: bool,
}

fn usable_model(value: &str) -> bool {
    (1..=200).contains(&value.len())
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-[]/@".contains(c))
}

fn usable_effort(level: &str) -> bool {
    (1..=16).contains(&level.len()) && level.chars().all(|c| c.is_ascii_lowercase())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    value: String,
    resolved_model: Option<String>,
    display_name: Option<String>,
    description: Option<String>,
    supports_effort: Option<bool>,
    supported_effort_levels: Option<Vec<String>>,
    disabled: Option<bool>,
}

impl Row {
    fn option(self) -> Option<ModelOption> {
        if self.disabled == Some(true) || !usable_model(&self.value) {
            return None;
        }
        let name = self.display_name.filter(|name| !name.trim().is_empty());
        let levels = self.supported_effort_levels.unwrap_or_default();
        let takes_effort =
            |level: &String| self.supports_effort == Some(true) && usable_effort(level);
        Some(ModelOption {
            name: clip(name.as_ref().unwrap_or(&self.value), 80),
            description: clip(&self.description.unwrap_or_default(), 300),
            efforts: levels.into_iter().filter(takes_effort).collect(),
            resolved: self.resolved_model.filter(|id| usable_model(id)),
            value: self.value,
            current: false,
        })
    }
}

pub fn parse(reply: &Value) -> Option<Vec<ModelOption>> {
    let rows = reply["models"].as_array()?.iter();
    let rows = rows.filter_map(|row| Row::deserialize(row).ok()?.option());
    let mut models: Vec<ModelOption> = rows.collect();
    let is_alias = |model: &ModelOption| model.id() != model.value;
    let last_alias = models.iter().rposition(is_alias);
    let aliases = models.iter().filter(|model| is_alias(model));
    let covered: Vec<String> = aliases.map(|model| model.id().to_owned()).collect();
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

pub(crate) fn id_in(models: &[ModelOption], model: &str) -> String {
    find(models, model)
        .map_or(model, ModelOption::id)
        .to_owned()
}

fn pick_of(models: &[ModelOption], row: &ModelOption, effort: Option<String>) -> Pick {
    Pick {
        model: row.id().to_owned(),
        name: Some(find(models, row.id()).unwrap_or(row).name.clone()),
        effort,
    }
}

pub(crate) fn usual(models: &[ModelOption]) -> Option<Pick> {
    let row = models.iter().find(|model| model.value == "default")?;
    Some(pick_of(models, row, None))
}

fn waiting(models: &[ModelOption]) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Settings {
        additional_model_options_cache: Vec<Waiting>,
    }
    #[derive(Deserialize)]
    struct Waiting {
        label: String,
        description: Option<String>,
        #[serde(default)]
        disabled: bool,
    }
    let settings = fs::read(home().join(".claude.json")).ok()?;
    let settings: Settings = serde_json::from_slice(&settings).ok()?;
    let rows = settings.additional_model_options_cache.into_iter();
    let rows = rows.filter(|row| {
        let why = row.description.as_deref().unwrap_or_default();
        row.disabled && why.trim_start().starts_with("Update to ")
    });
    let names = rows.map(|row| clip(row.label.trim().trim_end_matches("(disabled)"), 80));
    let new = names.filter(|name| models.iter().all(|model| model.name != *name));
    Some(new.take(6).collect())
}

impl Desk {
    pub(crate) fn starts_on(&self, folder: &Path, session: Option<&str>) -> Running {
        if let Some(id) = session {
            return self.store.lesson(folder, id).running();
        }
        let list = self.store.models().models;
        let Some(pick) = self.store.settings().pick else {
            return Running::default();
        };
        match find(&list, &pick.model) {
            None if !list.is_empty() => Running::default(),
            row => Running {
                model: Some(pick.model),
                effort: pick
                    .effort
                    .filter(|effort| row.is_none_or(|row| row.efforts.contains(effort))),
            },
        }
    }
}

impl Manager {
    fn model_choice(&self, on: Option<On>) -> ModelChoice {
        let list = self.store().models();
        let pick = self.store().settings().pick;
        let offered = |pick: &Pick| find(&list.models, &pick.model).is_some();
        let known = !list.models.is_empty();
        ModelChoice {
            not_offered: known && !pick.as_ref().is_none_or(offered),
            waiting: known
                .then(|| waiting(&list.models))
                .flatten()
                .unwrap_or_default(),
            models: list.models,
            failed: list.failed,
            pick,
            on,
        }
    }

    pub fn ask_models(&self) -> ModelChoice {
        let _one_at_a_time = lock(&self.asking_models);
        let kept = self.store().models();
        let fresh = !kept.failed && kept.at_ms.is_some_and(|at| now_ms() - at < 30_000);
        if !fresh {
            let claude = self.desk.claude().ok();
            let listed = claude.and_then(|it| claude::models(&it, self.desk.payment()));
            self.store().received_models(listed);
        }
        self.model_choice(None)
    }

    pub fn models_at(&self, folder: &Path, session: Option<&str>, live: bool) -> ModelChoice {
        let on = match self.lesson_at(folder, session, live) {
            Some(lesson) => Some((lesson.on(), lesson.runs())),
            None => session.map(|id| (self.store().lesson(folder, id).running(), false)),
        };
        self.model_choice(on.and_then(|(Running { model, effort }, live)| {
            model.map(|model| On {
                model,
                effort,
                live,
            })
        }))
    }

    fn checked(&self, model: &str, effort: Option<String>) -> Result<Pick, String> {
        let list = self.store().models().models;
        match find(&list, model) {
            Some(row) if effort.as_ref().is_none_or(|it| row.efforts.contains(it)) => {
                Ok(pick_of(&list, row, effort))
            }
            Some(row) => Err(format!("{} does not take that effort.", row.name)),
            None if list.is_empty()
                && usable_model(model)
                && effort.as_deref().is_none_or(usable_effort) =>
            {
                let model = model.to_owned();
                Ok(Pick {
                    model,
                    name: None,
                    effort,
                })
            }
            None => Err("That model is not on the agent's list now.".to_owned()),
        }
    }

    pub fn set_model_at(
        &self,
        folder: &Path,
        session: Option<&str>,
        live: bool,
        model: &str,
        effort: Option<String>,
    ) -> Result<ModelChoice, String> {
        let pick = self.checked(model, effort)?;
        let lesson = self.lesson_at(folder, session, live);
        if let Some(lesson) = &lesson {
            lesson.change_model(&pick)?;
        }
        if let Some(id) = session.or(lesson.as_ref().and_then(|lesson| lesson.id())) {
            self.store().note(folder, id, |note| {
                note.model = Some(pick.model.clone());
                note.effort.clone_from(&pick.effort);
            });
        }
        self.store().set(|all| all.pick = Some(pick));
        Ok(self.models_at(folder, session, live))
    }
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
        let rows: Vec<_> = models.iter().map(|m| (&*m.value, m.current)).collect();
        let kept = [
            ("default", true),
            ("opus", true),
            ("claude-opus-4-6", false),
        ];
        assert_eq!(rows, kept);
        assert_eq!(models[1].efforts, ["low", "max"]);
        assert_eq!(find(&models, "claude-opus-5-5").unwrap().value, "opus");
        assert_eq!(usual(&models).unwrap().model, "claude-opus-5-5");
    }
}
