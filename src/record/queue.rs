use std::collections::{BTreeMap, BTreeSet};

use super::schedule::ItemPlan;
use super::untried::Untried;
use crate::course_map::{Map, OpensWith, RecordTarget, Slot};

#[derive(Clone, Debug)]
pub(crate) struct Form {
    pub(crate) item: String,
    pub(crate) inside: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) enum Ask {
    Again(Option<Form>),
    Due,
    New { tries: Vec<String> },
    Paper { tasks: Vec<String> },
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) item: String,
    pub(crate) ask: Ask,
    pub(crate) carries: Vec<String>,
    pub(crate) block: Option<(i64, String)>,
    pub(crate) first_pass: bool,
    pub(crate) likely: Vec<String>,
    pub(crate) minutes: f64,
    pub(crate) solved: bool,
    need: f64,
}

impl Entry {
    pub(crate) const fn why(&self) -> &'static str {
        match self.ask {
            Ask::Again(_) => "again",
            Ask::Due => "due",
            Ask::New { .. } | Ask::Paper { .. } if self.solved => "given",
            Ask::New { .. } | Ask::Paper { .. } => "new",
        }
    }

    pub(crate) const fn is_check(&self) -> bool {
        matches!(self.ask, Ask::Again(_) | Ask::Due)
    }

    pub(crate) const fn form(&self) -> Option<&Form> {
        match &self.ask {
            Ask::Again(form) => form.as_ref(),
            Ask::Due | Ask::New { .. } | Ask::Paper { .. } => None,
        }
    }

    pub(crate) fn paper(&self) -> &[String] {
        match &self.ask {
            Ask::Paper { tasks } => tasks,
            _ => &[],
        }
    }

    pub(crate) fn tries(&self) -> &[String] {
        match &self.ask {
            Ask::New { tries } => tries,
            _ => &[],
        }
    }

    fn named(&self) -> impl Iterator<Item = &str> {
        let form = self.form().into_iter();
        let form = form.flat_map(|form| std::iter::once(&form.item).chain(&form.inside));
        std::iter::once(&self.item)
            .chain(self.tries())
            .chain(self.paper())
            .chain(&self.carries)
            .chain(form)
            .map(String::as_str)
    }

    pub(crate) fn asks(&self, item: &str) -> bool {
        self.named().any(|asked| asked == item)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Home<'a> {
    Slot(usize),
    Topic(&'a str),
}

struct Homes<'a> {
    map: &'a Map,
    target: Option<&'a RecordTarget>,
}

impl<'a> Homes<'a> {
    fn slots(&self) -> &'a [Slot] {
        self.target.map_or(&[], |target| &target.slots)
    }

    fn topic(&self, item: &'a str) -> Option<&'a str> {
        let topics = self.target.map(|target| &target.topics);
        let Some(topics) = topics.filter(|topics| !topics.is_empty()) else {
            return Some(self.map.above(item).last().copied().unwrap_or(item));
        };
        let own = topics
            .get(item)
            .or_else(|| topics.get(self.map.idea_of(item)?));
        let used = || {
            let used = self.map.uses(item).filter_map(|used| topics.get(used));
            used.max_by(|a, b| a.share.total_cmp(&b.share))
        };
        own.or_else(used).map(|topic| &*topic.id)
    }

    fn of(&self, item: &'a str) -> impl Iterator<Item = Home<'a>> {
        let slots = self.slots().iter().enumerate();
        let slots = slots.filter(move |(_, slot)| slot.asks.contains_key(item));
        let slots = slots.map(|(n, _)| Home::Slot(n));
        slots.chain(self.topic(item).map(Home::Topic))
    }

    fn stakes(&self, entry: &'a Entry) -> BTreeMap<Home<'a>, f64> {
        let mut stakes: BTreeMap<Home, f64> = BTreeMap::new();
        for item in entry.named() {
            for home in self.of(item) {
                let marks = match home {
                    Home::Slot(n) => self.slots()[n].share * self.slots()[n].asks[item],
                    Home::Topic(topic) => self
                        .target
                        .and_then(|target| target.topics.get(topic))
                        .map_or(1.0, |topic| topic.beyond_forecast),
                };
                let most = stakes.entry(home).or_insert(marks);
                *most = most.max(marks);
            }
        }
        stakes
    }
}

fn main_topic<'a>(stakes: &BTreeMap<Home<'a>, f64>) -> Option<Home<'a>> {
    let topics = stakes.iter().rev();
    let topics = topics.filter(|(home, _)| matches!(home, Home::Topic(_)));
    let most = topics.max_by(|a, b| a.1.total_cmp(b.1));
    most.map(|(home, _)| home.clone())
}

fn new_work(
    map: &Map,
    target: Option<&RecordTarget>,
    untried: &[&Untried],
    usual: f64,
) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();
    for one in untried {
        let set = one.to_set();
        let block = one.block.as_ref().zip(target).and_then(|((n, _), target)| {
            let mut ahead = target.ahead.iter();
            ahead.find(|block| block.n == *n && block.opens_with == Some(OpensWith::Paper))
        });
        let same = |entry: &&mut Entry| match &entry.ask {
            Ask::Paper { .. } => block.is_some() && entry.block == one.block,
            _ => block.is_none() && entry.item == set,
        };
        match (
            found.iter_mut().find(same).map(|entry| &mut entry.ask),
            block,
        ) {
            (Some(Ask::New { tries }), _) => tries.push(one.item.clone()),
            (Some(Ask::Paper { tasks }), _) if !tasks.iter().any(|task| task == set) => {
                tasks.push(set.to_owned());
            }
            (Some(_), _) => {}
            (None, paper) => found.push(Entry {
                item: set.to_owned(),
                ask: match paper {
                    Some(_) => Ask::Paper {
                        tasks: vec![set.to_owned()],
                    },
                    None => Ask::New {
                        tries: vec![one.item.clone()],
                    },
                },
                carries: Vec::new(),
                block: one.block.clone(),
                first_pass: false,
                likely: Vec::new(),
                minutes: paper
                    .and_then(|block| block.minutes.map(|minutes| minutes as f64))
                    .or_else(|| map.minutes_for(set))
                    .unwrap_or(usual),
                solved: false,
                need: 1.0,
            }),
        }
    }
    found
}

fn add_check(
    map: &Map,
    plan: &ItemPlan,
    checks: &mut Vec<Entry>,
    new: &mut Vec<Entry>,
    usual: f64,
) {
    let uses_it = |task: &str| map.uses(task).any(|used| used == plan.item);
    let asks_it = |tried: &String| map.idea_of(tried) == Some(plan.item);
    let mut formed = checks.iter_mut();
    let formed = formed.find(|entry| {
        let form = entry.form();
        form.is_some_and(|form| uses_it(form.inside.as_ref().unwrap_or(&form.item)))
    });
    if let Some(entry) = formed {
        entry.carries.push(plan.item.to_owned());
        return;
    }
    let mut single = None;
    for (at, entry) in new.iter_mut().enumerate() {
        let Ask::New { tries } = &entry.ask else {
            continue;
        };
        let form = tries.iter().find(|tried| asks_it(tried));
        if form.is_some() && tries.len() == 1 && entry.carries.is_empty() && !plan.held() {
            single = Some(at);
            break;
        }
        if form.is_some() || uses_it(&entry.item) {
            entry.carries.push(plan.item.to_owned());
            return;
        }
    }
    let taken = single.map(|at| new.remove(at));
    let form = taken.as_ref().map(|entry| Form {
        item: entry.tries()[0].clone(),
        inside: (entry.item != entry.tries()[0]).then(|| entry.item.clone()),
    });
    let (ask, need) = match plan.held() {
        true => (Ask::Due, 1.0 - plan.recall_then),
        false => (Ask::Again(form), 1.0 / plan.missed_days.max(1) as f64),
    };
    checks.push(Entry {
        item: plan.item.to_owned(),
        ask,
        carries: Vec::new(),
        block: taken.and_then(|entry| entry.block),
        first_pass: false,
        likely: Vec::new(),
        minutes: usual,
        solved: false,
        need,
    });
}

pub(super) struct Waiting<'a> {
    pub(super) map: &'a Map,
    pub(super) target: Option<&'a RecordTarget>,
    pub(super) checks: Vec<&'a ItemPlan<'a>>,
    pub(super) untried: Vec<&'a Untried>,
    pub(super) solved: Vec<&'a Untried>,
    pub(super) given_away: BTreeSet<String>,
    pub(super) met: Vec<&'a str>,
    pub(super) done: Vec<&'a str>,
    pub(super) usual: f64,
}

fn solved_last(waiting: &Waiting) -> impl Iterator<Item = Entry> {
    let solved = new_work(waiting.map, None, &waiting.solved, waiting.usual);
    solved.into_iter().map(|entry| Entry {
        solved: true,
        ..entry
    })
}

pub(super) fn line_up(waiting: &Waiting) -> Vec<Entry> {
    let map = waiting.map;
    let homes = Homes {
        map,
        target: waiting.target,
    };
    let mut new = new_work(map, waiting.target, &waiting.untried, waiting.usual);
    let later = |entry: &Entry| {
        let mut asked = std::iter::once(&entry.item).chain(entry.tries());
        asked.any(|item| waiting.given_away.contains(item))
    };
    let given_away: Vec<Entry> = new.extract_if(.., |entry| later(entry)).collect();
    let mut all: Vec<Entry> = Vec::new();
    for plan in &waiting.checks {
        add_check(map, plan, &mut all, &mut new, waiting.usual);
    }
    all.append(&mut new);
    let stakes: Vec<BTreeMap<Home, f64>> = all.iter().map(|entry| homes.stakes(entry)).collect();
    let main: Vec<Option<Home>> = stakes.iter().map(main_topic).collect();
    let mut opened: BTreeSet<Home> = waiting.met.iter().flat_map(|item| homes.of(item)).collect();
    let mut given: BTreeMap<Home, u32> = BTreeMap::new();
    for home in waiting.done.iter().flat_map(|item| homes.of(item)) {
        *given.entry(home).or_default() += 1;
    }
    let idea = |item: &str| map.idea_of(item).unwrap_or(item).to_owned();
    let teaches: Vec<BTreeSet<String>> = all
        .iter()
        .map(|entry| entry.tries().iter().map(|item| idea(item)).collect())
        .collect();
    let mut known: BTreeSet<String> = waiting.met.iter().map(|item| idea(item)).collect();
    let mut left: Vec<usize> = (0..all.len()).collect();
    let mut order: Vec<(usize, bool)> = Vec::with_capacity(all.len());
    while !left.is_empty() {
        let value = |at: usize| {
            let asked = matches!(all[at].ask, Ask::Again(_) | Ask::New { .. });
            let slots = stakes[at]
                .keys()
                .filter(|home| matches!(home, Home::Slot(_)));
            let mut opening = slots.chain(&main[at]);
            let opens = asked && opening.any(|home| !opened.contains(home));
            let marks = stakes[at].iter();
            let marks = marks.map(|(home, marks)| {
                marks / f64::from(1 + given.get(home).copied().unwrap_or_default())
            });
            let worth = marks.sum::<f64>() * all[at].need / all[at].minutes.max(0.5);
            (opens, worth)
        };
        let best = left.iter().rev().map(|at| (value(*at), *at));
        let best = best.max_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let Some((_, mut at)) = best else { break };
        let mut seen = BTreeSet::from([at]);
        loop {
            let needs = teaches[at].iter().flat_map(|idea| map.uses(idea));
            let needs: BTreeSet<&str> = needs
                .filter(|used| !teaches[at].contains(*used) && !known.contains(*used))
                .collect();
            let under = left.iter().find(|under| {
                let mut taught = teaches[**under].iter();
                !seen.contains(*under) && taught.any(|idea| needs.contains(&**idea))
            });
            let Some(under) = under else { break };
            at = *under;
            seen.insert(at);
        }
        known.extend(teaches[at].iter().cloned());
        left.retain(|one| *one != at);
        let first = main[at].as_ref().is_some_and(|home| !opened.contains(home));
        order.push((at, first));
        for home in stakes[at].keys() {
            *given.entry(home.clone()).or_default() += 1;
            opened.insert(home.clone());
        }
        let alike = |other: &&usize| {
            all[at].is_check()
                && all[**other].is_check()
                && map.alike(&all[at].item, &all[**other].item)
        };
        if let Some(pair) = left.iter().find(alike).copied() {
            left.retain(|one| *one != pair);
            order.push((pair, false));
        }
    }
    let likely: Vec<Vec<String>> = stakes
        .iter()
        .map(|stakes| {
            let slots = stakes.keys().filter_map(|home| match home {
                Home::Slot(n) => Some(homes.slots()[*n].title.clone()),
                Home::Topic(_) => None,
            });
            slots.collect()
        })
        .collect();
    drop(stakes);
    let line = order.into_iter().map(|(at, first)| Entry {
        first_pass: first && !matches!(all[at].ask, Ask::Due),
        likely: likely[at].clone(),
        ..all[at].clone()
    });
    line.chain(given_away).chain(solved_last(waiting)).collect()
}
