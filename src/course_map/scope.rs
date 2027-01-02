use std::collections::{BTreeMap, BTreeSet};

use super::map::{File, Item, Map, Origin, Placed, Target};
use super::request::{ItemKind, SlotWrite};
use super::tenth;

pub(crate) struct Scoped<'a> {
    pub(crate) map: &'a Map,
    pub(crate) target: &'a Target,
    states: BTreeMap<&'a str, &'a Placed>,
    pub(crate) items: Vec<&'a str>,
    pub(crate) cut: Vec<&'a str>,
    placed: BTreeSet<&'a str>,
}

impl<'a> Scoped<'a> {
    pub(crate) fn new(map: &'a Map, target: &'a Target) -> Self {
        let states = target.scope.iter();
        let mut scoped = Self {
            map,
            target,
            states: states.map(|row| (&*row.r#ref, &row.placed)).collect(),
            items: Vec::new(),
            cut: Vec::new(),
            placed: BTreeSet::new(),
        };
        let codes = map.files.iter().map(|file| (&*file.code, Vec::new()));
        let mut files: BTreeMap<&str, Vec<&str>> = codes.collect();
        for item in &map.items {
            if let Some(inside) = item.file.as_deref().and_then(|code| files.get_mut(code)) {
                inside.push(&item.id);
            }
        }
        let mut seen = BTreeSet::new();
        for row in target.scope.iter().filter(|row| row.placed == Placed::In) {
            let inside = files.get(&*row.r#ref).cloned();
            for id in inside.unwrap_or_else(|| map.under(&row.r#ref)) {
                if map.is(id, ItemKind::Task) || !seen.insert(id) {
                    continue;
                }
                if scoped.state_is_cut(id) {
                    scoped.cut.push(id);
                } else {
                    scoped.items.push(id);
                }
            }
        }
        let every = || map.items.iter().map(|item| &*item.id);
        let cut = every().filter(|id| !seen.contains(id) && scoped.leaves_out(id));
        let cut = cut.collect::<Vec<_>>();
        scoped.cut.extend(cut);
        scoped.placed = scoped.items.iter().copied().collect();
        let bridges = every().filter(|id| {
            map.is(id, ItemKind::Bridge)
                && !scoped.holds(id)
                && !scoped.leaves_out(id)
                && map.uses.contains_key(*id)
                && map.uses(id).all(|used| scoped.holds(used))
        });
        let bridges = bridges.collect::<Vec<_>>();
        scoped.placed.extend(&bridges);
        scoped.items.extend(bridges);
        scoped
    }

    pub(crate) fn holds(&self, id: &str) -> bool {
        self.placed.contains(id)
    }

    fn state_is_cut(&self, id: &str) -> bool {
        let file = self.map.item(id).and_then(|item| item.file.as_deref());
        let mut places = std::iter::once(id).chain(self.map.above(id)).chain(file);
        let nearest = places.find_map(|place| self.states.get(place));
        matches!(nearest, Some(Placed::Cut { .. }))
    }

    pub(crate) fn leaves_out(&self, id: &str) -> bool {
        !self.map.is(id, ItemKind::Task) && self.state_is_cut(id)
    }

    pub(crate) fn is_cut(&self, id: &str) -> bool {
        let asked = self.map.asks(id);
        let only_asks = self.map.asks_what_it_uses(id) && !self.states.contains_key(id);
        self.state_is_cut(id) || only_asks && asked.iter().all(|used| self.state_is_cut(used))
    }

    pub(crate) fn cuts(&self) -> impl Iterator<Item = Cut<'a>> + use<'a> {
        self.target
            .scope
            .iter()
            .filter_map(|row| match &row.placed {
                Placed::In => None,
                Placed::Cut { reason, agreed } => Some(Cut {
                    r#ref: &row.r#ref,
                    reason,
                    agreed: *agreed,
                }),
            })
    }

    pub(crate) fn is_spare(&self, id: &str) -> bool {
        let map = self.map;
        let direct = |used: &str| {
            !map.is(id, ItemKind::Question)
                && !map.is_problem(used)
                && !map.is(used, ItemKind::Task)
        };
        map.is_problem(id)
            && map
                .uses(id)
                .any(|used| self.holds(used) && (map.is_form(used) || direct(used)))
    }

    fn live_slots(&self) -> Vec<LiveSlot<'a>> {
        let map = self.map;
        let can_ask =
            |inside: &[&str]| self.items.is_empty() || inside.iter().any(|id| self.holds(id));
        let live = |slot: &'a SlotWrite| {
            let named = slot.items.iter().map(String::as_str);
            let asks = named
                .filter(|id| map.item(id).is_some() && !self.leaves_out(id))
                .map(|id| {
                    let mut inside = map.under(id);
                    if map.asks_what_it_uses(id) {
                        inside.extend(map.uses(id));
                    }
                    (id, inside)
                })
                .filter(|(_, inside)| can_ask(inside))
                .collect::<Vec<_>>();
            (!asks.is_empty()).then_some(LiveSlot { slot, asks })
        };
        self.target.forecast.slots.iter().filter_map(live).collect()
    }

    pub(crate) fn slots(&self) -> Vec<Slot> {
        let whole = self.target.forecast.whole_paper();
        let live = self.live_slots().into_iter();
        live.map(|LiveSlot { slot, asks: live }| {
            let mut asks: BTreeMap<String, f64> = BTreeMap::new();
            let listed = live.len() as f64;
            for (at, (_, inside)) in live.into_iter().enumerate() {
                let likely = 2.0 * (listed - at as f64) / (listed + 1.0);
                for one in inside {
                    let kept = asks.entry(one.to_owned()).or_insert(0.0);
                    *kept = kept.max(likely);
                }
            }
            Slot {
                title: slot.title.clone(),
                share: 100.0 * slot.marks * slot.sure.chance() / whole,
                asks,
            }
        })
        .collect()
    }

    pub(crate) fn weights(&self) -> Vec<Weight<'a>> {
        let map = self.map;
        let tops = self.items.iter().copied().filter(|id| {
            let parent = map.item(id).and_then(|item| item.parent.as_deref());
            matches!(
                map.kind(id),
                Some(ItemKind::Section | ItemKind::Reading | ItemKind::Idea)
            ) && parent.is_none_or(|parent| !self.holds(parent))
        });
        let mut rows = tops
            .map(|id| Weight::new(map, id))
            .collect::<Vec<Weight<'_>>>();
        let mut holders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, row) in rows.iter().enumerate() {
            for id in &row.inside {
                holders.entry(id).or_default().push(at);
            }
        }
        let hit = |id: &str| {
            let bridges = map.uses(id).filter(|used| map.is(used, ItemKind::Bridge));
            let behind = bridges.flat_map(|bridge| map.ideas_behind(bridge));
            let touched = std::iter::once(id).chain(map.uses(id)).chain(behind);
            let hit = touched.filter_map(|id| holders.get(id)).flatten().copied();
            hit.collect::<BTreeSet<_>>()
        };

        let others = map
            .targets
            .iter()
            .filter(|other| other.slug != self.target.slug);
        let elsewhere = others
            .flat_map(|other| Scoped::new(map, other).items)
            .filter(|id| !self.holds(id) && !self.leaves_out(id))
            .collect::<BTreeSet<_>>();
        let whole = |item: &Item| {
            let parent = map.item(item.parent.as_deref()?)?;
            parent.kind.is_problem().then_some(parent)
        };
        let exercises = map
            .items
            .iter()
            .filter(|item| item.kind == ItemKind::Exercise);
        for item in exercises.filter(|item| whole(item).is_none()) {
            let listed = self.holds(&item.id)
                || (!self.leaves_out(&item.id)
                    && !map.uses(&item.id).any(|used| elsewhere.contains(used)));
            for at in hit(&item.id).into_iter().filter(|_| listed) {
                rows[at].listed += 1;
            }
        }
        let questions = map
            .items
            .iter()
            .filter(|item| item.kind == ItemKind::Question);
        let marked = |id: &str| {
            let above = map
                .item(id)
                .filter(|above| above.kind == ItemKind::Question);
            above.is_some_and(|above| above.marks.is_some())
        };
        for question in questions.filter(|item| !map.above(&item.id).into_iter().any(marked)) {
            let sources = map.uses(&question.id).filter(|used| map.is_problem(used));
            let traced = std::iter::once(&*question.id).chain(sources);
            let hit: BTreeSet<_> = traced.flat_map(hit).collect();
            for at in &hit {
                rows[*at].paper_marks += question.marks.unwrap_or(0.0) / hit.len() as f64;
            }
        }
        for LiveSlot { slot, asks } in self.live_slots() {
            let hits = asks.iter().map(|(id, _)| hit(id));
            let hits = hits.filter(|hit| !hit.is_empty()).collect::<Vec<_>>();
            for hit in &hits {
                for at in hit {
                    rows[*at].expected +=
                        slot.marks * slot.sure.chance() / (hits.len() * hit.len()) as f64;
                }
            }
        }
        share_out(map, &mut rows, self.target.forecast.whole_paper());
        rows
    }

    pub(crate) fn topics<'w>(
        &self,
        weights: &'w [Weight<'a>],
    ) -> BTreeMap<&'a str, &'w Weight<'a>> {
        let mut topics = BTreeMap::new();
        for weight in weights {
            topics.extend(weight.inside.iter().map(|id| (*id, weight)));
        }
        let mut left = self.items.clone();
        left.retain(|id| !topics.contains_key(id));
        left.sort_by_key(|id| !self.map.is_form(id));
        for id in left {
            let used = self.map.uses(id).chain(self.map.ideas_behind(id));
            let most = used
                .filter_map(|used| topics.get(used).copied())
                .max_by(|a, b| a.share.total_cmp(&b.share));
            topics.extend(most.map(|weight| (id, weight)));
        }
        topics
    }
}

pub(crate) struct Cut<'a> {
    pub(crate) r#ref: &'a str,
    pub(crate) reason: &'a str,
    pub(crate) agreed: bool,
}

struct LiveSlot<'a> {
    slot: &'a SlotWrite,
    asks: Vec<(&'a str, Vec<&'a str>)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub(crate) title: String,
    pub(crate) share: f64,
    pub(crate) asks: BTreeMap<String, f64>,
}

pub(crate) struct Weight<'a> {
    pub(crate) id: &'a str,
    pub(crate) inside: BTreeSet<&'a str>,
    pub(crate) material: u32,
    pub(crate) unit: &'static str,
    pub(crate) listed: usize,
    pub(crate) paper_marks: f64,
    pub(crate) expected: f64,
    pub(crate) share: f64,
    pub(crate) beyond: f64,
}

impl<'a> Weight<'a> {
    fn new(map: &'a Map, id: &'a str) -> Self {
        let inside: BTreeSet<&str> = map.under(id).into_iter().collect();
        let item = map.item(id);
        let (material, unit) = if item
            .and_then(|item| map.file_of(item))
            .is_some_and(File::pdf)
        {
            let span = item.and_then(|item| item.anchor_end.zip(item.anchor_start));
            let pages = span.map_or(1, |(end, start)| end.saturating_sub(start) + 1);
            (pages, "pages")
        } else {
            let of_the_file =
                |id: &&&str| map.item(id).is_some_and(|i| i.origin == Origin::Extracted);
            let headings = inside.iter().filter(of_the_file).count();
            (headings.max(1) as u32, "headings")
        };
        Self {
            id,
            inside,
            material,
            unit,
            listed: 0,
            paper_marks: 0.0,
            expected: 0.0,
            share: 0.0,
            beyond: 0.0,
        }
    }
}

const SHARE_FLOOR: f64 = 1.0 / 3.0;

fn share_out(map: &Map, rows: &mut [Weight<'_>], whole_paper: f64) {
    let sum = |part: fn(&Weight<'_>) -> f64| rows.iter().map(part).sum::<f64>();
    let of = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };
    let placed = sum(|row| row.expected);
    let listed = sum(|row| row.listed as f64);
    let paper = sum(|row| row.paper_marks);
    let sure = of(placed, whole_paper);
    let told_by = [listed, paper].iter().filter(|told| **told > 0.0).count();

    let holds = |row: &Weight<'_>, what: fn(ItemKind) -> bool| {
        let mut inside = row.inside.iter().filter_map(|id| map.kind(id));
        inside.any(what)
    };
    let teaches = |kind: ItemKind| kind.is_idea() || kind == ItemKind::Form;
    let tests = |kind| {
        matches!(
            kind,
            ItemKind::Bridge | ItemKind::Exercise | ItemKind::Question
        )
    };
    let taught = rows.iter().any(|row| holds(row, teaches));
    let asks = |row: &Weight<'_>| {
        !taught
            || row.listed > 0
            || row.paper_marks > 0.0
            || row.expected > 0.0
            || holds(row, teaches)
            || holds(row, tests)
    };
    let asked = rows.iter().filter(|row| asks(row));
    let material: f64 = asked.clone().map(|row| f64::from(row.material)).sum();
    let floor = SHARE_FLOOR / asked.count() as f64;

    for row in rows {
        let (floor, material) = match asks(row) {
            true => (floor, of(f64::from(row.material), material)),
            false => (0.0, 0.0),
        };
        let emphasis = match told_by {
            0 => material,
            _ => (of(row.listed as f64, listed) + of(row.paper_marks, paper)) / told_by as f64,
        };
        let beyond = (1.0 - sure) * emphasis;
        let foreseen = of(sure * row.expected, placed);
        let percent = |part: f64| ((floor + (1.0 - SHARE_FLOOR) * part) * 1000.0).round() / 10.0;
        row.share = percent(foreseen + beyond);
        row.beyond = percent(beyond);
        row.paper_marks = tenth(row.paper_marks);
        row.expected = tenth(row.expected);
    }
}

pub(crate) fn share_basis(weights: &[Weight<'_>]) -> &'static str {
    if weights.iter().any(|w| w.expected > 0.0) {
        return "the paper this plan expects, as far as it is sure of it, and past that the listed exercises and past papers";
    }
    let listed = weights.iter().any(|w| w.listed > 0);
    let papers = weights.iter().any(|w| w.paper_marks > 0.0);
    match (listed, papers) {
        (true, true) => {
            "the instructor's listed exercises and the marks the instructor's past papers gave"
        }
        (true, false) => "the instructor's listed exercises",
        (false, true) => "the marks the instructor's past papers gave",
        (false, false) => {
            "its slides or pages, as the map has no listed exercise and no past paper with marks"
        }
    }
}
