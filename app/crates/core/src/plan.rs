use std::path::Path;

use serde::Serialize;

use crate::{runtime, study};

const MAX_PLAN_BYTES: u64 = 256 * 1024;
const MAX_ITEMS: usize = 60;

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
    pub goal: Option<String>,
    pub items: Vec<PlanItem>,
    pub text: Option<String>,
}

pub fn read(folder: &Path) -> Result<Plan, String> {
    let digest = runtime::digest(folder)?;
    let mut plan = Plan {
        goal: runtime::text(&digest["record"]["sessions"][0]["goal"]),
        ..Plan::default()
    };
    if let Some(chosen) = digest["plans"].as_array().and_then(|all| nearest(all)) {
        let target = runtime::text(&chosen["target"]);
        plan.text = target
            .as_deref()
            .and_then(|target| page(&study::enclosing_root(folder), target));
        plan.items = plan.text.as_deref().map(items).unwrap_or_default();
        plan.title = runtime::text(&chosen["title"]).or(target);
        plan.exam_date = runtime::text(&chosen["date"]);
    }
    Ok(plan)
}

pub fn nearest(plans: &[serde_json::Value]) -> Option<&serde_json::Value> {
    plans
        .iter()
        .filter(|plan| plan["days_left"].as_i64().is_some_and(|days| days >= 0))
        .min_by_key(|plan| plan["days_left"].as_i64())
        .or_else(|| plans.iter().find(|plan| plan["days_left"].is_null()))
        .or_else(|| plans.iter().max_by_key(|plan| plan["days_left"].as_i64()))
}

pub fn page(root: &Path, target: &str) -> Option<String> {
    let file = root.join("Study").join(target).join("plan.md");
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() || meta.len() > MAX_PLAN_BYTES {
        return None;
    }
    std::fs::read_to_string(file).ok()
}

pub fn length_minutes(page: &str) -> Option<u32> {
    let facts = table(page, "Facts", ["Item", "Value"]);
    let [_, length] = facts.iter().find(|[item, _]| item == "Length")?;
    length.split(' ').next()?.parse().ok()
}

fn cells(line: &str) -> Vec<String> {
    line.replace("\\|", "\0")
        .split('|')
        .map(|cell| cell.trim().replace('\0', "|"))
        .collect()
}

fn table<const N: usize>(page: &str, section: &str, columns: [&str; N]) -> Vec<[String; N]> {
    let part = page
        .split("\n## ")
        .find(|part| part.lines().next() == Some(section))
        .unwrap_or_default();
    let mut rows = part.lines().filter(|line| line.starts_with('|')).map(cells);
    let head = rows.next().unwrap_or_default();
    let places = columns.map(|name| head.iter().position(|cell| cell == name));
    rows.skip(1)
        .map(|row| places.map(|at| at.and_then(|at| row.get(at).cloned()).unwrap_or_default()))
        .collect()
}

fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn items(page: &str) -> Vec<PlanItem> {
    let mut items: Vec<PlanItem> = Vec::new();
    for [title, status] in table(page, "Blocks", ["Block", "Status"]) {
        if items.len() == MAX_ITEMS {
            break;
        }
        let base = slug(&title);
        let mut id = base.clone();
        let mut n = 1;
        while items.iter().any(|item| item.id == id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        items.push(PlanItem {
            id,
            title,
            status: if status.starts_with("done") {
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

    #[test]
    fn the_page_the_program_writes_gives_the_blocks_and_the_length() {
        let page = "# Final: study plan\n\n## Facts\n\n| Item | Value |\n|---|---|\n| Target | Final |\n| Length | 180 minutes |\n\n## Blocks\n\nBlocks group the work.\n\n| # | Block | Opens with | Sections | Tasks | Minutes | Status | Running total |\n|---|---|---|---|---|---|---|---|\n| 1 | P(A \\| B) | worked |  | `d1` Bayes | 40 | done 2026-11-12, 35 min | 0.0 h |\n| 2 | Redo |  |  |  | 30 | to do | 0.5 h |\n| 3 | Redo |  |  |  | 30 | to do | 1.0 h |\n\n## Tasks\n\n- `d1` Bayes\n";
        assert_eq!(length_minutes(page), Some(180));
        let items = items(page);
        let shown: Vec<_> = items
            .iter()
            .map(|item| (item.id.as_str(), item.title.as_str(), item.status))
            .collect();
        assert_eq!(
            shown,
            [
                ("p-a-b", "P(A | B)", "done"),
                ("redo", "Redo", "todo"),
                ("redo-2", "Redo", "todo")
            ]
        );
    }
}
