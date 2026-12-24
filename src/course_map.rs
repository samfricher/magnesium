mod evidence;
mod files;
mod find;
mod folder;
mod for_record;
mod headings;
mod history;
mod map;
mod pages;
mod plan;
mod request;
mod scope;
mod store;
mod views;
mod write;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::record::PlanEvidence;
use crate::workspace::{Workspace, source_index_path};
use evidence::Evidence;
pub(crate) use find::{found_on_the_map, nearest_items};
#[cfg(test)]
pub(crate) use for_record::{BlockAhead, Place, PlanBlock};
pub(crate) use for_record::{
    Plan, PlanFacts, RecordTarget, RecordView, cut_from_lesson, names_items, record_view,
};
pub(crate) use map::Map;
use map::{ScopeRow, Target};
pub(crate) use pages::when;
use plan::Standing;
pub(crate) use request::CourseMapRequest;
use request::MapAction;
use rusqlite::Connection;
pub(crate) use scope::{Scoped, Slot};
pub(crate) use store::check;
use store::fail;
use write::{Report, Writing, date_in, valid_slug};

const TOPICS_LISTED: usize = 40;
const A_GUESS_WITH_REPAIR: f64 = 1.5;

fn today() -> NaiveDate {
    crate::study_day::now().date_naive()
}

fn now_ms() -> i64 {
    crate::study_day::now_ms()
}

fn day(ms: i64) -> String {
    crate::study_day::local_day(ms).to_string()
}

fn tenth(number: f64) -> f64 {
    (number * 10.0).round() / 10.0
}

pub(crate) fn days_left(at: Option<&str>, today: NaiveDate) -> Option<i64> {
    let date = date_in(at?)?;
    Some((date - today).num_days())
}

fn without_nulls(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.retain(|_, value| !value.is_null());
    }
    value
}

fn workspace_at(cwd: &Path) -> Result<Workspace, String> {
    Workspace::discover(cwd)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no Magnesium study folder here; run `magnesium init` first".to_owned())
}

fn unconfirmed<'a>(scoped: &Scoped<'a>) -> impl Iterator<Item = &'a ScopeRow> {
    let map = scoped.map;
    scoped.cuts().filter(|cut| {
        let file = map.file(&cut.r#ref);
        !cut.confirmed && !file.is_some_and(|file| folder::is_a_page_of(map, &file.path))
    })
}

fn in_group<K: PartialEq, V: Default>(groups: &mut Vec<(K, V)>, key: K) -> &mut V {
    let at = groups.iter().position(|(known, _)| *known == key);
    let at = at.unwrap_or_else(|| {
        groups.push((key, V::default()));
        groups.len() - 1
    });
    &mut groups[at].1
}

fn cuts_not_agreed<'a>(scoped: &Scoped<'a>) -> Vec<(&'a str, (usize, Vec<String>))> {
    let map = scoped.map;
    let mut groups: Vec<(&str, (usize, Vec<String>))> = Vec::new();
    for row in unconfirmed(scoped) {
        let reason = row.reason.as_deref().unwrap_or_default();
        let (cuts, takes_out) = in_group(&mut groups, reason);
        *cuts += 1;
        let titles = map.takes_out(&row.r#ref);
        if !titles.is_empty() && takes_out.len() < TOPICS_LISTED {
            let path = map.file(&row.r#ref).map(|file| file.path.clone());
            let name = path.unwrap_or_else(|| map.title(&row.r#ref));
            takes_out.push(format!("{name}: {}", titles.join("; ")));
        }
    }
    groups
}

struct Open<'a> {
    workspace: &'a Workspace,
    index: PathBuf,
    conn: Connection,
    map: Map,
    view: RecordView,
    marks: PlanEvidence,
}

impl<'a> Open<'a> {
    fn new(workspace: &'a Workspace, conn: Connection, map: Map) -> Self {
        Self {
            workspace,
            index: source_index_path(workspace.root()),
            view: RecordView::of(&map),
            marks: crate::record::plan_evidence(workspace).unwrap_or_default(),
            conn,
            map,
        }
    }

    fn existing(workspace: &'a Workspace) -> Result<Option<Self>, String> {
        let found = store::load(workspace)?;
        Ok(found.map(|(conn, map)| Self::new(workspace, conn, map)))
    }

    fn evidence(&self, target: Option<&str>) -> Evidence<'_> {
        let view = Some(&self.view);
        let record = crate::record::evidence(self.workspace, view, target, now_ms());
        Evidence {
            record: record.unwrap_or_default(),
            ..Evidence::of_marks(&self.map, &self.marks)
        }
    }

    fn earlier_values(&self, slug: &str) -> Vec<Value> {
        history::earlier_values(&self.conn, slug)
    }
}

pub(crate) fn handle(cwd: &Path, mut request: CourseMapRequest) -> Result<Value, String> {
    let workspace = workspace_at(cwd)?;
    let noted = crate::problems::note(
        &workspace,
        crate::problems::Sender::Planner,
        request.problem.take().as_deref(),
        now_ms(),
    );
    let mut value = act(&workspace, &request)?;
    if let Err(why) = noted {
        value["problem_not_kept"] = json!(why);
    }
    Ok(value)
}

fn act(workspace: &Workspace, request: &CourseMapRequest) -> Result<Value, String> {
    let slug = request.target.as_deref();
    match request.action {
        MapAction::Inventory => folder::inventory(workspace, request.path_prefix.as_deref()),
        MapAction::AddFiles if request.files.is_empty() => {
            Err("add_files needs files: [{\"path\": \"...\"}]".into())
        }
        MapAction::AddFiles | MapAction::Write => write(workspace, request),
        MapAction::Read => {
            let Some(open) = Open::existing(workspace)? else {
                return Ok(
                    json!({"map": "none", "note": "No course map yet. A planning run builds it: inventory the folder, add the files in scope, then write items, links, scope and the schedule."}),
                );
            };
            let evidence = &open.evidence(slug);
            if let Some(item) = &request.item {
                return views::item_view(evidence, item, slug);
            }
            if let Some(file) = &request.file {
                return views::file_view(evidence, &open.index, file);
            }
            Ok(match slug {
                Some(slug) => views::target_view(&open, evidence, &valid_slug(slug)?, false),
                None => views::overview(evidence),
            })
        }
        MapAction::Reach => {
            let open = Open::existing(workspace)?.ok_or("no course map yet")?;
            views::reach(&open.evidence(slug), slug, &request.candidates)
        }
    }
}

fn write(workspace: &Workspace, request: &CourseMapRequest) -> Result<Value, String> {
    let mut conn = store::open(workspace)?;
    let now_ms = now_ms();
    let marks = crate::record::plan_evidence(workspace).unwrap_or_default();
    let tx = store::begin(&mut conn)?;
    let mut writing = Writing {
        map: Map::load(&tx).map_err(fail)?,
        root: workspace.root(),
        index: source_index_path(workspace.root()),
        marks: &marks,
        now_ms,
        report: Report::default(),
    };
    writing.apply(request)?;
    let Writing {
        mut map, report, ..
    } = writing;
    map.arrange();
    map.revision += 1;
    map.save(&tx).map_err(fail)?;
    history::keep(&tx, workspace.rollover().hour(), now_ms)?;
    let removed = report.removed.iter().map(|(id, _)| id.clone());
    let ((), told) = crate::record::off_the_map(
        workspace,
        &removed.collect::<Vec<_>>(),
        &report.moved,
        now_ms,
        || tx.commit().map_err(fail),
    )?;

    let open = Open::new(workspace, conn, map);
    let (pages, problems) = pages::write_pages(&open);
    let mut value = report.to_json(open.map.revision);
    value["pages"] = json!(pages);
    if !problems.is_empty() {
        value["page_warnings"] = json!(problems);
    }
    if !told.is_empty() {
        let row = |removal: &crate::record::Removal| {
            let gone = report.removed.iter().find(|(id, _)| *id == removal.item);
            without_nulls(json!({
                "id": removal.item,
                "answers": removal.answers,
                "title": gone.map(|(_, title)| title),
                "moved_to": removal.moved_to,
                "left_the_schedule": removal.moved_to.is_none().then_some(true),
            }))
        };
        value["removed_with_answers"] = told.iter().map(row).collect();
        value["removed_note"] = json!(
            "Their answers stay in the record. Those with moved_to now count for that item; the rest are no longer asked. If one was merged into or renamed as another item, write move_items: {\"<its id>\": \"<the item it became>\"}."
        );
    }
    if let Some(slug) = &request.target {
        let slug = valid_slug(slug)?;
        let evidence = open.evidence(Some(&slug));
        let nothing = Target::default();
        let target = open.map.target(&slug).unwrap_or(&nothing);
        let standing = Standing::new(&evidence, target);
        value["coverage"] = views::target_counts(&standing);
        if request.blocks.is_some() {
            let missing = standing.forms().missing().into_iter();
            let checks = json!({
                "forms_with_no_task": views::some(missing),
                "left_out": views::left_out(&standing, &report.owed_and_removed),
            });
            views::add(&mut value, without_nulls(checks));
        }
    }
    Ok(value)
}

pub(crate) fn current(workspace: &Workspace) -> Result<Option<Map>, String> {
    Ok(store::load(workspace)?.map(|(_, map)| map))
}

pub(crate) fn facts_changed_since(workspace: &Workspace, since_ms: i64) -> Vec<Value> {
    let conn = store::existing(workspace).ok().flatten();
    conn.map_or_else(Vec::new, |conn| history::changed_since(&conn, since_ms))
}

pub(crate) fn notice_clause(workspace: &Workspace) -> Option<String> {
    let open = Open::existing(workspace).ok()??;
    let today = today();
    let scoped = open.map.targets.iter().filter(|t| !t.scope.is_empty());
    let target = scoped.min_by_key(|target| match days_left(target.at.as_deref(), today) {
        Some(days) if days >= 0 => days,
        Some(_) => i64::MAX - 1,
        None => i64::MAX,
    })?;
    let evidence = open.evidence(Some(&target.slug));
    let counts = views::target_counts(&Standing::new(&evidence, target));
    Some(format!(
        " Course map, {}: {} items in scope, {} never asked, {} asked by no planned task, {} due.",
        target.slug,
        counts["items"],
        counts["never_asked"],
        counts["asked_by_no_planned_task"],
        counts["due"]
    ))
}

pub(crate) fn print_map(
    target: Option<&str>,
    as_of: Option<&str>,
    as_json: bool,
    rewrite: bool,
) -> ExitCode {
    let cwd = std::env::current_dir().map_err(|e| e.to_string());
    let value = cwd.and_then(|cwd| told(&workspace_at(&cwd)?, target, as_of, rewrite));
    match value {
        Ok(value) if as_json => {
            let text = serde_json::to_string_pretty(&value).unwrap_or_default();
            println!("{text}");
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

fn told(
    workspace: &Workspace,
    target: Option<&str>,
    as_of: Option<&str>,
    rewrite: bool,
) -> Result<Value, String> {
    let Some(open) = Open::existing(workspace)? else {
        let marks = PlanEvidence::default();
        let map = Map::default();
        let record = crate::record::evidence(workspace, None, None, now_ms());
        let evidence = Evidence {
            record: record.unwrap_or_default(),
            ..Evidence::of_marks(&map, &marks)
        };
        return Ok(json!({"map": "none", "noticed_beside": views::noticed_beside(&evidence)}));
    };
    let slug = target.map(valid_slug).transpose();
    if let Some(text) = as_of {
        let at = chrono::DateTime::parse_from_rfc3339(text)
            .map_err(|e| format!("--as-of {text}: {e}"))?;
        let mut facts = history::as_of(&open.conn, at.timestamp_millis())?;
        if let Some(slug) = slug? {
            facts.retain(|fact| fact["target"] == *slug || fact["target"] == history::FOLDER);
        }
        return Ok(json!({"as_of": text, "facts": facts}));
    }
    if rewrite && let Some(problem) = pages::write_pages(&open).1.into_iter().next() {
        return Err(problem);
    }
    let evidence = &open.evidence(target);
    if let Some(slug) = slug? {
        return Ok(views::target_view(&open, evidence, &slug, true));
    }
    let mut value = views::overview(evidence);
    if open.map.targets.is_empty() {
        value["noticed_beside"] = views::noticed_beside(evidence);
    }
    Ok(value)
}

fn text_view(value: &Value) -> String {
    let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let each = |list: &Value, line: &dyn Fn(&Value) -> String| -> String {
        list.as_array().into_iter().flatten().map(line).collect()
    };
    if value["map"] == "none" {
        return "No course map in this folder yet.\n".into();
    }
    if value["facts"].is_array() {
        let as_of = word(&value["as_of"]);
        let lines = each(&value["facts"], &|fact| {
            let named = [word(&fact["target"]), word(&fact["fact"])].join(" ");
            let (named, was) = (named.trim_start(), word(&fact["value"]));
            let until = fact["until"].as_str().map(|day| format!(", changed {day}"));
            let (from, until) = (word(&fact["from"]), until.unwrap_or_default());
            format!("  {named}: {was} (from {from}{until})\n")
        });
        if lines.is_empty() {
            return format!("Nothing on the map had been written down by {as_of}.\n");
        }
        return format!("The map as it stood at {as_of}\n{lines}");
    }
    let counts = |value: &Value| {
        let coverage = &value["coverage"];
        format!(
            "{}: {} items in scope, {} never asked, {} asked by no planned task",
            word(&value["label"]),
            coverage["items"],
            coverage["never_asked"],
            coverage["asked_by_no_planned_task"]
        )
    };
    if value["targets"].is_array() {
        let targets = each(&value["targets"], &|target| counts(target) + ".\n");
        return format!(
            "Course map: {} files, {} items, {} use links.\n{targets}",
            value["files_on_map"], value["items"], value["links"]
        );
    }
    let files = each(&value["files"], &|file| {
        let name = file["file"].as_str().or(file["title"].as_str());
        let (name, items) = (name.unwrap_or_default(), &file["items"]);
        match items.as_u64() {
            Some(0) => String::new(),
            _ => format!(
                "  {name}: {items} items, {} never asked\n",
                file["never_asked"]
            ),
        }
    });
    let cut = &value["coverage"]["cut"];
    format!("{}, {cut} cut.\n{files}", counts(value))
}
