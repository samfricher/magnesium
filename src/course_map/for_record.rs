use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::json;

use super::evidence::Evidence;
use super::map::{Block, Map, Target};
use super::plan::{Standing, TaskState, words};
use super::request::ItemKind;
use super::scope::{Scoped, Slot, Weight};
use super::{cuts_not_agreed, days_left, store};
use crate::record::PlanEvidence;
use crate::workspace::Workspace;

#[derive(Clone, Default)]
pub(crate) struct Course {
    pub(crate) map: Rc<Map>,
    pub(crate) targets: Vec<RecordTarget>,
    pub(crate) unread: Option<String>,
}

#[derive(Clone)]
pub(crate) struct RecordTarget {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) at: Option<String>,
    pub(crate) next_minutes: Option<i64>,
    pub(crate) hours: Option<f64>,
    pub(crate) cut: BTreeSet<String>,
    pub(crate) scope: BTreeSet<String>,
    pub(crate) topics: BTreeMap<String, Topic>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) in_order: Vec<String>,
    pub(crate) ahead: Vec<Block>,
    pub(crate) solved: Vec<Block>,
}

#[derive(Clone)]
pub(crate) struct Topic {
    pub(crate) id: String,
    pub(crate) share: f64,
    pub(crate) beyond_forecast: f64,
}

fn owned<T: FromIterator<String>>(ids: &[&str]) -> T {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

impl RecordTarget {
    fn of(map: &Map, target: &Target) -> Self {
        let scoped = Scoped::new(map, target);
        let weights = scoped.weights();
        let topics = scoped.topics(&weights).into_iter();
        let topic = |weight: &Weight<'_>| Topic {
            id: weight.id.to_owned(),
            share: weight.share,
            beyond_forecast: weight.beyond,
        };
        let open = target.blocks.iter().filter(|block| block.done.is_none());
        let ahead: Vec<Block> = open.cloned().collect();
        Self {
            slug: target.slug.clone(),
            label: target.label.clone(),
            at: target.at.clone(),
            next_minutes: ahead.first().and_then(|block| block.minutes),
            hours: target.hours,
            cut: map
                .items
                .iter()
                .filter(|item| scoped.is_cut(&item.id))
                .map(|item| item.id.clone())
                .collect(),
            scope: owned(&scoped.items),
            topics: topics
                .map(|(id, weight)| (id.to_owned(), topic(weight)))
                .collect(),
            slots: scoped.slots(),
            in_order: course_order(&scoped),
            ahead,
            solved: Vec::new(),
        }
    }
}

impl Course {
    pub(crate) fn of(map: Map) -> Self {
        let targets = map.targets.iter();
        Self {
            targets: targets
                .map(|target| RecordTarget::of(&map, target))
                .collect(),
            map: Rc::new(map),
            unread: None,
        }
    }

    pub(crate) fn load(workspace: &Workspace, marks: &PlanEvidence) -> Self {
        match store::load(workspace) {
            Ok(Some((_, map))) => Self::of(map).after_answers(marks),
            Ok(None) => Self::default(),
            Err(why) => Self {
                unread: Some(why),
                ..Self::default()
            },
        }
    }

    pub(crate) fn target(&self, slug: Option<&str>) -> Option<&RecordTarget> {
        let mut targets = self.targets.iter();
        targets.find(|target| Some(&*target.slug) == slug)
    }

    pub(crate) fn after_answers(mut self, marks: &PlanEvidence) -> Self {
        let evidence = Evidence::of_marks(&self.map, marks);
        for (seen, target) in self.targets.iter_mut().zip(&self.map.targets) {
            let standing = Standing::new(&evidence, target);
            seen.next_minutes = standing.ahead().next.and_then(|block| block.minutes);
            seen.ahead.retain_mut(|block| {
                let only_sections = block.tasks.is_empty() && !block.sections.is_empty();
                let left = |task: &String| standing.task_state(task) == TaskState::Left;
                block.tasks.retain(left);
                only_sections || !block.tasks.is_empty()
            });
            seen.solved = target.blocks.clone();
            seen.solved.retain_mut(|block| {
                let solved = |task: &String| standing.task_state(task) == TaskState::Solved;
                block.tasks.retain(solved);
                !block.tasks.is_empty()
            });
        }
        self
    }

    pub(crate) fn plan_facts(&self, slug: &str, marks: &PlanEvidence) -> Option<PlanFacts> {
        let map = &*self.map;
        let target = map.target(slug)?;
        let evidence = Evidence::of_marks(map, marks);
        let standing = Standing::new(&evidence, target);
        let open = standing.open_blocks();
        if open.clone().all(|block| block.tasks.is_empty()) {
            return None;
        }
        let ahead = standing.ahead();
        let tasks = target.blocks.iter().flat_map(|block| block.tasks.iter());
        let done = tasks.filter(|task| standing.task_state(task) == TaskState::Done);
        let forms = standing.forms().all.into_iter();
        let untried = forms.filter(|(_, form)| !form.tried && !form.cut);
        let block = |block: &Block| {
            let own = |task| map.item(task).filter(|item| item.kind == ItemKind::Task);
            let own_ref = |task| own(task)?.r#ref.as_deref();
            let tasks = words(&block.tasks);
            let asked = tasks.flat_map(|task| map.asks(task).into_iter().chain(own_ref(task)));
            let under = words(&block.sections).flat_map(|section| map.under(section));
            let items = words(&block.tasks).chain(asked).chain(under);
            PlanBlock {
                n: block.n,
                title: block.title.clone(),
                minutes: block.minutes,
                items: items.map(str::to_owned).collect(),
            }
        };
        let not_agreed = cuts_not_agreed(&standing.scoped).into_iter();
        let skipped = ahead.skipped.iter().map(|(_, task)| *task);
        let solved = standing.solved().into_iter();
        let calendar_day = crate::study_day::now().date_naive();
        Some(PlanFacts {
            blocks: open.map(block).collect(),
            next: ahead.next.map(|block| block.n),
            skipped: skipped.map(str::to_owned).collect(),
            solved: solved.map(|(_, task)| task.to_owned()).collect(),
            broke: owned(&ahead.broke),
            answered: done.cloned().collect(),
            untried: untried.map(|(id, _)| id.to_owned()).collect(),
            not_agreed: not_agreed.map(|(reason, _)| reason.to_owned()).collect(),
            written_ms: target.written_ms,
            replan_asked_ms: target.replan_asked_ms,
            past: days_left(target.at.as_deref(), calendar_day).is_some_and(|days| days < 0),
        })
    }
}

fn course_order(scoped: &Scoped<'_>) -> Vec<String> {
    let map = scoped.map;
    let mut seen: BTreeSet<&str> = scoped.items.iter().chain(&scoped.cut).copied().collect();
    let mut order = Vec::new();
    for id in &scoped.items {
        order.push(*id);
        let under = map.under(id).into_iter().skip(1);
        order.extend(under.filter(|child| map.is_form(child) && seen.insert(child)));
    }
    owned(&order)
}

pub(crate) struct PlanBlock {
    pub(crate) n: i64,
    pub(crate) title: String,
    pub(crate) minutes: Option<i64>,
    pub(crate) items: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct PlanFacts {
    pub(crate) blocks: Vec<PlanBlock>,
    pub(crate) next: Option<i64>,
    pub(crate) skipped: Vec<String>,
    pub(crate) solved: Vec<String>,
    pub(crate) broke: Vec<String>,
    pub(crate) answered: Vec<String>,
    pub(crate) untried: Vec<String>,
    pub(crate) not_agreed: Vec<String>,
    pub(crate) written_ms: Option<i64>,
    pub(crate) replan_asked_ms: Option<i64>,
    pub(crate) past: bool,
}

pub(crate) fn replan_asked(workspace: &Workspace, slug: &str, now_ms: i64) -> Result<(), String> {
    let mut conn = store::open(workspace)?;
    let (tx, mut map) = store::begin(&mut conn)?;
    map.target_mut(slug).replan_asked_ms = Some(now_ms);
    store::save(&tx, &map)?;
    tx.commit().map_err(store::fail)
}

pub(crate) fn cut_from_lesson(
    workspace: &Workspace,
    target: &str,
    item: &str,
    reason: &str,
) -> Result<(), String> {
    let request = json!({
        "action": "write",
        "target": target,
        "scope": [{"ref": item, "state": "cut", "reason": reason, "confirmed": true}],
    });
    super::handle(workspace.root(), request).map(|_| ())
}
