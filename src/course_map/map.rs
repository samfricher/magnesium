use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::Connection;

use super::request::{ForecastWrite, Quote};
use super::store::{Json, Table, fill, table};
use crate::sql::Sql;
use crate::workspace::shown_path;

table! { "files" File {
    code: String,
    path: String,
    content_sha256: Option<String>,
    anchor_kind: Option<String>,
    readable: bool,
} }

table! { "items" Item {
    id: String,
    file: Option<String>,
    parent: Option<String>,
    kind: String,
    origin: String,
    title: String,
    r#ref: Option<String>,
    knowledge_type: Option<String>,
    note: Option<String>,
    anchor_start: Option<u32>,
    anchor_end: Option<u32>,
    position: i64,
    content_sha256: Option<String>,
    marks: Option<f64>,
} }

table! { "traces" Trace {
    question: String,
    source: String,
    changed: String,
} }

table! { "targets" Target {
    slug: String,
    label: String,
    at: Option<String>,
    hours: Option<f64>,
    length_minutes: Option<i64>,
    goal: Option<String>,
    aids: Option<String>,
    words: Json<Vec<Quote>>,
    sessions: Json<Vec<String>>,
    forecast: Json<ForecastWrite>,
} with {
    scope: Vec<ScopeRow>,
    blocks: Vec<Block>,
    carried: Vec<Carry>,
    planned: BTreeMap<String, i64>,
    schedule: Option<Schedule>,
    rolled: Vec<Rolled>,
    left_out: Vec<LeftOut>,
} }

table! { "study_rules" StudyRule {
    rule_no: i64,
    target: String,
    rule: String,
    at_ms: i64,
} }

table! { "scope" ScopeRow {
    target: String,
    r#ref: String,
    state: String,
    position: i64,
    reason: Option<String>,
    confirmed: bool,
} }

table! { "blocks" Block {
    target: String,
    n: i64,
    title: String,
    sections: Json<Vec<String>>,
    tasks: Json<Vec<String>>,
    minutes: Option<i64>,
    opens_with: Option<String>,
    note: Option<String>,
    done: Option<String>,
    spent: Option<i64>,
} }

table! { "carried" Carry {
    target: String,
    idea: String,
    by_item: String,
    reserve: Option<String>,
} }

table! { "schedules" Schedule {
    target: String,
    written_ms: i64,
    replan_asked_ms: Option<i64>,
} }

table! { "rolled" Rolled {
    target: String,
    task: String,
    from_block: String,
    closed: String,
    at_ms: i64,
} }

table! { "left_out" LeftOut {
    target: String,
    item: String,
    what: String,
    from_block: String,
    at_ms: i64,
} }

impl Block {
    pub(crate) fn label(&self) -> String {
        match &self.note {
            Some(note) => format!("{}. {note}", self.title),
            None => self.title.clone(),
        }
    }
}

impl File {
    pub(crate) fn pdf(&self) -> bool {
        self.path.to_lowercase().ends_with(".pdf")
    }
}

pub(crate) type Links = BTreeMap<String, BTreeSet<String>>;

#[derive(Default)]
pub(crate) struct Map {
    pub(crate) revision: i64,
    pub(crate) files: Vec<File>,
    pub(crate) items: Vec<Item>,
    pub(crate) uses: Links,
    pub(crate) used_by: Links,
    pub(crate) confusable: Links,
    pub(crate) traces: Vec<Trace>,
    pub(crate) takes: BTreeMap<String, i64>,
    pub(crate) retired: BTreeSet<String>,
    pub(crate) targets: Vec<Target>,
    pub(crate) rules: Vec<StudyRule>,
    index: BTreeMap<String, usize>,
    children: BTreeMap<String, Vec<String>>,
}

pub(crate) fn relink(links: &mut Links, from: String, to: String, add: bool) -> bool {
    let linked = links.entry(from).or_default();
    if add {
        linked.insert(to)
    } else {
        linked.remove(&to)
    }
}

fn pairs(links: &Links) -> impl Iterator<Item = (&String, &String)> {
    links
        .iter()
        .flat_map(|(from, to)| to.iter().map(move |to| (from, to)))
}

const NAMING: [&str; 7] = [
    "question", "exercise", "problem", "example", "q", "ex", "no",
];

fn names_the_number(title: &str, number: &str) -> bool {
    let title = title.to_lowercase();
    let plain = number.chars().all(|c| c.is_ascii_digit());
    title
        .match_indices(|c: char| c.is_ascii_digit())
        .any(|(at, _)| {
            let (before, rest) = title.split_at(at);
            let word = before.trim_end_matches(|c: char| !c.is_alphanumeric());
            let word = word.rsplit(|c: char| !c.is_alphabetic()).next();
            let word = word.unwrap_or_default();
            let whole = !before.ends_with(|c: char| c.is_numeric() || c == '.')
                && (word == "q" || !before.ends_with(char::is_alphabetic));
            whole
                && after_the_number(rest, number).is_some_and(|after| {
                    let leads = before.trim().is_empty() && !after.starts_with(' ');
                    !plain || leads || NAMING.contains(&word)
                })
        })
}

fn after_the_number<'a>(text: &'a str, number: &str) -> Option<&'a str> {
    let mut rest = text;
    for part in number.chars() {
        let open = rest.trim_start_matches([' ', '(', ')', '[', ']']);
        rest = match open.strip_prefix(part) {
            Some(after) => after,
            None if !part.is_alphanumeric() && open.starts_with(char::is_alphabetic) => open,
            None => return None,
        };
    }
    let more = rest.strip_prefix('.').unwrap_or(rest);
    let goes_on = rest.starts_with(char::is_alphanumeric) || more.starts_with(char::is_numeric);
    (!goes_on).then_some(rest)
}

impl Map {
    pub(crate) fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let revision = conn.value("SELECT revision FROM meta", [])?;
        if revision == 0 {
            return Ok(Self::default());
        }
        let mut map = Map {
            revision,
            files: File::load(conn, "", [])?,
            items: Item::load(conn, "", [])?,
            traces: Trace::load(conn, "ORDER BY question, source", [])?,
            targets: Target::load(conn, "ORDER BY slug", [])?,
            rules: StudyRule::load(conn, "ORDER BY rule_no DESC", [])?,
            ..Map::default()
        };
        let retired: Vec<String> = conn.values("SELECT id FROM retired", [])?;
        map.retired.extend(retired);
        let takes: Vec<(String, i64)> = conn.rows("SELECT task, minutes FROM takes", [])?;
        map.takes.extend(takes);
        for (item, used) in conn.rows("SELECT item, uses FROM uses", [])? {
            relink(&mut map.uses, item, used, true);
        }
        for (a, b) in conn.rows::<(String, String)>("SELECT a, b FROM confusable_with", [])? {
            relink(&mut map.confusable, a.clone(), b.clone(), true);
            relink(&mut map.confusable, b, a, true);
        }
        for target in &mut map.targets {
            let slug = [target.slug.as_str()];
            let of = "WHERE target = ?1 ORDER BY";
            let planned = "SELECT task, planned_ms FROM planned WHERE target = ?1";
            target.planned = conn.rows(planned, slug)?.into_iter().collect();
            target.scope = Table::load(conn, &format!("{of} position, ref"), slug)?;
            target.blocks = Table::load(conn, &format!("{of} n"), slug)?;
            target.carried = Table::load(conn, &format!("{of} idea"), slug)?;
            target.schedule = Table::load(conn, &format!("{of} target"), slug)?.pop();
            target.rolled = Table::load(conn, &format!("{of} at_ms, task"), slug)?;
            target.left_out = Table::load(conn, &format!("{of} at_ms, rowid"), slug)?;
        }
        map.arrange();
        Ok(map)
    }

    pub(crate) fn save(&self, conn: &Connection) -> rusqlite::Result<()> {
        conn.execute("UPDATE meta SET revision = ?1", [self.revision])?;
        let targets = &self.targets;
        File::save(conn, &self.files)?;
        Item::save(conn, &self.items)?;
        Trace::save(conn, &self.traces)?;
        StudyRule::save(conn, &self.rules)?;
        Target::save(conn, targets)?;
        ScopeRow::save(conn, targets.iter().flat_map(|t| &t.scope))?;
        Block::save(conn, targets.iter().flat_map(|t| &t.blocks))?;
        Carry::save(conn, targets.iter().flat_map(|t| &t.carried))?;
        Schedule::save(conn, targets.iter().flat_map(|t| &t.schedule))?;
        Rolled::save(conn, targets.iter().flat_map(|t| &t.rolled))?;
        LeftOut::save(conn, targets.iter().flat_map(|t| &t.left_out))?;
        fill(conn, "uses(item, uses)", pairs(&self.uses))?;
        let alike = pairs(&self.confusable).filter(|(a, b)| a < b);
        fill(conn, "confusable_with(a, b)", alike)?;
        fill(conn, "takes(task, minutes)", &self.takes)?;
        fill(conn, "retired(id)", self.retired.iter().map(|id| [id]))?;
        let planned = targets.iter().flat_map(|target| {
            let tasks = target.planned.iter();
            tasks.map(move |(task, at)| (&target.slug, task, at))
        });
        fill(conn, "planned(target, task, planned_ms)", planned)
    }

    pub(crate) fn arrange(&mut self) {
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        let files = self.files.iter().enumerate();
        let files: BTreeMap<_, _> = files.map(|(at, file)| (&*file.code, at)).collect();
        let last = files.len();
        self.items.sort_by_cached_key(|item| {
            let file = item.file.as_deref().and_then(|code| files.get(code));
            (*file.unwrap_or(&last), item.position, item.id.clone())
        });
        self.traces
            .sort_by(|a, b| (&a.question, &a.source).cmp(&(&b.question, &b.source)));
        self.index.clear();
        self.children.clear();
        for (at, item) in self.items.iter().enumerate() {
            self.index.insert(item.id.clone(), at);
            if let Some(parent) = &item.parent {
                let children = self.children.entry(parent.clone()).or_default();
                children.push(item.id.clone());
            }
        }
        self.uses.retain(|_, used| !used.is_empty());
        self.confusable.retain(|_, alike| !alike.is_empty());
        self.used_by.clear();
        for (item, used) in pairs(&self.uses) {
            relink(&mut self.used_by, used.clone(), item.clone(), true);
        }
    }

    pub(crate) fn add(&mut self, item: Item) {
        self.index.insert(item.id.clone(), self.items.len());
        if let Some(parent) = &item.parent {
            let children = self.children.entry(parent.clone()).or_default();
            children.push(item.id.clone());
        }
        self.items.push(item);
    }

    pub(crate) fn drop_items(&mut self, gone: &BTreeSet<String>) {
        let stays = |id: &String| !gone.contains(id);
        self.items.retain(|item| stays(&item.id));
        for links in [&mut self.uses, &mut self.confusable] {
            links.retain(|item, _| stays(item));
            links.values_mut().for_each(|linked| linked.retain(stays));
        }
        self.traces
            .retain(|trace| stays(&trace.question) && stays(&trace.source));
        self.takes.retain(|task, _| stays(task));
        for target in &mut self.targets {
            target.scope.retain(|row| stays(&row.r#ref));
            for block in &mut target.blocks {
                block.sections.retain(stays);
                block.tasks.retain(stays);
            }
            target
                .carried
                .retain(|carry| stays(&carry.idea) && stays(&carry.by_item));
            for carry in &mut target.carried {
                carry.reserve = carry.reserve.take().filter(stays);
            }
            target.planned.retain(|task, _| stays(task));
            target.rolled.retain(|row| stays(&row.task));
            target.left_out.retain(|row| stays(&row.item));
        }
        self.retired.extend(gone.iter().cloned());
        self.arrange();
    }

    pub(crate) fn place(&mut self, id: &str, parent: Option<String>) {
        for children in self.children.values_mut() {
            children.retain(|child| child != id);
        }
        if let Some(parent) = &parent {
            let children = self.children.entry(parent.clone()).or_default();
            children.push(id.to_owned());
        }
        if let Some(item) = self.item_mut(id) {
            item.parent = parent;
        }
    }

    pub(crate) fn item(&self, id: &str) -> Option<&Item> {
        self.index.get(id).map(|&at| &self.items[at])
    }

    pub(crate) fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.index.get(id).map(|&at| &mut self.items[at])
    }

    pub(crate) fn id_taken(&self, id: &str) -> bool {
        self.index.contains_key(id) || self.retired.contains(id)
    }

    pub(crate) fn target(&self, slug: &str) -> Option<&Target> {
        self.targets.iter().find(|target| target.slug == slug)
    }

    pub(crate) fn target_mut(&mut self, slug: &str) -> &mut Target {
        let found = self
            .targets
            .binary_search_by(|target| (*target.slug).cmp(slug));
        let at = found.unwrap_or_else(|at| {
            let slug = slug.to_owned();
            let label = slug.clone();
            let new = Target {
                slug,
                label,
                ..Target::default()
            };
            self.targets.insert(at, new);
            at
        });
        &mut self.targets[at]
    }

    pub(crate) fn file(&self, code: &str) -> Option<&File> {
        self.files.iter().find(|file| file.code == code)
    }

    pub(crate) fn file_by_ref(&self, reference: &str) -> Option<&File> {
        let reference = shown_path(Path::new(reference.trim()));
        let reference = reference.trim_start_matches("./");
        let code = reference.to_lowercase();
        self.files
            .iter()
            .find(|file| file.code == code || file.path == reference)
    }

    pub(crate) fn file_of(&self, item: &Item) -> Option<&File> {
        self.file(item.file.as_deref()?)
    }

    pub(crate) fn in_file(&self, code: &str) -> impl Iterator<Item = &Item> {
        let inside = move |item: &&Item| item.file.as_deref() == Some(code);
        self.items.iter().filter(inside)
    }

    pub(crate) fn kind(&self, id: &str) -> &str {
        self.item(id).map_or("", |item| &item.kind)
    }

    pub(crate) fn is_form(&self, id: &str) -> bool {
        matches!(self.kind(id), "form" | "bridge")
    }

    pub(crate) fn title(&self, id: &str) -> String {
        let Some(item) = self.item(id) else {
            return id.to_owned();
        };
        let word = match item.kind.as_str() {
            "exercise" => "Exercise",
            "question" => "Question",
            "example" => "Example",
            _ => return item.title.clone(),
        };
        let reference = item.r#ref.as_deref().unwrap_or_default();
        let number = reference.strip_prefix('q').unwrap_or(reference);
        if !number.starts_with(|c: char| c.is_ascii_digit())
            || names_the_number(&item.title, number)
        {
            return item.title.clone();
        }
        format!("{word} {number}: {}", item.title)
    }

    pub(crate) fn children<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a str> {
        self.children
            .get(id)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    pub(crate) fn uses<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a str> + Clone {
        self.uses.get(id).into_iter().flatten().map(String::as_str)
    }

    pub(crate) fn used_by<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a str> + Clone {
        let by = self.used_by.get(id).into_iter().flatten();
        by.map(String::as_str)
    }

    pub(crate) fn under<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        let mut found = vec![id];
        for child in self.children(id) {
            found.extend(self.under(child));
        }
        found
    }

    pub(crate) fn above<'a>(&'a self, id: &str) -> Vec<&'a str> {
        let mut found = Vec::new();
        let mut at = self.item(id);
        while let Some(parent) = at.and_then(|item| item.parent.as_deref())
            && !found.contains(&parent)
        {
            found.push(parent);
            at = self.item(parent);
        }
        found
    }

    pub(crate) fn counted(&self, id: &str) -> bool {
        let split: &[&str] = match self.kind(id) {
            "idea" | "foundation" | "form" | "bridge" => &["idea", "form", "foundation"],
            "exercise" | "question" | "example" => &["exercise", "question", "example"],
            _ => return false,
        };
        !self
            .children(id)
            .any(|child| split.contains(&self.kind(child)))
    }

    pub(crate) fn has_forms(&self, id: &str) -> bool {
        self.children(id).any(|child| self.kind(child) == "form")
    }

    pub(crate) fn ideas_behind<'a>(&'a self, form: &'a str) -> Vec<&'a str> {
        let idea_of = |form| {
            let mut above = self.above(form).into_iter();
            above.find(|parent| !self.is_form(parent))
        };
        if self.kind(form) == "form" {
            return idea_of(form).into_iter().collect();
        }
        if self.kind(form) != "bridge" {
            return Vec::new();
        }
        let parent = self.item(form).and_then(|item| item.parent.as_deref());
        let parent = parent.filter(|id| matches!(self.kind(id), "idea" | "form" | "foundation"));
        let mut ideas = Vec::new();
        for used in self.uses(form).chain(parent) {
            let of_a_form = (self.kind(used) == "form").then(|| idea_of(used)).flatten();
            let idea = of_a_form.unwrap_or(used);
            if self.kind(idea) != "task" && !ideas.contains(&idea) {
                ideas.push(idea);
            }
        }
        ideas
    }

    pub(crate) fn knowledge_type(&self, id: &str) -> Option<&str> {
        let own = |id: &str| self.item(id)?.knowledge_type.as_deref();
        let of_the_idea = || match self.kind(id) {
            "form" => own(self.ideas_behind(id).first()?),
            _ => None,
        };
        own(id).or_else(of_the_idea)
    }

    pub(crate) fn asks<'a>(&'a self, task: &'a str) -> Vec<&'a str> {
        let used = self.uses(task).collect::<Vec<_>>();
        if used.is_empty() { vec![task] } else { used }
    }

    pub(crate) fn reaches<'a>(&'a self, task: &'a str) -> Vec<&'a str> {
        let mut reached = vec![task];
        let mut at = 0;
        while let Some(&id) = reached.get(at) {
            let used = self.uses(id).filter(|_| at == 0 || self.is_form(id));
            let idea = match self.kind(id) {
                "form" => self.ideas_behind(id),
                _ => Vec::new(),
            };
            for next in used.chain(idea) {
                if !reached.contains(&next) {
                    reached.push(next);
                }
            }
            at += 1;
        }
        reached
    }

    pub(crate) fn takes_out(&self, reference: &str) -> Vec<&str> {
        let below = |id: &str| self.children(id).collect::<Vec<_>>();
        let level = if self.file(reference).is_some() {
            let tops = self.in_file(reference).filter(|item| item.parent.is_none());
            let mut level = tops.map(|item| item.id.as_str()).collect::<Vec<_>>();
            while let [only] = level[..]
                && self.children.contains_key(only)
            {
                level = below(only);
            }
            level
        } else {
            let own = self.item(reference).map(|item| item.id.as_str());
            own.into_iter().chain(below(reference)).collect()
        };
        let mut titles: Vec<&str> = Vec::new();
        for title in level
            .iter()
            .filter_map(|id| Some(self.item(id)?.title.trim()))
        {
            if !titles.iter().any(|t| t.eq_ignore_ascii_case(title)) {
                titles.push(title);
            }
        }
        titles.truncate(6);
        titles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problems_number_is_said_once_and_never_dropped() {
        for (reference, title, shown) in [
            ("q2", "Question 2: bias", "Question 2: bias"),
            ("q2", "Q2 bias", "Q2 bias"),
            ("q2.a", "Question 2(a): bias", "Question 2(a): bias"),
            (
                "8.16b",
                "Textbook Problem 8.16(b): a smaller formula",
                "Textbook Problem 8.16(b): a smaller formula",
            ),
            ("6.63", "Textbook 6.63: bias", "Textbook 6.63: bias"),
            ("3", "3. The bias", "3. The bias"),
            (
                "3",
                "MLE from 30 samples",
                "Question 3: MLE from 30 samples",
            ),
            ("3", "MLE from 3 samples", "Question 3: MLE from 3 samples"),
            ("2", "Problem 2.31 again", "Question 2: Problem 2.31 again"),
            ("6.6", "Textbook 6.63", "Question 6.6: Textbook 6.63"),
        ] {
            let mut map = Map::default();
            map.add(Item {
                id: "outline.q".into(),
                kind: "question".into(),
                title: title.into(),
                r#ref: Some(reference.into()),
                ..Item::default()
            });
            assert_eq!(map.title("outline.q"), shown, "{reference}");
        }
    }
}
