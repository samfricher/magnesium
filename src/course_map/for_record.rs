use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use super::evidence::Evidence;
use super::map::{Item, Map, Target};
use super::plan::{Standing, TaskState};
use super::request::CourseMapRequest;
use super::scope::{Scoped, Slot};
use super::store::MapStore;
use super::{A_GUESS_WITH_REPAIR, cuts_not_agreed, days_left, today};
use crate::record::PlanEvidence;
use crate::sql::Sql;
use crate::workspace::Workspace;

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
    pub(crate) takes: BTreeMap<String, f64>,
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

pub(crate) fn knowledge_words(knowledge_type: &str) -> &'static str {
    match knowledge_type {
        "fact" => "fact",
        "skill" => "skill",
        _ => "causal model",
    }
}

fn owned<T: FromIterator<String>>(ids: &[&str]) -> T {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

impl RecordView {
    pub(crate) fn knowledge(&self, item: &str) -> Option<&'static str> {
        self.kinds.get(item).map(|known| knowledge_words(known))
    }

    pub(crate) fn of(map: &Map) -> Self {
        let mut view = Self {
            retired: map.retired.clone(),
            takes: map
                .takes
                .iter()
                .map(|(task, minutes)| (task.clone(), *minutes as f64 * A_GUESS_WITH_REPAIR))
                .collect(),
            ..Self::default()
        };
        let linked = |links: &BTreeMap<String, BTreeSet<String>>| {
            let lists = links.iter();
            let lists = lists.map(|(id, linked)| (id.clone(), linked.iter().cloned().collect()));
            lists.collect::<BTreeMap<String, Vec<String>>>()
        };
        view.uses = linked(&map.uses);
        view.used_by = linked(&map.used_by);
        view.confusable = linked(&map.confusable);
        for item in &map.items {
            let id = || item.id.clone();
            let top = map.above(&item.id).last().copied().unwrap_or(&item.id);
            view.items.insert(id(), item.title.clone());
            view.item_kinds.insert(id(), item.kind.clone());
            view.sections.insert(id(), top.to_owned());
            let known = map.knowledge_type(&item.id);
            view.kinds
                .extend(known.map(|known| (id(), known.to_owned())));
            let place = Place {
                title: titled_once(map, item),
                reference: item.r#ref.clone(),
                parent: item.parent.clone(),
                file: map.file_of(item).map(|file| file.path.clone()),
                start: item.anchor_start,
                end: item.anchor_end,
            };
            view.places.insert(id(), place);
        }
        for target in &map.targets {
            view.add_target(map, target);
        }
        view
    }

    fn add_target(&mut self, map: &Map, target: &Target) {
        let slug = &target.slug;
        let scoped = Scoped::new(map, target);
        let weights = scoped.weights();
        let topics = scoped.topics(&weights);
        let each = |part: fn(f64, f64) -> f64| {
            let topics = topics.iter();
            topics
                .map(|(id, topic)| ((*id).to_owned(), part(topic.share, topic.beyond)))
                .collect()
        };
        let open = target.blocks.iter().filter(|block| block.done.is_none());
        let rules = map.rules.iter().filter(|rule| rule.target == *slug);
        self.targets.push(RecordTarget {
            slug: slug.clone(),
            label: target.label.clone(),
            at: target.at.clone(),
            next_minutes: open.clone().next().and_then(|block| block.minutes),
            hours: target.hours,
            cut: owned(&scoped.cut),
            scope: owned(&scoped.items),
            shares: each(|share, _| share),
            beyond_forecast: each(|_, beyond| beyond),
            topics: topics
                .iter()
                .map(|(id, topic)| ((*id).to_owned(), topic.id.to_owned()))
                .collect(),
            slots: scoped.slots(),
            rule_at: rules.map(|rule| rule.at_ms).max(),
        });
        self.course.insert(slug.clone(), course_order(&scoped));
        if !target.blocks.is_empty() {
            let ahead = open.map(|block| BlockAhead {
                n: block.n,
                title: block.title.clone(),
                tasks: block.tasks.0.clone(),
                sections: block.sections.0.clone(),
                minutes: block.minutes,
                paper: block.opens_with.as_deref() == Some("paper"),
            });
            self.ahead.insert(slug.clone(), ahead.collect());
        }
    }

    pub(crate) fn after_answers(mut self, map: &Map, marks: &PlanEvidence) -> Self {
        let evidence = Evidence::of_marks(map, marks);
        for (seen, target) in self.targets.iter_mut().zip(&map.targets) {
            let standing = Standing::new(&evidence, target);
            seen.next_minutes = standing.ahead().next.and_then(|block| block.minutes);
            let Some(blocks) = self.ahead.get_mut(&target.slug) else {
                continue;
            };
            for block in blocks.iter_mut().filter(|block| !block.tasks.is_empty()) {
                block
                    .tasks
                    .retain(|task| standing.task_state(task) == TaskState::Left);
                if block.tasks.is_empty() {
                    block.sections.clear();
                }
            }
            blocks.retain(|block| !block.tasks.is_empty() || !block.sections.is_empty());
        }
        self
    }
}

fn titled_once(map: &Map, item: &Item) -> String {
    let run_together = |text: &str| -> String {
        let kept = text.chars().filter(|c| c.is_alphanumeric());
        kept.flat_map(char::to_lowercase).collect()
    };
    let reference = item.r#ref.as_deref().map(run_together);
    if reference.is_some_and(|reference| run_together(&item.title).contains(&reference)) {
        return item.title.clone();
    }
    map.title(&item.id)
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

pub(crate) fn record_view(workspace: &Workspace) -> Option<RecordView> {
    let map = Plan::load(workspace)?.map;
    let view = RecordView::of(&map);
    Some(match crate::record::plan_evidence(workspace) {
        Some(marks) => view.after_answers(&map, &marks),
        None => view,
    })
}

pub(crate) fn names_items(workspace: &Workspace) -> bool {
    let store = MapStore::open_existing(workspace).ok().flatten();
    let any = "SELECT EXISTS(SELECT 1 FROM items)";
    store.is_some_and(|store| store.conn.value(any, []).unwrap_or(false))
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
            written_ms: Some(0),
            ..Self::default()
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

    pub(crate) fn facts(&self, slug: &str, marks: &PlanEvidence) -> Option<PlanFacts> {
        let map = &self.map;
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
        let rolled = target.rolled.iter().map(|row| &row.task);
        let moved_on = rolled.filter(|task| open.clone().any(|b| b.tasks.contains(task)));
        let forms = standing.forms().all.into_iter();
        let untried = forms.filter(|(_, form)| !form.tried && !form.cut);
        let block = |block: &super::map::Block| {
            let mut items = BTreeSet::new();
            for task in block.tasks.iter() {
                items.insert(task.clone());
                let own = map.item(task).filter(|item| item.kind == "task");
                items.extend(own.and_then(|item| item.r#ref.clone()));
                items.extend(map.asks(task).into_iter().map(str::to_owned));
            }
            let under = block.sections.iter().flat_map(|section| map.under(section));
            items.extend(under.map(str::to_owned));
            PlanBlock {
                n: block.n,
                title: block.title.clone(),
                minutes: block.minutes,
                items,
            }
        };
        let skipped = ahead.skipped.iter().map(|(_, task)| *task);
        let mut facts = PlanFacts {
            blocks: open.clone().map(block).collect(),
            next: ahead.next.map(|block| block.n),
            skipped: skipped.map(str::to_owned).collect(),
            broke: owned(&ahead.broke),
            answered: done.cloned().collect(),
            moved_on: moved_on.cloned().collect(),
            untried: untried.map(|(id, _)| id.to_owned()).collect(),
            not_agreed: cuts_not_agreed(&standing.scoped)
                .into_iter()
                .map(|(reason, ..)| reason.to_owned())
                .collect(),
            written_ms: target.schedule.as_ref().map(|written| written.written_ms),
            replan_asked_ms: target
                .schedule
                .as_ref()
                .and_then(|written| written.replan_asked_ms),
            past: days_left(target.at.as_deref(), today()).is_some_and(|days| days < 0),
            titles: BTreeMap::new(),
        };
        let named = [
            &facts.skipped,
            &facts.broke,
            &facts.answered,
            &facts.moved_on,
            &facts.untried,
        ];
        let named = named.into_iter().flatten().map(String::as_str);
        let named = named.chain(ahead.left.iter().copied());
        let titles = named.map(|id| (id.to_owned(), map.title(id)));
        facts.titles = titles.collect();
        Some(facts)
    }

    pub(crate) fn replan_asked(&self, slug: &str, now_ms: i64) {
        let _ = self.store.conn.execute(
            "UPDATE schedules SET replan_asked_ms = ?2 WHERE target = ?1",
            rusqlite::params![slug, now_ms],
        );
    }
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
    super::handle(workspace.root(), request).map(|_| ())
}
