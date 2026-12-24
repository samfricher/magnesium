use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, Local, NaiveDate, NaiveTime, TimeZone};

use super::book::{Answer, Book, Chosen, Part, Task, Unsure};
use super::memory::{Memory, Rating, recall_after, stability_after};
use super::queue::{self, Costs, Entry, Home, Why};
use super::state::{History, ItemState, Kind};
use super::turn::{Choice, Help, Mark, day_in};
use super::untried::{self, Askable, Untried};
use crate::course_map::{RecordTarget, RecordView};
use crate::sittings::SITTING_GAP_MS;

mod words;
pub(crate) use words::text;

const SETTLED_NEVER_MISSED: usize = 2;
const SETTLED_AFTER_A_MISS: usize = 3;
const LAST_DAYS: i64 = 3;
pub(super) const RETENTION_FOR_A_TEST: f64 = 0.90;
pub(super) const RETENTION_WITH_NO_TEST: f64 = 0.85;
const HORIZON_WITH_NO_TEST: i64 = 30;
const TRIAGE_DAYS: i64 = 2;
const CARRY_LINKS: u8 = 2;
const CARRY_SHARE: f64 = 0.5;
const NO_PACE_MINUTES: f64 = 8.0;
const PACE_ANSWERS: usize = 3;
const SITTING_WITH_NOTHING: i64 = 60;
const HOURS_AT_MOST: i64 = 12;
const HELP_AFTER: f64 = 4.0 / 3.0;
const COST_FROM: usize = 3;
const COST_GAP_MS: i64 = 45 * 60 * 1000;
const COST_MINUTES: (f64, f64) = (2.0, 60.0);
const AT_LEAST: usize = 4;
const AT_MOST: usize = 8;
const LAST_DAY_REST_MS: i64 = 2 * 60 * 60 * 1000;
const A_REPEAT: u32 = 2;
const NOTE_CHARS: usize = 120;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Forecast {
    pub(crate) stability: Option<f64>,
    pub(crate) today: Option<f64>,
    pub(crate) then: Option<f64>,
    pub(crate) gain: f64,
}

fn forecast(memory: Option<&Memory>, today: NaiveDate, then: NaiveDate) -> Forecast {
    let ahead = (then - today).num_days().max(0);
    let elapsed = memory.map_or(0, |memory| (today - memory.day).num_days());
    let after = |rating| recall_after(stability_after(memory, elapsed, rating), ahead);
    let Some(memory) = memory else {
        return Forecast {
            gain: after(Rating::Good),
            ..Forecast::default()
        };
    };
    let now = memory.recall(today);
    let without = memory.recall(then.max(today));
    Forecast {
        stability: Some(f64::from(memory.stability)),
        today: Some(now),
        then: Some(without),
        gain: (now * after(Rating::Good) + (1.0 - now) * after(Rating::Again) - without).max(0.0),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Credit {
    pub(crate) by: String,
    pub(crate) links: u8,
    pub(crate) days: i64,
}

fn carriers(view: &RecordView, item: &str) -> Vec<(String, u8)> {
    let mut found: Vec<(String, u8)> = Vec::new();
    let mut edge = vec![item.to_owned()];
    for links in 1..=CARRY_LINKS {
        let mut next = Vec::new();
        for by in edge.iter().filter_map(|at| view.used_by.get(at)).flatten() {
            if by != item && !found.iter().any(|(seen, _)| seen == by) {
                found.push((by.clone(), links));
                next.push(by.clone());
            }
        }
        edge = next;
    }
    found
}

fn credit_of(book: &Book, item: &str, memory: &Memory) -> Option<Credit> {
    carriers(book.view, item)
        .into_iter()
        .filter_map(|(by, links)| {
            let passed = book.items.get(&by)?.state.answer_passed?;
            let since = (passed - memory.day).num_days();
            let days = (since as f64 * CARRY_SHARE.powi(i32::from(links))).floor() as i64;
            (days > 0).then_some(Credit { by, links, days })
        })
        .max_by(|a, b| a.days.cmp(&b.days).then(b.by.cmp(&a.by)))
}

pub(crate) struct ItemPlan<'a> {
    pub(crate) item: &'a str,
    pub(crate) state: &'a ItemState,
    pub(crate) needed: usize,
    pub(crate) settled: bool,
    pub(crate) cut: bool,
    pub(crate) aside: bool,
    pub(crate) due: NaiveDate,
    pub(crate) new_setting_needed: bool,
    pub(crate) repeat: bool,
    pub(crate) broke: Option<String>,
    pub(crate) form_of: Option<String>,
    pub(crate) last_at: i64,
    pub(crate) share: f64,
    pub(crate) recheck: bool,
    pub(crate) forecast: Forecast,
    pub(crate) minutes: f64,
    pub(crate) value: f64,
    pub(crate) ready_ms: i64,
    pub(crate) ready: bool,
    pub(crate) certainty: &'static str,
    pub(crate) credit: Option<Credit>,
    pub(crate) rests_on: Vec<Unsure<'a>>,
    pub(crate) confusable: &'a [String],
    pub(crate) missed_days: usize,
}

impl ItemPlan<'_> {
    pub(crate) fn on_list(&self) -> bool {
        !self.cut
    }

    pub(crate) fn due_on(&self, today: NaiveDate) -> bool {
        self.on_list() && self.ready && self.due <= today
    }

    pub(crate) fn has_gap(&self) -> bool {
        self.state.shown_gap.is_some()
    }

    pub(crate) fn never_passed(&self) -> bool {
        self.state.passes.is_empty()
    }

    fn rank(&self) -> (u8, &'static str) {
        match (self.state.sure_wrong, self.state.passes.len()) {
            (true, _) => (0, "sure and wrong, no pass since"),
            (_, 0) if self.state.unaided_right == Some(true) => {
                (1, "no pass yet, last unaided work right")
            }
            (_, 0) => (2, "no pass yet"),
            _ if self.has_gap() => (3, "a gap shown since the last pass"),
            (_, 1) => (3, "one pass"),
            _ => (4, "two or more passes"),
        }
    }

    pub(crate) fn why(&self) -> &'static str {
        self.rank().1
    }

    pub(super) fn held(&self) -> bool {
        !self.never_passed() && !self.has_gap()
    }

    pub(super) fn last_was_a_gap(&self) -> bool {
        self.state
            .last
            .as_ref()
            .is_some_and(|last| !last.slip && (last.mark != Mark::Right || last.help != Help::None))
    }
}

pub(crate) fn order(a: &ItemPlan, b: &ItemPlan) -> std::cmp::Ordering {
    a.rank()
        .0
        .cmp(&b.rank().0)
        .then(b.value.total_cmp(&a.value))
        .then(b.share.total_cmp(&a.share))
        .then(a.due.cmp(&b.due))
        .then(a.last_at.cmp(&b.last_at))
        .then(a.item.cmp(b.item))
}

pub(crate) struct Unchecked {
    pub(crate) never_passed: usize,
    pub(crate) fit: usize,
    pub(crate) cannot: Vec<String>,
}

pub(crate) struct Sitting {
    pub(crate) minutes: i64,
    pub(crate) minutes_from: &'static str,
    pub(crate) entries: Vec<Entry>,
    pub(crate) checks: Vec<String>,
    pub(crate) back_to_back: Vec<(String, String)>,
    pub(crate) carried: Vec<(String, String)>,
    pub(crate) later: Vec<String>,
    pub(crate) repeats: Vec<String>,
}

pub(crate) struct Schedule<'a> {
    pub(crate) book: &'a Book<'a>,
    pub(crate) slug: Option<String>,
    pub(crate) target: Option<&'a RecordTarget>,
    pub(crate) test_day: Option<NaiveDate>,
    pub(crate) items: BTreeMap<&'a str, ItemPlan<'a>>,
    askable: Option<Askable>,
    pub(crate) untried: Vec<Untried>,
    pub(crate) queue: Vec<Entry>,
    pub(crate) checks_queue: Vec<Entry>,
    until_the_test: Vec<Entry>,
    pub(crate) repeats: Vec<String>,
    other_tests: Vec<(&'a RecordTarget, NaiveDate)>,
    no_checks: bool,
    pub(super) costs: Costs,
}

fn time_of(text: &str) -> Option<NaiveTime> {
    let rest = text.get(10..)?.trim_start_matches(['T', ' ']);
    NaiveTime::parse_from_str(rest.get(..5)?, "%H:%M").ok()
}

fn mean(list: &[f64]) -> f64 {
    list.iter().sum::<f64>() / list.len() as f64
}

fn median(mut list: Vec<f64>) -> f64 {
    list.sort_by(f64::total_cmp);
    mean(&list[(list.len() - 1) / 2..=list.len() / 2])
}

struct Paces<'a> {
    book: &'a Book<'a>,
    first_answered: BTreeMap<&'a str, i64>,
}

impl<'a> Paces<'a> {
    fn of(book: &'a Book<'a>) -> Self {
        let mut first_answered = BTreeMap::new();
        for (answer, part) in book.marks() {
            let first = first_answered.entry(&*part.item).or_insert(answer.at);
            *first = answer.at.min(*first);
        }
        Self {
            book,
            first_answered,
        }
    }

    fn asked_before(&self, task: &Task) -> bool {
        let at = self.book.turn(task.turn).at;
        let before = |item: &String| {
            self.first_answered
                .get(&**item)
                .is_some_and(|first| *first < at)
        };
        task.items.iter().any(before)
    }

    fn on_one_item(&self) -> Vec<(&'a Task, f64)> {
        let mut seen = BTreeSet::new();
        let answers = self.book.answers.iter();
        answers
            .filter(|answer| answer.task.is_some_and(|task| seen.insert(task)))
            .filter(|answer| !answer.is_test())
            .filter_map(|answer| {
                let task = self.book.task(answer.task)?;
                let minutes = (answer.at - self.book.turn(task.turn).at) as f64 / 60_000.0;
                (task.items.len() == 1 && (0.5..=90.0).contains(&minutes))
                    .then_some((task, minutes))
            })
            .collect()
    }

    fn of_each_item(&self) -> BTreeMap<&'a str, f64> {
        let mut spent: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
        for (task, minutes) in self.on_one_item() {
            let item = task.items.iter().flat_map(|item| [&**item]);
            item.for_each(|item| spent.entry(item).or_default().push(minutes));
        }
        spent
            .into_iter()
            .map(|(item, list)| (item, median(list)))
            .collect()
    }

    fn usual(&self) -> Option<f64> {
        let again = self.on_one_item().into_iter();
        let spent: Vec<f64> = again
            .filter(|(task, _)| self.asked_before(task))
            .map(|(_, minutes)| minutes)
            .collect();
        (spent.len() >= PACE_ANSWERS).then(|| median(spent))
    }

    fn costs(&self) -> Costs {
        let mut turns: Vec<_> = self.book.turns.iter().collect();
        turns.sort_by_key(|turn| (turn.at, turn.no));
        let answered: BTreeSet<i64> = self.book.answers.iter().filter_map(|a| a.task).collect();
        let asked = self
            .book
            .tasks
            .iter()
            .filter(|task| answered.contains(&task.no));
        let set_in: BTreeMap<i64, &Task> = asked.map(|task| (task.turn, task)).collect();
        let mut spent: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
        let mut on: Option<(BTreeSet<&String>, bool, f64)> = None;
        let mut close = |on: &mut Option<(BTreeSet<&String>, bool, f64)>| {
            if let Some((_, before, minutes)) = on.take() {
                spent[usize::from(before)].push(minutes.clamp(COST_MINUTES.0, COST_MINUTES.1));
            }
        };
        let mut last: Option<(i64, bool)> = None;
        for turn in turns {
            if let Some((before, ended)) = last {
                let gap = turn.at - before;
                if ended || gap >= SITTING_GAP_MS {
                    close(&mut on);
                } else if let Some((_, _, minutes)) = &mut on {
                    *minutes += gap.clamp(0, COST_GAP_MS) as f64 / 60_000.0;
                }
            }
            if let Some(task) = set_in.get(&turn.no) {
                match &mut on {
                    Some((same, _, _)) if task.items.iter().any(|item| same.contains(item)) => {
                        same.extend(&task.items);
                    }
                    _ => {
                        close(&mut on);
                        on = Some((task.items.iter().collect(), self.asked_before(task), 0.0));
                    }
                }
            }
            last = Some((turn.at, turn.ended));
        }
        close(&mut on);
        let usual = self.usual().unwrap_or(NO_PACE_MINUTES) * HELP_AFTER;
        let [fresh, check] = spent.map(|minutes| match minutes.len() {
            0..COST_FROM => usual,
            _ => mean(&minutes),
        });
        Costs { check, fresh }
    }
}

pub(crate) fn pace(book: &Book) -> Option<f64> {
    Paces::of(book).usual()
}

fn covers(target: &RecordTarget, item: &str, on_map: bool, in_hand: bool) -> bool {
    !target.cut.contains(item)
        && (target.scope.is_empty() || target.scope.contains(item) || (in_hand && !on_map))
}

pub(crate) fn test_day(target: Option<&RecordTarget>, now_ms: i64) -> Option<NaiveDate> {
    let at = target?.at.as_deref()?;
    let day = day_in(at)?;
    let now = Local.timestamp_millis_opt(now_ms).single()?;
    let to_come = match day.cmp(&now.date_naive()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => time_of(at).is_none_or(|time| now.time() < time),
    };
    to_come.then_some(day)
}

pub(crate) fn only_test_to_come(targets: &[RecordTarget], now_ms: i64) -> Option<String> {
    let mut to_come = targets
        .iter()
        .filter(|t| t.at.is_none() || test_day(Some(t), now_ms).is_some());
    let only = to_come.next()?;
    to_come.next().is_none().then(|| only.slug.clone())
}

pub(crate) fn current_target(book: &Book, thread: Option<&str>) -> Option<String> {
    let last = |own: Option<&str>| {
        let mut turns = book.turns.iter().rev();
        turns.find_map(|t| {
            t.target
                .clone()
                .filter(|_| own.is_none_or(|own| t.thread == own))
        })
    };
    if let Some(own) = thread.and_then(|thread| last(Some(thread))) {
        return Some(own);
    }
    let targets = book.view.targets.as_slice();
    let to_come = |target: &&RecordTarget| test_day(Some(target), book.now).is_some();
    let only = only_test_to_come(targets, book.now);
    let Some(slug) = last(None) else {
        return only.or_else(|| match targets {
            [only] => Some(only.slug.clone()),
            _ => None,
        });
    };
    let over = |target: &RecordTarget| target.at.is_some() && !to_come(&target);
    if !book.view.target(Some(&slug)).is_some_and(over) {
        return Some(slug);
    }
    let soonest = targets
        .iter()
        .filter(to_come)
        .min_by_key(|target| (&target.at, &target.slug));
    only.or_else(|| soonest.map(|target| target.slug.clone()))
        .or(Some(slug))
}

pub(crate) fn pass_days<'a>(book: &'a Book) -> BTreeMap<(i64, &'a str), usize> {
    let mut out = BTreeMap::new();
    for (item, history) in &book.items {
        let mut days = BTreeSet::new();
        for event in &history.events {
            match event.kind {
                Kind::Pass => {
                    days.insert(event.day);
                    out.insert((event.answer, &**item), days.len());
                }
                Kind::Reset => days.clear(),
                Kind::Neutral => {}
            }
        }
    }
    out
}

fn clipped(note: &str) -> Option<String> {
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    let note = note.trim_end_matches(['.', ';', ',']);
    if note.chars().count() <= NOTE_CHARS {
        return (!note.is_empty()).then(|| note.to_owned());
    }
    let cut = crate::closing::clip_at_word(note, NOTE_CHARS);
    let phrase = cut
        .rfind("; ")
        .max(cut.rfind(". "))
        .filter(|at| at * 2 > cut.len());
    Some(format!("{}…", phrase.map_or(&*cut, |at| &cut[..at])))
}

fn choices<'a>(book: &'a Book, target: Option<&RecordTarget>) -> BTreeMap<&'a str, &'a Chosen> {
    let slug = target.map(|target| &target.slug);
    let holds = |chosen: &&Chosen| chosen.choice != Choice::Cut || chosen.target.as_ref() == slug;
    let chosen = book.choices.iter().filter(holds);
    chosen.map(|chosen| (&*chosen.home, chosen)).collect()
}

impl<'a> Schedule<'a> {
    pub(crate) fn of(book: &'a Book<'a>, slug: Option<&str>) -> Self {
        let (view, now) = (book.view, book.now);
        let target = view.target(slug);
        let others = view
            .targets
            .iter()
            .filter(|other| Some(&*other.slug) != slug);
        let paces = Paces::of(book);
        let mut schedule = Self {
            book,
            slug: slug.map(str::to_owned),
            target,
            test_day: test_day(target, now),
            items: BTreeMap::new(),
            askable: None,
            untried: Vec::new(),
            queue: Vec::new(),
            checks_queue: Vec::new(),
            until_the_test: Vec::new(),
            repeats: Vec::new(),
            other_tests: others
                .filter_map(|other| Some((other, test_day(Some(other), now)?)))
                .collect(),
            no_checks: super::standing::no_checks(book.conn),
            costs: paces.costs(),
        };
        let chosen = choices(book, target);
        let usual = paces.usual().unwrap_or(NO_PACE_MINUTES);
        let own = paces.of_each_item();
        let plan = |(item, history): (&'a String, &'a History)| {
            let minutes = own.get(&**item).copied().unwrap_or(usual);
            let chosen = chosen.get(&**item).copied();
            Some((
                &**item,
                schedule.plan(item, &history.state, chosen, minutes)?,
            ))
        };
        schedule.items = book.items.iter().filter_map(plan).collect();
        if let Some(target) = target {
            let cut = chosen
                .iter()
                .filter(|(_, chosen)| chosen.choice == Choice::Cut);
            let cut: BTreeSet<&str> = cut.map(|(item, _)| *item).collect();
            let askable = untried::askable(view, target, &cut);
            schedule.untried = untried::list(view, target, &askable, &untried::tried(book));
            schedule.askable = Some(askable);
        }
        let given_away = book.touches.iter().filter(|touch| {
            matches!(&*touch.how, "worked" | "read") && book.turn(touch.turn).at >= book.since
        });
        let mut put_off: BTreeSet<String> = given_away.map(|touch| touch.item.clone()).collect();
        let aside = chosen
            .values()
            .filter(|chosen| chosen.choice == Choice::SetAside);
        let aside = aside.filter(|chosen| chosen.at >= book.since);
        put_off.extend(aside.map(|chosen| chosen.home.clone()));
        schedule.line_up(&put_off);
        schedule
    }

    fn plan(
        &self,
        item: &'a str,
        state: &'a ItemState,
        chosen: Option<&Chosen>,
        minutes: f64,
    ) -> Option<ItemPlan<'a>> {
        let Book {
            view,
            moves,
            now,
            today,
            ..
        } = self.book;
        let (now, today) = (*now, *today);
        let on_map = view.items.contains_key(item);
        let known =
            state.last.is_some() || state.shown_gap.is_some() && (on_map || view.items.is_empty());
        if !known || moves.gone(item) || (!on_map && view.retired.contains(item)) {
            return None;
        }
        let passes = &state.passes;
        let last_at = state.last.as_ref().map_or(0, |last| last.at);
        let any_new = passes.iter().any(|(_, new)| *new);
        let needed = if state.reset {
            SETTLED_AFTER_A_MISS
        } else {
            SETTLED_NEVER_MISSED
        };
        let settled = passes.len() >= needed && any_new;
        let last_pass = passes.iter().map(|(day, _)| *day).max();
        let gap_day = state.shown_gap.map(|(_, day)| day);
        let last_day = state.last.as_ref().map(|last| last.day);
        let worked = last_day.max(last_pass).or(gap_day).unwrap_or(today);
        let rest = worked + Duration::days(1);
        let own_test = self.test_day.filter(|_| {
            self.target
                .is_some_and(|target| covers(target, item, on_map, true))
        });
        let others = self.other_tests.iter();
        let tests: Vec<NaiveDate> = others
            .filter(|(target, _)| covers(target, item, on_map, false))
            .map(|(_, day)| *day)
            .chain(own_test)
            .collect();
        let horizon = tests.iter().min().copied();
        let retention = if horizon.is_some() {
            RETENTION_FOR_A_TEST
        } else {
            RETENTION_WITH_NO_TEST
        };
        let then = horizon.unwrap_or(today + Duration::days(HORIZON_WITH_NO_TEST));
        let credit = state
            .memory
            .as_ref()
            .filter(|_| !passes.is_empty() && !state.sure_wrong)
            .and_then(|memory| credit_of(self.book, item, memory));
        let memory = state.memory.map(|memory| Memory {
            day: memory.day + Duration::days(credit.as_ref().map_or(0, |credit| credit.days)),
            ..memory
        });
        let forecast = forecast(memory.as_ref(), today, then);
        let mut due = match (last_pass, memory) {
            (Some(_), Some(memory)) => memory.day + Duration::days(memory.days_until(retention)),
            (Some(day), None) => day + Duration::days(1),
            (None, _) => state.anchor.unwrap_or(today) + Duration::days(1),
        };
        if let Some(test) = own_test.filter(|_| !settled) {
            due = due.min(test - Duration::days(1));
        }
        for (day, test) in last_pass
            .iter()
            .flat_map(|day| tests.iter().map(move |test| (*day, *test)))
        {
            let window = test - Duration::days(LAST_DAYS);
            if day < window {
                let wait = (test - day).num_days() / 3 + 1;
                due = due.min((day + Duration::days(wait)).max(window));
            }
        }
        if let Some(day) = gap_day {
            due = due.min(day + Duration::days(1));
        }
        due = due.max(rest);
        let recheck = self.last_days()
            && passes.is_empty()
            && state.last.is_some()
            && due > today
            && now - last_at >= LAST_DAY_REST_MS
            && !self.rested_and_right(item, state);
        if recheck {
            due = today;
        }
        let chosen = chosen.filter(|c| c.choice != Choice::SetAside || last_at <= c.at);
        let choice = chosen.map(|chosen| chosen.choice);
        let aside = choice == Some(Choice::SetAside);
        if let Some(chosen) = chosen.filter(|_| aside) {
            due = if chosen.at < self.book.since {
                due.min(today)
            } else {
                due.max(today + Duration::days(1))
            };
        }
        let shares = self.target.map(|target| &target.shares);
        let share = shares
            .and_then(|shares| shares.get(item))
            .copied()
            .unwrap_or(0.0);
        let shared = shares.is_some_and(|shares| shares.values().any(|share| *share > 0.0));
        let weight = if shared { share } else { 1.0 };
        let worked_at = match state.last_pass_at.unwrap_or(0).max(last_at) {
            0 => state.shown_gap.map_or(0, |(at, _)| at),
            at => at,
        };
        let rollover = crate::study_day::Rollover::current();
        let ready_ms = if worked_at > 0 {
            crate::study_day::earliest_pass_ms(worked_at, rollover)
        } else {
            0
        };
        let misses = || {
            self.book
                .on(item)
                .filter(|(answer, part)| answer.missed(part))
        };
        let missed_since = |(answer, _): &(&Answer, &Part)| {
            state.last_pass_at.is_none_or(|passed| answer.at > passed)
        };
        let remembered = forecast.today.is_some_and(|recall| recall >= retention);
        Some(ItemPlan {
            item,
            needed,
            settled,
            cut: self.target.is_some_and(|target| target.cut.contains(item))
                || choice == Some(Choice::Cut),
            aside,
            due,
            new_setting_needed: !any_new && passes.len() + 1 >= needed,
            repeat: !state.sure_wrong && !aside && gap_day.is_none() && state.rights >= A_REPEAT,
            broke: misses()
                .rev()
                .filter(|(answer, _)| answer.at == last_at)
                .find_map(|(_, part)| clipped(part.fix_note.as_ref().or(part.note.as_ref())?)),
            form_of: untried::idea_of(view, item),
            last_at,
            share,
            recheck,
            forecast,
            minutes,
            value: forecast.gain * weight / minutes.max(0.5),
            ready_ms,
            ready: recheck || aside || now >= ready_ms,
            certainty: match () {
                () if passes.is_empty() => "low",
                () if settled && gap_day.is_none() && remembered => "high",
                () => "medium",
            },
            credit,
            rests_on: self.book.unsure_under([item]),
            confusable: view.confusable.get(item).map_or(&[], Vec::as_slice),
            missed_days: misses()
                .filter(missed_since)
                .map(|(answer, _)| answer.day)
                .collect::<BTreeSet<_>>()
                .len(),
            state,
        })
    }

    fn last_days(&self) -> bool {
        self.test_day
            .is_some_and(|test| (test - self.book.today).num_days() <= TRIAGE_DAYS)
    }

    fn rested_and_right(&self, item: &str, state: &ItemState) -> bool {
        let today = self.book.today;
        let Some(last) = state.last.as_ref().filter(|last| last.day == today) else {
            return false;
        };
        let touches = self.book.touches.iter().filter(|touch| touch.item == item);
        let shown = touches
            .map(|touch| self.book.turn(touch.turn))
            .filter(|turn| turn.day == today && turn.at < last.at)
            .map(|turn| turn.at);
        let before = shown.chain(state.earlier_at).max();
        last.mark == Mark::Right
            && last.help == Help::None
            && !last.looked
            && before.is_some_and(|at| last.at - at >= LAST_DAY_REST_MS)
    }

    pub(crate) fn on_list(&self) -> impl Iterator<Item = &ItemPlan<'a>> {
        self.items.values().filter(|plan| plan.on_list())
    }

    pub(crate) fn due(&self) -> Vec<&ItemPlan<'a>> {
        let today = self.book.today;
        let mut due: Vec<&ItemPlan<'a>> = self.items.values().filter(|p| p.due_on(today)).collect();
        due.sort_by(|a, b| order(a, b));
        due
    }

    pub(super) fn leaves_out(&self, plan: &ItemPlan) -> bool {
        self.no_checks && plan.held()
    }

    fn untried_form_of(&self, idea: &str) -> Option<&Untried> {
        self.untried
            .iter()
            .find(|one| one.idea.as_deref() == Some(idea))
    }

    fn line_up(&mut self, put_off: &BTreeSet<String>) {
        let Book { view, today, .. } = self.book;
        let askable = self.askable.as_ref();
        let whole = |plan: &ItemPlan| askable.is_none_or(|list| list.has(plan.item));
        let topics = queue::Topics::of(view, self.target);
        let homes = |keep: &dyn Fn(&ItemPlan) -> bool| {
            topics.homes_of(
                self.on_list()
                    .filter(|plan| keep(plan))
                    .map(|plan| plan.item),
            )
        };
        let done = |plan: &ItemPlan| {
            plan.held()
                || plan
                    .state
                    .last
                    .as_ref()
                    .is_some_and(|last| last.day == *today)
        };
        let mut held = homes(&|plan| done(plan) && whole(plan));
        for topic in homes(&|plan| done(plan) && !whole(plan)).into_keys() {
            held.entry(topic).or_insert(1);
        }
        let opened: BTreeSet<Home> = homes(&|_| true).into_keys().collect();
        let mut back = self.due();
        back.retain(|plan| !self.rides_with_its_idea(plan));
        let (repeats, asked_again): (Vec<&ItemPlan>, Vec<&ItemPlan>) =
            back.iter().partition(|plan| {
                !self.untried.is_empty() && plan.repeat && self.untried_form_of(plan.item).is_none()
            });
        let line = |asked_again: &[&ItemPlan], untried: &[Untried]| {
            let waiting = queue::Waiting {
                topics: &topics,
                asked_again,
                untried,
                put_off,
                held: held.clone(),
                costs: self.costs,
            };
            queue::line_up(&waiting, opened.clone())
        };
        let wanted = |asked_again: &[&ItemPlan]| {
            let mut line = line(asked_again, &self.untried);
            line.retain(|entry| !self.no_checks || entry.why != Why::Held);
            line
        };
        let mut soon = asked_again.clone();
        soon.extend(self.on_list().filter(|plan| {
            plan.never_passed() && !plan.due_on(*today) && !self.rides_with_its_idea(plan)
        }));
        soon.sort_by(|a, b| order(a, b));
        let mut checks = line(&back, &[]);
        for check in &mut checks {
            check.form = self
                .untried_form_of(&check.item)
                .map(|one| one.item.clone());
        }
        let repeats = repeats
            .into_iter()
            .map(|plan| plan.item.to_owned())
            .collect();
        let (until_the_test, queue) = (wanted(&soon), wanted(&asked_again));
        self.repeats = repeats;
        self.queue = queue;
        self.checks_queue = checks;
        self.until_the_test = until_the_test;
    }

    pub(super) fn line(&self, checks_only: bool) -> &[Entry] {
        if checks_only {
            &self.checks_queue
        } else {
            &self.queue
        }
    }

    fn minutes(&self) -> (i64, &'static str) {
        let planned = self.target.and_then(|target| target.next_minutes);
        if let Some(minutes) = planned.filter(|minutes| *minutes > 0) {
            return (minutes, "the plan's next block");
        }
        let Some((target, test)) = self.target.zip(self.test_day) else {
            return (SITTING_WITH_NOTHING, "no plan and no test date");
        };
        let days = (test - self.book.today).num_days().max(1);
        let hours = target.hours.unwrap_or(days.min(HOURS_AT_MOST) as f64);
        let from = if target.hours.is_some() {
            "the learner's hours shared over the days left"
        } else {
            "the default hours shared over the days left"
        };
        (((hours * 60.0) / days as f64).round() as i64, from)
    }

    pub(crate) fn sitting(&self, checks_only: bool) -> Sitting {
        let (minutes, minutes_from) = self.minutes();
        let line = self.line(checks_only);
        let mut spent = 0.0;
        let fit = line
            .iter()
            .take_while(|entry| {
                spent += entry.minutes;
                spent <= minutes as f64
            })
            .count()
            .max(AT_LEAST.min(line.len()));
        let (entries, after) = line.split_at(if checks_only { fit } else { fit.min(AT_MOST) });
        let checks_in = |entries: &[Entry]| -> Vec<String> {
            let checks = entries.iter().filter(|entry| entry.is_check());
            checks.map(|entry| entry.item.clone()).collect()
        };
        let confused = |pair: &&[Entry]| {
            pair.iter().all(Entry::is_check)
                && self.items[&*pair[0].item]
                    .confusable
                    .contains(&pair[1].item)
        };
        let carried = line.iter().flat_map(|entry| {
            entry
                .carries
                .iter()
                .map(|item| (item.clone(), entry.item.clone()))
        });
        Sitting {
            minutes,
            minutes_from,
            checks: checks_in(entries),
            back_to_back: entries
                .windows(2)
                .filter(confused)
                .map(|pair| (pair[0].item.clone(), pair[1].item.clone()))
                .collect(),
            carried: carried.collect(),
            later: checks_in(after),
            repeats: if checks_only {
                Vec::new()
            } else {
                self.repeats.clone()
            },
            entries: entries.to_vec(),
        }
    }

    pub(super) fn unchecked(&self) -> Option<Unchecked> {
        let test = self.test_day?;
        let scope = self
            .target
            .map(|t| &t.scope)
            .filter(|scope| !scope.is_empty());
        let mut never: Vec<&ItemPlan> = self
            .on_list()
            .filter(|plan| plan.never_passed())
            .filter(|plan| scope.is_none_or(|scope| scope.contains(plan.item)))
            .collect();
        never.sort_by(|a, b| order(a, b));
        let days = (test - self.book.today).num_days().max(1);
        let mut left = days as f64 * self.minutes().0 as f64;
        let room = self.until_the_test.iter().take_while(|entry| {
            left -= entry.minutes;
            left >= 0.0
        });
        let room: Vec<&Entry> = room.collect();
        let cannot: Vec<String> = never
            .iter()
            .filter(|plan| !self.rides_with_its_idea(plan))
            .filter(|plan| !room.iter().any(|entry| entry.asks(plan.item)))
            .map(|plan| plan.item.to_owned())
            .collect();
        (!cannot.is_empty()).then(|| Unchecked {
            never_passed: never.len(),
            fit: never.len() - cannot.len(),
            cannot,
        })
    }

    fn rides_with_its_idea(&self, form: &ItemPlan) -> bool {
        let idea = form
            .form_of
            .as_ref()
            .and_then(|idea| self.items.get(&**idea));
        idea.is_some_and(|idea| {
            idea.on_list() && form.state.unaided_right == Some(true)
                || idea.due_on(self.book.today)
                    && idea.last_at == form.last_at
                    && idea.last_was_a_gap()
        })
    }
}
