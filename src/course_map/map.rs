use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::A_GUESS_WITH_REPAIR;
use super::request::{ForecastWrite, ItemKind, KnowledgeType, OpensWith, Quote};
use crate::workspace::shown_path;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Origin {
    Extracted,
    #[default]
    Read,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct File {
    pub(crate) code: String,
    pub(crate) path: String,
    pub(crate) content_sha256: Option<String>,
    pub(crate) readable: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) file: Option<String>,
    pub(crate) parent: Option<String>,
    pub(crate) kind: ItemKind,
    pub(crate) origin: Origin,
    pub(crate) title: String,
    pub(crate) r#ref: Option<String>,
    pub(crate) knowledge_type: Option<KnowledgeType>,
    pub(crate) note: Option<String>,
    pub(crate) anchor_start: Option<u32>,
    pub(crate) anchor_end: Option<u32>,
    pub(crate) position: i64,
    pub(crate) marks: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Target {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) at: Option<String>,
    pub(crate) hours: Option<f64>,
    pub(crate) length_minutes: Option<u32>,
    pub(crate) goal: Option<String>,
    pub(crate) aids: Option<String>,
    pub(crate) words: Vec<Quote>,
    pub(crate) sessions: Vec<String>,
    pub(crate) forecast: ForecastWrite,
    pub(crate) scope: Vec<ScopeRow>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) carried: BTreeMap<String, Carry>,
    pub(crate) planned: BTreeMap<String, i64>,
    pub(crate) written_ms: Option<i64>,
    pub(crate) replan_asked_ms: Option<i64>,
    pub(crate) earlier: Vec<Earlier>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct ScopeRow {
    pub(crate) r#ref: String,
    pub(crate) placed: Placed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Placed {
    In,
    Cut { reason: String, agreed: bool },
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Block {
    pub(crate) n: i64,
    pub(crate) title: String,
    pub(crate) sections: Vec<String>,
    pub(crate) tasks: Vec<String>,
    pub(crate) minutes: Option<i64>,
    pub(crate) opens_with: Option<OpensWith>,
    pub(crate) note: Option<String>,
    pub(crate) done: Option<Done>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Done {
    pub(crate) day: String,
    pub(crate) spent: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Carry {
    pub(crate) by: String,
    pub(crate) reserve: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Earlier {
    pub(crate) fact: String,
    pub(crate) was: String,
    pub(crate) until_ms: i64,
}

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

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Map {
    pub(crate) revision: i64,
    pub(crate) files: Vec<File>,
    pub(crate) items: Vec<Item>,
    pub(crate) uses: Links,
    pub(crate) confusable: Links,
    pub(crate) takes: BTreeMap<String, u32>,
    pub(crate) retired: BTreeSet<String>,
    pub(crate) targets: Vec<Target>,
    #[serde(skip)]
    pub(crate) used_by: Links,
    #[serde(skip)]
    index: BTreeMap<String, usize>,
    #[serde(skip)]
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
    pub(crate) fn arrange(&mut self) {
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        let files = self.files.iter().enumerate();
        let files: BTreeMap<_, _> = files.map(|(at, file)| (&*file.code, at)).collect();
        let last = files.len();
        self.items.sort_by_cached_key(|item| {
            let file = item.file.as_deref().and_then(|code| files.get(code));
            (*file.unwrap_or(&last), item.position, item.id.clone())
        });
        self.index.clear();
        self.children.clear();
        for item in std::mem::take(&mut self.items) {
            self.add(item);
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
        self.takes.retain(|task, _| stays(task));
        for target in &mut self.targets {
            target.scope.retain(|row| stays(&row.r#ref));
            for block in &mut target.blocks {
                block.sections.retain(stays);
                block.tasks.retain(stays);
            }
            target
                .carried
                .retain(|idea, carry| stays(idea) && stays(&carry.by));
            for carry in target.carried.values_mut() {
                carry.reserve = carry.reserve.take().filter(stays);
            }
            target.planned.retain(|task, _| stays(task));
        }
        self.retired.extend(gone.iter().cloned());
        self.arrange();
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
        let reference = shown_path(Path::new(reference.trim().trim_start_matches("./")));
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

    pub(crate) fn kind(&self, id: &str) -> Option<ItemKind> {
        self.item(id).map(|item| item.kind)
    }

    pub(crate) fn is(&self, id: &str, kind: ItemKind) -> bool {
        self.kind(id) == Some(kind)
    }

    pub(crate) fn is_form(&self, id: &str) -> bool {
        self.kind(id).is_some_and(ItemKind::is_form)
    }

    pub(crate) fn is_idea(&self, id: &str) -> bool {
        self.kind(id).is_some_and(ItemKind::is_idea)
    }

    pub(crate) fn is_problem(&self, id: &str) -> bool {
        self.kind(id).is_some_and(ItemKind::is_problem)
    }

    pub(crate) fn asks_what_it_uses(&self, id: &str) -> bool {
        self.kind(id).is_some_and(ItemKind::asks_what_it_uses)
    }

    pub(crate) fn named(&self, id: &str) -> String {
        match self.item(id) {
            Some(item) => format!("{id} ({})", item.title),
            None => id.to_owned(),
        }
    }

    pub(crate) fn minutes_for(&self, task: &str) -> Option<f64> {
        let told = self.takes.get(task)?;
        Some(f64::from(*told) * A_GUESS_WITH_REPAIR)
    }

    pub(crate) fn alike(&self, a: &str, b: &str) -> bool {
        self.confusable
            .get(a)
            .is_some_and(|alike| alike.contains(b))
    }

    pub(crate) fn title(&self, id: &str) -> String {
        let Some(item) = self.item(id) else {
            return id.to_owned();
        };
        let word = match item.kind {
            ItemKind::Exercise => "Exercise",
            ItemKind::Question => "Question",
            ItemKind::Example => "Example",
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
        while let Some(parent) = at.and_then(|item| item.parent.as_deref()) {
            found.push(parent);
            at = self.item(parent);
        }
        found
    }

    pub(crate) fn counted(&self, id: &str) -> bool {
        let Some(kind) = self.kind(id) else {
            return false;
        };
        let taught = |kind: ItemKind| kind.is_idea() || kind.is_form();
        let splits = |child: &str| {
            let child = self.kind(child).filter(|child| *child != ItemKind::Bridge);
            child.is_some_and(|child| match kind.is_problem() {
                true => child.is_problem(),
                false => taught(child),
            })
        };
        (kind.is_problem() || taught(kind)) && !self.children(id).any(splits)
    }

    pub(crate) fn has_forms(&self, id: &str) -> bool {
        self.children(id)
            .any(|child| self.is(child, ItemKind::Form))
    }

    pub(crate) fn idea_of<'a>(&'a self, form: &str) -> Option<&'a str> {
        let above = self.is(form, ItemKind::Form).then(|| self.above(form))?;
        above.into_iter().find(|parent| !self.is_form(parent))
    }

    pub(crate) fn ideas_behind<'a>(&'a self, form: &'a str) -> Vec<&'a str> {
        if !self.is(form, ItemKind::Bridge) {
            return self.idea_of(form).into_iter().collect();
        }
        let parent = self.item(form).and_then(|item| item.parent.as_deref());
        let parent = parent.filter(|id| self.is_idea(id) || self.is(id, ItemKind::Form));
        let mut ideas = Vec::new();
        for used in self.uses(form).chain(parent) {
            let idea = self.idea_of(used).unwrap_or(used);
            if !self.is(idea, ItemKind::Task) && !ideas.contains(&idea) {
                ideas.push(idea);
            }
        }
        ideas
    }

    pub(crate) fn knowledge_type(&self, id: &str) -> Option<KnowledgeType> {
        let own = |id: &str| self.item(id)?.knowledge_type;
        own(id).or_else(|| own(self.idea_of(id)?))
    }

    pub(crate) fn knowledge(&self, id: &str) -> Option<&'static str> {
        Some(match self.knowledge_type(id)? {
            KnowledgeType::Fact => "fact",
            KnowledgeType::Skill => "skill",
            KnowledgeType::Causal => "causal model",
        })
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
            for next in used.chain(self.idea_of(id)) {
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
                kind: ItemKind::Question,
                title: title.into(),
                r#ref: Some(reference.into()),
                ..Item::default()
            });
            assert_eq!(map.title("outline.q"), shown, "{reference}");
        }
    }
}
