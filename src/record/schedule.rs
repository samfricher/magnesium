use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, Local, NaiveDate, NaiveTime, TimeZone};

use super::book::{Book, Chosen, Task, Turn, Unsure};
use super::queue::{self, Entry};
use super::state::{History, ItemState, Kind};
use super::turn::{Choice, day_in};
use super::untried::{self, Untried};
use crate::course_map::RecordTarget;
use crate::study_day::SITTING_GAP_MS;

mod words;

const SETTLED_NEVER_MISSED: usize = 2;
const SETTLED_AFTER_A_MISS: usize = 3;
const LAST_DAYS: i64 = 3;
const RETENTION_FOR_A_TEST: f64 = 0.90;
const RETENTION_WITH_NO_TEST: f64 = 0.85;
const HORIZON_WITH_NO_TEST: i64 = 30;
const TRIAGE_DAYS: i64 = 2;
const CARRY_SHARE: f64 = 0.5;
pub(crate) const NO_PACE_MINUTES: f64 = 8.0;
const PACE_TASKS: usize = 3;
const TASK_MINUTES: (f64, f64) = (2.0, 60.0);
const AWAY_MS: i64 = 45 * 60 * 1000;
const SITTING_WITH_NOTHING: i64 = 60;
pub(crate) const HOURS_AT_MOST: i64 = 12;
pub(crate) const HELP_AFTER: f64 = 4.0 / 3.0;
const AT_LEAST: usize = 4;
const AT_MOST: usize = 8;
const LAST_DAY_REST_MS: i64 = 2 * 60 * 60 * 1000;
const RIGHT_ENOUGH: u32 = 2;
const NOTE_CHARS: usize = 120;

pub(crate) struct ItemPlan<'a> {
    pub(crate) item: &'a str,
    pub(crate) state: &'a ItemState,
    pub(crate) needed: usize,
    pub(crate) settled: bool,
    pub(crate) cut: bool,
    pub(crate) aside: bool,
    pub(crate) due: NaiveDate,
    pub(crate) new_setting_needed: bool,
    pub(crate) broke: Option<String>,
    pub(crate) form_of: Option<String>,
    pub(crate) last_at: i64,
    pub(crate) recheck: bool,
    pub(crate) recall_today: Option<f64>,
    pub(crate) recall_then: f64,
    pub(crate) ready_ms: i64,
    pub(crate) ready: bool,
    pub(crate) rests_on: Vec<Unsure<'a>>,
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

    pub(super) fn held(&self) -> bool {
        !self.never_passed() && !self.has_gap()
    }

    pub(super) fn last_was_a_gap(&self) -> bool {
        self.state
            .last
            .as_ref()
            .is_some_and(|last| last.kind == Kind::Gap)
    }
}

pub(crate) struct Schedule<'a> {
    pub(crate) book: &'a Book<'a>,
    pub(crate) slug: Option<String>,
    pub(crate) target: Option<&'a RecordTarget>,
    pub(crate) test_day: Option<NaiveDate>,
    pub(crate) items: BTreeMap<&'a str, ItemPlan<'a>>,
    askable: Vec<&'a str>,
    pub(crate) untried: Vec<Untried>,
    pub(crate) solved: Vec<Untried>,
    aside: BTreeSet<&'a str>,
    pub(crate) queue: Vec<Entry>,
    other_tests: Vec<(&'a RecordTarget, NaiveDate)>,
    no_checks: bool,
}

fn time_of(text: &str) -> Option<NaiveTime> {
    let rest = text.get(10..)?.trim_start_matches(['T', ' ']);
    NaiveTime::parse_from_str(rest.get(..5)?, "%H:%M").ok()
}

fn usual_minutes(book: &Book) -> f64 {
    let answered: BTreeSet<i64> = book.answers.iter().filter_map(|one| one.task).collect();
    let set = book.tasks.iter().filter(|task| answered.contains(&task.no));
    let set: BTreeMap<i64, &Task> = set.map(|task| (task.turn, task)).collect();
    let mut turns: Vec<&Turn> = book.turns.iter().collect();
    turns.sort_by_key(|turn| (turn.at, turn.no));
    let mut spent: Vec<(&Task, f64)> = Vec::new();
    let mut working = false;
    let mut last: Option<&Turn> = None;
    for turn in turns {
        let gap = last.map_or(0, |last| turn.at - last.at);
        working &= gap < SITTING_GAP_MS && !last.is_some_and(|last| last.ended);
        if let Some((_, minutes)) = spent.last_mut().filter(|_| working) {
            *minutes += gap.min(AWAY_MS) as f64 / 60_000.0;
        }
        if let Some(task) = set.get(&turn.no) {
            let before = spent.last().filter(|_| working);
            if before.is_none_or(|(before, _)| before.items.is_disjoint(&task.items)) {
                spent.push((task, 0.0));
            }
            working = true;
        }
        last = Some(turn);
    }
    if spent.len() < PACE_TASKS {
        return NO_PACE_MINUTES * HELP_AFTER;
    }
    let (least, most) = TASK_MINUTES;
    let minutes = spent.iter().map(|(_, minutes)| minutes.clamp(least, most));
    minutes.sum::<f64>() / spent.len() as f64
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
    let targets = book.course.targets.as_slice();
    let to_come = |target: &&RecordTarget| test_day(Some(target), book.now).is_some();
    let only = only_test_to_come(targets, book.now);
    let Some(slug) = last(None) else {
        return only.or_else(|| match targets {
            [only] => Some(only.slug.clone()),
            _ => None,
        });
    };
    let over = |target: &RecordTarget| target.at.is_some() && !to_come(&target);
    if !book.course.target(Some(&slug)).is_some_and(over) {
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
    for (item, history) in book.items() {
        let mut days = BTreeSet::new();
        for event in &history.events {
            match event.kind {
                Kind::Pass { .. } | Kind::StepPass => {
                    days.insert(event.day);
                    out.insert((event.answer, &**item), days.len());
                }
                Kind::Gap => days.clear(),
                Kind::Slip | Kind::Practised(_) => {}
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

fn rests_since(book: &Book, item: &str, state: &ItemState) -> Option<NaiveDate> {
    let memory = state.memory?;
    let kept = !state.passes.is_empty() && !state.sure_wrong;
    let days = book
        .course
        .map
        .used_by(item)
        .filter(|_| kept)
        .filter_map(|by| {
            let passed = book.items().get(by)?.state.answer_passed?;
            Some(((passed - memory.day).num_days() as f64 * CARRY_SHARE) as i64)
        });
    Some(memory.day + Duration::days(days.max().unwrap_or(0).max(0)))
}

impl<'a> Schedule<'a> {
    pub(crate) fn of(book: &'a Book<'a>, slug: Option<&str>) -> Self {
        let (course, now) = (book.course, book.now);
        let target = course.target(slug);
        let others = course.targets.iter();
        let others = others.filter(|other| Some(&*other.slug) != slug);
        let mut schedule = Self {
            book,
            slug: slug.map(str::to_owned),
            target,
            test_day: test_day(target, now),
            items: BTreeMap::new(),
            askable: Vec::new(),
            untried: Vec::new(),
            solved: Vec::new(),
            aside: BTreeSet::new(),
            queue: Vec::new(),
            other_tests: others
                .filter_map(|other| Some((other, test_day(Some(other), now)?)))
                .collect(),
            no_checks: super::standing::no_checks(book.conn),
        };
        let chosen = choices(book, target);
        let plan = |(item, history): (&'a String, &'a History)| {
            let chosen = chosen.get(&**item).copied();
            Some((&**item, schedule.plan(item, &history.state, chosen)?))
        };
        schedule.items = book.items().iter().filter_map(plan).collect();
        if let Some(target) = target {
            let cut = chosen
                .values()
                .filter(|chosen| chosen.choice == Choice::Cut);
            let cut: BTreeSet<&str> = cut.map(|chosen| &*chosen.home).collect();
            schedule.askable = untried::askable(&course.map, target, &cut);
            (schedule.untried, schedule.solved) =
                untried::with_solved(book, target, &schedule.askable);
        }
        let given_away = book.solutions().filter(|(_, at)| *at >= book.since);
        let aside = chosen
            .values()
            .filter(|chosen| chosen.choice == Choice::SetAside && chosen.at >= book.since);
        schedule.aside = aside.map(|chosen| &*chosen.home).collect();
        let given_away = given_away.map(|(touch, _)| touch.home.clone()).collect();
        schedule.queue = schedule.line_up(given_away);
        schedule
    }

    fn plan(
        &self,
        item: &'a str,
        state: &'a ItemState,
        chosen: Option<&Chosen>,
    ) -> Option<ItemPlan<'a>> {
        let (map, moves) = (&*self.book.course.map, &self.book.moves);
        let (now, today) = (self.book.now, self.book.today);
        let on_map = map.item(item).is_some();
        let known =
            state.last.is_some() || state.shown_gap.is_some() && (on_map || map.items.is_empty());
        if !known || moves.gone(item) || (!on_map && map.retired.contains(item)) {
            return None;
        }
        let tomorrow = |day: NaiveDate| day + Duration::days(1);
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
        let test = self.test_of(item, on_map);
        let rested = rests_since(self.book, item, state);
        let memory = state.memory.zip(rested).map(|(mut memory, day)| {
            memory.day = day;
            memory
        });
        let retention = match test {
            Some(_) => RETENTION_FOR_A_TEST,
            None => RETENTION_WITH_NO_TEST,
        };
        let mut due = match (last_pass, memory) {
            (Some(_), Some(memory)) => memory.day + Duration::days(memory.days_until(retention)),
            (Some(day), None) => tomorrow(day),
            (None, _) => tomorrow(state.anchor.unwrap_or(today)),
        };
        if let Some((test, day)) = test.zip(last_pass) {
            let window = test - Duration::days(LAST_DAYS);
            if day < window {
                due = due.min(window);
            } else if !settled {
                due = due.min(test - Duration::days(1));
            }
        }
        if let Some(day) = gap_day {
            due = due.min(tomorrow(day));
        }
        due = due.max(tomorrow(worked));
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
                due.max(tomorrow(today))
            };
        }
        let answered = state
            .last_pass_at
            .max(state.last.as_ref().map(|last| last.at));
        let worked_at = answered.or(state.shown_gap.map(|(at, _)| at))?;
        let ready_ms = crate::study_day::earliest_pass_ms(worked_at);
        let (missed_days, broke) = self.misses(item, state.last_pass_at, last_at);
        let then = test.unwrap_or(today + Duration::days(HORIZON_WITH_NO_TEST));
        Some(ItemPlan {
            item,
            needed,
            settled,
            cut: self.target.is_some_and(|target| target.cut.contains(item))
                || choice == Some(Choice::Cut),
            aside,
            due,
            new_setting_needed: !any_new && passes.len() + 1 >= needed,
            broke,
            form_of: map.idea_of(item).map(str::to_owned),
            last_at,
            recheck,
            recall_today: memory.map(|memory| memory.recall(today)),
            recall_then: memory.map_or(0.0, |memory| memory.recall(then)),
            ready_ms,
            ready: recheck || aside || now >= ready_ms,
            rests_on: self.book.unsure_under([item]),
            missed_days,
            state,
        })
    }

    fn test_of(&self, item: &str, on_map: bool) -> Option<NaiveDate> {
        let own = self.target.zip(self.test_day);
        let own = own.filter(|(target, _)| covers(target, item, on_map, true));
        let others = self.other_tests.iter();
        let others = others.filter(|(target, _)| covers(target, item, on_map, false));
        others.copied().chain(own).map(|(_, day)| day).min()
    }

    fn misses(&self, item: &str, passed: Option<i64>, last_at: i64) -> (usize, Option<String>) {
        let missed = self.book.on(item);
        let missed: Vec<_> = missed
            .filter(|(answer, part)| answer.missed(part))
            .collect();
        let since = missed
            .iter()
            .filter(|(answer, _)| passed.is_none_or(|passed| answer.at > passed));
        let days: BTreeSet<NaiveDate> = since.map(|(answer, _)| answer.day).collect();
        let mut last = missed
            .iter()
            .rev()
            .filter(|(answer, _)| answer.at == last_at);
        let broke =
            last.find_map(|(_, part)| clipped(part.fix_note.as_ref().or(part.note.as_ref())?));
        (days.len(), broke)
    }

    fn last_days(&self) -> bool {
        self.test_day
            .is_some_and(|test| (test - self.book.today).num_days() <= TRIAGE_DAYS)
    }

    fn rested_and_right(&self, item: &str, state: &ItemState) -> bool {
        let today = self.book.today;
        let last = state.last.as_ref().filter(|last| last.day == today);
        last.filter(|last| last.kind.recalled())
            .is_some_and(|last| {
                let touches = self.book.touches.iter().filter(|touch| touch.home == item);
                let shown = touches.map(|touch| self.book.turn(touch.turn).at);
                let shown = shown.filter(|at| *at < last.at).max();
                let before = shown.max(state.earlier_at);
                before.is_some_and(|at| last.at - at >= LAST_DAY_REST_MS)
            })
    }

    pub(super) fn waits_for_the_untried(&self, plan: &ItemPlan) -> bool {
        let mut to_come = self.to_come(&self.untried).peekable();
        let missed = plan.state.reset && plan.never_passed();
        let shaky = plan.state.sure_wrong || plan.aside || plan.has_gap() || missed;
        plan.state.rights >= RIGHT_ENOUGH
            && !shaky
            && to_come.peek().is_some()
            && to_come.all(|one| one.idea.as_deref() != Some(plan.item))
    }

    fn to_come<'b>(&'b self, list: &'b [Untried]) -> impl Iterator<Item = &'b Untried> {
        let named =
            |one: &Untried| [&*one.item, one.to_set()].map(|item| self.aside.contains(item));
        let aside: BTreeSet<&str> = list
            .iter()
            .filter(|one| named(one).contains(&true))
            .map(Untried::to_set)
            .collect();
        list.iter().filter(move |one| !aside.contains(one.to_set()))
    }

    pub(crate) fn on_list(&self) -> impl Iterator<Item = &ItemPlan<'a>> {
        self.items.values().filter(|plan| plan.on_list())
    }

    pub(super) fn leaves_out(&self, plan: &ItemPlan) -> bool {
        self.no_checks && plan.held()
    }

    fn line_up(&self, given_away: BTreeSet<String>) -> Vec<Entry> {
        let today = self.book.today;
        let answered_today = |plan: &&ItemPlan| {
            let last = plan.state.last.as_ref();
            plan.held() || last.is_some_and(|last| last.day == today)
        };
        let due = self.items.values().filter(|plan| {
            plan.due_on(today)
                && !self.leaves_out(plan)
                && !self.rides_with_its_idea(plan)
                && !self.waits_for_the_untried(plan)
        });
        let mut checks: Vec<&ItemPlan> = due.collect();
        checks.sort_by_key(|plan| (!plan.state.sure_wrong, plan.held(), plan.due));
        queue::line_up(&queue::Waiting {
            map: &self.book.course.map,
            target: self.target,
            checks,
            untried: self.to_come(&self.untried).collect(),
            solved: self.to_come(&self.solved).collect(),
            given_away,
            met: self.on_list().map(|plan| plan.item).collect(),
            done: self
                .on_list()
                .filter(answered_today)
                .map(|plan| plan.item)
                .collect(),
            usual: usual_minutes(self.book),
        })
    }

    fn minutes(&self) -> i64 {
        let planned = self.target.and_then(|target| target.next_minutes);
        if let Some(minutes) = planned.filter(|minutes| *minutes > 0) {
            return minutes;
        }
        let Some((target, test)) = self.target.zip(self.test_day) else {
            return SITTING_WITH_NOTHING;
        };
        let days = (test - self.book.today).num_days().max(1);
        let hours = target.hours.unwrap_or(days.min(HOURS_AT_MOST) as f64);
        ((hours * 60.0) / days as f64).round() as i64
    }

    pub(crate) fn sitting(&self) -> &[Entry] {
        let mut left = self.minutes() as f64;
        let fit = self.queue.iter().take_while(|entry| {
            left -= entry.minutes;
            left >= 0.0
        });
        let fit = fit.count().clamp(AT_LEAST, AT_MOST);
        &self.queue[..fit.min(self.queue.len())]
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
