use std::collections::{BTreeMap, BTreeSet};

use super::evidence::Evidence;
use super::map::{Block, Carry, LeftOut, Map, Target};
use super::scope::Scoped;

pub(crate) struct Standing<'a> {
    pub(crate) map: &'a Map,
    pub(crate) target: &'a Target,
    pub(crate) evidence: &'a Evidence<'a>,
    pub(crate) scoped: Scoped<'a>,
    pub(crate) asked_by: BTreeMap<&'a str, Vec<String>>,
    pub(crate) in_block: BTreeMap<&'a str, i64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TaskState {
    Left,
    Done,
    Skipped,
}

#[derive(Default)]
pub(crate) struct Ahead<'a> {
    pub(crate) next: Option<&'a Block>,
    pub(crate) left: Vec<&'a str>,
    pub(crate) skipped: Vec<(i64, &'a str)>,
    pub(crate) broke: Vec<&'a str>,
}

impl<'a> Standing<'a> {
    pub(crate) fn new(evidence: &'a Evidence<'a>, target: &'a Target) -> Self {
        let map = evidence.map;
        let mut standing = Self {
            map,
            target,
            evidence,
            scoped: Scoped::new(map, target),
            asked_by: BTreeMap::new(),
            in_block: BTreeMap::new(),
        };
        for block in &target.blocks {
            for id in block.sections.iter().flat_map(|section| map.under(section)) {
                standing.in_block.entry(id).or_insert(block.n);
            }
            for task in block.tasks.iter() {
                if block.done.is_some() && standing.task_state(task) == TaskState::Left {
                    continue;
                }
                for id in map.reaches(task) {
                    let by = standing.asked_by.entry(id).or_default();
                    by.push(format!("{task} (block {})", block.n));
                }
            }
        }
        standing
    }

    pub(crate) fn counted(&self) -> impl Iterator<Item = &'a str> {
        let ids = self.scoped.items.iter().copied();
        ids.filter(|id| self.map.counted(id))
    }

    pub(crate) fn cut_count(&self) -> usize {
        let cut = self.scoped.cut.iter();
        cut.filter(|id| self.map.counted(id)).count()
    }

    pub(crate) fn open_blocks(&self) -> impl Iterator<Item = &'a Block> + Clone {
        let blocks = self.target.blocks.iter();
        blocks.filter(|block| block.done.is_none())
    }

    pub(crate) fn carried(&self, id: &str) -> Option<&'a Carry> {
        let mut carried = self.target.carried.iter();
        carried.find(|carry| {
            let mut blocks = self.target.blocks.iter();
            carry.idea == id && blocks.any(|block| block.tasks.contains(&carry.by_item))
        })
    }

    pub(crate) fn asked(&self, id: &str) -> bool {
        self.asked_by.contains_key(id) || self.carried(id).is_some()
    }

    pub(crate) fn needs_a_task(&self, id: &'a str) -> bool {
        if self.map.is_form(id) {
            return !self.asked_by.contains_key(id) && !self.evidence.tried(id);
        }
        !self.asked(id) && !self.scoped.is_spare(id)
    }

    pub(crate) fn with_no_task(&self) -> Vec<&'a str> {
        self.counted().filter(|id| self.needs_a_task(id)).collect()
    }

    pub(crate) fn task_state(&self, task: &str) -> TaskState {
        let Some(planned) = self.target.planned.get(task) else {
            return TaskState::Left;
        };
        let answered = self.evidence.answered_at(task);
        let passed = |id: &str| {
            let latest = self.evidence.marks.latest.get(id);
            latest.is_some_and(|(pass, at)| *pass && at > planned)
        };
        if answered.is_some_and(|at| at > *planned) {
            TaskState::Done
        } else if self.map.asks(task).into_iter().all(passed) {
            TaskState::Skipped
        } else {
            TaskState::Left
        }
    }

    pub(crate) fn ahead(&self) -> Ahead<'a> {
        let mut out = Ahead::default();
        for block in self.open_blocks() {
            let mut left = Vec::new();
            for task in block.tasks.iter().map(String::as_str) {
                match self.task_state(task) {
                    TaskState::Left => left.push(task),
                    TaskState::Skipped => out.skipped.push((block.n, task)),
                    TaskState::Done => {}
                }
                let planned = self.target.planned.get(task);
                for id in self.map.asks(task) {
                    let latest = self.evidence.marks.latest.get(id);
                    let missed_at = latest.filter(|(pass, _)| !pass).map(|(_, at)| at);
                    let broke = missed_at.zip(planned).is_some_and(|(at, from)| at > from);
                    if broke && !out.broke.contains(&id) {
                        out.broke.push(id);
                    }
                }
            }
            if out.next.is_none() && (block.tasks.is_empty() || !left.is_empty()) {
                out.next = Some(block);
                out.left = left;
            }
        }
        out
    }

    pub(crate) fn still_owed(&self, block: &'a Block) -> Vec<&'a str> {
        let tasks = block.tasks.iter().map(String::as_str);
        tasks
            .filter(|task| self.task_state(task) == TaskState::Left && !self.scoped.is_cut(task))
            .collect()
    }

    pub(crate) fn owed(&self, now_ms: i64) -> Vec<LeftOut> {
        let mut out = self.target.left_out.clone();
        let mut add = |item: &str, what: &str, block: &Block| {
            if !out.iter().any(|row| row.item == item) {
                out.push(LeftOut {
                    target: self.target.slug.clone(),
                    item: item.to_owned(),
                    what: what.to_owned(),
                    from_block: block.title.clone(),
                    at_ms: now_ms,
                });
            }
        };
        for block in &self.target.blocks {
            let mut tasks = self.still_owed(block);
            tasks.retain(|task| self.evidence.answered_at(task).is_none());
            for task in &tasks {
                add(task, "task", block);
                for id in self.map.asks(task) {
                    if self.map.is_form(id) && self.evidence.tried_by(id).is_empty() {
                        add(id, "form", block);
                    }
                }
            }
            if block.done.is_none() && (block.tasks.is_empty() || !tasks.is_empty()) {
                for section in block.sections.iter() {
                    add(section, "section", block);
                }
            }
        }
        out
    }

    pub(crate) fn asked_by_others(&self, task: &str) -> bool {
        let map = self.map;
        let asks = map.asks(task);
        if !asks.iter().any(|id| map.is_form(id)) {
            return false;
        }
        let tasks = self.open_blocks().flat_map(|block| block.tasks.iter());
        let mut others = tasks
            .filter(|other| *other != task)
            .flat_map(|other| map.asks(other))
            .collect::<BTreeSet<_>>();
        let behind = others
            .iter()
            .chain(&asks)
            .flat_map(|id| map.ideas_behind(id));
        let behind = behind.collect::<Vec<_>>();
        others.extend(behind);
        asks.iter()
            .filter(|id| map.is_form(id) || map.counted(id) || map.has_forms(id))
            .all(|id| others.contains(id) || !self.evidence.tried_by(id).is_empty())
    }

    pub(crate) fn left_out(&self, owed: &[LeftOut]) -> Vec<LeftOut> {
        let map = self.map;
        let blocks = self.open_blocks();
        let sections: BTreeSet<&str> = blocks.clone().flat_map(|b| words(&b.sections)).collect();
        let tasks: BTreeSet<&str> = blocks.flat_map(|b| words(&b.tasks)).collect();
        let asks: BTreeSet<&str> = tasks.iter().flat_map(|task| map.asks(task)).collect();
        let held = || sections.iter().chain(&tasks).chain(&asks).copied();
        let places: BTreeSet<&str> = held().chain(held().flat_map(|id| map.above(id))).collect();
        let still_out = |row: &&LeftOut| {
            let id = row.item.as_str();
            map.item(id).is_some()
                && !self.scoped.is_cut(id)
                && match row.what.as_str() {
                    "task" => {
                        !tasks.contains(id)
                            && self.evidence.answered_at(id).is_none()
                            && !self.asked_by_others(id)
                    }
                    "form" => !asks.contains(id) && self.evidence.tried_by(id).is_empty(),
                    _ => {
                        !places.contains(id)
                            && !map.above(id).iter().any(|up| sections.contains(up))
                    }
                }
        };
        owed.iter().filter(still_out).cloned().collect()
    }

    pub(crate) fn forms(&self) -> Forms<'a> {
        let map = self.map;
        let mut out = Forms::default();
        let mut under = |idea: &'a str, form: &'a str| {
            let at = out.ideas.iter().position(|(id, _)| *id == idea);
            let at = at.unwrap_or_else(|| {
                out.ideas.push((idea, Vec::new()));
                out.ideas.len() - 1
            });
            if !out.ideas[at].1.contains(&form) {
                out.ideas[at].1.push(form);
            }
        };
        for id in self.scoped.items.iter().chain(&self.scoped.cut).copied() {
            let forms = map.children(id).filter(|child| map.kind(child) == "form");
            match map.kind(id) {
                "form" | "bridge" => map
                    .ideas_behind(id)
                    .into_iter()
                    .for_each(|idea| under(idea, id)),
                "idea" | "foundation" if !self.scoped.leaves_out(id) => {
                    if map.counted(id) {
                        out.without.push(id);
                    }
                    forms.for_each(|form| under(id, form));
                }
                "exercise" | "question" | "example"
                    if !self.scoped.leaves_out(id)
                        && map.counted(id)
                        && map.uses(id).any(|used| map.has_forms(used))
                        && !map.uses(id).any(|used| map.is_form(used)) =>
                {
                    out.no_form_link.push(id);
                }
                _ => {}
            }
        }
        out.ideas.retain(|(idea, _)| !self.scoped.leaves_out(idea));
        out.without
            .retain(|idea| !out.ideas.iter().any(|(id, _)| id == idea));
        for id in out.ideas.iter().flat_map(|(_, forms)| forms) {
            out.all.entry(id).or_insert_with(|| Form {
                tried: !self.evidence.tried_by(id).is_empty(),
                tasks: self.asked_by.get(id).cloned().unwrap_or_default(),
                cut: self.scoped.leaves_out(id),
            });
        }
        out
    }
}

pub(crate) fn words(ids: &[String]) -> impl Iterator<Item = &str> {
    ids.iter().map(String::as_str)
}

pub(crate) struct Form {
    pub(crate) tried: bool,
    pub(crate) tasks: Vec<String>,
    pub(crate) cut: bool,
}

impl Form {
    pub(crate) fn state(&self) -> String {
        let tasks = self.tasks.join(", ");
        match (self.cut, self.tried, self.tasks.is_empty()) {
            (true, ..) => "cut".to_owned(),
            (_, true, true) => "tried".to_owned(),
            (_, true, false) => format!("tried; again in {tasks}"),
            (_, false, true) => "no task".to_owned(),
            (_, false, false) => format!("in {tasks}"),
        }
    }

    pub(crate) fn missing(&self) -> bool {
        !self.cut && !self.tried && self.tasks.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Forms<'a> {
    pub(crate) all: BTreeMap<&'a str, Form>,
    pub(crate) ideas: Vec<(&'a str, Vec<&'a str>)>,
    pub(crate) without: Vec<&'a str>,
    pub(crate) no_form_link: Vec<&'a str>,
}

impl<'a> Forms<'a> {
    pub(crate) fn missing(&self) -> Vec<&'a str> {
        let mut ids = Vec::new();
        for id in self.ideas.iter().flat_map(|(_, forms)| forms) {
            if self.all[id].missing() && !ids.contains(id) {
                ids.push(*id);
            }
        }
        ids
    }
}
