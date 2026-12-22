use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, Local, NaiveDate, NaiveTime, TimeZone};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::course_map::{RecordTarget, RecordView};

const SETTLED_NEVER_MISSED: usize = 2;
const SETTLED_AFTER_A_MISS: usize = 3;
#[cfg(test)]
const GAPS: [i64; 5] = [1, 3, 7, 16, 35];
const LAST_DAYS: i64 = 3;
const RETENTION_FOR_A_TEST: f64 = 0.90;
const RETENTION_WITH_NO_TEST: f64 = 0.85;
const HORIZON_WITH_NO_TEST: i64 = 30;
const TRIAGE_DAYS: i64 = 2;
const CARRY_LINKS: u8 = 2;
const CARRY_SHARE: f64 = 0.5;
const NO_PACE_MINUTES: f64 = 8.0;
const PACE_ANSWERS: usize = 3;
const SITTING_WITH_NOTHING: i64 = 60;
const HOURS_AT_MOST: i64 = 12;
const CHECK_SHARE: f64 = 1.0 / 3.0;
const LAST_DAY_REST_MS: i64 = 2 * 60 * 60 * 1000;
const A_REPEAT: usize = 2;
const NEXT_NAMED: usize = 4;
const LATER_NAMED: usize = 5;
const NOTE_CHARS: usize = 120;
const RECHECK: &str = "asked again today because the test is close: a right answer now is practice, not a pass, and it is not asked again today";

pub(crate) use super::state::Last;
use super::state::{ItemState, Kind, Memory, Model, Rating};
use super::untried::{self, Untried};

#[cfg(test)]
thread_local! {
    static FIXED_GAPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn space_by_fixed_gaps(on: bool) {
    FIXED_GAPS.with(|fixed| fixed.set(on));
}

fn fixed_gaps() -> bool {
    #[cfg(test)]
    {
        FIXED_GAPS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Certainty {
    Low,
    Medium,
    High,
}

impl Certainty {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Forecast {
    pub(crate) stability: Option<f64>,
    pub(crate) today: Option<f64>,
    pub(crate) then: Option<f64>,
    pub(crate) gain: f64,
}

fn forecast(model: &Model, memory: Option<&Memory>, today: NaiveDate, then: NaiveDate) -> Forecast {
    let ahead = (then - today).num_days().max(0);
    let Some(memory) = memory else {
        return Forecast {
            gain: model
                .after(None, 0, Rating::Good)
                .map_or(0.0, |stability| model.recall_of(stability, ahead)),
            ..Forecast::default()
        };
    };
    let elapsed = (today - memory.day).num_days().max(0);
    let now = model.recall(memory, today);
    let without = model.recall(memory, then.max(today));
    let good = model
        .after(Some(memory), elapsed, Rating::Good)
        .map_or(without, |stability| model.recall_of(stability, ahead));
    let again = model
        .after(Some(memory), elapsed, Rating::Again)
        .map_or(0.0, |stability| model.recall_of(stability, ahead));
    Forecast {
        stability: Some(f64::from(memory.stability)),
        today: Some(now),
        then: Some(without),
        gain: (now * good + (1.0 - now) * again - without).max(0.0),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Credit {
    pub(crate) by: String,
    pub(crate) links: u8,
    pub(crate) days: i64,
}

fn carriers(view: Option<&RecordView>, item: &str) -> Vec<(String, u8)> {
    let Some(view) = view else {
        return Vec::new();
    };
    let mut found: Vec<(String, u8)> = Vec::new();
    let mut edge = vec![item.to_owned()];
    for links in 1..=CARRY_LINKS {
        let mut next = Vec::new();
        for at in &edge {
            for by in view.used_by.get(at).into_iter().flatten() {
                if by != item && !found.iter().any(|(seen, _)| seen == by) {
                    found.push((by.clone(), links));
                    next.push(by.clone());
                }
            }
        }
        edge = next;
    }
    found
}

fn credit_of(
    view: Option<&RecordView>,
    states: &BTreeMap<String, ItemState>,
    item: &str,
    memory: &Memory,
) -> Option<Credit> {
    carriers(view, item)
        .into_iter()
        .filter_map(|(by, links)| {
            let passed = states.get(&by)?.answer_passed?;
            let since = (passed - memory.day).num_days();
            let days = (since as f64 * CARRY_SHARE.powi(i32::from(links))).floor() as i64;
            (days > 0).then_some(Credit { by, links, days })
        })
        .max_by(|a, b| a.days.cmp(&b.days).then(b.by.cmp(&a.by)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unsure {
    pub(crate) item: String,
    pub(crate) missed: bool,
}

fn unsure_under(
    view: Option<&RecordView>,
    states: &BTreeMap<String, ItemState>,
    item: &str,
) -> Vec<Unsure> {
    view.and_then(|v| v.uses.get(item))
        .into_iter()
        .flatten()
        .filter_map(|used| {
            let state = states.get(used)?;
            (state.missed_since || state.gap_since).then(|| Unsure {
                item: used.clone(),
                missed: state.missed_since,
            })
        })
        .collect()
}

pub(crate) fn unsure_under_now(
    conn: &Connection,
    view: Option<&RecordView>,
    items: &[String],
    now_ms: i64,
) -> Vec<Unsure> {
    let states = states_with_earlier(conn, view, &super::state::Moves::load(conn), now_ms);
    let mut named = BTreeSet::new();
    items
        .iter()
        .flat_map(|item| unsure_under(view, &states, item))
        .filter(|one| named.insert(one.item.clone()))
        .collect()
}

#[derive(Clone, Debug)]
pub(crate) struct ItemPlan {
    pub(crate) item: String,
    pub(crate) passes: Vec<(NaiveDate, bool)>,
    pub(crate) needed: usize,
    pub(crate) settled: bool,
    pub(crate) slips: usize,
    pub(crate) cut: bool,
    pub(crate) aside: bool,
    pub(crate) due: Option<NaiveDate>,
    pub(crate) new_setting_needed: bool,
    pub(crate) sure_wrong: bool,
    pub(crate) unaided_right: Option<bool>,
    pub(crate) repeat: bool,
    pub(crate) last: Option<Last>,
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
    pub(crate) certainty: Certainty,
    pub(crate) credit: Option<Credit>,
    pub(crate) foundation_risk: Vec<Unsure>,
    pub(crate) gap: Option<NaiveDate>,
    pub(crate) confusable: Vec<String>,
}

impl ItemPlan {
    pub(crate) fn on_list(&self) -> bool {
        !self.cut
    }

    pub(crate) fn due_on(&self, today: NaiveDate) -> bool {
        self.on_list() && self.ready && self.due.is_some_and(|d| d <= today)
    }

    pub(crate) fn rank(&self) -> u8 {
        match (self.sure_wrong, self.passes.len(), self.unaided_right) {
            (true, _, _) => 0,
            (false, 0, Some(true)) => 1,
            (false, 0, _) => 2,
            (false, 1, _) => 3,
            _ if self.gap.is_some() => 3,
            _ => 4,
        }
    }

    fn last_was_a_gap(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|last| !last.slip && (last.mark != "right" || last.help != "none"))
    }

    pub(crate) fn why(&self) -> &'static str {
        match self.rank() {
            0 => "sure and wrong, no pass since",
            1 => "no pass yet, last unaided work right",
            2 => "no pass yet",
            3 if self.gap.is_some() => "a gap shown since the last pass",
            3 => "one pass",
            _ => "two or more passes",
        }
    }
}

pub(crate) fn order(a: &ItemPlan, b: &ItemPlan) -> std::cmp::Ordering {
    a.rank()
        .cmp(&b.rank())
        .then(b.value.total_cmp(&a.value))
        .then(b.share.total_cmp(&a.share))
        .then(a.due.cmp(&b.due))
        .then(a.last_at.cmp(&b.last_at))
        .then(a.item.cmp(&b.item))
}

pub(crate) struct Unchecked {
    pub(crate) never_passed: usize,
    pub(crate) fit: usize,
    pub(crate) cannot: Vec<String>,
}

pub(crate) struct Sitting {
    pub(crate) minutes: i64,
    pub(crate) minutes_from: &'static str,
    pub(crate) check_minutes: i64,
    pub(crate) per_check: f64,
    pub(crate) checks: Vec<String>,
    pub(crate) pairs: Vec<(String, String)>,
    pub(crate) carried: Vec<(String, String)>,
    pub(crate) tasks: Vec<(String, Vec<String>)>,
    pub(crate) later: Vec<String>,
    pub(crate) repeats: Vec<String>,
    pub(crate) next: Vec<String>,
    pub(crate) forms: BTreeMap<String, String>,
    pub(crate) unchecked: Option<Unchecked>,
}

pub(crate) struct Schedule {
    pub(crate) personal: bool,
    pub(crate) today: NaiveDate,
    pub(crate) test_day: Option<NaiveDate>,
    pub(crate) items: BTreeMap<String, ItemPlan>,
    pub(crate) untried: Vec<Untried>,
}

fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

fn time_of(text: &str) -> Option<NaiveTime> {
    let rest = text.get(10..)?.trim_start_matches(['T', ' ']);
    NaiveTime::parse_from_str(rest.get(..5)?, "%H:%M").ok()
}

#[cfg(test)]
fn gap(passes: usize) -> i64 {
    GAPS[passes.clamp(1, GAPS.len()) - 1]
}

fn item_paces(conn: &Connection, now_ms: i64) -> BTreeMap<String, f64> {
    let mut spent: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT n.item, a.at_ms - p.at_ms
           FROM answers a JOIN tasks t ON t.task_no = a.task_no JOIN turns p ON p.turn_no = t.turn_no
           JOIN task_items n ON n.task_no = t.task_no
          WHERE a.kind = 'practice' AND a.at_ms <= ?1
            AND a.answer_no = (SELECT min(b.answer_no) FROM answers b WHERE b.task_no = t.task_no)
            AND (SELECT count(*) FROM task_items m WHERE m.task_no = t.task_no) = 1",
    ) else {
        return BTreeMap::new();
    };
    let rows = statement.query_map([now_ms], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    });
    for (item, ms) in rows.into_iter().flatten().flatten() {
        let minutes = ms as f64 / 60_000.0;
        if (0.5..=90.0).contains(&minutes) {
            spent.entry(item).or_default().push(minutes);
        }
    }
    spent
        .into_iter()
        .map(|(item, mut list)| {
            list.sort_by(|a, b| a.total_cmp(b));
            let mid = list.len() / 2;
            let median = if list.len().is_multiple_of(2) {
                (list[mid - 1] + list[mid]) / 2.0
            } else {
                list[mid]
            };
            (item, median)
        })
        .collect()
}

fn states_with_earlier(
    conn: &Connection,
    view: Option<&RecordView>,
    moves: &super::state::Moves,
    now_ms: i64,
) -> BTreeMap<String, ItemState> {
    let mut states = super::state::states(conn, now_ms);
    for (item, missed) in view.into_iter().flat_map(|view| &view.missed_before) {
        let state = states.entry(moves.home(item)).or_default();
        if state.last.is_some() || !state.passes.is_empty() {
            continue;
        }
        let day = crate::sittings::local_day(missed.at_ms);
        state.last = Some(Last {
            day,
            mark: missed.mark.clone(),
            help: missed.help.clone(),
            sure: missed.sure.clone(),
            slip: false,
            looked: false,
            at: missed.at_ms,
        });
        state.reset = true;
        state.anchor = Some(day);
        state.last_gap_at = Some(missed.at_ms);
        state.missed_since = true;
        state.sure_wrong = missed.sure.as_deref() == Some("sure") && missed.mark != "right";
        state.unaided_right = (missed.help == "none").then_some(false);
    }
    states
}

fn covers(target: &RecordTarget, item: &str, on_map: bool, in_hand: bool) -> bool {
    if target.cut.contains(item) {
        return false;
    }
    target.scope.is_empty() || target.scope.contains(item) || (in_hand && !on_map)
}

pub(crate) fn test_day(target: Option<&RecordTarget>, now_ms: i64) -> Option<NaiveDate> {
    let at = target?.at.as_deref()?;
    let day = day_of(at)?;
    let now = Local.timestamp_millis_opt(now_ms).single()?;
    match day.cmp(&now.date_naive()) {
        std::cmp::Ordering::Greater => Some(day),
        std::cmp::Ordering::Less => None,
        std::cmp::Ordering::Equal => time_of(at)
            .is_none_or(|time| now.time() < time)
            .then_some(day),
    }
}

pub(crate) fn only_test_to_come(targets: &[RecordTarget], now_ms: i64) -> Option<String> {
    let mut to_come = targets
        .iter()
        .filter(|t| t.at.is_none() || test_day(Some(t), now_ms).is_some());
    let only = to_come.next()?;
    to_come.next().is_none().then(|| only.slug.clone())
}

pub(crate) fn pass_day_of(conn: &Connection, now_ms: i64) -> BTreeMap<(i64, String), usize> {
    let mut out = BTreeMap::new();
    for (item, list) in super::state::events(conn, now_ms) {
        let mut days: Vec<NaiveDate> = Vec::new();
        for event in &list {
            match event.kind {
                Kind::Pass => {
                    if !days.contains(&event.day) {
                        days.push(event.day);
                    }
                    out.insert((event.answer, item.clone()), days.len());
                }
                Kind::Reset => days.clear(),
                Kind::Neutral => {}
            }
        }
    }
    out
}

fn notes_on_misses(
    conn: &Connection,
    moves: &super::state::Moves,
    now_ms: i64,
) -> BTreeMap<(String, i64), String> {
    let Ok(mut statement) = conn.prepare(
        "SELECT m.item, a.at_ms,
                coalesce((SELECT c.note FROM corrections c
                           WHERE c.answer_no = m.answer_no AND c.item = m.item AND c.note IS NOT NULL
                           ORDER BY c.correction_no DESC LIMIT 1), n.text)
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no
           LEFT JOIN notes n ON n.answer_no = m.answer_no AND n.item = m.item
          WHERE a.at_ms <= ?1 AND coalesce(a.guess, 0) = 0
            AND (m.mark <> 'right' OR a.help <> 'none')
          ORDER BY a.answer_no",
    ) else {
        return BTreeMap::new();
    };
    let rows = statement.query_map([now_ms], |r| {
        Ok((
            (moves.home(&r.get::<_, String>(0)?), r.get::<_, i64>(1)?),
            r.get::<_, Option<String>>(2)?,
        ))
    });
    rows.into_iter()
        .flatten()
        .flatten()
        .filter_map(|(at, note)| Some((at, clipped(&note?)?)))
        .collect()
}

fn clipped(note: &str) -> Option<String> {
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    let note = note.trim_end_matches(['.', ';', ',']);
    if note.is_empty() {
        return None;
    }
    if note.chars().count() <= NOTE_CHARS {
        return Some(note.to_owned());
    }
    let cut = crate::closing::clip_at_word(note, NOTE_CHARS);
    let phrase = cut
        .rfind("; ")
        .max(cut.rfind(". "))
        .filter(|at| at * 2 > cut.len());
    Some(format!("{}…", phrase.map_or(&*cut, |at| &cut[..at])))
}

fn choices(
    conn: &Connection,
    moves: &super::state::Moves,
    slug: Option<&str>,
    now_ms: i64,
) -> BTreeMap<String, (String, i64)> {
    let mut out = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT item, target, choice, at_ms FROM choices WHERE at_ms <= ?1 ORDER BY choice_no",
    ) else {
        return out;
    };
    let rows = statement.query_map([now_ms], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    });
    for (item, target, choice, at) in rows.into_iter().flatten().flatten() {
        if choice == "cut" && target.as_deref() != slug {
            continue;
        }
        out.insert(moves.home(&item), (choice, at));
    }
    out
}

pub(crate) fn pace(conn: &Connection, now_ms: i64) -> Option<f64> {
    let mut statement = conn
        .prepare(
            "SELECT a.at_ms - p.at_ms
               FROM answers a JOIN tasks t ON t.task_no = a.task_no JOIN turns p ON p.turn_no = t.turn_no
              WHERE a.kind = 'practice' AND a.at_ms <= ?1
                AND a.answer_no = (SELECT min(b.answer_no) FROM answers b WHERE b.task_no = t.task_no)
                AND (SELECT count(*) FROM task_items n WHERE n.task_no = t.task_no) = 1
                AND EXISTS (SELECT 1 FROM task_items n JOIN answer_items i ON i.item = n.item
                              JOIN answers e ON e.answer_no = i.answer_no
                             WHERE n.task_no = t.task_no AND e.at_ms < p.at_ms)",
        )
        .ok()?;
    let mut spent: Vec<f64> = statement
        .query_map([now_ms], |r| r.get::<_, i64>(0))
        .ok()?
        .flatten()
        .map(|ms| ms as f64 / 60_000.0)
        .filter(|minutes| (0.5..=90.0).contains(minutes))
        .collect();
    if spent.len() < PACE_ANSWERS {
        return None;
    }
    spent.sort_by(|a, b| a.total_cmp(b));
    let mid = spent.len() / 2;
    Some(if spent.len().is_multiple_of(2) {
        (spent[mid - 1] + spent[mid]) / 2.0
    } else {
        spent[mid]
    })
}

fn shown_today(conn: &Connection, today: NaiveDate, now_ms: i64) -> BTreeMap<String, Vec<i64>> {
    let mut out: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT x.item, t.at_ms FROM touches x JOIN turns t ON t.turn_no = x.turn_no
          WHERE t.day = ?1 AND t.at_ms <= ?2",
    ) else {
        return out;
    };
    let rows = statement.query_map(params![today.to_string(), now_ms], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    });
    for (item, at) in rows.into_iter().flatten().flatten() {
        out.entry(item).or_default().push(at);
    }
    out
}

fn rested_and_right(state: &ItemState, shown: Option<&Vec<i64>>, today: NaiveDate) -> bool {
    let Some(last) = state.last.as_ref() else {
        return false;
    };
    if last.day != today || last.mark != "right" || last.help != "none" || last.looked {
        return false;
    }
    let before = state
        .earlier_at
        .into_iter()
        .chain(
            shown
                .into_iter()
                .flatten()
                .copied()
                .filter(|at| *at < last.at),
        )
        .max();
    before.is_some_and(|at| last.at - at >= LAST_DAY_REST_MS)
}

#[cfg(test)]
pub(crate) fn compute(
    conn: &Connection,
    target: Option<&RecordTarget>,
    sitting_start: i64,
    now_ms: i64,
) -> Schedule {
    compute_in(conn, None, target, sitting_start, now_ms)
}

pub(crate) fn compute_in(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&RecordTarget>,
    sitting_start: i64,
    now_ms: i64,
) -> Schedule {
    let today = crate::sittings::local_day(now_ms);
    let test = test_day(target, now_ms);
    let last_day = test.is_some_and(|test| {
        (test - today).num_days() <= if fixed_gaps() { 1 } else { TRIAGE_DAYS }
    });
    let model = Model::load(conn);
    let rollover = crate::study_day::Rollover::current();
    let usual_minutes = pace(conn, now_ms).unwrap_or(NO_PACE_MINUTES);
    let own_minutes = item_paces(conn, now_ms);
    let shared = target.is_some_and(|t| t.shares.values().any(|share| *share > 0.0));
    let moves = super::state::Moves::load(conn);
    let chosen = choices(conn, &moves, target.map(|t| t.slug.as_str()), now_ms);
    let others: Vec<(&RecordTarget, NaiveDate)> = view
        .map(|v| v.targets.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|t| target.is_none_or(|own| own.slug != t.slug))
        .filter_map(|t| test_day(Some(t), now_ms).map(|day| (t, day)))
        .collect();
    let shown = if last_day {
        shown_today(conn, today, now_ms)
    } else {
        BTreeMap::new()
    };
    let mut items = BTreeMap::new();
    let states = states_with_earlier(conn, view, &moves, now_ms);
    let notes = notes_on_misses(conn, &moves, now_ms);
    let no_map = view.is_none_or(|v| v.items.is_empty());
    for (item, state) in &states {
        let on_map = view.is_some_and(|v| v.items.contains_key(item));
        let shown_gap = state.shown_gap;
        if state.last.is_none() && (shown_gap.is_none() || !(on_map || no_map)) {
            continue;
        }
        if moves.gone(item) || (!on_map && view.is_some_and(|v| v.retired.contains(item))) {
            continue;
        }
        let item = item.clone();
        let passes = state.passes.clone();
        let anchor = state.anchor;
        let reset = state.reset;
        let slips = state.slips as usize;
        let sure_wrong = state.sure_wrong;
        let unaided_right = state.unaided_right;
        let last_at = state.last.as_ref().map_or(0, |l| l.at);
        let last = state.last.clone();
        let k = passes.len();
        let any_new = passes.iter().any(|(_, n)| *n);
        let needed = if reset {
            SETTLED_AFTER_A_MISS
        } else {
            SETTLED_NEVER_MISSED
        };
        let settled = k >= needed && any_new;
        let new_setting_needed = !any_new && k + 1 >= needed;
        let last_pass = passes.iter().map(|(d, _)| *d).max();
        let worked = last
            .as_ref()
            .map(|l| l.day)
            .max(last_pass)
            .or(shown_gap.map(|(_, day)| day))
            .unwrap_or(today);
        let rest = worked + Duration::days(1);
        let own = target
            .zip(test)
            .filter(|(t, _)| covers(t, &item, on_map, true));
        let tests: Vec<NaiveDate> = own
            .into_iter()
            .chain(
                others
                    .iter()
                    .copied()
                    .filter(|(t, _)| covers(t, &item, on_map, false)),
            )
            .map(|(_, day)| day)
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
            .filter(|_| !passes.is_empty() && !sure_wrong && !fixed_gaps())
            .and_then(|memory| credit_of(view, &states, &item, memory));
        let held = state.memory.map(|memory| Memory {
            day: memory.day + Duration::days(credit.as_ref().map_or(0, |credit| credit.days)),
            ..memory
        });
        let memory = held.as_ref();
        let forecast = forecast(&model, memory, today, then);
        let foundation_risk = unsure_under(view, &states, &item);
        let confusable = view
            .and_then(|v| v.confusable.get(&item))
            .cloned()
            .unwrap_or_default();
        let mut due = match (last_pass, memory) {
            #[cfg(test)]
            (Some(day), _) if fixed_gaps() => day + Duration::days(gap(k)),
            (Some(_), Some(memory)) => {
                memory.day + Duration::days(model.days_until(memory, retention))
            }
            (Some(day), None) => day + Duration::days(1),
            (None, _) => anchor.unwrap_or(today) + Duration::days(1),
        }
        .max(rest);
        if let Some((_, test)) = own
            && !settled
        {
            due = due.min(test - Duration::days(1)).max(rest);
        }
        if let Some(day) = last_pass {
            for test in &tests {
                let window = *test - Duration::days(LAST_DAYS);
                if day < window {
                    let wait = (*test - day).num_days() / 3 + 1;
                    due = due.min((day + Duration::days(wait)).max(window)).max(rest);
                }
            }
        }
        if let Some((_, day)) = shown_gap {
            due = due.min(day + Duration::days(1)).max(rest);
        }
        let recheck = last_day
            && k == 0
            && last.is_some()
            && due > today
            && now_ms - last_at >= LAST_DAY_REST_MS
            && !rested_and_right(state, shown.get(&item), today);
        if recheck {
            due = today;
        }
        let choice = chosen
            .get(&item)
            .filter(|(c, at)| c != "set_aside" || last_at <= *at);
        let cut = target.is_some_and(|t| t.cut.contains(&item))
            || choice.is_some_and(|(c, _)| c == "cut");
        let aside = choice.is_some_and(|(c, _)| c == "set_aside");
        if let Some((_, at)) = choice.filter(|(c, _)| c == "set_aside") {
            due = if *at < sitting_start {
                due.min(today)
            } else {
                due.max(today + Duration::days(1))
            };
        }
        let share = target
            .and_then(|t| t.shares.get(&item))
            .copied()
            .unwrap_or(0.0);
        let minutes = own_minutes.get(&item).copied().unwrap_or(usual_minutes);
        let weight = if shared { share } else { 1.0 };
        let value = forecast.gain * weight / minutes.max(0.5);
        let worked_at = match state.last_pass_at.unwrap_or(0).max(last_at) {
            0 => shown_gap.map_or(0, |(at, _)| at),
            at => at,
        };
        let ready_ms = if worked_at > 0 {
            crate::study_day::earliest_pass_ms(worked_at, rollover)
        } else {
            0
        };
        let ready = recheck || aside || now_ms >= ready_ms;
        let certainty = if k == 0 {
            Certainty::Low
        } else if settled
            && shown_gap.is_none()
            && forecast.today.is_some_and(|recall| recall >= retention)
        {
            Certainty::High
        } else {
            Certainty::Medium
        };
        items.insert(
            item.clone(),
            ItemPlan {
                passes,
                needed,
                settled,
                slips,
                cut,
                aside,
                due: Some(due),
                new_setting_needed,
                repeat: !sure_wrong
                    && !aside
                    && shown_gap.is_none()
                    && state.rights as usize >= A_REPEAT,
                broke: notes.get(&(item.clone(), last_at)).cloned().or_else(|| {
                    let missed = view?.missed_before.get(&item)?;
                    let asked = clipped(&missed.question)?;
                    (missed.at_ms == last_at).then(|| format!("it was asked “{asked}”"))
                }),
                form_of: view.and_then(|view| untried::idea_of(view, &item)),
                sure_wrong,
                unaided_right,
                last,
                last_at,
                share,
                recheck,
                forecast,
                minutes,
                value,
                ready_ms,
                ready,
                certainty,
                credit,
                foundation_risk,
                gap: shown_gap.map(|(_, day)| day),
                confusable,
                item,
            },
        );
    }
    let untried = view
        .zip(target)
        .map(|(view, target)| {
            let mut list = untried_now(Some(conn), view, target, now_ms);
            list.sort_by_key(|untried| {
                chosen
                    .get(&untried.item)
                    .is_some_and(|(choice, at)| choice == "set_aside" && *at >= sitting_start)
            });
            list
        })
        .unwrap_or_default();
    Schedule {
        personal: model.personal(),
        today,
        test_day: test,
        items,
        untried,
    }
}

pub(crate) fn untried_now(
    conn: Option<&Connection>,
    view: &RecordView,
    target: &RecordTarget,
    now_ms: i64,
) -> Vec<Untried> {
    untried::list(
        view,
        target,
        &askable_now(conn, view, target, now_ms),
        &untried::tried(conn, view, now_ms),
    )
}

fn askable_now(
    conn: Option<&Connection>,
    view: &RecordView,
    target: &RecordTarget,
    now_ms: i64,
) -> untried::Askable {
    let cut = conn.map(|conn| {
        let moves = super::state::Moves::load(conn);
        cut_by_choice(&choices(conn, &moves, Some(&target.slug), now_ms))
    });
    untried::askable(view, target, &cut.unwrap_or_default())
}

fn cut_by_choice(chosen: &BTreeMap<String, (String, i64)>) -> BTreeSet<String> {
    chosen
        .iter()
        .filter(|(_, (choice, _))| choice == "cut")
        .map(|(item, _)| item.clone())
        .collect()
}

impl Schedule {
    pub(crate) fn due(&self) -> Vec<&ItemPlan> {
        let mut due: Vec<&ItemPlan> = self
            .items
            .values()
            .filter(|p| p.due_on(self.today))
            .collect();
        due.sort_by(|a, b| order(a, b));
        due
    }

    pub(crate) fn sitting(
        &self,
        target: Option<&RecordTarget>,
        sections: Option<&BTreeMap<String, String>>,
        pace_minutes: Option<f64>,
        checks_only: bool,
    ) -> Sitting {
        let (minutes, minutes_from) = match (target.and_then(|t| t.next_minutes), target) {
            (Some(m), _) if m > 0 => (m, "the plan's next block"),
            (_, Some(t)) => match self.test_day {
                Some(test) => {
                    let days = (test - self.today).num_days().max(1);
                    let hours = t.hours.unwrap_or(days.min(HOURS_AT_MOST) as f64);
                    (
                        ((hours * 60.0) / days as f64).round() as i64,
                        if t.hours.is_some() {
                            "the learner's hours shared over the days left"
                        } else {
                            "the default hours shared over the days left"
                        },
                    )
                }
                None => (SITTING_WITH_NOTHING, "no plan and no test date"),
            },
            _ => (SITTING_WITH_NOTHING, "no plan and no test date"),
        };
        let check_minutes = if checks_only {
            minutes
        } else {
            (minutes as f64 * CHECK_SHARE).round() as i64
        };
        let cost = pace_minutes.unwrap_or(NO_PACE_MINUTES) * 4.0 / 3.0;
        let per_check = if check_minutes > 0 {
            cost.min(check_minutes as f64 / 2.0)
        } else {
            cost
        };
        let due = self.due();
        let mut carried = Vec::new();
        let mut tasks: Vec<(u8, String, Vec<String>)> = Vec::new();
        let mut alone = Vec::new();
        let mut repeats = Vec::new();
        let hold_repeats = !checks_only && !self.untried.is_empty();
        let untried_form = |idea: &str| {
            self.untried
                .iter()
                .find(|untried| untried.idea.as_deref() == Some(idea))
                .map(|untried| untried.item.clone())
        };
        for plan in due {
            let by = target.filter(|_| !checks_only).and_then(|t| {
                t.next_tasks
                    .iter()
                    .find(|(_, covers)| covers.contains(&plan.item))
                    .map(|(task, _)| task.clone())
            });
            match by {
                Some(task) => {
                    match tasks.iter_mut().find(|(_, name, _)| *name == task) {
                        Some((_, _, items)) => items.push(plan.item.clone()),
                        None => tasks.push((plan.rank(), task.clone(), vec![plan.item.clone()])),
                    }
                    carried.push((plan.item.clone(), task));
                }
                None if self.rides_with_its_idea(plan) => {}
                None if hold_repeats && plan.repeat && untried_form(&plan.item).is_none() => {
                    repeats.push(plan.item.clone());
                }
                None => alone.push(plan),
            }
        }
        tasks.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.len().cmp(&a.2.len())));
        let fit = ((check_minutes as f64) / per_check).floor().max(0.0) as usize;
        let partner = |item: &str, list: &[String]| -> Option<String> {
            self.items[item]
                .confusable
                .iter()
                .find(|other| list.iter().any(|listed| listed == *other))
                .cloned()
        };
        let names: Vec<String> = alone.iter().map(|plan| plan.item.clone()).collect();
        let mut alone: Vec<&ItemPlan> = side_by_side(names, &partner)
            .iter()
            .map(|item| &self.items[item])
            .collect();
        let later = alone
            .split_off(fit.min(alone.len()))
            .into_iter()
            .map(|plan| plan.item.clone())
            .collect();
        let checks = side_by_side(mixed(alone, sections), &partner);
        let forms: BTreeMap<String, String> = checks
            .iter()
            .filter_map(|item| Some((item.clone(), untried_form(item)?)))
            .collect();
        let mut next: Vec<String> = Vec::new();
        for untried in &self.untried {
            if next.len() == NEXT_NAMED {
                break;
            }
            if !next.iter().any(|item| item == untried.to_set())
                && !checks.iter().any(|item| item == untried.to_set())
                && !forms.values().any(|form| *form == untried.item)
            {
                next.push(untried.to_set().to_owned());
            }
        }
        let pairs = checks
            .windows(2)
            .filter(|pair| self.items[&pair[0]].confusable.contains(&pair[1]))
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect();
        let unchecked = self.test_day.and_then(|test| {
            let scope = target.map(|t| &t.scope).filter(|scope| !scope.is_empty());
            let mut never: Vec<&ItemPlan> = self
                .items
                .values()
                .filter(|p| p.on_list() && p.passes.is_empty())
                .filter(|p| scope.is_none_or(|scope| scope.contains(&p.item)))
                .collect();
            never.sort_by(|a, b| order(a, b));
            let never_passed = never.len();
            never.retain(|p| !carried.iter().any(|(item, _)| *item == p.item));
            let sittings = (test - self.today).num_days().max(1) as usize;
            let room = sittings * fit;
            (never.len() > room).then(|| Unchecked {
                never_passed,
                fit: never_passed - (never.len() - room),
                cannot: never[room..].iter().map(|p| p.item.clone()).collect(),
            })
        });
        Sitting {
            minutes,
            minutes_from,
            check_minutes,
            per_check: (per_check * 10.0).round() / 10.0,
            checks,
            pairs,
            carried,
            tasks: tasks
                .into_iter()
                .map(|(_, task, items)| (task, items))
                .collect(),
            later,
            repeats,
            next,
            forms,
            unchecked,
        }
    }

    fn rides_with_its_idea(&self, form: &ItemPlan) -> bool {
        form.form_of
            .as_ref()
            .and_then(|idea| self.items.get(idea))
            .is_some_and(|idea| {
                idea.on_list() && form.unaided_right == Some(true)
                    || idea.due_on(self.today)
                        && idea.last_at == form.last_at
                        && idea.last_was_a_gap()
            })
    }
}

fn side_by_side(
    list: Vec<String>,
    partner: &dyn Fn(&str, &[String]) -> Option<String>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for item in &list {
        if out.contains(item) {
            continue;
        }
        out.push(item.clone());
        if let Some(other) = partner(item, &list).filter(|other| !out.contains(other)) {
            out.push(other);
        }
    }
    out
}

fn mixed(plans: Vec<&ItemPlan>, sections: Option<&BTreeMap<String, String>>) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < plans.len() {
        let rank = plans[from].rank();
        let to = plans[from..]
            .iter()
            .position(|p| p.rank() != rank)
            .map_or(plans.len(), |n| from + n);
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for plan in &plans[from..to] {
            let section = sections
                .and_then(|s| s.get(&plan.item))
                .cloned()
                .unwrap_or_else(|| plan.item.clone());
            match groups.iter_mut().find(|(s, _)| *s == section) {
                Some((_, list)) => list.push(plan.item.clone()),
                None => groups.push((section, vec![plan.item.clone()])),
            }
        }
        let mut round = 0;
        loop {
            let mut any = false;
            for (_, list) in &groups {
                if let Some(item) = list.get(round) {
                    out.push(item.clone());
                    any = true;
                }
            }
            if !any {
                break;
            }
            round += 1;
        }
        from = to;
    }
    out
}

fn short_day(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        _ => day.format("%b %-d").to_string(),
    }
}

pub(crate) fn status(plan: &ItemPlan, today: NaiveDate) -> Option<String> {
    if plan.cut {
        return None;
    }
    let due = plan.due?;
    let days = plan.passes.len();
    let mut text = if plan.settled {
        format!("settled, passes on {days} days")
    } else {
        format!("passes on {days} of {} days", plan.needed)
    };
    if plan.new_setting_needed {
        text.push_str(", next one in a new setting");
    }
    if due <= today && !plan.ready {
        text.push_str(&format!(
            ", next check from {}",
            chrono::DateTime::from_timestamp_millis(plan.ready_ms)
                .map(|t| t.with_timezone(&Local).format("%H:%M").to_string())
                .unwrap_or_default()
        ));
    } else if due <= today {
        text.push_str(", due now");
    } else {
        text.push_str(&format!(", next check {}", short_day(due, today)));
    }
    Some(text)
}

fn title(view: Option<&RecordView>, item: &str) -> String {
    match view.and_then(|v| v.items.get(item)) {
        Some(title) => format!("{item} ({title})"),
        None => item.to_owned(),
    }
}

pub(crate) fn rests_on_words(view: Option<&RecordView>, unsure: &[Unsure]) -> String {
    format!(
        "{}: check that first, or open this with a worked example",
        rests_on(view, unsure)
    )
}

fn rests_on(view: Option<&RecordView>, unsure: &[Unsure]) -> String {
    let names = |missed: bool| {
        unsure
            .iter()
            .filter(|one| one.missed == missed)
            .map(|one| title(view, &one.item))
            .collect::<Vec<_>>()
            .join(" and ")
    };
    let parts: Vec<String> = [
        (names(true), "missed with no pass since"),
        (names(false), "a gap shown there with nothing right since"),
    ]
    .into_iter()
    .filter(|(names, _)| !names.is_empty())
    .map(|(names, why)| format!("{names}, {why}"))
    .collect();
    format!("rests on {}", parts.join(", and on "))
}

fn pass_words(plan: &ItemPlan, today: NaiveDate) -> String {
    if plan.passes.is_empty() {
        return "no pass yet".to_owned();
    }
    let count = if plan.settled {
        format!("settled, passes on {} days", plan.passes.len())
    } else {
        format!("passes on {} of {} days", plan.passes.len(), plan.needed)
    };
    let days = plan
        .passes
        .iter()
        .map(|(day, _)| short_day(*day, today))
        .collect::<Vec<_>>();
    format!("{count} ({})", days.join(", "))
}

fn last_words(plan: &ItemPlan, today: NaiveDate) -> Option<String> {
    let last = plan.last.as_ref()?;
    let before = plan.sure_wrong && last.mark == "right";
    let mut text = format!(
        "{}last answer {} {}",
        if before {
            "earlier said sure and got it wrong, "
        } else {
            ""
        },
        last.mark,
        short_day(last.day, today)
    );
    if last.slip {
        text.push_str(" (a slip)");
    }
    if last.help != "none" {
        text.push_str(&format!(", with help ({})", last.help));
    }
    if plan.sure_wrong && !before {
        text.push_str(", said sure and got it wrong");
    }
    if let Some(broke) = &plan.broke {
        text.push_str(&format!(": {broke}"));
    }
    Some(text)
}

fn counted(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

fn named(view: Option<&RecordView>, items: &[String], most: usize) -> String {
    let mut names: Vec<String> = items
        .iter()
        .take(most)
        .map(|item| title(view, item))
        .collect();
    if items.len() > most {
        names.push(format!("and {} more", items.len() - most));
    }
    names.join(", ")
}

fn how_to_ask(
    view: Option<&RecordView>,
    plan: &ItemPlan,
    untried_form: Option<&str>,
) -> Option<String> {
    let form = untried_form.map(|form| {
        let name = view.map_or_else(|| form.to_owned(), |view| untried::title(view, form));
        format!("in the form never tried, {form} ({name})")
    });
    match (plan.gap.is_some() || plan.last_was_a_gap(), form) {
        (true, Some(form)) => Some(format!("as it was first taught, then {form}")),
        (true, None) => Some("as it was first taught".into()),
        (false, Some(form)) => Some(form),
        (false, None) => plan
            .form_of
            .as_ref()
            .map(|_| "in this same form, with new values".into()),
    }
}

fn untried_name(view: Option<&RecordView>, item: &str) -> String {
    let Some(view) = view else {
        return item.to_owned();
    };
    let idea = untried::idea_of(view, item);
    match idea {
        Some(idea) => format!(
            "{item} ({}; a form of {})",
            untried::title(view, item),
            untried::title(view, &idea)
        ),
        None => format!("{item} ({})", untried::title(view, item)),
    }
}

pub(crate) fn sitting_lines(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    sitting_start: i64,
    now_ms: i64,
    checks_only: bool,
) -> Vec<String> {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let schedule = compute_in(conn, view, found, sitting_start, now_ms);
    let on_list = schedule.items.values().filter(|p| p.on_list()).count();
    if on_list == 0 && checks_only {
        return vec!["Just the checks: nothing is on the ask-again list yet. Say so in a line, set no task and ask no question.".into()];
    }
    let sitting = schedule.sitting(
        found,
        view.map(|v| &v.sections),
        pace(conn, now_ms),
        checks_only,
    );
    let due =
        sitting.checks.len() + sitting.carried.len() + sitting.later.len() + sitting.repeats.len();
    if checks_only && due == 0 {
        let next = schedule
            .items
            .values()
            .filter(|p| p.on_list())
            .filter_map(|p| p.due)
            .min();
        let names: Vec<String> = schedule
            .items
            .values()
            .filter(|p| p.on_list() && p.due == next)
            .map(|p| title(view, &p.item))
            .collect();
        return vec![match next {
            Some(day) => format!(
                "Just the checks: none is due now. The next are due {}: {}. Say so in a line, set no task and ask no question.",
                short_day(day, schedule.today),
                names.join(", ")
            ),
            None => "Just the checks: none is due now. Say so in a line, set no task and ask no question.".into(),
        }];
    }
    let mut lines = Vec::new();
    if checks_only {
        lines.push(format!(
            "Just the checks: {due} due of {on_list} on the ask-again list. Teach nothing new and set no other task; after the last is answered or declined, send end_sitting."
        ));
    } else if on_list > 0 {
        lines.push(format!(
            "Ask-again list: {}, {due} due.",
            counted(on_list, "item")
        ));
    }
    if !sitting.checks.is_empty() {
        let written = super::facts::written_openings(conn, sitting_start);
        let task_for = |item: &String| {
            written
                .iter()
                .find(|task| task.items.contains(item))
                .map(|task| task.reference.clone())
        };
        let unwritten = sitting
            .checks
            .iter()
            .filter(|item| task_for(item).is_none())
            .count();
        let lines_for = sitting
            .checks
            .iter()
            .map(|item| {
                let plan = &schedule.items[item];
                let mut words = vec![title(view, item)];
                words.extend(how_to_ask(
                    view,
                    plan,
                    sitting.forms.get(item).map(String::as_str),
                ));
                words.extend(view.and_then(|v| v.knowledge(item)).map(str::to_owned));
                if let Some(task) = task_for(item) {
                    words.push(format!("its task and key are written as {task}"));
                }
                words.push(pass_words(plan, schedule.today));
                if plan.aside {
                    words.push("set aside last sitting".into());
                }
                if plan.recheck {
                    words.push(RECHECK.into());
                }
                if !plan.foundation_risk.is_empty() {
                    words.push(rests_on(view, &plan.foundation_risk));
                }
                if let Some(last) = last_words(plan, schedule.today) {
                    words.push(last);
                }
                words.join(", ")
            })
            .enumerate()
            .map(|(at, words)| match sitting.checks.len() {
                1 => words,
                _ => format!("({}) {words}", at + 1),
            })
            .collect::<Vec<_>>();
        let foundation_first = if sitting
            .checks
            .iter()
            .any(|item| !schedule.items[item].foundation_risk.is_empty())
        {
            " Where one rests on something shaky, check that first, or open it with a worked example."
        } else {
            ""
        };
        let write_first = match unwritten {
            0 => "",
            _ if unwritten == sitting.checks.len() => {
                " First send in `opening` the task and key of each one you will ask alone."
            }
            _ => " Before you pose one with no task written, send its task and key in `opening`.",
        };
        let on_both = if sitting.forms.is_empty() {
            ""
        } else {
            " Record an answer in a named form on both the idea and the form, posed new_setting."
        };
        lines.push(format!(
            "Ask these first, in this order, each whole, with no method named, and in a structure the learner has not met (posed new_setting) unless the entry says how: {}.{on_both}{foundation_first} If a larger task you set asks one whole, name it in that task's items and do not ask it alone.{write_first}",
            lines_for.join("; ")
        ));
    }
    if !sitting.pairs.is_empty() {
        lines.push(format!(
            "Easily confused: after the second of a pair, have the learner say in a sentence what tells the two apart: {}.",
            sitting
                .pairs
                .iter()
                .map(|(a, b)| format!("{} and {}", title(view, a), title(view, b)))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !sitting.tasks.is_empty() {
        let place = |task: &String| {
            found
                .and_then(|t| t.next_tasks.iter().position(|(name, _)| name == task))
                .unwrap_or(usize::MAX)
        };
        let mut planned: Vec<&(String, Vec<String>)> = sitting.tasks.iter().collect();
        planned.sort_by_key(|(task, _)| place(task));
        let neediest = match (sitting.tasks.first(), planned.first()) {
            (Some((top, _)), Some((first, _))) if top != first => {
                format!(" In a short sitting set {top} first.")
            }
            _ => String::new(),
        };
        lines.push(format!(
            "Due, but the plan's next tasks ask them, so ask none alone: {}.{neediest}",
            planned
                .iter()
                .map(|(task, items)| {
                    let carried: Vec<&str> = items
                        .iter()
                        .filter(|item| *item != task)
                        .map(String::as_str)
                        .collect();
                    if carried.is_empty() {
                        format!("{task} itself")
                    } else {
                        format!("{task} carries {}", carried.join(", "))
                    }
                })
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !checks_only && !sitting.next.is_empty() {
        lines.push(format!(
            "Never tried: {} in scope. {} in this order: {}.",
            untried_count(&schedule.untried),
            if sitting.checks.is_empty() {
                "Set these next,"
            } else {
                "After what is above, set these,"
            },
            sitting
                .next
                .iter()
                .map(|item| untried_name(view, item))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !sitting.repeats.is_empty() {
        lines.push(format!(
            "Right at least twice with no gap since, so only inside a larger task while anything is untried: {}.",
            named(view, &sitting.repeats, LATER_NAMED)
        ));
    }
    if !sitting.later.is_empty() {
        lines.push(format!(
            "{}: {}.",
            if checks_only {
                "Also due, for another sitting"
            } else {
                "Also due, for a larger task to carry"
            },
            named(view, &sitting.later, LATER_NAMED)
        ));
    }
    if on_list > 0 {
        lines.extend(super::evidence::errors_line(conn, view));
    }
    lines
}

fn untried_count(untried: &[Untried]) -> String {
    let forms = untried.iter().filter(|u| u.kind == "form").count();
    match (forms, untried.len() - forms) {
        (0, problems) => counted(problems, "problem"),
        (forms, 0) => counted(forms, "form"),
        (forms, problems) => format!(
            "{} and {}",
            counted(forms, "form"),
            counted(problems, "problem")
        ),
    }
}

pub(crate) fn checks_alone(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    sitting_start: i64,
    now_ms: i64,
    checks_only: bool,
) -> Vec<String> {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    compute_in(conn, view, found, sitting_start, now_ms)
        .sitting(
            found,
            view.map(|v| &v.sections),
            pace(conn, now_ms),
            checks_only,
        )
        .checks
}

pub(crate) fn due_fact(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    sitting_start: i64,
    now_ms: i64,
    checks_only: bool,
) -> Option<String> {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let schedule = compute_in(conn, view, found, sitting_start, now_ms);
    if !schedule.items.values().any(|p| p.on_list()) {
        return None;
    }
    let sitting = schedule.sitting(
        found,
        view.map(|v| &v.sections),
        pace(conn, now_ms),
        checks_only,
    );
    let mut parts = Vec::new();
    if !sitting.checks.is_empty() {
        parts.push(format!("{} to ask on their own", sitting.checks.len()));
    }
    if !sitting.carried.is_empty() {
        parts.push(format!(
            "{} inside the plan's next tasks",
            sitting.carried.len()
        ));
    }
    if !sitting.later.is_empty() {
        parts.push(format!("{} waiting for time", sitting.later.len()));
    }
    let sure_and_wrong: Vec<&str> = schedule
        .items
        .values()
        .filter(|plan| plan.on_list() && plan.sure_wrong)
        .map(|plan| plan.item.as_str())
        .take(4)
        .collect();
    let mut text = if parts.is_empty() {
        " No check is due.".to_owned()
    } else {
        format!(" Checks due: {}.", parts.join(", "))
    };
    if !sure_and_wrong.is_empty() {
        text.push_str(&format!(
            " Sure and wrong, no pass since: {}.",
            sure_and_wrong.join(", ")
        ));
    }
    Some(text)
}

pub(crate) fn closing(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Option<crate::closing::Closing> {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let start = super::facts::sitting_start(conn, now_ms);
    let schedule = compute_in(conn, view, found, start, now_ms);
    let today = schedule.today;
    let mut statement = conn
        .prepare(
            "SELECT i.item FROM marks i JOIN answers a ON a.answer_no = i.answer_no
              WHERE a.day = ?1 AND a.at_ms <= ?2 AND i.mark <> 'blank'
              GROUP BY i.item ORDER BY min(a.at_ms), i.item",
        )
        .ok()?;
    let answered: Vec<String> = statement
        .query_map(rusqlite::params![today.to_string(), now_ms], |r| r.get(0))
        .ok()?
        .flatten()
        .collect();
    if answered.is_empty() {
        return None;
    }
    let name = |item: &str| {
        view.and_then(|v| v.items.get(item))
            .cloned()
            .unwrap_or_else(|| item.to_owned())
    };
    let mut closing = crate::closing::Closing {
        today,
        ..Default::default()
    };
    let mut next: BTreeMap<NaiveDate, Vec<String>> = BTreeMap::new();
    for item in &answered {
        let Some(plan) = schedule.items.get(item) else {
            continue;
        };
        if plan.passes.iter().any(|(day, _)| *day == today) {
            if plan.settled {
                closing.proved.push(name(item));
            } else {
                closing.earned.push(name(item));
            }
        }
        if let Some(day) = plan.due.filter(|d| plan.on_list() && *d > today) {
            next.entry(day).or_default().push(name(item));
        }
    }
    closing.next = next.into_iter().collect();
    if let Some((view, target)) = view.zip(found) {
        let askable = askable_now(Some(conn), view, target, now_ms);
        let tried = untried::tried(Some(conn), view, now_ms);
        closing.first_tried = crate::closing::FirstTried {
            problems: untried::first_tried_on(&askable, &tried, &today.to_string())
                .iter()
                .map(|item| untried::full_title(view, item))
                .collect(),
            left: schedule.untried.len(),
            up_next: schedule
                .untried
                .first()
                .map(|untried| untried::full_title(view, untried.to_set())),
        };
    }
    Some(closing)
}

fn thousandths(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

pub(crate) fn to_json(
    conn: &Connection,
    view: Option<&RecordView>,
    target: Option<&str>,
    now_ms: i64,
) -> Value {
    let found =
        target.and_then(|slug| view.and_then(|v| v.targets.iter().find(|t| t.slug == slug)));
    let start = super::facts::sitting_start(conn, now_ms);
    let schedule = compute_in(conn, view, found, start, now_ms);
    let pace_minutes = pace(conn, now_ms);
    let sitting = schedule.sitting(found, view.map(|v| &v.sections), pace_minutes, false);
    let per_check = sitting.per_check;
    let mut ranked: Vec<&ItemPlan> = schedule.items.values().filter(|p| p.on_list()).collect();
    ranked.sort_by(|a, b| order(a, b));
    let row = |p: &ItemPlan| {
        json!({
            "item": p.item,
            "title": view.and_then(|v| v.items.get(&p.item)),
            "on_list": p.on_list(),
            "due": p.due.filter(|_| p.on_list()).map(|d| d.to_string()),
            "pass_days": p.passes.iter().map(|(d, n)| json!({"day": d.to_string(), "new_setting": n})).collect::<Vec<_>>(),
            "due_now": p.due_on(schedule.today),
            "settled": p.settled,
            "needed": p.needed,
            "slips": p.slips,
            "order": p.why(),
            "repeat": p.repeat,
            "last": p.last.as_ref().map(|l| json!({"day": l.day.to_string(), "mark": l.mark, "help": l.help, "confidence": l.sure, "error": l.slip.then_some("slip"), "note": p.broke})),
            "status": status(p, schedule.today),
            "certainty": p.certainty.as_str(),
            "forecast": {
                "stability_days": p.forecast.stability.map(thousandths),
                "recall_today": p.forecast.today.map(thousandths),
                "recall_at_horizon": p.forecast.then.map(thousandths),
                "gain_from_a_check": thousandths(p.forecast.gain),
                "minutes": thousandths(p.minutes),
            },
            "credit": p.credit.as_ref().map(|c| json!({"from": c.by, "links": c.links, "days": c.days})),
            "foundation_risk": p.foundation_risk.iter().map(|one| &one.item).collect::<Vec<_>>(),
            "confusable_with": p.confusable,
        })
    };
    json!({
        "today": schedule.today.to_string(),
        "test_day": schedule.test_day.map(|d| d.to_string()),
        "spacing": {
            "model": "FSRS-6",
            "weights": if schedule.personal { "fitted to this record" } else { "standard" },
            "fit": super::fit::last(conn).map(|fit| fit.to_json()),
            "retention_for_a_test": RETENTION_FOR_A_TEST,
            "retention_with_no_test": RETENTION_WITH_NO_TEST,
        },
        "pace_minutes": pace_minutes,
        "minutes_a_check": per_check,
        "sitting": {
            "begins": start == now_ms,
            "minutes": sitting.minutes,
            "from": sitting.minutes_from,
            "check_minutes": sitting.check_minutes,
            "checks": sitting.checks,
            "back_to_back": sitting.pairs.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>(),
            "carried": sitting.carried.iter().map(|(i, t)| json!({"item": i, "by": t})).collect::<Vec<_>>(),
            "tasks": sitting.tasks.iter().map(|(t, items)| json!({"task": t, "carries": items})).collect::<Vec<_>>(),
            "later": sitting.later,
            "repeats": sitting.repeats,
            "asked_as": sitting.forms,
            "next_untried": sitting.next.iter().map(|item| json!({"item": item, "title": view.map(|v| untried::full_title(v, item))})).collect::<Vec<_>>(),
        },
        "untried": {
            "count": schedule.untried.len(),
            "items": schedule.untried.iter().map(|u| json!({
                "item": u.item,
                "title": view.map(|v| untried::full_title(v, &u.item)),
                "kind": u.kind,
                "set_by": u.by,
                "block": u.block.as_ref().map(|(n, _)| n),
                "share": found.and_then(|t| t.shares.get(&u.item)),
                "topic": found.and_then(|t| t.topics.get(&u.item)),
            })).collect::<Vec<_>>(),
        },
        "unchecked": sitting.unchecked.as_ref().map(|u| json!({
            "never_passed": u.never_passed,
            "fit": u.fit,
            "cannot": u.cannot.iter().map(|item| json!({"item": item, "title": view.and_then(|v| v.items.get(item))})).collect::<Vec<_>>(),
        })),
        "ranked": ranked.into_iter().map(row).collect::<Vec<_>>(),
        "items": schedule.items.values().map(row).collect::<Vec<_>>(),
    })
}

pub(crate) fn text(value: &Value) -> String {
    let anything = value["items"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
        || value["sitting"]["later"]
            .as_array()
            .is_some_and(|later| !later.is_empty());
    if !anything {
        return "Nothing is due: no answer has joined this list yet. `magnesium attempts` shows every mark, older ones too.".into();
    }
    let mut out = format!(
        "Today {}. Test day: {}.\n",
        value["today"].as_str().unwrap_or(""),
        value["test_day"].as_str().unwrap_or("none"),
    );
    let sitting = &value["sitting"];
    for (label, key) in [
        ("Ask now", "checks"),
        ("Not this sitting", "later"),
        ("Held back while something is untried", "repeats"),
    ] {
        let list = sitting[key]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if !list.is_empty() {
            out.push_str(&format!("{label}: {list}\n"));
        }
    }
    if value["untried"]["count"].as_u64().unwrap_or(0) > 0 {
        let next = sitting["next_untried"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["title"].as_str().or(row["item"].as_str()))
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "Never tried: {}. Next: {}.\n",
            value["untried"]["count"],
            next.join("; ")
        ));
    }
    if let Some(unchecked) = value["unchecked"].as_object() {
        let cannot = unchecked["cannot"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|row| row["title"].as_str().or(row["item"].as_str()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        out.push_str(&format!(
            "Never passed: {}. Before the test {} can be checked, so {} cannot: {}.\n",
            unchecked["never_passed"],
            unchecked["fit"],
            cannot.len(),
            cannot.join(", ")
        ));
    }
    out.push_str("The list in the order it is asked; a star marks what is due now:\n");
    for row in value["ranked"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "  {} {}  {}  {}\n",
            if row["due_now"] == true { "*" } else { " " },
            row["item"].as_str().unwrap_or(""),
            row["order"].as_str().unwrap_or(""),
            row["status"].as_str().unwrap_or("")
        ));
    }
    out
}
