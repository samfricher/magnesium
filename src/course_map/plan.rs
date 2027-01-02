use std::collections::BTreeMap;

use super::evidence::Evidence;
use super::in_group;
use super::map::{Block, Carry, Map, Target};
use super::request::ItemKind;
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
    Solved,
    Cut,
}

#[derive(Default)]
pub(crate) struct Ahead<'a> {
    pub(crate) next: Option<&'a Block>,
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
                let never_asked = match standing.task_state(task) {
                    TaskState::Left | TaskState::Solved => block.done.is_some(),
                    state => state == TaskState::Cut,
                };
                if never_asked {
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
        let carry = self.target.carried.get(id)?;
        let mut blocks = self.target.blocks.iter();
        blocks
            .any(|block| block.tasks.contains(&carry.by))
            .then_some(carry)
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
        let cut = self.scoped.is_cut(task);
        let Some(planned) = self.target.planned.get(task) else {
            return if cut { TaskState::Cut } else { TaskState::Left };
        };
        let answered = self.evidence.answered_at(task);
        let passed = |id: &str| {
            let latest = self.evidence.marks.latest.get(id);
            latest.is_some_and(|(pass, at)| *pass && at > planned)
        };
        if answered.is_some_and(|at| at > *planned) {
            TaskState::Done
        } else if cut {
            TaskState::Cut
        } else if self.map.asks(task).into_iter().all(passed) {
            TaskState::Skipped
        } else if self.evidence.solved_at(task) > Some(*planned) {
            TaskState::Solved
        } else {
            TaskState::Left
        }
    }

    pub(crate) fn solved(&self) -> Vec<(i64, &'a str)> {
        let blocks = self.target.blocks.iter();
        let tasks = blocks.flat_map(|block| words(&block.tasks).map(|task| (block.n, task)));
        tasks
            .filter(|(_, task)| self.task_state(task) == TaskState::Solved)
            .collect()
    }

    pub(crate) fn ahead(&self) -> Ahead<'a> {
        let mut out = Ahead::default();
        for block in self.open_blocks() {
            let mut left = false;
            for task in block.tasks.iter().map(String::as_str) {
                match self.task_state(task) {
                    TaskState::Left => left = true,
                    TaskState::Skipped => out.skipped.push((block.n, task)),
                    TaskState::Solved | TaskState::Done | TaskState::Cut => {}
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
            if out.next.is_none() && (block.tasks.is_empty() || left) {
                out.next = Some(block);
            }
        }
        out
    }

    pub(crate) fn still_owed(&self, block: &'a Block) -> Vec<&'a str> {
        let tasks = block.tasks.iter().map(String::as_str);
        tasks
            .filter(|task| self.task_state(task) == TaskState::Left)
            .collect()
    }

    pub(crate) fn forms(&self) -> Forms<'a> {
        let map = self.map;
        let mut out = Forms::default();
        let mut under = |idea: &'a str, form: &'a str| {
            let forms = in_group(&mut out.ideas, idea);
            if !forms.contains(&form) {
                forms.push(form);
            }
        };
        for id in self.scoped.items.iter().chain(&self.scoped.cut).copied() {
            let forms = map
                .children(id)
                .filter(|child| map.is(child, ItemKind::Form));
            let Some(kind) = map.kind(id) else { continue };
            match kind {
                ItemKind::Form | ItemKind::Bridge => map
                    .ideas_behind(id)
                    .into_iter()
                    .for_each(|idea| under(idea, id)),
                ItemKind::Idea | ItemKind::Foundation if !self.scoped.leaves_out(id) => {
                    if map.counted(id) {
                        out.without.push(id);
                    }
                    forms.for_each(|form| under(id, form));
                }
                _ if kind.is_problem()
                    && !self.scoped.leaves_out(id)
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
