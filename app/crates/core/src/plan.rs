use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::{runtime, study};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanItem {
    pub id: String,
    pub title: String,
    pub status: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    pub title: Option<String>,
    pub exam_date: Option<String>,
    pub items: Vec<PlanItem>,
    pub text: Option<String>,
}

pub fn read(folder: &Path) -> Result<Plan, String> {
    let told = runtime::home(folder)?;
    let plans = told["plans"].as_array();
    Ok(of(folder, plans.map_or(&[], Vec::as_slice)))
}

pub fn of(folder: &Path, plans: &[Value]) -> Plan {
    let mut plan = Plan::default();
    if let Some(chosen) = nearest(plans) {
        let target = runtime::text(&chosen["target"]);
        plan.text = target
            .as_deref()
            .and_then(|target| page(&study::enclosing_root(folder), target));
        plan.items = items(&chosen["blocks"]);
        plan.title = runtime::text(&chosen["title"]).or(target);
        plan.exam_date = runtime::text(&chosen["date"]);
    }
    plan
}

pub fn nearest(plans: &[Value]) -> Option<&Value> {
    plans
        .iter()
        .filter(|plan| plan["days_left"].as_i64().is_some_and(|days| days >= 0))
        .min_by_key(|plan| plan["days_left"].as_i64())
        .or_else(|| plans.iter().find(|plan| plan["days_left"].is_null()))
        .or_else(|| plans.iter().max_by_key(|plan| plan["days_left"].as_i64()))
}

fn page(root: &Path, target: &str) -> Option<String> {
    std::fs::read_to_string(root.join("Study").join(target).join("plan.md")).ok()
}

fn items(blocks: &Value) -> Vec<PlanItem> {
    let mut items: Vec<PlanItem> = Vec::new();
    for block in blocks.as_array().into_iter().flatten() {
        let title = block["title"].as_str().unwrap_or_default().to_owned();
        let mut id = title.clone();
        let mut n = 1;
        while items.iter().any(|item| item.id == id) {
            n += 1;
            id = format!("{title}-{n}");
        }
        items.push(PlanItem {
            id,
            title,
            status: if block["done"] == true {
                "done"
            } else {
                "todo"
            },
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocks_with_one_title_are_told_apart() {
        let items = items(&json!([
            {"title": "P(A | B)", "done": true},
            {"title": "Redo", "done": false},
            {"title": "Redo", "done": false},
        ]));
        let shown: Vec<_> = items
            .iter()
            .map(|item| (item.id.as_str(), item.title.as_str(), item.status))
            .collect();
        assert_eq!(
            shown,
            [
                ("P(A | B)", "P(A | B)", "done"),
                ("Redo", "Redo", "todo"),
                ("Redo-2", "Redo", "todo")
            ]
        );
    }
}
