mod earlier;
mod facts;
mod find;
mod headings;
mod history;
mod render;
pub(crate) mod request;
mod store;
mod write;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use chrono::NaiveDate;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::workspace::{Workspace, reject_symlink_components, source_index_path};
pub(crate) use earlier::{MissedBefore, Placing};
pub(crate) use facts::Slot;
use facts::{Counts, Evidence, Map, days_left, planned, reach_of};
pub(crate) use request::CourseMapRequest;
use request::MapAction;
use store::MapStore;
use write::{Source, valid_slug};

const LISTED: usize = 40;
const LISTED_FOLDERS: usize = 120;

fn today() -> NaiveDate {
    crate::study_day::now().date_naive()
}

fn now_ms() -> i64 {
    crate::study_day::now_ms()
}

fn workspace_at(cwd: &Path) -> Result<Workspace, String> {
    Workspace::discover(cwd)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no Magnesium study folder here; run `magnesium init` first".to_owned())
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) struct Written {
    page: String,
    backup: Option<String>,
}

fn write_page(
    workspace: &Workspace,
    store: &MapStore,
    slug: &str,
    name: &str,
    text: &str,
) -> Result<Written, String> {
    let relative = format!("Study/{slug}/{name}");
    let path = workspace.root().join(&relative);
    reject_symlink_components(&path, workspace.root()).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let current = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Some(std::fs::read(&path).map_err(|e| e.to_string())?),
        Ok(_) => {
            return Err(format!(
                "{relative} is not a regular file, so Magnesium did not write it"
            ));
        }
        Err(_) => None,
    };
    if current.as_deref() == Some(text.as_bytes()) {
        store.remember_page(&relative, &sha(text.as_bytes()))?;
        return Ok(Written {
            page: relative,
            backup: None,
        });
    }
    let mut kept = None;
    if let Some(current) = &current
        && store.page_hash(&relative)?.as_deref() != Some(sha(current).as_str())
    {
        let stamp = crate::study_day::now().format("%Y%m%dT%H%M%S%3f");
        let backup = workspace
            .control()
            .join("backups")
            .join("map")
            .join(format!(
                "{slug}-{}-{stamp}.md",
                name.trim_end_matches(".md")
            ));
        reject_symlink_components(&backup, workspace.control()).map_err(|e| e.to_string())?;
        if let Some(parent) = backup.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        reject_symlink_components(&backup, workspace.control()).map_err(|e| e.to_string())?;
        crate::workspace::write_private_atomic(&backup, current).map_err(|e| e.to_string())?;
        kept = Some(
            backup
                .strip_prefix(workspace.root())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| backup.display().to_string()),
        );
    }
    crate::workspace::write_user_owned_atomic(&path, text.as_bytes()).map_err(|e| e.to_string())?;
    store.remember_page(&relative, &sha(text.as_bytes()))?;
    Ok(Written {
        page: relative,
        backup: kept,
    })
}

fn write_pages(
    workspace: &Workspace,
    store: &MapStore,
    map: &Map,
    slugs: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut pages = Vec::new();
    let mut problems = Vec::new();
    for slug in slugs {
        let Some(target) = map.target(slug) else {
            continue;
        };
        let evidence = &evidence_for(workspace, store, map, Some(slug));
        for (name, text) in [
            ("map.md", render::map_page(map, evidence, target, today())),
            ("plan.md", render::plan_page(map, evidence, target, today())),
        ] {
            match write_page(workspace, store, slug, name, &text) {
                Ok(written) => {
                    if let Some(backup) = written.backup {
                        problems.push(format!(
                            "{} was edited outside Magnesium or written by hand, so it was saved to {backup} before Magnesium wrote it from the map",
                            written.page
                        ));
                    }
                    pages.push(written.page);
                }
                Err(error) => {
                    problems.push(format!("Study/{slug}/{name} was not written: {error}"))
                }
            }
        }
    }
    (pages, problems)
}

fn carry_hand_plan(
    workspace: &Workspace,
    store: &MapStore,
    request: &mut CourseMapRequest,
) -> Result<Option<Value>, String> {
    let Some(slug) = request.target.as_deref().map(valid_slug).transpose()? else {
        return Ok(None);
    };
    let known: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM targets WHERE slug = ?1)",
            [&slug],
            |r| r.get(0),
        )
        .map_err(store::fail)?;
    let relative = format!("Study/{slug}/plan.md");
    if known || store.page_hash(&relative)?.is_some() {
        return Ok(None);
    }
    let path = workspace.root().join(&relative);
    reject_symlink_components(&path, workspace.root()).map_err(|e| e.to_string())?;
    let Some(text) = crate::digest::read_small(&path) else {
        return Ok(None);
    };
    let facts_table = crate::digest::Table::parse(crate::digest::section(&text, "Facts"));
    let fact = |name: &str| {
        facts_table
            .rows
            .iter()
            .find(|row| {
                facts_table
                    .cell(row, "Item")
                    .is_some_and(|c| c.eq_ignore_ascii_case(name))
            })
            .and_then(|row| facts_table.cell(row, "Value"))
            .filter(|value| !crate::digest::is_placeholder(value))
            .map(str::to_owned)
    };
    let sessions = crate::digest::section(&text, "Sessions")
        .text
        .lines()
        .map(|line| line.trim().trim_start_matches(['-', '*']).trim())
        .filter(|line| line.starts_with("If "))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut carried = Vec::new();
    let facts = request.facts.get_or_insert_with(Default::default);
    if facts.label.is_none()
        && let Some(label) = fact("Target")
    {
        facts.label = Some(label);
        carried.push("its title");
    }
    if facts.at.is_none()
        && let Some(date) = fact("When").as_deref().and_then(crate::digest::first_date)
    {
        facts.at = Some(date.to_string());
        carried.push("the test date");
    }
    if facts.sessions.is_none() && !sessions.is_empty() {
        facts.sessions = Some(sessions);
        carried.push("its session lines");
    }
    Ok(Some(json!({
        "page": relative,
        "carried": carried,
        "note": "This target had a plan.md written before the course map. Magnesium kept what is listed here, saved the old page under .magnesium/backups/map/, and writes plan.md from the map from now on. Its blocks, gap tags and graph.yaml are not carried: tell the learner, and plan them again on the map.",
    })))
}

fn noticed_beside(map: Option<&Map>, evidence: &Evidence) -> Value {
    let shown = map
        .into_iter()
        .flat_map(|map| {
            let items = map
                .targets
                .iter()
                .flat_map(|target| map.in_scope(&target.slug).items);
            items.filter(|id| map.counted(id)).collect::<Vec<_>>()
        })
        .collect::<BTreeSet<_>>();
    evidence
        .detail
        .iter()
        .filter(|(id, detail)| detail.noticed.is_some() && !shown.contains(*id))
        .map(|(id, detail)| {
            json!({
                "id": id,
                "title": map.filter(|map| map.item(id).is_some()).map(|map| map.title(id)),
                "noticed": detail.noticed,
            })
        })
        .collect()
}

fn record_evidence(workspace: &Workspace, map: &Map, target: Option<&str>) -> Evidence {
    let view = view_of(map);
    let mut evidence = Evidence::from_record(crate::record::evidence(
        workspace,
        Some(&view),
        target,
        now_ms(),
    ));
    evidence.marks = crate::record::plan_evidence(workspace).unwrap_or_default();
    evidence
}

fn evidence_for(
    workspace: &Workspace,
    store: &MapStore,
    map: &Map,
    target: Option<&str>,
) -> Evidence {
    let mut evidence = record_evidence(workspace, map, target);
    evidence.earlier = earlier::Earlier::read(workspace, &store.conn);
    evidence
}

pub(crate) fn placing(workspace: &Workspace) -> Option<Placing> {
    let store = MapStore::open_existing(workspace).ok()??;
    Placing::load(&store.conn).ok()
}

fn store_for_placing(workspace: &Workspace) -> Result<MapStore, String> {
    MapStore::open_existing(workspace)?.ok_or_else(|| {
        "no course map yet: an earlier answer is placed on one of its items, so build the map first"
            .to_owned()
    })
}

pub(crate) fn handle(cwd: &Path, mut request: CourseMapRequest) -> Result<Value, String> {
    let workspace = workspace_at(cwd)?;
    let noted = crate::problems::note(
        &workspace,
        crate::problems::Sender::Planner,
        request.problem.take().as_deref(),
        now_ms(),
    );
    let mut value = act(&workspace, request)?;
    if let Err(why) = noted
        && let Some(object) = value.as_object_mut()
    {
        object.insert("problem_not_kept".to_owned(), json!(why));
    }
    Ok(value)
}

fn act(workspace: &Workspace, request: CourseMapRequest) -> Result<Value, String> {
    match request.action {
        MapAction::Inventory => inventory(workspace, request.path_prefix.as_deref()),
        MapAction::AddFiles | MapAction::Write => {
            if request.action == MapAction::AddFiles && request.files.is_empty() {
                return Err("add_files needs files: [{\"path\": \"...\"}]".into());
            }
            let mut store = MapStore::open(workspace)?;
            let index = source_index_path(workspace.root());
            let source = Source {
                root: workspace.root(),
                index: &index,
                now_ms: now_ms(),
                marks: crate::record::plan_evidence(workspace).unwrap_or_default(),
            };
            let mut request = request;
            let carried = carry_hand_plan(workspace, &store, &mut request)?;
            let tx = store.write()?;
            let (report, revision) = write::apply(&tx, &source, &request)?;
            history::keep_rollover(&tx, workspace.rollover().hour(), source.now_ms)?;
            let removed = report
                .removed
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
            let ((), told) = crate::record::off_the_map(
                workspace,
                &removed,
                &report.moved,
                source.now_ms,
                || tx.commit().map_err(store::fail),
            )?;
            let map = Map::load(&store.conn)?;
            let slugs = map
                .targets
                .iter()
                .map(|t| t.slug.clone())
                .collect::<Vec<_>>();
            let (pages, problems) = write_pages(workspace, &store, &map, &slugs);
            let mut value = report.to_json(revision);
            if !told.is_empty() {
                value["removed_with_answers"] = json!(
                    told.iter()
                        .map(|removal| {
                            let mut row = json!({"id": removal.item, "answers": removal.answers});
                            if let Some((_, title)) =
                                report.removed.iter().find(|(id, _)| *id == removal.item)
                            {
                                row["title"] = json!(title);
                            }
                            match &removal.moved_to {
                                Some(to) => row["moved_to"] = json!(to),
                                None => row["left_the_schedule"] = json!(true),
                            }
                            row
                        })
                        .collect::<Vec<_>>()
                );
                value["removed_note"] = json!(
                    "Their answers stay in the record. Those with moved_to now count for that item; the rest are no longer asked. If one was merged into or renamed as another item, write move_items: {\"<its id>\": \"<the item it became>\"}."
                );
            }
            let written = report.targets.iter().next();
            let evidence = evidence_for(workspace, &store, &map, written.map(|slug| &**slug));
            if let Some(slug) = written {
                value["coverage"] = target_counts(&map, &evidence, slug);
                if report.blocks.is_some() {
                    let missing = facts::forms(&map, slug, &evidence.marks).missing();
                    if !missing.is_empty() {
                        value["forms_with_no_task"] = json!(missing);
                    }
                    let removed = report
                        .owed_and_removed
                        .iter()
                        .map(|row| {
                            let title = report
                                .removed
                                .iter()
                                .find(|(id, _)| *id == row.item)
                                .map(|(_, title)| title.clone());
                            json!({"id": row.item, "what": row.what, "title": title, "from": row.from, "removed": true})
                        })
                        .collect::<Vec<_>>();
                    if let Some(left) = left_out(&map, &evidence, slug, removed) {
                        value["left_out"] = left;
                    }
                }
                if report.blocks.is_some()
                    && let Some(worked) = earlier::worked(&map, &evidence, slug)
                    && worked.get("taught_first").is_some()
                {
                    value["worked_on_earlier"] = worked;
                }
            }
            if let Some(waiting) = evidence.earlier.waiting() {
                value["earlier_answers"] = waiting;
            }
            if !problems.is_empty() {
                value["page_warnings"] = json!(problems);
            }
            if let Some(carried) = carried {
                value["carried_from_hand_plan"] = carried;
            }
            value["pages"] = json!(pages);
            Ok(value)
        }
        MapAction::Read => {
            let Some(store) = MapStore::open_existing(workspace)? else {
                let mut value = json!({"map": "none", "note": "No course map yet. A planning run builds it: inventory the folder, add the files in scope, then write items, links, scope and the schedule."});
                if let Some(fact) = earlier::before_a_map(workspace) {
                    value["earlier_answers"] = fact;
                }
                return Ok(value);
            };
            let map = Map::load(&store.conn)?;
            let evidence = evidence_for(workspace, &store, &map, request.target.as_deref());
            if let Some(item) = request.item.as_deref() {
                return item_view(&map, &evidence, item, request.target.as_deref());
            }
            if let Some(file) = request.file.as_deref() {
                return file_view(&map, &evidence, file, &source_index_path(workspace.root()));
            }
            match request.target.as_deref() {
                Some(slug) => target_view(workspace, &map, &evidence, &valid_slug(slug)?, false),
                None => Ok(overview(&map, &evidence)),
            }
        }
        MapAction::Reach => {
            let Some(store) = MapStore::open_existing(workspace)? else {
                return Err("no course map yet".into());
            };
            let map = Map::load(&store.conn)?;
            let evidence = evidence_for(workspace, &store, &map, request.target.as_deref());
            reach(
                &map,
                &evidence,
                request.target.as_deref(),
                &request.candidates,
            )
        }
        MapAction::Earlier => {
            let store = store_for_placing(workspace)?;
            let map = Map::load(&store.conn)?;
            let found = earlier::Earlier::read(workspace, &store.conn);
            earlier::list(&map, &found, request.items_page)
        }
        MapAction::Place => {
            let mut store = store_for_placing(workspace)?;
            let map = Map::load(&store.conn)?;
            let found = earlier::Earlier::read(workspace, &store.conn);
            let tx = store.write()?;
            let mut value = earlier::place(&tx, &map, &found, &request.placements, now_ms())?;
            tx.commit().map_err(store::fail)?;
            let evidence = evidence_for(workspace, &store, &map, None);
            value["earlier_answers"] = evidence.earlier.counts();
            let slugs = map
                .targets
                .iter()
                .map(|t| t.slug.clone())
                .collect::<Vec<_>>();
            if evidence.earlier.waiting().is_none() {
                let worked = slugs
                    .iter()
                    .filter_map(|slug| {
                        let mut fact = earlier::worked(&map, &evidence, slug)?;
                        fact["target"] = json!(slug);
                        Some(fact)
                    })
                    .collect::<Vec<_>>();
                if !worked.is_empty() {
                    value["worked_on_earlier"] = json!(worked);
                }
            }
            let (_, problems) = write_pages(workspace, &store, &map, &slugs);
            if !problems.is_empty() {
                value["page_warnings"] = json!(problems);
            }
            Ok(value)
        }
    }
}

fn left_out(map: &Map, evidence: &Evidence, slug: &str, mut removed: Vec<Value>) -> Option<Value> {
    let owed = facts::owed(map, slug, &evidence.marks, now_ms());
    let mut rows = facts::left_out(map, slug, &evidence.marks, &owed)
        .into_iter()
        .map(|row| json!({"id": row.item, "what": row.what, "title": map.title(&row.item), "from": row.from}))
        .collect::<Vec<_>>();
    rows.append(&mut removed);
    (!rows.is_empty()).then(|| {
        json!({
            "items": rows,
            "note": "An earlier version of this plan owed these and nothing in the open blocks does now: they were never answered and nobody cut them. Put each in a block, or cut it by name with its reason. They stay in this list until then.",
        })
    })
}

fn forecast_value(map: &Map, evidence: &Evidence, target: &facts::Target) -> Option<Value> {
    let forecast = &target.forecast;
    if forecast.slots.is_empty() {
        return target.at.as_ref().map(|_| {
            json!({
                "slots": [],
                "habits": forecast.habits,
                "note": "No predicted paper yet, so sections share the marks by the lists and past papers alone. Write forecast: one slot per question you expect, from how this instructor has tested before.",
            })
        });
    }
    let plan = planned(map, &target.slug, &evidence.marks);
    let live = facts::slots(map, &target.slug);
    let set = |id: &String| {
        plan.asked_by.contains_key(id)
            || plan.in_block.contains_key(id)
            || plan.carried_by.contains_key(id)
            || evidence.tried(map, id)
    };
    let unset = live
        .iter()
        .filter(|slot| !slot.asks.keys().any(set))
        .map(|slot| slot.title.as_str())
        .collect::<Vec<_>>();
    let gone = forecast
        .slots
        .iter()
        .filter(|slot| !live.iter().any(|kept| kept.title == slot.title))
        .map(|slot| slot.title.as_str())
        .collect::<Vec<_>>();
    let mut value = json!({
        "habits": forecast.habits,
        "slots": forecast.slots,
        "marks": facts::whole_paper(forecast),
        "note": "The paper this test is likely to be. Each slot is opened before anything is repeated, in proportion to its marks and how sure it is. Write it again when a new paper, homework or the instructor's words change it.",
    });
    if !unset.is_empty() {
        value["slots_with_no_task"] = json!(unset);
    }
    if !gone.is_empty() {
        value["slots_with_nothing_in_scope"] = json!(gone);
    }
    Some(value)
}

fn forms_value(map: &Map, evidence: &Evidence, slug: &str, full: bool) -> Option<Value> {
    let forms = facts::forms(map, slug, &evidence.marks);
    if forms.all.is_empty() && forms.without.is_empty() {
        return None;
    }
    let count =
        |kept: &dyn Fn(&facts::Form) -> bool| forms.all.values().filter(|f| kept(f)).count();
    let missing = forms.missing();
    let way = |id: &String| {
        let mut row = json!({"id": id, "state": forms.all[id].state()});
        if full || missing.contains(id) {
            row["title"] = json!(map.title(id));
        }
        row
    };
    let mut value = json!({
        "forms": count(&|f| map.kind(&f.id) == "form"),
        "bridges": count(&|f| map.kind(&f.id) == "bridge"),
        "tried": count(&|f| f.tried),
        "cut": count(&|f| f.cut),
        "no_task": missing,
        "ideas": forms.ideas.iter().map(|(idea, ids)| json!({
            "id": idea,
            "title": map.title(idea),
            "asked_as": ids.iter().map(way).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "ideas_with_one_form": forms.without,
        "note": "Each idea with the forms it is asked in and the bridges that join it to another idea. A form is tried once it, or anything that uses it, has an answer on the record. no_task lists the forms and bridges that were never tried, are in no open block's task and are not cut: each is something the learner will meet for the first time on the test. ideas_with_one_form names the ideas with no forms written: each counts as asked one way only.",
    });
    if !forms.no_form_link.is_empty() {
        value["no_form_link"] = json!({
            "items": forms.no_form_link,
            "note": "These ask an idea that has forms and name none of them. Link each to the form or bridge it asks, or the record cannot tell that the form was tried.",
        });
    }
    Some(value)
}

fn target_counts(map: &Map, evidence: &Evidence, slug: &str) -> Value {
    let scoped = map.in_scope(slug);
    let in_scope: BTreeSet<&String> = scoped.items.iter().collect();
    let plan = planned(map, slug, &evidence.marks);
    let mut counts = Counts::default();
    let mut no_task = 0;
    let mut untyped = 0;
    for id in scoped.items.iter().filter(|id| map.counted(id)) {
        counts.add(map, evidence, id);
        if plan.needs_a_task(map, evidence, &in_scope, id) {
            no_task += 1;
        }
        if map.knowledge_type(id).is_none() {
            untyped += 1;
        }
    }
    let mut value = counts.to_json();
    value["asked_by_no_planned_task"] = json!(no_task);
    value["no_knowledge_type"] = json!(untyped);
    value["cut"] = json!(scoped.cut.iter().filter(|id| map.counted(id)).count());
    value["unconfirmed_cuts"] = json!(unconfirmed(map, &scoped).count());
    value["blocks_short_of_time"] = json!(short_blocks(map, evidence, slug).1.len());
    value
}

const TASK_MINUTES_WITH_NO_PACE: f64 = 8.0;
const HOURS_AT_MOST: i64 = 12;

const WITH_REPAIR: f64 = 4.0 / 3.0;
const A_GUESS_WITH_REPAIR: f64 = 1.5;

fn minutes_of(map: &Map, task: &str, usual: f64) -> f64 {
    map.takes
        .get(task)
        .map_or(usual, |minutes| *minutes as f64 * A_GUESS_WITH_REPAIR)
}

fn short_blocks(map: &Map, evidence: &Evidence, slug: &str) -> (f64, Vec<Value>) {
    let per_task = evidence
        .pace()
        .map_or(TASK_MINUTES_WITH_NO_PACE, |(minutes, _)| minutes)
        * WITH_REPAIR;
    let short = map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|b| b.done.is_none() && !b.tasks.is_empty())
        .filter_map(|b| {
            let needs = b
                .tasks
                .iter()
                .map(|task| minutes_of(map, task, per_task))
                .sum::<f64>()
                .round() as i64;
            let minutes = b.minutes.unwrap_or(0);
            ((minutes as f64) < needs as f64 * 0.8).then(|| {
                json!({"n": b.n, "title": b.title, "tasks": b.tasks.len(), "minutes": minutes, "needs_about": needs})
            })
        })
        .collect();
    ((per_task * 10.0).round() / 10.0, short)
}

fn every_cut(map: &Map, scoped: &facts::Scoped) -> Vec<Value> {
    scoped
        .cuts
        .iter()
        .map(|c| json!({"ref": c.reference, "title": map.item(&c.reference).map(|i| i.title.clone()).or_else(|| map.file(&c.reference).map(|f| f.path.clone())), "reason": c.reason, "agreed": c.confirmed}))
        .collect()
}

fn cuts_by_reason(scoped: &facts::Scoped) -> Vec<Value> {
    let mut groups: Vec<(&str, bool, Vec<&str>)> = Vec::new();
    for cut in &scoped.cuts {
        let reason = cut.reason.as_deref().unwrap_or_default();
        match groups
            .iter_mut()
            .find(|(r, agreed, _)| *r == reason && *agreed == cut.confirmed)
        {
            Some((_, _, refs)) => refs.push(&cut.reference),
            None => groups.push((reason, cut.confirmed, vec![&cut.reference])),
        }
    }
    groups
        .into_iter()
        .map(|(reason, agreed, refs)| {
            json!({
                "reason": reason,
                "agreed": agreed,
                "cuts": refs.len(),
                "refs": refs.iter().take(LISTED).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn unconfirmed<'a>(
    map: &'a Map,
    scoped: &'a facts::Scoped,
) -> impl Iterator<Item = &'a facts::ScopeRow> {
    scoped.cuts.iter().filter(|cut| {
        !cut.confirmed
            && map
                .file(&cut.reference)
                .is_none_or(|file| !plans_own_page(map, &file.path))
    })
}

fn cuts_not_agreed(map: &Map, scoped: &facts::Scoped) -> Vec<(String, usize, Vec<String>)> {
    let mut groups: Vec<(String, usize, Vec<String>)> = Vec::new();
    for row in unconfirmed(map, scoped) {
        let reason = row.reason.clone().unwrap_or_default();
        let at = match groups.iter().position(|(r, _, _)| *r == reason) {
            Some(at) => at,
            None => {
                groups.push((reason, 0, Vec::new()));
                groups.len() - 1
            }
        };
        let titles = map.takes_out(&row.reference);
        let group = &mut groups[at];
        group.1 += 1;
        if !titles.is_empty() && group.2.len() < LISTED {
            let name = map
                .file(&row.reference)
                .map(|f| f.path.clone())
                .unwrap_or_else(|| map.title(&row.reference));
            group.2.push(format!("{name}: {}", titles.join("; ")));
        }
    }
    groups
}

fn cuts_to_agree(map: &Map, scoped: &facts::Scoped) -> Vec<Value> {
    cuts_not_agreed(map, scoped)
        .into_iter()
        .map(|(reason, count, takes_out)| json!({"reason": reason, "cuts": count, "takes_out": takes_out}))
        .collect()
}

fn overview(map: &Map, evidence: &Evidence) -> Value {
    let mut value = overview_counts(map, evidence);
    if let Some(fact) = evidence.earlier.fact() {
        value["earlier_answers"] = fact;
    }
    value
}

fn overview_counts(map: &Map, evidence: &Evidence) -> Value {
    json!({
        "revision": map.revision,
        "files_on_map": map.files.len(),
        "items": map.items.iter().filter(|i| map.counted(&i.id)).count(),
        "links": map.uses.values().map(Vec::len).sum::<usize>(),
        "targets": map.targets.iter().map(|t| json!({
            "target": t.slug,
            "label": t.label,
            "at": t.at,
            "days_left": days_left(t.at.as_deref(), today()),
            "coverage": target_counts(map, evidence, &t.slug),
        })).collect::<Vec<_>>(),
    })
}

fn item_line(map: &Map, evidence: &Evidence, id: &str) -> Value {
    let item = map.item(id);
    let mut value = json!({
        "id": id,
        "title": item.map(|i| i.title.clone()),
        "kind": item.map(|i| i.kind.clone()),
        "record": evidence.words(map, id),
    });
    if let Some(known) = map.knowledge_type(id) {
        value["knowledge_type"] = json!(known);
    }
    value
}

struct Beside {
    files: Vec<String>,
    cut_unread: Vec<String>,
    copies: Vec<Value>,
}

fn folder_facts(workspace: &Workspace, map: &Map, slug: &str) -> Beside {
    let index = source_index_path(workspace.root());
    let Ok(files) = crate::retrieval::indexed_files(&index) else {
        return Beside {
            files: Vec::new(),
            cut_unread: Vec::new(),
            copies: Vec::new(),
        };
    };
    let rows = map.scope.get(slug).cloned().unwrap_or_default();
    let mut scoped_paths = std::collections::BTreeSet::new();
    let mut cut_paths = std::collections::BTreeSet::new();
    for row in &rows {
        let path = map
            .file(&row.reference)
            .map(|f| f.path.clone())
            .or_else(|| {
                map.item(&row.reference)
                    .and_then(|i| i.file.as_deref())
                    .and_then(|f| map.file(f))
                    .map(|f| f.path.clone())
            });
        if let Some(path) = path {
            if row.state == "cut" {
                cut_paths.insert(path);
            } else {
                scoped_paths.insert(path);
            }
        }
    }
    let parent = |path: &str| {
        Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let stem = |path: &str| {
        Path::new(path)
            .with_extension("")
            .to_string_lossy()
            .into_owned()
    };
    let folders: std::collections::BTreeSet<String> =
        scoped_paths.iter().map(|p| parent(p)).collect();
    let scoped = map.in_scope(slug);
    let path_of = |id: &String| {
        map.item(id)?
            .file
            .as_deref()
            .and_then(|code| map.file(code))
            .map(|f| f.path.clone())
    };
    let put_in: BTreeSet<String> = scoped
        .items
        .iter()
        .filter_map(path_of)
        .chain(scoped_paths.iter().cloned())
        .collect();
    let cut: BTreeSet<String> = scoped
        .cut
        .iter()
        .filter_map(path_of)
        .chain(cut_paths.iter().cloned())
        .collect();
    let with_items: BTreeSet<&str> = map
        .items
        .iter()
        .filter_map(|i| map.file(i.file.as_deref()?))
        .map(|f| f.path.as_str())
        .collect();
    let readable = |f: &crate::retrieval::IndexedFile| {
        matches!(f.source_kind.as_str(), "text" | "pdf")
            && f.index_status == "indexed"
            && f.has_text
            && !page_code(&f.path)
    };
    let by_eye = |f: &crate::retrieval::IndexedFile| {
        !readable(f)
            && matches!(kind_of(f), "image" | "document" | "pdf" | "text")
            && matches!(
                f.exclusion_reason.as_deref(),
                None | Some("unsupported" | "too_large")
            )
            && !page_code(&f.path)
    };
    let undecided = files
        .iter()
        .filter(|f| (readable(f) || by_eye(f)) && folders.contains(&parent(&f.path)))
        .filter(|f| !plans_own_page(map, &f.path))
        .filter(|f| !put_in.contains(&f.path))
        .filter(|f| !scoped_paths.iter().any(|s| stem(s) == stem(&f.path)))
        .collect::<Vec<_>>();
    let beside = undecided
        .iter()
        .filter(|f| !cut.contains(&f.path))
        .map(|f| f.path.clone())
        .collect::<Vec<_>>();
    let cut_unread = undecided
        .iter()
        .filter(|f| by_eye(f) && cut.contains(&f.path) && !with_items.contains(f.path.as_str()))
        .map(|f| f.path.clone())
        .collect::<Vec<_>>();
    let titled: BTreeMap<String, (String, usize)> = files
        .iter()
        .filter(|f| readable(f) && f.titled > 0)
        .map(|f| (stem(&f.path), (f.path.clone(), f.titled)))
        .collect();
    let copies = scoped_paths
        .iter()
        .filter(|path| {
            !map.items.iter().any(|i| {
                i.origin == "extracted"
                    && i.file.as_deref().and_then(|f| map.file(f)).is_some_and(|f| &f.path == *path)
            })
        })
        .filter_map(|path| {
            titled
                .get(&stem(path))
                .filter(|(copy, _)| copy != path)
                .map(|(copy, sections)| json!({"in_scope": path, "copy": copy, "sections": sections}))
        })
        .collect::<Vec<_>>();
    Beside {
        files: beside,
        cut_unread,
        copies,
    }
}

fn study_rules(map: &Map) -> Option<Value> {
    (!map.rules.is_empty()).then(|| {
        json!({
            "rules": map.rules.iter().take(8).map(|r| json!({"rule": r.rule, "after": r.target})).collect::<Vec<_>>(),
            "note": "Rules the learner set for themselves after a test, newest first. Build each into this plan: say in the block's note which task practises it.",
        })
    })
}

fn target_view(
    workspace: &Workspace,
    map: &Map,
    evidence: &Evidence,
    slug: &str,
    full: bool,
) -> Result<Value, String> {
    let Some(target) = map.target(slug) else {
        let mut value = json!({"target": slug, "map": "none", "note": format!("No target {slug} on the map yet. Write its facts and scope first.")});
        if let Some(fact) = evidence.earlier.fact() {
            value["earlier_answers"] = fact;
        }
        return Ok(value);
    };
    let scoped = map.in_scope(slug);
    let in_scope: BTreeSet<&String> = scoped.items.iter().collect();
    let plan = planned(map, slug, &evidence.marks);
    let asked = scoped
        .items
        .iter()
        .filter(|id| map.counted(id))
        .cloned()
        .collect::<Vec<_>>();
    let never = asked
        .iter()
        .filter(|id| !evidence.tried(map, id))
        .cloned()
        .collect::<Vec<_>>();
    let no_task = asked
        .iter()
        .filter(|id| plan.needs_a_task(map, evidence, &in_scope, id))
        .cloned()
        .collect::<Vec<_>>();
    let (asking, silent): (Vec<_>, Vec<_>) = render::coverage_by_top(map, evidence, &scoped)
        .into_iter()
        .partition(|(_, counts)| full || counts.items > 0);
    let silent = silent
        .iter()
        .filter_map(|(group, _)| map.file(group))
        .map(|file| file.path.as_str())
        .collect::<Vec<_>>();
    let files = asking
        .into_iter()
        .map(|(group, counts)| {
            let mut value = counts.to_json();
            match map.file(&group) {
                Some(file) => {
                    value["file"] = json!(file.path);
                    value["code"] = json!(file.code);
                    if !file.readable {
                        value["read_by_eye"] = json!(true);
                    }
                }
                None => {
                    value["group"] = json!(group);
                    value["title"] = json!(render::group_title(map, &group));
                }
            }
            value
        })
        .collect::<Vec<_>>();
    let blocks = map.blocks.get(slug).cloned().unwrap_or_default();
    let schedule = blocks
        .iter()
        .map(|b| {
            let mut row = json!({
                "n": b.n,
                "title": b.title,
                "opens_with": b.opens_with,
                "sections": b.sections,
                "tasks": b.tasks,
                "takes": b.tasks.iter().map(|task| map.takes.get(task)).collect::<Vec<_>>(),
                "minutes": b.minutes,
                "done": b.done,
                "spent": b.spent,
            });
            let rolled = map
                .rolled
                .get(slug)
                .into_iter()
                .flatten()
                .filter(|r| b.done.is_none() && b.tasks.contains(&r.task))
                .map(|r| json!({"task": r.task, "from": r.from, "closed": r.closed}))
                .collect::<Vec<_>>();
            if !rolled.is_empty() {
                row["rolled_in"] = json!(rolled);
            }
            row
        })
        .collect::<Vec<_>>();
    let cuts = if full {
        every_cut(map, &scoped)
    } else {
        cuts_by_reason(&scoped)
    };
    let mut value = json!({
        "target": slug,
        "label": target.label,
        "at": target.at,
        "days_left": days_left(target.at.as_deref(), today()),
        "hours": target.hours,
        "goal": target.goal,
        "revision": map.revision,
        "coverage": target_counts(map, evidence, slug),
        "files": files,
        "schedule": schedule,
        "cuts": cuts,
        "pages": [format!("Study/{slug}/map.md"), format!("Study/{slug}/plan.md")],
    });
    if !silent.is_empty() {
        value["files_with_only_headings"] = json!({
            "count": silent.len(),
            "files": silent.iter().take(LISTED).collect::<Vec<_>>(),
        });
    }
    if let Some(forms) = forms_value(map, evidence, slug, full) {
        value["forms"] = forms;
    }
    if let Some(left) = left_out(map, evidence, slug, Vec::new()) {
        value["left_out"] = left;
    }
    if let Some(earlier) = map.earlier_values.get(slug) {
        value["earlier_values"] = json!(earlier);
    }
    if let Some(rules) = study_rules(map) {
        value["study_rules"] = rules;
    }
    if let Some(forecast) = forecast_value(map, evidence, target) {
        value["forecast"] = forecast;
    }
    let weights = facts::weights(map, slug);
    value["sections"] = json!(
        weights
            .iter()
            .take(if full { usize::MAX } else { 60 })
            .map(|w| {
                let item = map.item(&w.id).expect("weighted sections are on the map");
                let mut row = json!({
                    "id": w.id,
                    "title": item.title,
                    w.unit: w.material,
                    "listed_exercises": w.listed,
                    "paper_marks": w.paper_marks,
                    "share_percent": w.share,
                });
                if w.expected > 0.0 {
                    row["expected_marks"] = json!(w.expected);
                }
                let mut inside = Vec::new();
                map.descendants(&w.id, &mut inside);
                let asked_here = std::iter::once(&w.id).chain(&inside).any(|id| {
                    map.counted(id)
                        || map
                            .used_by
                            .get(id)
                            .is_some_and(|by| by.iter().any(|by| map.counted(by)))
                });
                if !asked_here {
                    row["nothing_asked"] = json!(true);
                }
                if map.uses.get(&w.id).is_none_or(Vec::is_empty)
                    && !inside
                        .iter()
                        .any(|i| map.uses.get(i).is_some_and(|u| !u.is_empty()))
                {
                    row["no_use_links"] = json!(true);
                }
                row
            })
            .collect::<Vec<_>>()
    );
    value["sections_note"] = json!(format!(
        "A section's share of the test: a third of the time is a floor that every section in scope shares equally, so no section falls to zero. The rest follows the instructor's emphasis, here from {}. Emphasis comes from the listed exercises that sit in a section or use it, and from paper_marks: the marks that questions of the instructor's past papers gave it, each question's marks split over the sections it uses or was traced to. Slides or pages count only when the map has neither. Where there is a forecast, expected_marks gives each section its part of the slots' marks, and the share follows that as far as the forecast is sure. no_use_links marks a section that neither it nor anything inside it links to what it uses. A section is a place in a file and is never counted as an item; nothing_asked marks one with no idea, form or problem in it or using it, so whatever it teaches is in no count.",
        facts::share_basis(&weights)
    ));
    let Beside {
        files: beside,
        cut_unread,
        copies,
    } = folder_facts(workspace, map, slug);
    let shown = if full { usize::MAX } else { LISTED };
    if !beside.is_empty() {
        value["beside_scope"] = json!({
            "count": beside.len(),
            "files": beside.iter().take(shown).collect::<Vec<_>>(),
            "note": "Files in the same folders as the scope that are neither in it nor cut, images and scans among them. Leaving one out is a cut nobody named: read each, by eye where the runtime cannot, then put it in, or cut it with its content and reason.",
        });
    }
    if !cut_unread.is_empty() {
        value["cut_unread"] = json!({
            "count": cut_unread.len(),
            "files": cut_unread.iter().take(shown).collect::<Vec<_>>(),
            "note": "Images and scans you cut with nothing from them on the map. A file's name is not its content: open each, add an item for what it holds, then keep the cut or put it in. The plan is not done while this list is here.",
        });
    }
    if !copies.is_empty() {
        value["copies_with_sections"] = json!({
            "files": copies,
            "note": "Files in scope that have no sections of their own, beside a copy whose headings the runtime read. Use the copy, so its sections come from the file.",
        });
    }
    let to_agree = cuts_to_agree(map, &scoped);
    if !to_agree.is_empty() {
        value["cuts_to_agree"] = json!({
            "groups": to_agree,
            "note": "Each cut the learner has not agreed, grouped by its reason, with the headings of what it takes out. Ask about a cut by these topics, not by a count of files: a topic that no in-scope item teaches is lost with it.",
        });
    }
    let assumed = target
        .hours
        .is_none()
        .then(|| days_left(target.at.as_deref(), today()).filter(|d| *d > 0))
        .flatten()
        .map(|days| days.min(HOURS_AT_MOST));
    if let Some(hours) = assumed {
        value["hours_default"] = json!({
            "hours": hours,
            "note": "No hours from the learner, so plan for these: one hour a day from today to the day before the test, at most twelve. Leave hours unwritten and ask the learner for theirs; time_check holds the plan to these until they answer.",
        });
    }
    if !blocks.is_empty() {
        let (per_task, short) = short_blocks(map, evidence, slug);
        let open = || blocks.iter().filter(|b| b.done.is_none());
        let timed = open()
            .flat_map(|b| &b.tasks)
            .any(|task| map.takes.contains_key(task));
        let planned_minutes: i64 = if timed {
            open()
                .flat_map(|b| &b.tasks)
                .map(|task| minutes_of(map, task, per_task))
                .sum::<f64>()
                .round() as i64
        } else {
            open().filter_map(|b| b.minutes).sum()
        };
        let hours_minutes = target
            .hours
            .map(|h| (h * 60.0).round() as i64)
            .or(assumed.map(|h| h * 60));
        value["time_check"] = json!({
            "minutes_a_task": per_task,
            "from": if evidence.pace().is_some() { "the learner's pace, plus a third for marking and repair" } else { "eight minutes, plus a third for marking and repair, as the record has no pace yet" },
            "planned_minutes": planned_minutes,
            "hours_minutes": hours_minutes,
            "hours_from": if target.hours.is_some() { "the learner" } else if assumed.is_some() { "hours_default, until the learner gives theirs" } else { "nothing: no hours and no date" },
            "planned_from": if timed { "takes of every open task, plus half for marking and repair" } else { "the minutes of the open blocks, as no task has takes" },
            "over_by_minutes": hours_minutes.map(|h| planned_minutes - h).filter(|over| *over > 0),
            "spare_minutes": hours_minutes.map(|h| h - planned_minutes).filter(|spare| *spare > 0),
            "blocks_short": short,
            "note": "A block in blocks_short sets more tasks than its minutes allow at minutes_a_task. Give it the minutes, or take out a repeat: a task whose every form another task in an open block asks, or that was already tried. Never take out the only task of a form that was not tried. If the plan is still over, cut a topic by name, with its reason. planned_minutes must fit hours_minutes: over_by_minutes must be absent, and spare_minutes should be small: spend them on forms and slots with no task, then on a second question for the slots worth most.",
        });
        let no_words: Vec<Value> = open()
            .flat_map(|b| &b.tasks)
            .filter_map(|task| map.item(task))
            .filter(|item| item.file.is_none() && item.kind != "task")
            .map(|item| json!({"task": item.id, "title": item.title}))
            .collect();
        if !no_words.is_empty() {
            value["tasks_with_no_words"] = json!({
                "tasks": no_words,
                "note": "Planned questions that stand in no file: the learner would see a title and nothing to answer. Write each one out in full in drills.md, as a task with its own item and its link in the note, and set that task instead.",
            });
        }
        let ahead = facts::ahead(map, slug, &evidence.marks);
        if !ahead.skipped.is_empty() {
            value["skipped_on_evidence"] = json!({
                "tasks": ahead.skipped.iter().map(|(n, task)| json!({"task": task, "title": map.title(task), "block": n})).collect::<Vec<_>>(),
                "note": "Planned tasks the lesson no longer sets: every item each one asks has a blank-page pass since it was planned. A later miss on one of its items brings the task back. On a re-plan, leave them out and give their minutes to forms never tried, then to what broke.",
            });
        }
    }
    let listed_exercises = facts::listed(map, slug, &evidence.marks);
    if listed_exercises.in_scope > 0 {
        value["listed_exercises"] = json!({
            "in_scope": listed_exercises.in_scope,
            "set": listed_exercises.set,
            "carried": listed_exercises.carried,
            "in_reserve": listed_exercises.in_reserve.len(),
            "no_use_links": listed_exercises.no_use_links.iter().take(if full { usize::MAX } else { LISTED }).collect::<Vec<_>>(),
            "note": "A listed exercise is the first place to take a task from: itself when it takes ten minutes or less, and otherwise its deciding part, in the instructor's wording, as a drill linked to it. in_reserve counts the ones no block sets that are linked to what they ask: spare problems for a form that breaks, once every form has a task of its own. no_use_links lists exercises linked to no idea, form or section in scope: link each to what it asks, or it stays in asked_by_no_planned_task until a block sets it or it is cut.",
        });
    }
    match evidence.pace() {
        Some((minutes, answers)) => {
            value["pace"] = json!({"minutes_per_answer": minutes, "from_gaps": answers, "note": "the median time between this learner's marked answers, from the record"});
        }
        None => {
            value["pace"] = json!({"minutes_per_answer": null, "note": "too few marked answers in the record to know this learner's pace yet"});
        }
    }
    if let Some(fact) = evidence.earlier.fact() {
        value["earlier_answers"] = fact;
    }
    if let Some(worked) = earlier::worked(map, evidence, slug) {
        value["worked_on_earlier"] = worked;
    }
    let listed = if full { usize::MAX } else { LISTED };
    value["never_asked"] = json!(
        never
            .iter()
            .take(listed)
            .map(|id| item_line(map, evidence, id))
            .collect::<Vec<_>>()
    );
    value["asked_by_no_planned_task"] = json!(
        no_task
            .iter()
            .take(listed)
            .map(|id| item_line(map, evidence, id))
            .collect::<Vec<_>>()
    );
    if !full && (never.len() > LISTED || no_task.len() > LISTED) {
        value["note"] = json!(format!(
            "Lists show the first {LISTED} in the instructor's order; map.md has every item."
        ));
    }
    if full {
        value["items"] = json!(scoped.items.iter().map(|id| {
            let item = map.item(id).expect("scoped items are on the map");
            json!({
                "id": id,
                "title": item.title,
                "kind": item.kind,
                "origin": item.origin,
                "knowledge_type": item.knowledge_type,
                "parent": item.parent,
                "file": item.file.as_deref().and_then(|f| map.file(f)).map(|f| f.path.clone()),
                "anchor_start": item.start,
                "anchor_end": item.end,
                "leaf": map.counted(id),
                "record": evidence.words(map, id),
                "evidence": evidence.detail_json(id),
                "asked_by_plan": plan.asked(id),
                "uses": map.uses.get(id).cloned().unwrap_or_default(),
                "used_by": map.used_by.get(id).cloned().unwrap_or_default(),
                "confusable_with": map.confusable.get(id).cloned().unwrap_or_default(),
                "reach": reach_of(map, evidence, id),
            })
        }).collect::<Vec<_>>());
        value["noticed_beside"] = noticed_beside(Some(map), evidence);
        value["carried"] = json!(
            map.carried
                .get(slug)
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|c| json!({"idea": c.idea, "by": c.by, "reserve": c.reserve}))
                .collect::<Vec<_>>()
        );
        value["traces"] = json!(
            map.traces
                .iter()
                .map(|t| json!({"question": t.question, "source": t.source, "changed": t.changed}))
                .collect::<Vec<_>>()
        );
        value["not_tried"] = crate::record::not_tried(
            workspace,
            &view_now(workspace, map, evidence.earlier.items()),
            slug,
            now_ms(),
        );
        value["sureness"] = crate::record::sureness(workspace);
        value["sure_later"] = crate::record::sure_later(&value["sureness"]);
        value["carrying"] = json!(
            crate::record::carrying(workspace, slug, now_ms())
                .into_iter()
                .filter_map(|(task, items)| {
                    let carries = items
                        .iter()
                        .filter(|item| **item != task)
                        .map(|item| json!({"item": item, "title": map.title(item)}))
                        .collect::<Vec<_>>();
                    (!carries.is_empty()).then(
                        || json!({"task": task, "title": map.title(&task), "carries": carries}),
                    )
                })
                .collect::<Vec<_>>()
        );
        value["errors"] = crate::record::errors(workspace, Some(&view_of(map)));
        value["earlier"] = evidence.earlier.full();
        let index = source_index_path(workspace.root());
        if let Ok(files) = crate::retrieval::indexed_files(&index) {
            let on_map = map
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            value["folder"] = json!({"files": files.len(), "on_map": files.iter().filter(|f| on_map.contains(f.path.as_str())).count()});
        }
    }
    Ok(value)
}

fn file_view(
    map: &Map,
    evidence: &Evidence,
    reference: &str,
    index: &Path,
) -> Result<Value, String> {
    let file = map
        .file_by_ref(reference)
        .ok_or_else(|| format!("{reference:?} is not on the map; add_files puts it there"))?;
    let now = crate::retrieval::sections_at(index, Path::new(&file.path))
        .ok()
        .flatten()
        .and_then(|(row, _)| row.content_sha256);
    let items = map
        .items
        .iter()
        .filter(|i| i.file.as_deref() == Some(file.code.as_str()))
        .map(|i| {
            let mut value = json!({"id": i.id, "title": i.title, "kind": i.kind});
            if let Some(known) = &i.knowledge_type {
                value["knowledge_type"] = json!(known);
            }
            if now.is_some() && i.sha.is_some() && i.sha != now {
                value["changed_since_taken"] = json!(true);
            }
            if let Some(parent) = &i.parent {
                value["parent"] = json!(parent);
            }
            if let Some(start) = i.start {
                value["anchor_start"] = json!(start);
                value["anchor_end"] = json!(i.end);
            }
            if map.counted(&i.id) || evidence.on_record(&i.id) {
                value["record"] = json!(evidence.words(map, &i.id));
            }
            if let Some(uses) = map.uses.get(&i.id) {
                value["uses"] = json!(uses);
            }
            if let Some(by) = map.used_by.get(&i.id) {
                value["used_by"] = json!(by);
            }
            if let Some(with) = map.confusable.get(&i.id) {
                value["confusable_with"] = json!(with);
            }
            value
        })
        .collect::<Vec<_>>();
    let changed = matches!((&file.sha, &now), (Some(mapped), Some(now)) if mapped != now);
    Ok(json!({
        "file": file.path,
        "code": file.code,
        "readable": file.readable,
        "anchor": if file.path.to_lowercase().ends_with(".pdf") { "page" } else { "line" },
        "items": items,
        "changed_since_mapped": changed,
    }))
}

fn item_view(
    map: &Map,
    evidence: &Evidence,
    id: &str,
    slug: Option<&str>,
) -> Result<Value, String> {
    let id = id.trim().to_lowercase();
    let item = map
        .item(&id)
        .ok_or_else(|| format!("no item {id:?} on the map"))?;
    let mut value = json!({
        "id": item.id,
        "title": item.title,
        "kind": item.kind,
        "origin": item.origin,
        "knowledge_type": item.knowledge_type,
        "file": item.file.as_deref().and_then(|f| map.file(f)).map(|f| f.path.clone()),
        "anchor_start": item.start,
        "anchor_end": item.end,
        "parent": item.parent,
        "children": map.children.get(&id).cloned().unwrap_or_default(),
        "note": item.note,
        "uses": map.uses.get(&id).cloned().unwrap_or_default().iter().map(|u| item_line(map, evidence, u)).collect::<Vec<_>>(),
        "used_by": map.used_by.get(&id).cloned().unwrap_or_default().iter().map(|u| item_line(map, evidence, u)).collect::<Vec<_>>(),
        "confusable_with": map.confusable.get(&id).cloned().unwrap_or_default().iter().map(|u| item_line(map, evidence, u)).collect::<Vec<_>>(),
        "record": evidence.words(map, &id),
        "reach": reach_of(map, evidence, &id),
    });
    if let Some(slug) = slug {
        let plan = planned(map, slug, &evidence.marks);
        if let Some(tasks) = plan.asked_by.get(&id) {
            value["asked_by"] = json!(tasks);
        }
        if let Some((by, reserve)) = plan.carried_by.get(&id) {
            value["carried_by"] = json!({"by": by, "reserve": reserve});
        }
    }
    let traced = map
        .traces
        .iter()
        .filter(|t| t.question == id || t.source == id)
        .map(|t| json!({"question": t.question, "source": t.source, "changed": t.changed}))
        .collect::<Vec<_>>();
    if !traced.is_empty() {
        value["traces"] = json!(traced);
    }
    if let Some(earlier) = evidence.earlier.on_item(&id) {
        value["earlier"] = earlier;
    }
    Ok(value)
}

fn reach(
    map: &Map,
    evidence: &Evidence,
    slug: Option<&str>,
    candidates: &[String],
) -> Result<Value, String> {
    let mut ids: Vec<String> = candidates.iter().map(|c| c.trim().to_lowercase()).collect();
    if ids.is_empty() {
        let slug = slug.ok_or("reach needs candidates or target")?;
        let slug = valid_slug(slug)?;
        let scoped = map.in_scope(&slug);
        ids.extend(
            scoped
                .items
                .iter()
                .filter(|id| {
                    map.item(id)
                        .is_some_and(|i| i.parent.is_none() || map.children.contains_key(*id))
                })
                .cloned(),
        );
        for block in map.blocks.get(&*slug).into_iter().flatten() {
            for task in &block.tasks {
                if !ids.contains(task) {
                    ids.push(task.clone());
                }
            }
        }
    }
    for id in &ids {
        if map.item(id).is_none() {
            return Err(format!("no item {id:?} on the map"));
        }
    }
    let mut rows = ids
        .iter()
        .map(|id| reach_of(map, evidence, id))
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        let key = |v: &Value| {
            (
                v["never_asked"].as_u64().unwrap_or(0)
                    + v["no_blank_page_pass"].as_u64().unwrap_or(0)
                    + v["due"].as_u64().unwrap_or(0),
                v["uses"].as_u64().unwrap_or(0),
            )
        };
        key(b).cmp(&key(a))
    });
    Ok(json!({
        "reach": rows,
        "note": "For each candidate: inside is how many items it holds; uses is how many items outside it are linked as used by it or by the items inside it, and of those, how many were never asked, have no blank-page pass, or are due. Counts only, sorted by their sum; nothing is weighted and nothing passes along a link.",
    }))
}

fn kind_of(file: &crate::retrieval::IndexedFile) -> &'static str {
    let extension = Path::new(&file.path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match (file.source_kind.as_str(), file.exclusion_reason.as_deref()) {
        (_, Some("sensitive" | "sensitive_content" | "sensitive_extracted")) => "private",
        ("pdf", _) => "pdf",
        ("text", _) => "text",
        _ if [
            "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp",
        ]
        .contains(&extension.as_str()) =>
        {
            "image"
        }
        _ if [
            "doc", "docx", "ppt", "pptx", "key", "pages", "xls", "xlsx", "numbers", "odt", "odp",
            "ods", "rtf", "epub", "djvu",
        ]
        .contains(&extension.as_str()) =>
        {
            "document"
        }
        _ => "other",
    }
}

fn plans_own_page(map: &Map, path: &str) -> bool {
    path.strip_prefix("Study/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(slug, name)| {
            ["plan.md", "map.md", "drills-key.md"].contains(&name) && map.target(slug).is_some()
        })
}

fn page_code(path: &str) -> bool {
    let extension = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    ["css", "scss", "less", "js", "mjs", "cjs", "map"].contains(&extension.as_str())
        || path.split('/').rev().skip(1).any(|part| {
            ["_assets", "site_libs", "libs", "assets", "static", "vendor"].contains(&part)
                || part.ends_with("_files")
        })
}

fn inventory(workspace: &Workspace, prefix: Option<&str>) -> Result<Value, String> {
    let index = source_index_path(workspace.root());
    if !index.is_file() {
        return Ok(
            json!({"indexed": false, "note": "The folder has not been indexed yet. Ask again in a moment."}),
        );
    }
    let files = crate::retrieval::indexed_files(&index).map_err(|e| e.to_string())?;
    let status = crate::retrieval::folder_files(&index).ok();
    let on_map: BTreeMap<String, (String, Option<String>)> =
        match MapStore::open_existing(workspace)? {
            Some(store) => Map::load(&store.conn)?
                .files
                .into_iter()
                .map(|f| (f.path, (f.code, f.sha)))
                .collect(),
            None => BTreeMap::new(),
        };
    let mut changed = Vec::new();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut folders: BTreeMap<String, [usize; 5]> = BTreeMap::new();
    let mut listing = Vec::new();
    let mut page_files = 0;
    for file in &files {
        if file.exclusion_reason.as_deref() == Some("magnesiumignore") {
            continue;
        }
        if page_code(&file.path) {
            page_files += 1;
            continue;
        }
        let kind = kind_of(file);
        *kinds.entry(kind).or_insert(0) += 1;
        if kind == "private" {
            continue;
        }
        let readable =
            matches!(kind, "text" | "pdf") && file.index_status == "indexed" && file.has_text;
        let eye = !readable || (kind == "pdf" && file.titled == 0);
        let folder = Path::new(&file.path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| ".".to_owned());
        let counts = folders.entry(folder).or_default();
        counts[0] += 1;
        counts[1] += readable as usize;
        counts[2] += (file.titled > 0) as usize;
        counts[3] += eye as usize;
        counts[4] += on_map.contains_key(&file.path) as usize;
        if let Some(prefix) = prefix
            && file.path.starts_with(prefix.trim_start_matches("./"))
        {
            let mut row = json!({"path": file.path, "kind": kind});
            if readable {
                row["sections"] = json!(file.titled);
            } else if file.index_status != "indexed" && matches!(kind, "text" | "pdf") {
                row["waiting"] = json!(true);
            }
            if eye {
                row["read_by_eye"] = json!(true);
            }
            if let Some((code, _)) = on_map.get(&file.path) {
                row["on_map"] = json!(code);
            }
            listing.push(row);
        }
        if let Some((code, Some(mapped))) = on_map.get(&file.path)
            && file
                .content_sha256
                .as_ref()
                .is_some_and(|now| now != mapped)
        {
            changed.push(json!({"path": file.path, "code": code}));
        }
    }
    let total_folders = folders.len();
    let mut value = json!({
        "files": kinds,
        "page_code_files": page_files,
        "folders": folders.into_iter().take(LISTED_FOLDERS).map(|(folder, c)| json!({
            "folder": folder, "files": c[0], "readable": c[1], "with_titles": c[2], "read_by_eye": c[3], "on_map": c[4],
        })).collect::<Vec<_>>(),
        "note": "read_by_eye counts images, documents, scans and PDFs with no titles: the runtime cannot name their sections, so the planning run reads them and adds their items. Files left out for privacy are counted under private and never listed.",
    });
    if total_folders > LISTED_FOLDERS {
        value["folders_not_listed"] = json!(total_folders - LISTED_FOLDERS);
    }
    if let Some(status) = status {
        value["indexed"] = json!(format!(
            "{} of {} readable files",
            status.indexed, status.readable
        ));
        value["first_scan_done"] = json!(status.first_scan_done);
    }
    if prefix.is_some() {
        value["listing"] = json!(listing);
    }
    if !changed.is_empty() {
        value["changed_since_mapped"] = json!(changed);
        value["note_changed"] = json!(
            "These files changed after their items were taken: read them again and revise their items."
        );
    }
    Ok(value)
}

pub(crate) fn notice_clause(workspace: &Workspace) -> Option<String> {
    let store = MapStore::open_existing(workspace).ok()??;
    let map = Map::load(&store.conn).ok()?;
    let today = today();
    let target = map
        .targets
        .iter()
        .filter(|t| map.scope.contains_key(&t.slug))
        .min_by_key(|t| match days_left(t.at.as_deref(), today) {
            Some(days) if days >= 0 => days,
            Some(_) => i64::MAX - 1,
            None => i64::MAX,
        })?;
    let evidence = record_evidence(workspace, &map, Some(&target.slug));
    let counts = target_counts(&map, &evidence, &target.slug);
    Some(format!(
        " Course map, {}: {} items in scope, {} never asked, {} asked by no planned task, {} due.",
        target.slug,
        counts["items"],
        counts["never_asked"],
        counts["asked_by_no_planned_task"],
        counts["due"]
    ))
}

pub(crate) fn scoped_leaf_ids(root: &Path, slug: &str) -> std::collections::BTreeSet<String> {
    let Ok(Some(workspace)) = Workspace::discover(root) else {
        return Default::default();
    };
    let Ok(Some(store)) = MapStore::open_existing(&workspace) else {
        return Default::default();
    };
    let Ok(map) = Map::load(&store.conn) else {
        return Default::default();
    };
    let marks = crate::record::plan_evidence(&workspace).unwrap_or_default();
    let tried = |id: &str| map.is_form(id) && !facts::tried_by(&map, &marks, id).is_empty();
    map.in_scope(slug)
        .items
        .into_iter()
        .filter(|id| map.counted(id) && !tried(id))
        .collect()
}

fn facts_as_of(store: &MapStore, target: Option<&str>, text: &str) -> Result<Value, String> {
    let at = chrono::DateTime::parse_from_rfc3339(text)
        .map_err(|e| format!("--as-of {text}: {e}"))?
        .timestamp_millis();
    let slug = target.map(valid_slug).transpose()?;
    let facts = history::as_of(&store.conn, at)?
        .into_iter()
        .filter(|fact| {
            slug.as_deref()
                .is_none_or(|slug| fact["target"] == slug || fact["target"] == history::FOLDER)
        })
        .collect::<Vec<_>>();
    Ok(json!({"as_of": text, "facts": facts}))
}

fn facts_text(value: &Value) -> String {
    let facts = value["facts"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if facts.is_empty() {
        return format!(
            "Nothing on the map had been written down by {}.\n",
            value["as_of"].as_str().unwrap_or_default()
        );
    }
    let mut out = format!(
        "The map as it stood at {}\n",
        value["as_of"].as_str().unwrap_or_default()
    );
    for fact in facts {
        let target = fact["target"].as_str().unwrap_or_default();
        let until = fact["until"]
            .as_str()
            .map(|day| format!(", changed {day}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {}{}: {} (from {}{until})\n",
            if target.is_empty() {
                String::new()
            } else {
                format!("{target} ")
            },
            fact["fact"].as_str().unwrap_or_default(),
            fact["value"].as_str().unwrap_or_default(),
            fact["from"].as_str().unwrap_or_default(),
        ));
    }
    out
}

pub(crate) fn print_map(
    target: Option<&str>,
    as_of: Option<&str>,
    as_json: bool,
    rewrite: bool,
) -> ExitCode {
    let result = (|| -> Result<Value, String> {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let workspace = workspace_at(&cwd)?;
        let Some(store) = MapStore::open_existing(&workspace)? else {
            let found = crate::record::evidence(&workspace, None, None, now_ms());
            let beside = noticed_beside(None, &Evidence::from_record(found));
            return Ok(json!({"map": "none", "noticed_beside": beside}));
        };
        if let Some(text) = as_of {
            return facts_as_of(&store, target, text);
        }
        let map = Map::load(&store.conn)?;
        let evidence = evidence_for(&workspace, &store, &map, target);
        if rewrite {
            let slugs = map
                .targets
                .iter()
                .map(|t| t.slug.clone())
                .collect::<Vec<_>>();
            let (_, problems) = write_pages(&workspace, &store, &map, &slugs);
            if let Some(problem) = problems.first() {
                return Err(problem.clone());
            }
        }
        match target {
            Some(slug) => target_view(&workspace, &map, &evidence, &valid_slug(slug)?, true),
            None => {
                let mut value = overview(&map, &evidence);
                if map.targets.is_empty() {
                    value["noticed_beside"] = noticed_beside(Some(&map), &evidence);
                }
                Ok(value)
            }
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
        Ok(value) if value.get("facts").is_some() => {
            print!("{}", facts_text(&value));
            ExitCode::SUCCESS
        }
        Ok(value) => {
            print!("{}", text_view(&value));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("magnesium: {error}");
            ExitCode::FAILURE
        }
    }
}

fn text_view(value: &Value) -> String {
    if value["map"] == "none" {
        return "No course map in this folder yet.\n".into();
    }
    let mut text = String::new();
    if let Some(targets) = value["targets"].as_array() {
        text.push_str(&format!(
            "Course map: {} files, {} items, {} use links.\n",
            value["files_on_map"], value["items"], value["links"]
        ));
        for target in targets {
            let c = &target["coverage"];
            text.push_str(&format!(
                "{}: {} items in scope, {} never asked, {} asked by no planned task.\n",
                target["label"].as_str().unwrap_or(""),
                c["items"],
                c["never_asked"],
                c["asked_by_no_planned_task"]
            ));
        }
        return text;
    }
    let c = &value["coverage"];
    text.push_str(&format!(
        "{}: {} items in scope, {} never asked, {} asked by no planned task, {} cut.\n",
        value["label"].as_str().unwrap_or(""),
        c["items"],
        c["never_asked"],
        c["asked_by_no_planned_task"],
        c["cut"]
    ));
    for file in value["files"].as_array().into_iter().flatten() {
        if file["items"] == 0 {
            continue;
        }
        text.push_str(&format!(
            "  {}: {} items, {} never asked\n",
            file["file"]
                .as_str()
                .or(file["title"].as_str())
                .unwrap_or(""),
            file["items"],
            file["never_asked"]
        ));
    }
    let earlier = &value["earlier"];
    if let Some(total) = earlier["total"].as_u64() {
        text.push_str(&format!(
            "Earlier answers: {total} from before this record, {} placed on items ({} by a model), {} not sorted onto the map. Items worked on earlier: {}.\n",
            earlier["placed"],
            earlier["by_model"],
            earlier["unsorted"].as_array().map_or(0, Vec::len),
            value["worked_on_earlier"]["count"].as_u64().unwrap_or(0)
        ));
    }
    text
}

pub(crate) fn exported<T>(
    workspace: &Workspace,
    read: impl FnOnce(&rusqlite::Connection) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let Some(store) = MapStore::open_existing(workspace)? else {
        return Ok(None);
    };
    let snapshot = store.conn.unchecked_transaction().map_err(store::fail)?;
    read(&snapshot).map(Some)
}

#[cfg(test)]
pub(crate) fn name_files(
    workspace: &Workspace,
    files: &[(&str, Option<&str>)],
) -> Result<(), String> {
    let store = MapStore::open(workspace)?;
    for (at, (path, sha)) in files.iter().enumerate() {
        store
            .conn
            .execute(
                "INSERT INTO files(code, path, content_sha256, readable, added_ms) VALUES (?1, ?2, ?3, 1, 0)",
                rusqlite::params![format!("f{at}"), path, sha],
            )
            .map_err(store::fail)?;
    }
    Ok(())
}

pub(crate) struct RecordTarget {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) at: Option<String>,
    pub(crate) next_minutes: Option<i64>,
    pub(crate) hours: Option<f64>,
    pub(crate) cut: BTreeSet<String>,
    pub(crate) scope: BTreeSet<String>,
    pub(crate) shares: BTreeMap<String, f64>,
    pub(crate) beyond_forecast: BTreeMap<String, f64>,
    pub(crate) topics: BTreeMap<String, String>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) rule_at: Option<i64>,
}

#[derive(Default)]
pub(crate) struct RecordView {
    pub(crate) items: BTreeMap<String, String>,
    pub(crate) kinds: BTreeMap<String, String>,
    pub(crate) sections: BTreeMap<String, String>,
    pub(crate) uses: BTreeMap<String, Vec<String>>,
    pub(crate) used_by: BTreeMap<String, Vec<String>>,
    pub(crate) confusable: BTreeMap<String, Vec<String>>,
    pub(crate) targets: Vec<RecordTarget>,
    pub(crate) retired: BTreeSet<String>,
    pub(crate) item_kinds: BTreeMap<String, String>,
    pub(crate) places: BTreeMap<String, Place>,
    pub(crate) course: BTreeMap<String, Vec<String>>,
    pub(crate) ahead: BTreeMap<String, Vec<BlockAhead>>,
    pub(crate) tried_before: BTreeSet<String>,
    pub(crate) missed_before: BTreeMap<String, MissedBefore>,
    pub(crate) takes: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Place {
    pub(crate) title: String,
    pub(crate) reference: Option<String>,
    pub(crate) parent: Option<String>,
    pub(crate) file: Option<String>,
    pub(crate) start: Option<u32>,
    pub(crate) end: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BlockAhead {
    pub(crate) n: i64,
    pub(crate) title: String,
    pub(crate) tasks: Vec<String>,
    pub(crate) sections: Vec<String>,
    pub(crate) minutes: Option<i64>,
    pub(crate) paper: bool,
}

pub(crate) fn found_on_the_map(
    workspace: &Workspace,
    query: &str,
    path_prefix: Option<&str>,
) -> Vec<Value> {
    find::found(workspace, query, path_prefix)
}

pub(crate) fn nearest_items(
    items: &BTreeMap<String, String>,
    name: &str,
    at_most: usize,
) -> Vec<String> {
    find::nearest(items, name, at_most)
}

pub(crate) fn facts_changed_since(workspace: &Workspace, since_ms: i64) -> Vec<Value> {
    MapStore::open_existing(workspace)
        .ok()
        .flatten()
        .map(|store| history::changed_since(&store.conn, since_ms))
        .unwrap_or_default()
}

pub(crate) fn names_items(workspace: &Workspace) -> bool {
    MapStore::open_existing(workspace)
        .ok()
        .flatten()
        .is_some_and(|store| {
            store
                .conn
                .query_row("SELECT EXISTS(SELECT 1 FROM items)", [], |r| r.get(0))
                .unwrap_or(false)
        })
}

pub(crate) fn record_view(workspace: &Workspace) -> Option<RecordView> {
    let store = MapStore::open_existing(workspace).ok()??;
    let map = Map::load(&store.conn).ok()?;
    let earlier = earlier::Earlier::read(workspace, &store.conn);
    let mut view = view_now(workspace, &map, earlier.items());
    view.missed_before = earlier.missed();
    Some(view)
}

fn view_now(workspace: &Workspace, map: &Map, tried_before: BTreeSet<String>) -> RecordView {
    let mut view = view_of(map);
    view.tried_before = tried_before;
    if let Some(marks) = crate::record::plan_evidence(workspace) {
        for target in &mut view.targets {
            let ahead = facts::ahead(map, &target.slug, &marks);
            if let Some(blocks) = view.ahead.get_mut(&target.slug) {
                for block in blocks.iter_mut() {
                    let planned = block.tasks.len();
                    block.tasks.retain(|task| {
                        facts::task_state(map, &target.slug, task, &marks) == facts::TaskState::Left
                    });
                    if planned > 0 && block.tasks.is_empty() {
                        block.sections.clear();
                    }
                }
                blocks.retain(|block| !block.tasks.is_empty() || !block.sections.is_empty());
            }
            target.next_minutes = ahead.next.and_then(|n| {
                map.blocks
                    .get(&target.slug)?
                    .iter()
                    .find(|b| b.n == n && b.done.is_none())?
                    .minutes
            });
        }
    }
    view
}

pub(crate) struct PlanBlock {
    pub(crate) n: i64,
    pub(crate) title: String,
    pub(crate) minutes: Option<i64>,
    pub(crate) items: BTreeSet<String>,
}

pub(crate) struct PlanFacts {
    pub(crate) blocks: Vec<PlanBlock>,
    pub(crate) next: Option<i64>,
    pub(crate) skipped: Vec<String>,
    pub(crate) broke: Vec<String>,
    pub(crate) answered: Vec<String>,
    pub(crate) moved_on: Vec<String>,
    pub(crate) untried: Vec<String>,
    pub(crate) not_agreed: Vec<String>,
    pub(crate) written_ms: Option<i64>,
    pub(crate) replan_asked_ms: Option<i64>,
    pub(crate) past: bool,
    titles: BTreeMap<String, String>,
}

impl PlanFacts {
    #[cfg(test)]
    pub(crate) fn of_blocks(blocks: Vec<PlanBlock>) -> Self {
        Self {
            blocks,
            next: None,
            skipped: Vec::new(),
            broke: Vec::new(),
            answered: Vec::new(),
            moved_on: Vec::new(),
            untried: Vec::new(),
            not_agreed: Vec::new(),
            written_ms: Some(0),
            replan_asked_ms: None,
            past: false,
            titles: BTreeMap::new(),
        }
    }

    pub(crate) fn named(&self, id: &str) -> String {
        match self.titles.get(id) {
            Some(title) => format!("{id} ({title})"),
            None => id.to_owned(),
        }
    }
}

pub(crate) struct Plan {
    store: MapStore,
    map: Map,
}

impl Plan {
    pub(crate) fn load(workspace: &Workspace) -> Option<Self> {
        let store = MapStore::open_existing(workspace).ok()??;
        let map = Map::load(&store.conn).ok()?;
        Some(Self { store, map })
    }

    pub(crate) fn facts(
        &self,
        slug: &str,
        marks: &crate::record::PlanEvidence,
    ) -> Option<PlanFacts> {
        let map = &self.map;
        let target = map.target(slug)?;
        let blocks = map
            .blocks
            .get(slug)?
            .iter()
            .filter(|b| b.done.is_none())
            .collect::<Vec<_>>();
        if blocks.iter().all(|b| b.tasks.is_empty()) {
            return None;
        }
        let ahead = facts::ahead(map, slug, marks);
        let written = map.written.get(slug);
        let answered = map
            .blocks
            .get(slug)?
            .iter()
            .flat_map(|b| &b.tasks)
            .filter(|task| facts::task_state(map, slug, task, marks) == facts::TaskState::Done)
            .cloned()
            .collect::<Vec<_>>();
        let moved_on = map
            .rolled
            .get(slug)
            .into_iter()
            .flatten()
            .filter(|r| blocks.iter().any(|b| b.tasks.contains(&r.task)))
            .map(|r| r.task.clone())
            .collect::<Vec<_>>();
        let untried = facts::forms(map, slug, marks)
            .all
            .into_values()
            .filter(|form| !form.tried && !form.cut)
            .map(|form| form.id)
            .collect::<Vec<_>>();
        let mut titles = BTreeMap::new();
        for id in ahead
            .left
            .iter()
            .chain(ahead.skipped.iter().map(|(_, task)| task))
            .chain(&ahead.broke)
            .chain(&answered)
            .chain(&moved_on)
            .chain(&untried)
        {
            titles.insert(id.clone(), map.title(id));
        }
        Some(PlanFacts {
            blocks: blocks
                .iter()
                .map(|b| PlanBlock {
                    n: b.n,
                    title: b.title.clone(),
                    minutes: b.minutes,
                    items: facts::block_items(map, b),
                })
                .collect(),
            next: ahead.next,
            skipped: ahead.skipped.into_iter().map(|(_, task)| task).collect(),
            broke: ahead.broke,
            answered,
            moved_on,
            untried,
            not_agreed: cuts_not_agreed(map, &map.in_scope(slug))
                .into_iter()
                .map(|(reason, _, _)| reason)
                .collect(),
            written_ms: written.map(|w| w.at_ms),
            replan_asked_ms: written.and_then(|w| w.replan_asked_ms),
            past: days_left(target.at.as_deref(), today()).is_some_and(|days| days < 0),
            titles,
        })
    }

    pub(crate) fn replan_asked(&self, slug: &str, now_ms: i64) {
        let _ = self.store.conn.execute(
            "UPDATE schedules SET replan_asked_ms = ?2 WHERE target = ?1",
            rusqlite::params![slug, now_ms],
        );
    }
}

pub(crate) fn knowledge_words(knowledge_type: &str) -> &'static str {
    match knowledge_type {
        "fact" => "fact",
        "skill" => "skill",
        _ => "causal model",
    }
}

impl RecordView {
    pub(crate) fn knowledge(&self, item: &str) -> Option<&'static str> {
        self.kinds.get(item).map(|known| knowledge_words(known))
    }
}

fn view_of(map: &Map) -> RecordView {
    let items = map
        .items
        .iter()
        .map(|item| (item.id.clone(), item.title.clone()))
        .collect();
    let kinds = map
        .items
        .iter()
        .filter_map(|item| Some((item.id.clone(), map.knowledge_type(&item.id)?.to_owned())))
        .collect();
    let sections = map
        .items
        .iter()
        .map(|item| {
            let mut top = item.id.clone();
            let mut seen = BTreeSet::new();
            while let Some(parent) = map.item(&top).and_then(|i| i.parent.clone()) {
                if !seen.insert(parent.clone()) {
                    break;
                }
                top = parent;
            }
            (item.id.clone(), top)
        })
        .collect();
    let targets = map
        .targets
        .iter()
        .map(|target| {
            let next = map
                .blocks
                .get(&target.slug)
                .and_then(|blocks| blocks.iter().find(|b| b.done.is_none()));
            let scoped = map.in_scope(&target.slug);
            let topics = facts::topics(map, &target.slug);
            RecordTarget {
                slug: target.slug.clone(),
                label: target.label.clone(),
                at: target.at.clone(),
                next_minutes: next.and_then(|b| b.minutes),
                hours: target.hours,
                cut: scoped.cut.into_iter().collect(),
                scope: scoped.items.into_iter().collect(),
                shares: topics
                    .iter()
                    .map(|(id, topic)| (id.clone(), topic.share))
                    .collect(),
                beyond_forecast: topics
                    .iter()
                    .map(|(id, topic)| (id.clone(), topic.beyond))
                    .collect(),
                topics: topics
                    .into_iter()
                    .map(|(id, topic)| (id, topic.id))
                    .collect(),
                slots: facts::slots(map, &target.slug),
                rule_at: map
                    .rules
                    .iter()
                    .filter(|rule| rule.target == target.slug)
                    .map(|rule| rule.at_ms)
                    .max(),
            }
        })
        .collect();
    RecordView {
        items,
        kinds,
        sections,
        uses: map.uses.clone(),
        used_by: map.used_by.clone(),
        confusable: map.confusable.clone(),
        targets,
        retired: map.retired.clone(),
        item_kinds: map
            .items
            .iter()
            .map(|item| (item.id.clone(), item.kind.clone()))
            .collect(),
        places: map
            .items
            .iter()
            .map(|item| {
                let place = Place {
                    title: titled_once(map, item),
                    reference: item.reference.clone(),
                    parent: item.parent.clone(),
                    file: item
                        .file
                        .as_deref()
                        .and_then(|code| map.file(code))
                        .map(|file| file.path.clone()),
                    start: item.start,
                    end: item.end,
                };
                (item.id.clone(), place)
            })
            .collect(),
        course: map
            .targets
            .iter()
            .map(|target| (target.slug.clone(), course_order(map, &target.slug)))
            .collect(),
        ahead: map
            .blocks
            .iter()
            .map(|(slug, blocks)| {
                let ahead = blocks
                    .iter()
                    .filter(|block| block.done.is_none())
                    .map(|block| BlockAhead {
                        n: block.n,
                        title: block.title.clone(),
                        tasks: block.tasks.clone(),
                        sections: block.sections.clone(),
                        minutes: block.minutes,
                        paper: block.opens_with.as_deref() == Some("paper"),
                    })
                    .collect();
                (slug.clone(), ahead)
            })
            .collect(),
        tried_before: BTreeSet::new(),
        missed_before: BTreeMap::new(),
        takes: map
            .takes
            .iter()
            .map(|(task, minutes)| (task.clone(), *minutes as f64 * A_GUESS_WITH_REPAIR))
            .collect(),
    }
}

fn titled_once(map: &Map, item: &facts::Item) -> String {
    let run_together = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let named = item
        .reference
        .as_deref()
        .is_some_and(|reference| run_together(&item.title).contains(&run_together(reference)));
    if named {
        item.title.clone()
    } else {
        map.title(&item.id)
    }
}

fn course_order(map: &Map, slug: &str) -> Vec<String> {
    let scoped = map.in_scope(slug);
    let mut seen: BTreeSet<String> = scoped.items.iter().chain(&scoped.cut).cloned().collect();
    let mut order = Vec::with_capacity(scoped.items.len());
    for id in &scoped.items {
        order.push(id.clone());
        let mut under = Vec::new();
        map.descendants(id, &mut under);
        for child in under {
            let asked = map
                .item(&child)
                .is_some_and(|item| matches!(item.kind.as_str(), "form" | "bridge"));
            if asked && seen.insert(child.clone()) {
                order.push(child);
            }
        }
    }
    order
}

pub(crate) fn cut_from_lesson(
    workspace: &Workspace,
    target: &str,
    item: &str,
    reason: &str,
) -> Result<(), String> {
    let request: CourseMapRequest = serde_json::from_value(json!({
        "action": "write",
        "target": target,
        "scope": [{"ref": item, "state": "cut", "reason": reason, "confirmed": true}],
    }))
    .map_err(|e| e.to_string())?;
    handle(workspace.root(), request).map(|_| ())
}
