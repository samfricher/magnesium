use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::evidence::Evidence;
use super::map::{Block, Carry, Done, Item, Map, Origin, Placed, ScopeRow, relink};
use super::plan::{Standing, words};
use super::request::{
    BlockDone, BlockWrite, CarryWrite, CourseMapRequest, ForecastWrite, ItemKind, ItemWrite,
    LinkWrite, Quote, ScopeState, ScopeWrite, SlotWrite, TargetFacts,
};
use super::scope::Scoped;
use crate::record::store::open_read;
use crate::record::{PlanEvidence, day_in};
use crate::sql::Sql;
use crate::workspace::Workspace;

pub(crate) const MAX_TITLE: usize = 200;
const MAX_NOTE: usize = 600;

pub(crate) struct Writing<'a> {
    pub(crate) map: Map,
    pub(crate) workspace: &'a Workspace,
    pub(crate) root: &'a Path,
    pub(crate) index: PathBuf,
    pub(crate) marks: &'a PlanEvidence,
    pub(crate) now_ms: i64,
    pub(crate) report: Report,
    pub(crate) at: String,
    pub(crate) faults: Vec<Fault>,
}

#[derive(PartialEq)]
pub(crate) struct Fault {
    pub(crate) at: String,
    pub(crate) why: String,
    pub(crate) wrong: Option<String>,
    pub(crate) meant: Option<String>,
}

#[derive(Default)]
pub(crate) struct Report {
    told: serde_json::Map<String, Value>,
    pub(crate) removed: Vec<(String, String)>,
    pub(crate) moved: Vec<(String, String)>,
}

impl Report {
    fn count(&mut self, what: &str, more: usize) {
        let so_far = self.told.get(what).and_then(Value::as_u64);
        let total = so_far.unwrap_or(0) + more as u64;
        self.told.insert(what.to_owned(), json!(total));
    }

    pub(crate) fn list(&mut self, what: &str, one: impl Into<Value>) {
        let list = self.told.entry(what).or_insert_with(|| json!([]));
        if let Some(list) = list.as_array_mut() {
            list.push(one.into());
        }
    }

    pub(crate) fn to_json(&self, revision: i64) -> Value {
        let mut value = json!(self.told);
        value["revision"] = json!(revision);
        if let Some(tasks) = self.told.get("rolled_forward") {
            value["rolled_forward"] = json!({
                "tasks": tasks,
                "note": "These tasks were in a block that is now closed and were never answered, so they moved, with their minutes, to the front of the block named here. Set them there first. If one was answered under another name, say so with move_items: {that name: the task}, and its answers count for the task.",
            });
        }
        value
    }
}

pub(crate) fn clean_text(text: &str, limit: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(limit).collect()
}

fn cleaned(text: Option<&str>, limit: usize) -> Option<String> {
    let text = clean_text(text?, limit);
    (!text.is_empty()).then_some(text)
}

fn valid_ref(text: &str) -> Result<String, String> {
    let cleaned = text.trim().to_lowercase().replace(' ', "");
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-';
    if cleaned.is_empty()
        || cleaned.len() > 24
        || !cleaned.chars().all(plain)
        || cleaned.starts_with('.')
        || cleaned.ends_with('.')
    {
        return Err(format!(
            "ref {text:?} must be up to 24 letters, digits, dots or hyphens, such as 6.63 or q2"
        ));
    }
    Ok(cleaned)
}

fn valid_day(text: &str) -> Result<String, String> {
    let day = day_in(text).map(|day| day.to_string());
    day.ok_or_else(|| format!("done {text:?} must be a date as YYYY-MM-DD"))
}

fn paper_marks(marks: Option<f64>, kind: ItemKind) -> Result<Option<f64>, String> {
    match marks {
        Some(_) if kind != ItemKind::Question => {
            Err("marks are for a question of an earlier test: kind question".into())
        }
        Some(marks) if !marks.is_finite() || marks < 0.0 => {
            Err("marks must be zero or more".into())
        }
        marks => Ok(marks),
    }
}

fn anchors(start: Option<u32>, end: Option<u32>) -> Result<(Option<u32>, Option<u32>), String> {
    match (start, end) {
        (Some(0), _) => Err("anchor_start counts from 1".into()),
        (Some(start), Some(end)) if end < start => Err("anchor_end is before anchor_start".into()),
        (None, Some(_)) => Err("anchor_end needs anchor_start".into()),
        (start, end) => Ok((start, end.or(start))),
    }
}

const FORM_NEEDS_ITS_IDEA: &str = "a form needs parent: the idea it is one way of asking";

impl Writing<'_> {
    pub(crate) fn apply(&mut self, request: &CourseMapRequest) -> Result<(), String> {
        let slug = request.target.clone();
        let revision = self.map.revision;
        if let Some(base) = request.base_revision.filter(|base| *base != revision) {
            return Err(format!(
                "conflict: the map is at revision {revision}, not {base}; read it again and write your change on top of it"
            ));
        }
        let needs_target = request.facts.is_some()
            || !request.scope.is_empty()
            || request.blocks.is_some()
            || request.forecast.is_some()
            || !request.blocks_done.is_empty()
            || request.carried.is_some();
        if needs_target && slug.is_none() {
            return Err("facts, scope, forecast, blocks and carried need target".into());
        }
        let slug = slug.unwrap_or_default();
        let owed = self.questions_owed(&slug);
        if let Some(facts) = &request.facts {
            self.at = "facts".to_owned();
            let set = self.set_facts(&slug, facts);
            self.or_fault(set);
        }
        self.each("files", &request.files, |on, file| {
            on.add_file(&file.path, file.code.as_deref()).map(drop)
        });
        self.each("items", &request.items, |on, item| match &item.id {
            Some(id) => on.change_item(id, item),
            None => on.add_item(item),
        });
        self.map.arrange();
        self.each("remove_items", &request.remove_items, |on, id| {
            on.remove_item(id)
        });
        for (from, to) in &request.move_items {
            self.at = format!("move_items[{from}]");
            let moved = self.move_item(from, to).map(Some);
            let moved = self.or_fault(moved);
            self.report.moved.extend(moved);
        }
        self.move_in_forecasts();
        self.each("links", &request.links, |on, link| {
            on.link(link, true);
            Ok(())
        });
        self.each("unlink", &request.unlink, |on, link| {
            on.link(link, false);
            Ok(())
        });
        self.each("scope", &request.scope, |on, row| on.set_scope(&slug, row));
        self.map.arrange();
        if let Some(blocks) = &request.blocks {
            self.set_blocks(&slug, blocks);
            self.report.count("blocks", blocks.len());
        }
        if self.faults.is_empty() {
            for n in 1..=request.blocks.as_ref().map_or(0, Vec::len) as i64 {
                self.roll_forward(&slug, n);
            }
            self.each("blocks_done", &request.blocks_done, |on, done| {
                on.close_block(&slug, done)
            });
            self.warn_of_dropped(&slug, &owed);
        }
        if let Some(forecast) = &request.forecast {
            self.set_forecast(&slug, forecast);
            self.report.count("forecast_slots", forecast.slots.len());
        }
        if let Some(carried) = &request.carried {
            self.set_carried(&slug, carried);
            self.report.count("carried", carried.len());
        }
        Ok(())
    }

    fn each<T>(
        &mut self,
        what: &str,
        list: &[T],
        write: impl Fn(&mut Self, &T) -> Result<(), String>,
    ) {
        for (n, one) in list.iter().enumerate() {
            self.at = format!("{what}[{n}]");
            let written = write(self, one);
            self.or_fault(written);
        }
    }

    fn or_fault<T: Default>(&mut self, found: Result<T, String>) -> T {
        found.unwrap_or_else(|why| {
            self.fault(why, None, None);
            T::default()
        })
    }

    fn fault(&mut self, why: String, wrong: Option<String>, meant: Option<String>) {
        let at = self.at.clone();
        let fault = Fault {
            at,
            why,
            wrong,
            meant,
        };
        if !self.faults.contains(&fault) {
            self.faults.push(fault);
        }
    }

    fn named(&mut self, id: &str) -> String {
        self.need_item(id).unwrap_or_else(|why| {
            let id = id.trim().to_lowercase();
            let meant = self.meant(&id);
            self.fault(why, Some(id.clone()), meant.clone());
            meant.unwrap_or(id)
        })
    }

    fn meant(&self, id: &str) -> Option<String> {
        let (first, reference) = id.split_once('.')?;
        let named = |item: &&Item| {
            let place = item.file.as_deref().or(item.id.split('.').next());
            item.r#ref.as_deref() == Some(reference) && place == Some(first)
        };
        let mut alike = self.map.items.iter().filter(named);
        match (alike.next(), alike.next()) {
            (Some(only), None) => Some(only.id.clone()),
            (Some(_), Some(_)) => None,
            _ => {
                let (above, last) = id.rsplit_once('.')?;
                let whole = format!("{}.{last}", self.meant(above)?);
                self.map.item(&whole).map(|item| item.id.clone())
            }
        }
    }

    fn need_item(&self, id: &str) -> Result<String, String> {
        let id = id.trim().to_lowercase();
        match self.map.item(&id) {
            Some(_) => Ok(id),
            None => Err(format!("no item {id:?} on the map")),
        }
    }

    fn all_named(&mut self, list: &[String]) -> Vec<String> {
        let mut ids = Vec::new();
        for id in list {
            let id = self.named(id);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    fn need_file(&mut self, reference: &str) -> Result<String, String> {
        match self.map.file_by_ref(reference) {
            Some(file) => Ok(file.code.clone()),
            None => self.add_file(reference, None),
        }
    }

    fn add_item(&mut self, item: &ItemWrite) -> Result<(), String> {
        let kind = item.kind.map(Some).ok_or("a new item needs kind: section, idea, form, bridge, exercise, question, example, reading, foundation or task".to_owned());
        let kind = self.or_fault(kind).unwrap_or(ItemKind::Question);
        let title = cleaned(item.title.as_deref(), MAX_TITLE);
        let title = self.or_fault(title.ok_or("a new item needs a title".to_owned()));
        let parent = item.parent.as_deref().map(|parent| self.named(parent));
        if kind == ItemKind::Form && parent.is_none() {
            self.or_fault(Err::<(), _>(FORM_NEEDS_ITS_IDEA.into()));
        }
        let file = match item.file.as_deref() {
            Some(reference) => Some(self.need_file(reference)?),
            None => parent
                .as_deref()
                .and_then(|parent| self.map.item(parent)?.file.clone()),
        };
        let base = match (parent.as_ref().or(file.as_ref()), kind) {
            (Some(base), _) => base,
            (None, ItemKind::Task) => "task",
            (None, ItemKind::Foundation) => "found",
            (None, ItemKind::Bridge) => "bridge",
            _ => "outline",
        };
        let reference = item.r#ref.as_deref().map(valid_ref).transpose()?;
        let id = match &reference {
            Some(reference) => format!("{base}.{reference}"),
            None => self.next_child(base),
        };
        if self.map.item(&id).is_some() {
            return Err(format!(
                "item {id:?} is already on the map; give its id to change it"
            ));
        }
        if self.map.id_taken(&id) {
            self.or_fault(Err::<(), _>(format!(
                "item {id:?} was on the map before and was removed; its answers stay with it, so give the new item another ref"
            )));
        }
        let parent = parent.filter(|parent| self.map.item(parent).is_some());
        let given = self.or_fault(anchors(item.anchor_start, item.anchor_end));
        let whole = parent.as_deref().and_then(|parent| self.map.item(parent));
        let whole = whole
            .filter(|whole| item.file.is_none() && given.0.is_none() && whole.kind.is_problem());
        let (anchor_start, anchor_end) =
            whole.map_or(given, |whole| (whole.anchor_start, whole.anchor_end));
        let marks = self.or_fault(paper_marks(item.marks, kind));
        let position = self.make_room(file.as_deref(), parent.as_deref());
        let added = json!({"id": id, "title": title});
        self.report.list("items_added", added);
        self.map.add(Item {
            id,
            file,
            parent,
            kind,
            origin: Origin::Read,
            title,
            r#ref: reference,
            knowledge_type: item.knowledge_type,
            note: cleaned(item.note.as_deref(), MAX_NOTE),
            anchor_start,
            anchor_end,
            position,
            marks,
        });
        Ok(())
    }

    fn next_child(&self, base: &str) -> String {
        let number = |id: &str| {
            id.strip_prefix(base)?
                .strip_prefix('.')?
                .parse::<u32>()
                .ok()
        };
        let on_the_map = self.map.items.iter().map(|item| &item.id);
        let used = on_the_map.chain(&self.map.retired);
        let highest = used.filter_map(|id| number(id)).max().unwrap_or(0);
        format!("{base}.{}", highest + 1)
    }

    fn make_room(&mut self, file: Option<&str>, parent: Option<&str>) -> i64 {
        let map = &mut self.map;
        let place = |id: &&str| map.item(id).map(|item| item.position);
        let after = parent.and_then(|parent| {
            let under = map.under(parent);
            let last = under[1..].iter().filter_map(place).max();
            last.or_else(|| place(&parent))
        });
        let beside = map.items.iter_mut();
        let beside = beside.filter(|item| item.file.as_deref() == file);
        let Some(after) = after else {
            return beside.map(|item| item.position).max().unwrap_or(0) + 1;
        };
        for item in beside.filter(|item| item.position > after) {
            item.position += 1;
        }
        after + 1
    }

    fn record(&self) -> Result<Option<rusqlite::Connection>, String> {
        Ok(open_read(self.workspace)?)
    }

    fn change_item(&mut self, id: &str, write: &ItemWrite) -> Result<(), String> {
        let id = self.named(id);
        if self.map.item(&id).is_none() {
            return Ok(());
        }
        let title = cleaned(write.title.as_deref(), MAX_TITLE);
        let renamed = title.as_ref().and_then(|title| {
            let item = self.map.item(&id)?;
            (*title != item.title).then_some(item.origin)
        });
        if renamed == Some(Origin::Extracted) {
            return Err(format!(
                "{id} takes its title from the file's own heading; add an item inside it instead"
            ));
        }
        if renamed.is_some()
            && let Some(conn) = self.record()?
            && crate::record::has_answers(&conn, &id)?
        {
            return Err(format!(
                "{id} already has answers recorded against it, so its title stays; add a new item for the new meaning"
            ));
        }
        self.stays_as_named(&id, write)?;
        if let Some(reference) = &write.file {
            self.stand_in_file(&id, reference)?;
        }
        let item = self.map.item_mut(&id).expect("needed above");
        item.kind = write.kind.unwrap_or(item.kind);
        item.knowledge_type = write.knowledge_type.or(item.knowledge_type);
        item.title = title.unwrap_or_else(|| item.title.clone());
        if write.note.is_some() {
            item.note = cleaned(write.note.as_deref(), MAX_NOTE);
        }
        if write.marks.is_some() {
            item.marks = paper_marks(write.marks, item.kind)?;
        }
        if write.anchor_start.is_some() || write.anchor_end.is_some() {
            (item.anchor_start, item.anchor_end) = anchors(write.anchor_start, write.anchor_end)?;
        }
        if let Some(parent) = &write.parent {
            let parent = self.named(parent);
            if self.map.item(&parent).is_none() {
                return Ok(());
            }
            if parent == id || self.map.above(&parent).contains(&&*id) {
                return Err(format!("{parent} is inside {id}, so it cannot hold it"));
            }
            if let Some(item) = self.map.item_mut(&id) {
                item.parent = Some(parent);
            }
            self.map.arrange();
        }
        let alone = |item: &Item| item.kind == ItemKind::Form && item.parent.is_none();
        if self.map.item(&id).is_some_and(alone) {
            return Err(FORM_NEEDS_ITS_IDEA.into());
        }
        self.report.count("items_changed", 1);
        Ok(())
    }

    fn stays_as_named(&self, id: &str, write: &ItemWrite) -> Result<(), String> {
        let item = self.map.item(id).expect("needed by its caller");
        let reference = write.r#ref.as_deref().map(valid_ref).transpose()?;
        if reference.is_some() && reference != item.r#ref {
            return Err(format!(
                "ref is part of the id {id}, so it stays; to change it, add a new item, remove {id} and name both in move_items"
            ));
        }
        Ok(())
    }

    fn stand_in_file(&mut self, id: &str, reference: &str) -> Result<(), String> {
        let code = self.need_file(reference)?;
        let item = self.map.item(id);
        let moves = item.is_some_and(|item| item.file.as_ref() != Some(&code));
        if moves && item.is_some_and(|item| item.origin == Origin::Extracted) {
            return Err(format!(
                "{id} is a heading of its own file, so it cannot stand in another"
            ));
        }
        if moves {
            let position = self.make_room(Some(&code), None);
            if let Some(item) = self.map.item_mut(id) {
                item.file = Some(code);
                item.position = position;
                (item.anchor_start, item.anchor_end) = (None, None);
            }
        }
        Ok(())
    }

    fn remove_item(&mut self, id: &str) -> Result<(), String> {
        let id = self.need_item(id)?;
        let under = self.map.under(&id).into_iter();
        let titled = |id: &str| Some((id.to_owned(), self.map.item(id)?.title.clone()));
        let gone = under.filter_map(titled).collect::<Vec<_>>();
        self.map
            .drop_items(&gone.iter().map(|(id, _)| id.clone()).collect());
        self.report.count("items_removed", gone.len());
        self.report.removed.extend(gone);
        Ok(())
    }

    fn move_item(&self, from: &str, to: &str) -> Result<(String, String), String> {
        let from = from.trim().to_lowercase();
        let to = to.trim().to_lowercase();
        if self.map.item(&from).is_some() {
            return Err(format!(
                "{from} is still on the map; name it in remove_items too, or move only an id removed from the map"
            ));
        }
        let answered = "SELECT item FROM answer_items WHERE lower(item) = ?1
             UNION ALL SELECT ref FROM answers WHERE lower(ref) = ?1
             UNION ALL SELECT k.ref FROM tasks k JOIN answers a ON a.task_no = k.task_no
                        WHERE lower(k.ref) = ?1
             LIMIT 1";
        let from = if self.map.retired.contains(&from) {
            from
        } else {
            let conn = self.record()?;
            let found = conn.and_then(|conn| conn.value(answered, [&from]).ok());
            found.ok_or_else(|| {
                format!("{from} was never on the map and the record has no answers on it")
            })?
        };
        if self.map.item(&to).is_none() {
            return Err(format!(
                "{to} is not on the map after this write; move into an item that stays"
            ));
        }
        Ok((from, to))
    }

    fn move_in_forecasts(&mut self) {
        let moved = &self.report.moved;
        let targets = self.map.targets.iter_mut();
        for slot in targets.flat_map(|target| &mut target.forecast.slots) {
            let mut items = Vec::new();
            for item in &slot.items {
                let follow = |at, (from, to)| if from == at { to } else { at };
                let now = moved.iter().map(|(from, to)| (from, to)).fold(item, follow);
                if !items.contains(now) {
                    items.push(now.clone());
                }
            }
            slot.items = items;
        }
    }

    fn link(&mut self, write: &LinkWrite, add: bool) {
        let item = self.named(&write.item);
        for used in &write.uses {
            let (item, used) = (item.clone(), self.named(used));
            if used != item && relink(&mut self.map.uses, item, used, add) {
                let what = ["links_removed", "links_added"][usize::from(add)];
                self.report.count(what, 1);
            }
        }
        for other in &write.confusable_with {
            let (item, other) = (item.clone(), self.named(other));
            let alike = &mut self.map.confusable;
            if other != item && relink(alike, item.clone(), other.clone(), add) {
                relink(alike, other, item, add);
                let what = ["confusable_removed", "confusable_added"][usize::from(add)];
                self.report.count(what, 1);
            }
        }
    }

    fn set_facts(&mut self, slug: &str, facts: &TargetFacts) -> Result<(), String> {
        let text = |value: &Option<String>| value.as_deref().map(|v| clean_text(v, MAX_NOTE));
        let at = text(&facts.at);
        if let Some(at) = at.as_deref().filter(|at| !at.is_empty())
            && day_in(at).is_none()
        {
            return Err(format!("at {at:?} must start with the date as YYYY-MM-DD"));
        }
        if facts.hours.is_some_and(|h| !h.is_finite() || h < 0.0) {
            return Err("hours must be a positive number".into());
        }
        let said = facts.hours_said.as_deref().unwrap_or("").trim();
        if facts.hours.is_some() && said.is_empty() {
            return Err("hours come only from the learner: quote their words about the time they have in hours_said, such as \"about two hours a night\". When they gave none, leave hours out: read gives hours_default, one hour a day, and time_check holds the plan to it. An assumption is not their words.".into());
        }
        let target = self.map.target_mut(slug);
        let label = text(&facts.label).filter(|label| !label.is_empty());
        target.label = label.unwrap_or_else(|| target.label.clone());
        if let Some(at) = at {
            target.at = Some(at).filter(|at| !at.is_empty());
        }
        target.hours = facts.hours.or(target.hours);
        target.length_minutes = facts.length_minutes.or(target.length_minutes);
        target.aids = text(&facts.aids).or(target.aids.take());
        target.goal = text(&facts.goal).or(target.goal.take());
        if let Some(words) = &facts.words {
            let quote = |said: &Quote| Quote {
                quote: clean_text(&said.quote, 1200),
                source: said.source.as_deref().map(|s| clean_text(s, MAX_TITLE)),
                date: said.date.as_deref().map(|d| clean_text(d, 40)),
            };
            target.words = words.iter().map(quote).collect();
        }
        if let Some(sessions) = &facts.sessions {
            let lines = sessions.iter().map(|line| cleaned(Some(line), MAX_NOTE));
            target.sessions = lines.flatten().collect();
        }
        Ok(())
    }

    fn scope_refs(&mut self, reference: &str) -> Result<Vec<String>, String> {
        let reference = reference.trim();
        if reference.ends_with('/') || reference == "." {
            return self.add_folder(reference);
        }
        if let Ok(id) = self.need_item(reference) {
            return Ok(vec![id]);
        }
        if let Some(file) = self.map.file_by_ref(reference) {
            return Ok(vec![file.code.clone()]);
        }
        if reference.contains('/') || reference.contains('.') && self.root.join(reference).is_file()
        {
            return Ok(vec![self.add_file(reference, None)?]);
        }
        if self.meant(&reference.to_lowercase()).is_some() {
            return Ok(vec![self.named(reference)]);
        }
        Err(format!(
            "{reference:?} is not an item id, a file on the map, a file path or a folder ending in /"
        ))
    }

    fn set_scope(&mut self, slug: &str, row: &ScopeWrite) -> Result<(), String> {
        self.map.target_mut(slug);
        for mut reference in self.scope_refs(&row.r#ref)? {
            if row.state == ScopeState::In
                && let Some((copy, original)) = self.sectioned_copy(&reference)?
            {
                reference = self.add_file(&copy, None)?;
                self.report.list("warnings", format!(
                    "{original} has no section titles the runtime could read, and {copy} beside it does: {copy} is in scope in its place"
                ));
            }
            let scope = &mut self.map.target_mut(slug).scope;
            let at = scope.iter().position(|kept| kept.r#ref == reference);
            let earlier = at.map(|at| &mut scope[at].placed);
            let placed = match (row.state, earlier) {
                (ScopeState::Confirm, Some(Placed::Cut { agreed, .. })) => {
                    *agreed = true;
                    None
                }
                (ScopeState::Confirm, _) => {
                    return Err(format!("{reference} has no cut to confirm for {slug}"));
                }
                (ScopeState::Cut, earlier) => {
                    let reason = cleaned(row.reason.as_deref(), MAX_NOTE)
                        .ok_or("a cut needs reason: what is cut, by its content, and why")?;
                    let agreed = row.confirmed.unwrap_or(false);
                    let cut = Placed::Cut { reason, agreed };
                    match earlier {
                        Some(earlier) => {
                            *earlier = cut;
                            None
                        }
                        None => Some(cut),
                    }
                }
                (ScopeState::In | ScopeState::Clear, _) => {
                    scope.retain(|kept| kept.r#ref != reference);
                    (row.state == ScopeState::In).then_some(Placed::In)
                }
            };
            scope.extend(placed.map(|placed| ScopeRow {
                r#ref: reference,
                placed,
            }));
            self.report.count("scope_rows", 1);
        }
        Ok(())
    }

    fn block(&mut self, n: i64, write: &BlockWrite) -> Result<Block, String> {
        let title = cleaned(Some(&write.title), MAX_TITLE)
            .ok_or_else(|| format!("block {n} needs a title"))?;
        let tasks = self.all_named(&write.tasks);
        if !write.takes.is_empty() && write.takes.len() != write.tasks.len() {
            return Err(format!(
                "block {n} has {} tasks and {} takes: give one number of minutes for each task, in the same order",
                write.tasks.len(),
                write.takes.len()
            ));
        }
        for (task, minutes) in write.tasks.iter().zip(&write.takes) {
            let task = self.named(task);
            self.map.takes.insert(task, (*minutes).max(1));
        }
        let done = write.done.as_deref().map(valid_day).transpose()?;
        Ok(Block {
            n,
            title,
            sections: self.all_named(&write.sections),
            tasks,
            minutes: write.minutes.map(i64::from),
            opens_with: write.opens_with,
            note: write.note.as_deref().map(|note| clean_text(note, MAX_NOTE)),
            done: done.map(|day| Done {
                day,
                spent: write.spent,
            }),
        })
    }

    fn set_blocks(&mut self, slug: &str, writes: &[BlockWrite]) {
        let earlier = std::mem::take(&mut self.map.target_mut(slug).blocks);
        let closed = earlier.into_iter().filter(|block| block.done.is_some());
        let mut closed = closed.collect::<Vec<_>>();
        let mut blocks = Vec::new();
        for (write, n) in writes.iter().zip(1..) {
            self.at = format!("blocks[{}]", n - 1);
            let block = self.block(n, write);
            let mut block = self.or_fault(block);
            let same = |old: &Block| {
                old.title.eq_ignore_ascii_case(&block.title)
                    || (!old.tasks.is_empty() && old.tasks == block.tasks)
            };
            if block.done.is_none()
                && let Some(at) = closed.iter().position(same)
            {
                block.done = closed.remove(at).done;
            }
            blocks.push(block);
        }
        for block in closed {
            let day = block.done.map(|done| done.day).unwrap_or_default();
            self.report.list("warnings", format!(
                "the block \"{}\", done {day}, is not in the new schedule; its work stays in the record",
                block.title
            ));
        }
        let now_ms = self.now_ms;
        let target = self.map.target_mut(slug);
        let mut earlier = std::mem::take(&mut target.planned);
        for task in blocks.iter().flat_map(|block| block.tasks.iter()) {
            let planned = earlier.remove(task).unwrap_or(now_ms);
            target.planned.entry(task.clone()).or_insert(planned);
        }
        target.blocks = blocks;
        target.written_ms = Some(now_ms);
        target.replan_asked_ms = None;
    }

    fn close_block(&mut self, slug: &str, done: &BlockDone) -> Result<(), String> {
        let n = i64::from(done.n);
        let day = valid_day(&done.done)?;
        let mut blocks = self.map.target_mut(slug).blocks.iter_mut();
        let block = blocks.find(|block| block.n == n);
        let block = block.ok_or_else(|| format!("{slug} has no block {n}"))?;
        block.done = Some(Done {
            day,
            spent: done.spent,
        });
        self.roll_forward(slug, n);
        Ok(())
    }

    fn roll_forward(&mut self, slug: &str, n: i64) {
        let blocks = self.map.target(slug).into_iter().flat_map(|on| &on.blocks);
        let mut done = blocks.filter(|block| block.done.is_some());
        let Some(closed) = done.find(|block| block.n == n).cloned() else {
            return;
        };
        self.count_what_was_answered(slug, &closed);
        let evidence = Evidence::of_marks(&self.map, self.marks);
        let Some(target) = self.map.target(slug) else {
            return;
        };
        let standing = Standing::new(&evidence, target);
        let open = standing.open_blocks();
        let elsewhere: BTreeSet<&str> = open.flat_map(|block| words(&block.tasks)).collect();
        let owed = standing.still_owed(&closed);
        let moving = owed.iter().filter(|task| !elsewhere.contains(*task));
        let moving: Vec<(String, String)> = moving
            .map(|task| ((*task).to_owned(), self.map.title(task)))
            .collect();
        let kept = closed.tasks.iter().filter(|task| !owed.contains(&&***task));
        let kept: Vec<String> = kept.cloned().collect();
        let share = moving.len() as f64 / closed.tasks.len().max(1) as f64;
        let minutes = (closed.minutes.unwrap_or(0) as f64 * share).round() as i64;

        let blocks = &mut self.map.target_mut(slug).blocks;
        for block in blocks.iter_mut().filter(|block| block.n == n) {
            block.tasks = kept.clone();
            block.minutes = block.minutes.map(|planned| planned - minutes);
        }
        if moving.is_empty() {
            return;
        }
        let is_open = |block: &Block| block.done.is_none();
        let later = blocks
            .iter()
            .position(|block| is_open(block) && block.n > n);
        let next = later.or_else(|| blocks.iter().position(is_open));
        let at = next.unwrap_or_else(|| {
            blocks.push(Block {
                n: blocks.len() as i64 + 1,
                title: clean_text(&format!("Not done yet: {}", closed.title), MAX_TITLE),
                minutes: closed.minutes.map(|_| 0),
                opens_with: closed.opens_with,
                ..Block::default()
            });
            blocks.len() - 1
        });
        let to = &mut blocks[at];
        to.tasks
            .splice(0..0, moving.iter().map(|(task, _)| task.clone()));
        to.minutes = to.minutes.map(|planned| planned + minutes);
        for (task, title) in moving {
            self.report.list(
                "rolled_forward",
                json!({
                    "task": task,
                    "title": title,
                    "from": closed.title,
                    "to_block": to.n,
                    "to": to.title,
                }),
            );
        }
    }

    fn count_what_was_answered(&mut self, slug: &str, closed: &Block) {
        let evidence = Evidence::of_marks(&self.map, self.marks);
        let answered = closed.tasks.iter().filter_map(|task| {
            let answered = evidence.answered_at(task);
            let at = answered.or_else(|| evidence.solved_at(task))?;
            Some((task.clone(), at - 1))
        });
        let answered: Vec<_> = answered.collect();
        let planned = &mut self.map.target_mut(slug).planned;
        for (task, before) in answered {
            if planned.get(&task) == Some(&self.now_ms) {
                planned.insert(task, before);
            }
        }
    }

    fn questions_owed(&self, slug: &str) -> Vec<(String, String)> {
        let map = &self.map;
        let evidence = Evidence::of_marks(map, self.marks);
        let Some(target) = map.target(slug) else {
            return Vec::new();
        };
        let standing = Standing::new(&evidence, target);
        let blocks = target.blocks.iter();
        let owed = blocks.flat_map(|block| standing.still_owed(block));
        owed.filter(|id| map.is(id, ItemKind::Exercise) || map.is(id, ItemKind::Question))
            .filter(|id| evidence.answered_at(id).is_none())
            .map(|id| (id.to_owned(), map.title(id)))
            .collect()
    }

    fn warn_of_dropped(&mut self, slug: &str, owed: &[(String, String)]) {
        let map = &self.map;
        let Some(target) = map.target(slug) else {
            return;
        };
        let scoped = Scoped::new(map, target);
        let tasks = target.blocks.iter().flat_map(|block| words(&block.tasks));
        let set: BTreeSet<&str> = tasks
            .flat_map(|task| std::iter::once(task).chain(map.uses(task)))
            .collect();
        let dropped = owed.iter().filter(|(id, _)| {
            let moved = self.report.moved.iter().find(|(from, _)| from == id);
            let id = moved.map_or(id, |(_, to)| to);
            let above = map.above(id).into_iter().filter(|id| map.is_problem(id));
            let near = map.under(id).into_iter().chain(above);
            !scoped.is_cut(id) && !near.into_iter().any(|id| set.contains(id))
        });
        let dropped = dropped.map(|(id, title)| format!("{title} ({id})"));
        let dropped = dropped.collect::<Vec<_>>().join("; ");
        if !dropped.is_empty() {
            self.report.list("warnings", format!(
                "these course questions were planned and never answered, and no block sets them now: {dropped}. Put each back in a block, or cut it by name with its reason."
            ));
        }
    }

    fn slot(&mut self, slot: &SlotWrite) -> Result<SlotWrite, String> {
        let title = clean_text(&slot.title, MAX_TITLE);
        let why = clean_text(&slot.why, MAX_NOTE);
        if title.is_empty() || why.is_empty() {
            return Err("say what it asks in title and the evidence for it in why".into());
        }
        if !slot.marks.is_finite() || slot.marks <= 0.0 {
            return Err("marks must be above zero".into());
        }
        let items = self.all_named(&slot.items);
        if items.is_empty() {
            return Err("name in items what it may ask, so the lesson can set it".into());
        }
        Ok(SlotWrite {
            title,
            items,
            why,
            ..slot.clone()
        })
    }

    fn set_forecast(&mut self, slug: &str, forecast: &ForecastWrite) {
        let mut slots = Vec::new();
        for (n, slot) in forecast.slots.iter().enumerate() {
            self.at = format!("forecast.slots[{n}]");
            let slot = self.slot(slot).map(Some);
            slots.extend(self.or_fault(slot));
        }
        let habits = forecast.habits.iter();
        let habits = habits.filter_map(|habit| cleaned(Some(habit), MAX_NOTE));
        let habits = habits.collect::<Vec<_>>();
        let marks = forecast.marks;
        if marks.is_some_and(|marks| !marks.is_finite() || marks <= 0.0) {
            self.at = "forecast".to_owned();
            self.or_fault(Err::<(), _>(
                "marks, the whole paper's, must be above zero".into(),
            ));
        }
        self.map.target_mut(slug).forecast = ForecastWrite {
            habits,
            slots,
            marks,
        };
    }

    fn set_carried(&mut self, slug: &str, writes: &[CarryWrite]) {
        let mut carried = BTreeMap::new();
        for (n, carry) in writes.iter().enumerate() {
            self.at = format!("carried[{n}]");
            let idea = self.named(&carry.idea);
            let by = self.named(&carry.by);
            if idea == by {
                self.or_fault(Err::<(), _>(format!("{idea} cannot carry itself")));
            }
            let reserve = carry.reserve.as_deref().map(|id| self.named(id));
            carried.insert(idea, Carry { by, reserve });
        }
        self.map.target_mut(slug).carried = carried;
    }
}
