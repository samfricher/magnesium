use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::workspace::Workspace;

const DAYS_IN_TEXT: usize = 14;

fn idea(row: &Value) -> Value {
    json!({
        "item": row["item"],
        "title": row["title"],
        "passes": row["pass_days"].as_array().map_or(0, Vec::len),
        "pass_days": row["pass_days"],
        "needed": row["needed"],
        "settled": row["settled"],
        "on_list": row["on_list"],
        "due": row["due"],
        "due_now": row["due_now"],
        "slips": row["slips"],
        "last": row["last"],
        "status": row["status"],
    })
}

fn counts(ideas: &[Value], not_answered: usize) -> Value {
    let settled = ideas.iter().filter(|i| i["settled"] == true).count();
    json!({
        "ideas": ideas.len() + not_answered,
        "settled": settled,
        "on_the_way": ideas.len() - settled,
        "not_answered": not_answered,
        "due_now": ideas.iter().filter(|i| i["due_now"] == true).count(),
    })
}

fn rows_of(schedule: Option<&Value>) -> Vec<&Value> {
    schedule
        .and_then(|value| value["items"].as_array())
        .into_iter()
        .flatten()
        .collect()
}

fn day_of(row: &Value) -> Option<&str> {
    row["answered_at"].as_str()?.get(..10)
}

pub(crate) fn progress(workspace: &Workspace, now_ms: i64) -> Result<Value, String> {
    let today = crate::sittings::local_day(now_ms).to_string();
    if workspace.upgrade_needed()? {
        return Ok(json!({"active": true, "upgrade_needed": true, "today": today}));
    }
    let earlier = crate::record::earlier_answers(workspace)?;
    let view = crate::course_map::record_view(workspace);
    let answers = crate::record::answer_rows(workspace, now_ms)?.unwrap_or_default();
    let now = crate::record::schedule_value(workspace, None, now_ms)?;
    let mut in_a_target: BTreeSet<String> = BTreeSet::new();
    let mut targets = Vec::new();
    for target in view.iter().flat_map(|view| &view.targets) {
        let schedule = crate::record::schedule_value(workspace, Some(&target.slug), now_ms)?;
        let ideas: Vec<Value> = rows_of(schedule.as_ref())
            .into_iter()
            .filter(|row| {
                row["item"].as_str().is_some_and(|item| {
                    !target.cut.contains(item)
                        && (target.scope.is_empty() || target.scope.contains(item))
                })
            })
            .map(idea)
            .collect();
        let answered: BTreeSet<&str> = ideas.iter().filter_map(|i| i["item"].as_str()).collect();
        let not_answered: Vec<Value> =
            crate::course_map::scoped_leaf_ids(workspace.root(), &target.slug)
                .into_iter()
                .filter(|id| !answered.contains(id.as_str()))
                .map(|id| {
                    let title = view.as_ref().and_then(|v| v.items.get(&id)).cloned();
                    json!({"item": id, "title": title})
                })
                .collect();
        in_a_target.extend(answered.iter().map(|item| (*item).to_owned()));
        targets.push(json!({
            "target": target.slug,
            "title": target.label,
            "test_day": schedule.as_ref().map_or(Value::Null, |s| s["test_day"].clone()),
            "progress": counts(&ideas, not_answered.len()),
            "ideas": ideas,
            "not_answered": not_answered,
        }));
    }
    let other: Vec<Value> = rows_of(now.as_ref())
        .into_iter()
        .filter(|row| {
            row["item"]
                .as_str()
                .is_some_and(|item| !in_a_target.contains(item))
        })
        .map(idea)
        .collect();
    let checks: Vec<&Value> = now
        .as_ref()
        .and_then(|value| value["ranked"].as_array())
        .into_iter()
        .flatten()
        .filter(|row| row["due_now"] == true)
        .collect();
    let alone = now
        .as_ref()
        .and_then(|value| value["sitting"]["checks"].as_array())
        .map_or(0, Vec::len);
    let days: BTreeSet<&str> = answers.iter().filter_map(day_of).collect();
    let mut first_day: BTreeMap<&str, &str> = BTreeMap::new();
    for row in &answers {
        if let (Some(item), Some(day)) = (row["item"].as_str(), day_of(row)) {
            first_day.entry(item).or_insert(day);
        }
    }
    let on_today = |row: &&Value| day_of(row) == Some(today.as_str());
    let receipts: serde_json::Map<String, Value> = answers
        .iter()
        .filter_map(|row| {
            Some((
                row["attempt_id"].as_str()?.to_owned(),
                json!({
                    "item": row["item"],
                    "title": row["label"],
                    "pass": row["pass"],
                    "text": row["receipt"].as_str()?,
                }),
            ))
        })
        .collect();
    let tomorrow = crate::sittings::local_day(now_ms)
        .succ_opt()
        .map(|day| day.to_string());
    let due_tomorrow = rows_of(now.as_ref())
        .into_iter()
        .filter(|row| row["on_list"] == true && row["due"].as_str() == tomorrow.as_deref())
        .count();
    Ok(json!({
        "active": true,
        "today": today,
        "from": if now.is_some() { "record" } else { "none" },
        "targets": targets,
        "other": {"progress": counts(&other, 0), "ideas": other},
        "due": {"checks": checks.len(), "checks_alone": alone},
        "first_check": checks.first().map(|row| json!({"item": row["item"], "title": row["title"]})),
        "days": days,
        "today_counts": {
            "answered": answers.iter().filter(on_today).count(),
            "started": first_day.values().filter(|day| **day == today).count(),
            "passes": answers.iter().filter(on_today).filter(|row| !row["pass"].is_null()).count(),
            "due_tomorrow": due_tomorrow,
        },
        "pass_receipts": receipts,
        "earlier": {"answers": earlier.len()},
    }))
}

fn dots(idea: &Value) -> String {
    let needed = idea["needed"].as_u64().unwrap_or(3).clamp(1, 6) as usize;
    let passes = (idea["passes"].as_u64().unwrap_or(0) as usize).min(needed);
    format!("{}{}", "●".repeat(passes), "○".repeat(needed - passes))
}

fn idea_line(idea: &Value) -> String {
    let name = idea["title"]
        .as_str()
        .or(idea["item"].as_str())
        .unwrap_or_default();
    match idea["status"].as_str() {
        Some(status) => format!("  {}  {name} · {status}\n", dots(idea)),
        None => format!("  {}  {name}\n", dots(idea)),
    }
}

fn counts_line(counts: &Value) -> String {
    format!(
        "{} of {} settled, {} on the way, {} not answered yet",
        counts["settled"], counts["ideas"], counts["on_the_way"], counts["not_answered"]
    )
}

fn render(value: &Value) -> String {
    if value["upgrade_needed"] == true {
        return "An earlier version of Magnesium set this folder up. Run `magnesium init --upgrade-instructions` to upgrade it, then ask again.\n".into();
    }
    let mut text = String::new();
    for target in value["targets"].as_array().into_iter().flatten() {
        let name = target["title"]
            .as_str()
            .or(target["target"].as_str())
            .unwrap_or_default();
        let test = target["test_day"]
            .as_str()
            .map(|day| format!(", test day {day}"))
            .unwrap_or_default();
        text.push_str(&format!(
            "{name}{test}: {}\n",
            counts_line(&target["progress"])
        ));
        for idea in target["ideas"].as_array().into_iter().flatten() {
            text.push_str(&idea_line(idea));
        }
    }
    let other = value["other"]["ideas"].as_array();
    if other.is_some_and(|ideas| !ideas.is_empty()) {
        let counts = &value["other"]["progress"];
        text.push_str(&format!(
            "In no plan: {} settled, {} on the way\n",
            counts["settled"], counts["on_the_way"]
        ));
        for idea in other.into_iter().flatten() {
            text.push_str(&idea_line(idea));
        }
    }
    let earlier = value["earlier"]["answers"].as_u64().unwrap_or(0);
    if value["days"].as_array().is_none_or(Vec::is_empty) {
        text.push_str("No answers recorded yet.\n");
    }
    if let Some(first) = value["first_check"].as_object() {
        let name = first["title"]
            .as_str()
            .or(first["item"].as_str())
            .unwrap_or_default();
        text.push_str(&format!(
            "Checks due now: {}. The first: {name}\n",
            value["due"]["checks"]
        ));
    }
    let days: Vec<&str> = value["days"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !days.is_empty() {
        let shown = &days[days.len().saturating_sub(DAYS_IN_TEXT)..];
        text.push_str(&format!(
            "Days with a marked answer: {} in all. The latest: {}\n",
            days.len(),
            shown.join(", ")
        ));
    }
    if earlier > 0 {
        text.push_str(&format!(
            "Answers kept from before this record: {earlier}. `magnesium attempts` lists them; none of them counts as a pass.\n"
        ));
    }
    text
}

pub(crate) fn print_progress(as_json: bool) -> ExitCode {
    let result = (|| {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        match Workspace::discover(&cwd).map_err(|e| e.to_string())? {
            Some(workspace) => progress(&workspace, chrono::Local::now().timestamp_millis()),
            None => Ok(json!({"active": false, "reason": "workspace_not_initialized"})),
        }
    })();
    match result {
        Ok(value) if as_json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Ok(value) if value["active"] == true => {
            print!("{}", render(&value));
            ExitCode::SUCCESS
        }
        Ok(_) => {
            eprintln!("magnesium: this folder is not a Magnesium study folder");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(item: &str, passes: usize, needed: usize, settled: bool) -> Value {
        json!({
            "item": item,
            "title": format!("the {item} idea"),
            "passes": passes,
            "needed": needed,
            "settled": settled,
            "status": if settled {
                format!("settled, passes on {passes} days")
            } else {
                format!("passes on {passes} of {needed} days, due now")
            },
        })
    }

    #[test]
    fn the_text_form_lists_each_idea_with_its_pass_days_out_of_the_days_it_needs() {
        let value = json!({
            "active": true,
            "today": "2026-11-12",
            "targets": [{
                "target": "quiz",
                "title": "Quiz",
                "test_day": "2026-11-20",
                "progress": {"ideas": 4, "settled": 1, "on_the_way": 1, "not_answered": 2},
                "ideas": [row("idea.a", 1, 3, false), row("idea.b", 2, 2, true)],
            }],
            "other": {
                "progress": {"settled": 0, "on_the_way": 1},
                "ideas": [row("idea.c", 0, 3, false)],
            },
            "due": {"checks": 2, "checks_alone": 2},
            "first_check": {"item": "idea.a", "title": "the idea.a idea"},
            "days": ["2026-11-10", "2026-11-12"],
            "earlier": {"answers": 4},
        });
        let text = render(&value);
        assert_eq!(
            text,
            "Quiz, test day 2026-11-20: 1 of 4 settled, 1 on the way, 2 not answered yet\n  ●○○  the idea.a idea · passes on 1 of 3 days, due now\n  ●●  the idea.b idea · settled, passes on 2 days\nIn no plan: 0 settled, 1 on the way\n  ○○○  the idea.c idea · passes on 0 of 3 days, due now\nChecks due now: 2. The first: the idea.a idea\nDays with a marked answer: 2 in all. The latest: 2026-11-10, 2026-11-12\nAnswers kept from before this record: 4. `magnesium attempts` lists them; none of them counts as a pass.\n"
        );
    }

    #[test]
    fn a_folder_with_no_answer_says_so_and_an_older_folder_is_told_to_upgrade() {
        let none = json!({"active": true, "targets": [], "other": {"ideas": []}, "days": []});
        assert_eq!(render(&none), "No answers recorded yet.\n");
        let older = json!({"active": true, "upgrade_needed": true});
        assert!(render(&older).contains("magnesium init --upgrade-instructions"));
    }

    #[test]
    fn the_counts_tell_settled_ideas_from_those_on_the_way_and_those_never_answered() {
        let ideas = [
            json!({"settled": true, "due_now": false}),
            json!({"settled": false, "due_now": true}),
            json!({"settled": false, "due_now": false}),
        ];
        assert_eq!(
            counts(&ideas, 2),
            json!({"ideas": 5, "settled": 1, "on_the_way": 2, "not_answered": 2, "due_now": 1})
        );
    }
}
