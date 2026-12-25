use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use super::evidence::Evidence;
use super::map::{
    Block, Carry, Item, LeftOut, Map, Rolled, Schedule, ScopeRow, StudyRule, Trace, relink,
};
use super::plan::{Standing, words};
use super::request::{
    BlockWrite, CarryWrite, CourseMapRequest, ForecastWrite, ItemKind, ItemWrite, LinkWrite, Quote,
    ScopeState, ScopeWrite, SlotWrite, TargetFacts, TraceWrite, word,
};
use super::store::Json;
use crate::ids::TargetSlug;
use crate::record::PlanEvidence;
use crate::sql::Sql;

pub(crate) const MAX_TITLE: usize = 200;
const MAX_NOTE: usize = 600;
const MAX_ITEMS_PER_WRITE: usize = 800;

pub(crate) struct Writing<'a> {
    pub(crate) map: Map,
    pub(crate) root: &'a Path,
    pub(crate) index: PathBuf,
    pub(crate) marks: &'a PlanEvidence,
    pub(crate) now_ms: i64,
    pub(crate) report: Report,
}

#[derive(Default)]
pub(crate) struct Report {
    told: serde_json::Map<String, Value>,
    pub(crate) removed: Vec<(String, String)>,
    pub(crate) moved: Vec<(String, String)>,
    pub(crate) owed_and_removed: Vec<(String, LeftOut)>,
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

pub(crate) fn valid_slug(slug: &str) -> Result<String, String> {
    TargetSlug::parse(slug).map(|slug| slug.to_string())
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

pub(crate) fn date_in(text: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

fn valid_day(text: &str) -> Result<String, String> {
    let text = text.trim();
    let day = date_in(text).map(|day| day.to_string());
    day.ok_or_else(|| format!("done {text:?} must be a date as YYYY-MM-DD"))
}

fn origin_for(item: &ItemWrite, kind: ItemKind, has_file: bool) -> Result<&'static str, String> {
    Ok(match item.origin.as_deref().map(str::trim) {
        Some("read") => "read",
        Some("outline") => "outline",
        Some("written") => "written",
        Some("lesson") => "lesson",
        Some("foundation") if has_file => "read",
        Some("foundation") => "lesson",
        Some(other) => {
            return Err(format!(
                "origin {other:?} is not one of read, outline, written, lesson"
            ));
        }
        None if kind == ItemKind::Task => "written",
        None if has_file => "read",
        None if kind == ItemKind::Foundation => "lesson",
        None => "outline",
    })
}

fn paper_marks(marks: Option<f64>, kind: &str) -> Result<Option<f64>, String> {
    match marks {
        Some(_) if kind != "question" => {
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
        let slug = request.target.as_deref().map(valid_slug).transpose()?;
        let revision = self.map.revision;
        if let Some(base) = request.base_revision.filter(|base| *base != revision) {
            return Err(format!(
                "conflict: the map is at revision {revision}, not {base}; read it again and write your change on top of it"
            ));
        }
        if request.items.len() > MAX_ITEMS_PER_WRITE {
            return Err(format!("at most {MAX_ITEMS_PER_WRITE} items in one write"));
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
        let owed = match self.map.target(&slug) {
            Some(target) if request.blocks.is_some() => {
                let evidence = Evidence::of_marks(&self.map, self.marks);
                Standing::new(&evidence, target).owed(self.now_ms)
            }
            _ => Vec::new(),
        };
        if let Some(facts) = &request.facts {
            self.set_facts(&slug, facts)?;
        }
        for file in &request.files {
            self.add_file(&file.path, file.code.as_deref())?;
        }
        self.each("items", &request.items, |on, item| match &item.id {
            Some(id) => on.change_item(id, item),
            None => on.add_item(item),
        })?;
        self.map.arrange();
        for id in &request.remove_items {
            self.remove_item(id)?;
        }
        for (from, to) in &request.move_items {
            let moved = self.move_item(from, to);
            let moved = moved.map_err(|e| format!("move_items {from}: {e}"))?;
            self.report.moved.push(moved);
        }
        self.move_in_forecasts();
        self.each("links", &request.links, |on, link| on.link(link, true))?;
        self.each("unlink", &request.unlink, |on, link| on.link(link, false))?;
        self.apply_scope(&slug, &request.scope)?;
        self.map.arrange();
        if let Some(blocks) = &request.blocks {
            let set = self.set_blocks(&slug, blocks);
            set.map_err(|e| format!("blocks: {e}"))?;
            self.report.count("blocks", blocks.len());
            for n in 1..=blocks.len() as i64 {
                self.roll_forward(&slug, n, true);
            }
        }
        for done in &request.blocks_done {
            let day = valid_day(&done.done)?;
            let mut blocks = self.map.target_mut(&slug).blocks.iter_mut();
            let block = blocks.find(|block| block.n == i64::from(done.n));
            let block =
                block.ok_or_else(|| format!("blocks_done: {slug} has no block {}", done.n))?;
            block.done = Some(day);
            block.spent = done.spent.map(i64::from);
        }
        for done in &request.blocks_done {
            self.roll_forward(&slug, i64::from(done.n), false);
        }
        if request.blocks.is_some() {
            self.keep_left_out(&slug, owed);
        }
        if let Some(forecast) = &request.forecast {
            let set = self.set_forecast(&slug, forecast);
            set.map_err(|e| format!("forecast: {e}"))?;
            self.report.count("forecast_slots", forecast.slots.len());
        }
        if let Some(carried) = &request.carried {
            let set = self.set_carried(&slug, carried);
            set.map_err(|e| format!("carried: {e}"))?;
            self.report.count("carried", carried.len());
        }
        self.each("traces", &request.traces, Self::add_trace)
    }

    fn each<T>(
        &mut self,
        what: &str,
        list: &[T],
        write: impl Fn(&mut Self, &T) -> Result<(), String>,
    ) -> Result<(), String> {
        for (n, one) in list.iter().enumerate() {
            write(self, one).map_err(|e| format!("{what}[{n}]: {e}"))?;
        }
        Ok(())
    }

    fn need_item(&self, id: &str) -> Result<String, String> {
        let id = id.trim().to_lowercase();
        match self.map.item(&id) {
            Some(_) => Ok(id),
            None => Err(format!("no item {id:?} on the map")),
        }
    }

    fn need_items(&self, list: &[String]) -> Result<Vec<String>, String> {
        let mut ids = Vec::new();
        for id in list {
            let id = self.need_item(id)?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    fn need_file(&mut self, reference: &str) -> Result<String, String> {
        match self.map.file_by_ref(reference) {
            Some(file) => Ok(file.code.clone()),
            None => self.add_file(reference, None),
        }
    }

    fn add_item(&mut self, item: &ItemWrite) -> Result<(), String> {
        let kind = item
            .kind
            .ok_or("a new item needs kind: section, idea, form, bridge, exercise, question, example, reading, foundation or task")?;
        let title = cleaned(item.title.as_deref(), MAX_TITLE).ok_or("a new item needs a title")?;
        let parent = item.parent.as_deref().map(|parent| self.need_item(parent));
        let parent = parent.transpose()?;
        if kind == ItemKind::Form && parent.is_none() {
            return Err(FORM_NEEDS_ITS_IDEA.into());
        }
        let file = match item.file.as_deref() {
            Some(reference) => Some(self.need_file(reference)?),
            None => parent
                .as_deref()
                .and_then(|parent| self.map.item(parent)?.file.clone()),
        };
        let origin = origin_for(item, kind, file.is_some())?;
        let base = match (parent.as_ref().or(file.as_ref()), kind, origin) {
            (Some(base), ..) => base,
            (None, ItemKind::Task, _) | (None, _, "written") => "task",
            (None, ItemKind::Foundation, _) => "found",
            (None, ItemKind::Bridge, _) => "bridge",
            (None, _, "lesson") => "lesson",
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
            return Err(format!(
                "item {id:?} was on the map before and was removed; its answers stay with it, so give the new item another ref"
            ));
        }
        let given = anchors(item.anchor_start, item.anchor_end)?;
        let whole = parent.as_deref().and_then(|parent| self.map.item(parent));
        let whole = whole.filter(|whole| {
            item.file.is_none()
                && given.0.is_none()
                && matches!(whole.kind.as_str(), "exercise" | "question" | "example")
        });
        let (anchor_start, anchor_end) =
            whole.map_or(given, |whole| (whole.anchor_start, whole.anchor_end));
        let kind = word(kind);
        let marks = paper_marks(item.marks, &kind)?;
        let mapped = file.as_deref().and_then(|code| self.map.file(code));
        let content_sha256 = mapped.and_then(|file| file.content_sha256.clone());
        let position = self.make_room(file.as_deref(), parent.as_deref());
        let added = json!({"id": id, "title": title});
        self.report.list("items_added", added);
        self.map.add(Item {
            id,
            file,
            parent,
            kind,
            origin: origin.to_owned(),
            title,
            r#ref: reference,
            knowledge_type: item.knowledge_type.map(word),
            note: cleaned(item.note.as_deref(), MAX_NOTE),
            anchor_start,
            anchor_end,
            position,
            content_sha256,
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
        let mut free = (highest + 1..).map(|n| format!("{base}.{n}"));
        free.find(|id| !self.map.id_taken(id)).unwrap_or_default()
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

    fn record(&self) -> Result<Option<Connection>, String> {
        let control = self.root.join(crate::workspace::CONTROL_DIR);
        let store = control.join(crate::record::store::STORE_FILE);
        if !store.is_file() {
            return Ok(None);
        }
        let Ok(conn) = Connection::open_with_flags(&store, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            return Ok(None);
        };
        crate::record::store::version(&conn)?;
        Ok(Some(conn))
    }

    fn change_item(&mut self, id: &str, write: &ItemWrite) -> Result<(), String> {
        let id = self.need_item(id)?;
        let title = cleaned(write.title.as_deref(), MAX_TITLE);
        let renamed = title.as_ref().and_then(|title| {
            let item = self.map.item(&id)?;
            (*title != item.title).then_some(&*item.origin)
        });
        if renamed == Some("extracted") {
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
        let Some(item) = self.map.item_mut(&id) else {
            return Ok(());
        };
        item.kind = write.kind.map_or_else(|| item.kind.clone(), word);
        item.knowledge_type = write
            .knowledge_type
            .map(word)
            .or(item.knowledge_type.take());
        item.title = title.unwrap_or_else(|| item.title.clone());
        if write.note.is_some() {
            item.note = cleaned(write.note.as_deref(), MAX_NOTE);
        }
        if write.marks.is_some() {
            item.marks = paper_marks(write.marks, &item.kind)?;
        }
        if write.anchor_start.is_some() || write.anchor_end.is_some() {
            (item.anchor_start, item.anchor_end) = anchors(write.anchor_start, write.anchor_end)?;
        }
        if let Some(parent) = &write.parent {
            let parent = self.need_item(parent)?;
            if parent == id || self.map.above(&parent).contains(&&*id) {
                return Err(format!("{parent} is inside {id}, so it cannot hold it"));
            }
            self.map.place(&id, Some(parent));
        }
        let alone = |item: &Item| item.kind == "form" && item.parent.is_none();
        if self.map.item(&id).is_some_and(alone) {
            return Err(FORM_NEEDS_ITS_IDEA.into());
        }
        self.report.count("items_changed", 1);
        Ok(())
    }

    fn stays_as_named(&self, id: &str, write: &ItemWrite) -> Result<(), String> {
        let Some(item) = self.map.item(id) else {
            return Ok(());
        };
        let reference = write.r#ref.as_deref().map(valid_ref).transpose()?;
        if reference.is_some() && reference != item.r#ref {
            return Err(format!(
                "ref is part of the id {id}, so it stays; to change it, add a new item, remove {id} and name both in move_items"
            ));
        }
        let origin = write.origin.as_deref().map(str::trim);
        let foundation = origin == Some("foundation") && item.kind == "foundation";
        if !foundation && origin.is_some_and(|origin| origin != item.origin) {
            return Err(format!(
                "origin is set when an item is added, and {id} has origin {}; leave it out",
                item.origin
            ));
        }
        Ok(())
    }

    fn stand_in_file(&mut self, id: &str, reference: &str) -> Result<(), String> {
        let code = self.need_file(reference)?;
        let file = self.map.file(&code);
        let content_sha256 = file.and_then(|file| file.content_sha256.clone());
        let item = self.map.item(id);
        let moves = item.is_some_and(|item| item.file.as_ref() != Some(&code));
        if moves && item.is_some_and(|item| item.origin == "extracted") {
            return Err(format!(
                "{id} is a heading of its own file, so it cannot stand in another"
            ));
        }
        let position = moves.then(|| self.make_room(Some(&code), None));
        if let Some(item) = self.map.item_mut(id) {
            item.content_sha256 = content_sha256;
            if let Some(position) = position {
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

    fn link(&mut self, write: &LinkWrite, add: bool) -> Result<(), String> {
        let item = self.need_item(&write.item)?;
        for used in &write.uses {
            let (item, used) = (item.clone(), self.need_item(used)?);
            if used != item && relink(&mut self.map.uses, item, used, add) {
                let what = ["links_removed", "links_added"][usize::from(add)];
                self.report.count(what, 1);
            }
        }
        for other in &write.confusable_with {
            let (item, other) = (item.clone(), self.need_item(other)?);
            let alike = &mut self.map.confusable;
            if other != item && relink(alike, item.clone(), other.clone(), add) {
                relink(alike, other, item, add);
                let what = ["confusable_removed", "confusable_added"][usize::from(add)];
                self.report.count(what, 1);
            }
        }
        Ok(())
    }

    fn set_facts(&mut self, slug: &str, facts: &TargetFacts) -> Result<(), String> {
        let text = |value: &Option<String>| value.as_deref().map(|v| clean_text(v, MAX_NOTE));
        let at = text(&facts.at);
        if let Some(at) = at.as_deref().filter(|at| !at.is_empty())
            && date_in(at).is_none()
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
        let minutes = facts.length_minutes.map(i64::from);
        target.length_minutes = minutes.or(target.length_minutes);
        target.aids = text(&facts.aids).or(target.aids.take());
        target.goal = text(&facts.goal).or(target.goal.take());
        if let Some(words) = &facts.words {
            let quote = |said: &Quote| Quote {
                quote: clean_text(&said.quote, 1200),
                source: said.source.as_deref().map(|s| clean_text(s, MAX_TITLE)),
                date: said.date.as_deref().map(|d| clean_text(d, 40)),
            };
            target.words = Json(words.iter().map(quote).collect());
        }
        if let Some(sessions) = &facts.sessions {
            let lines = sessions.iter().map(|line| cleaned(Some(line), MAX_NOTE));
            target.sessions = Json(lines.flatten().collect());
        }
        let rules = &mut self.map.rules;
        if let Some(rule) = cleaned(facts.study_rule.as_deref(), MAX_NOTE)
            && !rules.iter().any(|r| r.target == slug && r.rule == rule)
        {
            let rule = StudyRule {
                rule_no: rules.first().map_or(0, |last| last.rule_no) + 1,
                target: slug.to_owned(),
                rule,
                at_ms: self.now_ms,
            };
            rules.insert(0, rule);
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
        Err(format!(
            "{reference:?} is not an item id, a file on the map, a file path or a folder ending in /"
        ))
    }

    fn apply_scope(&mut self, slug: &str, rows: &[ScopeWrite]) -> Result<(), String> {
        for row in rows {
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
                let last = scope.iter().map(|row| row.position).max().unwrap_or(0);
                let at = scope.iter().position(|kept| kept.r#ref == reference);
                let earlier = at.map(|at| scope.remove(at));
                let new = |state: &str| ScopeRow {
                    target: slug.to_owned(),
                    r#ref: reference.clone(),
                    state: state.to_owned(),
                    position: last + 1,
                    ..ScopeRow::default()
                };
                scope.extend(match row.state {
                    ScopeState::Clear => None,
                    ScopeState::In => Some(new("in")),
                    ScopeState::Cut => {
                        let reason = cleaned(row.reason.as_deref(), MAX_NOTE)
                            .ok_or("a cut needs reason: what is cut, by its content, and why")?;
                        Some(ScopeRow {
                            reason: Some(reason),
                            confirmed: row.confirmed.unwrap_or(false),
                            position: earlier.map_or(last + 1, |earlier| earlier.position),
                            ..new("cut")
                        })
                    }
                    ScopeState::Confirm => {
                        let cut = earlier.filter(|earlier| earlier.state == "cut");
                        let cut = cut.ok_or_else(|| {
                            format!("{reference} has no cut to confirm for {slug}")
                        })?;
                        Some(ScopeRow {
                            confirmed: true,
                            ..cut
                        })
                    }
                });
                scope.sort_by(|a, b| (a.position, &a.r#ref).cmp(&(b.position, &b.r#ref)));
                self.report.count("scope_rows", 1);
            }
        }
        Ok(())
    }

    fn block(&mut self, n: i64, write: &BlockWrite) -> Result<Block, String> {
        let title = cleaned(Some(&write.title), MAX_TITLE)
            .ok_or_else(|| format!("block {n} needs a title"))?;
        let opens_with = write
            .opens_with
            .as_deref()
            .map(|opens| clean_text(opens, 40));
        let ways = ["test", "worked", "question", "teach", "paper"];
        if let Some(opens) = &opens_with
            && !ways.contains(&opens.as_str())
        {
            return Err(format!(
                "opens_with {opens:?} is not one of test, worked, question, teach, paper"
            ));
        }
        let tasks = self.need_items(&write.tasks)?;
        if !write.takes.is_empty() && write.takes.len() != write.tasks.len() {
            return Err(format!(
                "block {n} has {} tasks and {} takes: give one number of minutes for each task, in the same order",
                write.tasks.len(),
                write.takes.len()
            ));
        }
        for (task, minutes) in write.tasks.iter().zip(&write.takes) {
            let minutes = i64::from(*minutes).max(1);
            self.map.takes.insert(self.need_item(task)?, minutes);
        }
        Ok(Block {
            title,
            n,
            tasks: Json(tasks),
            done: write.done.as_deref().map(valid_day).transpose()?,
            sections: Json(self.need_items(&write.sections)?),
            minutes: write.minutes.map(i64::from),
            opens_with,
            note: write.note.as_deref().map(|note| clean_text(note, MAX_NOTE)),
            spent: write.spent.map(i64::from),
            ..Block::default()
        })
    }

    fn set_blocks(&mut self, slug: &str, writes: &[BlockWrite]) -> Result<(), String> {
        let earlier = std::mem::take(&mut self.map.target_mut(slug).blocks);
        let closed = earlier.into_iter().filter(|block| block.done.is_some());
        let mut closed = closed.collect::<Vec<_>>();
        let mut blocks = Vec::new();
        for (write, n) in writes.iter().zip(1..) {
            let mut block = self.block(n, write)?;
            block.target = slug.to_owned();
            let same = |old: &Block| {
                old.title.eq_ignore_ascii_case(&block.title)
                    || (!old.tasks.is_empty() && *old.tasks == *block.tasks)
            };
            if block.done.is_none()
                && let Some(at) = closed.iter().position(same)
            {
                let old = closed.remove(at);
                block.done = old.done;
                block.spent = block.spent.or(old.spent);
            }
            blocks.push(block);
        }
        for block in closed {
            self.report.list("warnings", format!(
                "the block \"{}\", done {}, is not in the new schedule; its work stays in the record",
                block.title,
                block.done.unwrap_or_default()
            ));
        }
        let now_ms = self.now_ms;
        let target = self.map.target_mut(slug);
        let open = blocks.iter().filter(|block| block.done.is_none());
        let open = open.flat_map(|block| block.tasks.iter());
        let open = open.collect::<BTreeSet<_>>();
        target.rolled.retain(|row| open.contains(&row.task));
        let mut earlier = std::mem::take(&mut target.planned);
        for task in blocks.iter().flat_map(|block| block.tasks.iter()) {
            let planned = earlier.remove(task).unwrap_or(now_ms);
            target.planned.entry(task.clone()).or_insert(planned);
        }
        target.blocks = blocks;
        target.schedule = Some(Schedule {
            target: slug.to_owned(),
            written_ms: now_ms,
            replan_asked_ms: None,
        });
        Ok(())
    }

    fn roll_forward(&mut self, slug: &str, n: i64, never_answered: bool) {
        let evidence = Evidence::of_marks(&self.map, self.marks);
        let Some(target) = self.map.target(slug) else {
            return;
        };
        let mut blocks = target.blocks.iter();
        let closed = blocks.find(|block| block.n == n && block.done.is_some());
        let Some(closed) = closed.cloned() else {
            return;
        };
        let standing = Standing::new(&evidence, target);
        let open = standing.open_blocks().flat_map(|block| words(&block.tasks));
        let open = open.collect::<BTreeSet<_>>();
        let mut owed = standing.still_owed(&closed);
        owed.retain(|task| {
            !never_answered
                || (evidence.answered_at(task).is_none()
                    && (open.contains(task) || !standing.asked_by_others(task)))
        });
        let moving = owed.iter().filter(|task| !open.contains(*task));
        let moving = moving.map(|task| ((*task).to_owned(), self.map.title(task)));
        let moving = moving.collect::<Vec<_>>();
        let owed = owed.into_iter().map(str::to_owned).collect::<Vec<_>>();
        let minutes = closed.minutes.unwrap_or(0) as f64;
        let minutes = (minutes * moving.len() as f64 / closed.tasks.len() as f64).round() as i64;

        let target = self.map.target_mut(slug);
        for block in target.blocks.iter_mut().filter(|block| block.n == n) {
            block.tasks.retain(|task| !owed.contains(task));
            block.minutes = block.minutes.map(|planned| planned - minutes);
        }
        if moving.is_empty() {
            return;
        }
        let blocks = &mut target.blocks;
        let is_open = |block: &Block| block.done.is_none();
        let mut later = blocks.iter();
        let later = later.position(|block| is_open(block) && block.n > n);
        let next = later.or_else(|| blocks.iter().position(is_open));
        let at = next.unwrap_or_else(|| {
            let last = blocks.iter().map(|block| block.n).max().unwrap_or(0);
            blocks.push(Block {
                target: slug.to_owned(),
                n: last + 1,
                title: clean_text(&format!("Not done yet: {}", closed.title), MAX_TITLE),
                minutes: closed.minutes.map(|_| 0),
                opens_with: closed.opens_with.clone(),
                ..Block::default()
            });
            blocks.len() - 1
        });
        let to = &mut blocks[at];
        let tasks = moving.iter().map(|(task, _)| task).chain(to.tasks.iter());
        to.tasks = Json(tasks.cloned().collect());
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
            target.rolled.retain(|row| row.task != task);
            target.rolled.push(Rolled {
                target: slug.to_owned(),
                task,
                from_block: closed.title.clone(),
                closed: closed.done.clone().unwrap_or_default(),
                at_ms: self.now_ms,
            });
        }
    }

    fn keep_left_out(&mut self, slug: &str, owed: Vec<LeftOut>) {
        let evidence = Evidence::of_marks(&self.map, self.marks);
        let Some(target) = self.map.target(slug) else {
            return;
        };
        let left_out = Standing::new(&evidence, target).left_out(&owed);
        self.map.target_mut(slug).left_out = left_out;
        let report = &mut self.report;
        for row in owed {
            let moved = report.moved.iter().any(|(from, _)| *from == row.item);
            let removed = report.removed.iter().find(|(id, _)| *id == row.item);
            if let Some((_, title)) = removed.filter(|_| !moved) {
                report.owed_and_removed.push((title.clone(), row));
            }
        }
    }

    fn set_forecast(&mut self, slug: &str, forecast: &ForecastWrite) -> Result<(), String> {
        let mut slots = Vec::new();
        for (n, slot) in forecast.slots.iter().enumerate() {
            let title = clean_text(&slot.title, MAX_TITLE);
            let why = clean_text(&slot.why, MAX_NOTE);
            if title.is_empty() || why.is_empty() {
                return Err(format!(
                    "slots[{n}]: say what it asks in title and the evidence for it in why"
                ));
            }
            if !slot.marks.is_finite() || slot.marks <= 0.0 {
                return Err(format!("slots[{n}]: marks must be above zero"));
            }
            let items = self.need_items(&slot.items);
            let items = items.map_err(|e| format!("slots[{n}]: {e}"))?;
            if items.is_empty() {
                return Err(format!(
                    "slots[{n}]: name in items what it may ask, so the lesson can set it"
                ));
            }
            slots.push(SlotWrite {
                title,
                items,
                why,
                ..slot.clone()
            });
        }
        let habits = forecast.habits.iter();
        let habits = habits.filter_map(|habit| cleaned(Some(habit), MAX_NOTE));
        let habits = habits.collect::<Vec<_>>();
        let marks = forecast.marks;
        if marks.is_some_and(|marks| !marks.is_finite() || marks <= 0.0) {
            return Err("marks, the whole paper's, must be above zero".into());
        }
        let empty = slots.is_empty() && habits.is_empty();
        self.map.target_mut(slug).forecast = Json(ForecastWrite {
            habits,
            slots,
            marks: marks.filter(|_| !empty),
        });
        Ok(())
    }

    fn set_carried(&mut self, slug: &str, writes: &[CarryWrite]) -> Result<(), String> {
        let mut carried: BTreeMap<String, Carry> = BTreeMap::new();
        for carry in writes {
            let idea = self.need_item(&carry.idea)?;
            let by_item = self.need_item(&carry.by)?;
            if idea == by_item {
                return Err(format!("{idea} cannot carry itself"));
            }
            let reserve = carry.reserve.as_deref().map(|id| self.need_item(id));
            let carry = Carry {
                target: slug.to_owned(),
                idea: idea.clone(),
                by_item,
                reserve: reserve.transpose()?,
            };
            carried.insert(idea, carry);
        }
        self.map.target_mut(slug).carried = carried.into_values().collect();
        Ok(())
    }

    fn add_trace(&mut self, trace: &TraceWrite) -> Result<(), String> {
        let question = self.need_item(&trace.question)?;
        let source = self.need_item(&trace.source)?;
        if question == source {
            return Err(format!("{question} cannot be its own source"));
        }
        let changed = cleaned(Some(&trace.changed), MAX_NOTE).ok_or(
            "a trace needs changed: what the test changed from its source, or \"nothing\"",
        )?;
        let traces = &mut self.map.traces;
        traces.retain(|kept| (&kept.question, &kept.source) != (&question, &source));
        traces.push(Trace {
            question,
            source,
            changed,
        });
        self.report.count("traces", 1);
        Ok(())
    }
}
