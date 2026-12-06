use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::course_map::{RecordTarget, RecordView};

const PASS_DAYS: usize = 3;
const NO_DATE_HORIZON_DAYS: i64 = 7;
const NO_PACE_MINUTES: f64 = 8.0;
const SITTING_WITH_NOTHING: i64 = 60;
const HOURS_AT_MOST: i64 = 12;
const CHECK_SHARE: f64 = 1.0 / 3.0;
const READINESS_WINDOW: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Pass,
    Reset,
    Neutral,
}

struct Event {
    at: i64,
    turn: i64,
    answer: i64,
    day: NaiveDate,
    kind: Kind,
    new_setting: bool,
    score: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct ItemPlan {
    pub(crate) item: String,
    pub(crate) joined: bool,
    pub(crate) passes: Vec<(NaiveDate, bool)>,
    pub(crate) left: bool,
    pub(crate) cut: bool,
    pub(crate) aside: bool,
    pub(crate) due: Option<NaiveDate>,
    pub(crate) new_setting_needed: bool,
    pub(crate) estimate: Option<f64>,
    pub(crate) readiness: f64,
    pub(crate) gain: f64,
}

impl ItemPlan {
    pub(crate) fn on_list(&self) -> bool {
        self.joined && !self.left && !self.cut
    }

    pub(crate) fn due_on(&self, today: NaiveDate) -> bool {
        self.on_list() && self.due.is_some_and(|d| d <= today)
    }
}

pub(crate) struct Sitting {
    pub(crate) minutes: i64,
    pub(crate) minutes_from: &'static str,
    pub(crate) check_minutes: i64,
    pub(crate) per_check: f64,
    pub(crate) checks: Vec<String>,
    pub(crate) carried: Vec<(String, String)>,
    pub(crate) later: Vec<String>,
}

pub(crate) struct Schedule {
    pub(crate) today: NaiveDate,
    pub(crate) test_day: Option<NaiveDate>,
    pub(crate) items: BTreeMap<String, ItemPlan>,
}

fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

fn score(mark: &str, help: &str) -> f64 {
    let value = match mark {
        "right" => 1.0,
        "partly" => 0.5,
        _ => 0.0,
    };
    if help == "none" { value } else { value * 0.5 }
}

fn half_life(passes: usize, new_setting: bool) -> f64 {
    let base = 2f64.powi(passes.saturating_sub(1) as i32);
    if new_setting { base * 2.0 } else { base }
}

fn chance(passes: usize, new_setting: bool, last: NaiveDate, at: NaiveDate) -> Option<f64> {
    (passes > 0).then(|| {
        let days = (at - last).num_days().max(0) as f64;
        2f64.powf(-days / half_life(passes, new_setting))
    })
}

fn gap(passes: usize) -> i64 {
    if passes >= 2 { 3 } else { 1 }
}

pub(crate) fn test_day(target: Option<&RecordTarget>, today: NaiveDate) -> Option<NaiveDate> {
    target
        .and_then(|t| t.at.as_deref())
        .and_then(day_of)
        .filter(|day| *day > today)
}

fn events(conn: &Connection, now_ms: i64) -> BTreeMap<String, Vec<Event>> {
    let mut out: BTreeMap<String, Vec<Event>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT i.item, a.kind, i.mark, i.outcome, coalesce(a.posed, ''), a.help, a.day, a.at_ms, a.turn_no, a.answer_no
           FROM marks i JOIN answers a ON a.answer_no = i.answer_no
          WHERE a.at_ms <= ?1 ORDER BY a.at_ms, a.turn_no, a.answer_no",
    ) else {
        return out;
    };
    let rows = statement.query_map([now_ms], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, i64>(9)?,
        ))
    });
    for (item, kind, mark, outcome, posed, help, day, at, turn, answer) in
        rows.into_iter().flatten().flatten()
    {
        let Some(day) = day_of(&day) else { continue };
        let (kind, new_setting) = if kind == "test" {
            if mark == "right" {
                (Kind::Pass, true)
            } else {
                (Kind::Reset, false)
            }
        } else {
            match outcome.as_str() {
                "pass" => (Kind::Pass, posed == "new_setting"),
                "helped" | "missed" => (Kind::Reset, false),
                _ => (Kind::Neutral, false),
            }
        };
        out.entry(item).or_default().push(Event {
            at,
            turn,
            answer,
            day,
            kind,
            new_setting,
            score: score(&mark, &help),
        });
    }
    for list in out.values_mut() {
        list.sort_by_key(|e| (e.at, e.turn, e.kind == Kind::Reset));
    }
    out
}

pub(crate) fn pass_day_of(conn: &Connection, now_ms: i64) -> BTreeMap<(i64, String), usize> {
    let mut out = BTreeMap::new();
    for (item, list) in events(conn, now_ms) {
        let mut days: Vec<NaiveDate> = Vec::new();
        let mut joined = false;
        for event in &list {
            match event.kind {
                Kind::Pass if joined => {
                    if !days.contains(&event.day) {
                        days.push(event.day);
                    }
                    out.insert((event.answer, item.clone()), days.len());
                }
                Kind::Pass => {}
                Kind::Reset => {
                    joined = true;
                    days.clear();
                }
                Kind::Neutral => joined = true,
            }
        }
    }
    out
}

fn choices(conn: &Connection, slug: Option<&str>, now_ms: i64) -> BTreeMap<String, (String, i64)> {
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
        if choice == "cut" && target.is_some() && target.as_deref() != slug {
            continue;
        }
        out.insert(item, (choice, at));
    }
    out
}

pub(crate) fn pace(conn: &Connection, now_ms: i64) -> Option<f64> {
    let mut statement = conn
        .prepare("SELECT at_ms FROM answers WHERE kind = 'practice' AND at_ms <= ?1 ORDER BY at_ms")
        .ok()?;
    let times: Vec<i64> = statement
        .query_map([now_ms], |r| r.get(0))
        .ok()?
        .flatten()
        .collect();
    let mut gaps: Vec<f64> = times
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 / 60_000.0)
        .filter(|g| (0.5..=90.0).contains(g))
        .collect();
    if gaps.len() < 5 {
        return None;
    }
    gaps.sort_by(|a, b| a.total_cmp(b));
    let mid = gaps.len() / 2;
    Some(if gaps.len().is_multiple_of(2) {
        (gaps[mid - 1] + gaps[mid]) / 2.0
    } else {
        gaps[mid]
    })
}

pub(crate) fn compute(
    conn: &Connection,
    target: Option<&RecordTarget>,
    sitting_start: i64,
    now_ms: i64,
) -> Schedule {
    let today = crate::sittings::local_day(now_ms);
    let test = test_day(target, today);
    let horizon = test.unwrap_or(today + Duration::days(NO_DATE_HORIZON_DAYS));
    let chosen = choices(conn, target.map(|t| t.slug.as_str()), now_ms);
    let mut items = BTreeMap::new();
    for (item, list) in events(conn, now_ms) {
        let mut joined = false;
        let mut passes: Vec<(NaiveDate, bool)> = Vec::new();
        let mut anchor = None;
        for event in &list {
            match event.kind {
                Kind::Pass => match passes.iter_mut().find(|(d, _)| *d == event.day) {
                    Some(found) => found.1 |= event.new_setting,
                    None => passes.push((event.day, event.new_setting)),
                },
                Kind::Reset => {
                    joined = true;
                    passes.clear();
                    anchor = Some(event.day);
                }
                Kind::Neutral => {
                    joined = true;
                    if passes.is_empty() {
                        anchor = Some(event.day);
                    }
                }
            }
        }
        let recent = &list[list.len().saturating_sub(READINESS_WINDOW)..];
        let sum: f64 = recent.iter().map(|e| e.score).sum();
        let count = recent.len();
        let k = passes.len();
        let any_new = passes.iter().any(|(_, n)| *n);
        let last = passes.iter().map(|(d, _)| *d).max();
        let from = last.or(anchor).unwrap_or(today);
        let mut left = k >= PASS_DAYS && any_new;
        if let (Some(test), Some(last)) = (test, last)
            && last + Duration::days(1) >= test
        {
            left = true;
        }
        let new_setting_needed = !left && k >= PASS_DAYS && !any_new;
        let earliest = from + Duration::days(1);
        let mut due = if k == 0 {
            earliest
        } else {
            from + Duration::days(gap(k))
        };
        if let Some(test) = test {
            due = due.min(test - Duration::days(1)).max(earliest);
        }
        let choice = chosen.get(&item);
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
        let estimate = last.and_then(|last| chance(k, any_new, last, horizon));
        let readiness = (sum + 1.0) / (count as f64 + 2.0);
        let after_k = if last == Some(today) { k } else { k + 1 };
        let after = chance(after_k, any_new || new_setting_needed, today, horizon).unwrap_or(0.0);
        let gain = readiness * (after - estimate.unwrap_or(0.0)).max(0.0);
        items.insert(
            item.clone(),
            ItemPlan {
                item,
                joined,
                passes,
                left,
                cut,
                aside,
                due: Some(due),
                new_setting_needed,
                estimate,
                readiness,
                gain,
            },
        );
    }
    Schedule {
        today,
        test_day: test,
        items,
    }
}

impl Schedule {
    pub(crate) fn due(&self) -> Vec<&ItemPlan> {
        let mut due: Vec<&ItemPlan> = self
            .items
            .values()
            .filter(|p| p.due_on(self.today))
            .collect();
        due.sort_by(|a, b| {
            b.gain
                .total_cmp(&a.gain)
                .then(a.due.cmp(&b.due))
                .then(a.item.cmp(&b.item))
        });
        due
    }

    pub(crate) fn sitting(
        &self,
        target: Option<&RecordTarget>,
        sections: Option<&BTreeMap<String, String>>,
        pace_minutes: Option<f64>,
        checks_only: bool,
    ) -> Sitting {
        let per_check = pace_minutes.unwrap_or(NO_PACE_MINUTES) * 4.0 / 3.0;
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
        let due = self.due();
        let mut carried = Vec::new();
        let mut alone = Vec::new();
        for plan in due {
            let by = target.filter(|_| !checks_only).and_then(|t| {
                t.next_tasks
                    .iter()
                    .find(|(_, covers)| covers.contains(&plan.item))
                    .map(|(task, _)| task.clone())
            });
            match by {
                Some(task) => carried.push((plan.item.clone(), task)),
                None => alone.push(plan.item.clone()),
            }
        }
        let fit = ((check_minutes as f64) / per_check).floor().max(0.0) as usize;
        let later = alone.split_off(fit.min(alone.len()));
        let checks = mixed(alone, sections);
        Sitting {
            minutes,
            minutes_from,
            check_minutes,
            per_check: (per_check * 10.0).round() / 10.0,
            checks,
            carried,
            later,
        }
    }
}

fn mixed(items: Vec<String>, sections: Option<&BTreeMap<String, String>>) -> Vec<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for item in items {
        let section = sections
            .and_then(|s| s.get(&item))
            .cloned()
            .unwrap_or_else(|| item.clone());
        match groups.iter_mut().find(|(s, _)| *s == section) {
            Some((_, list)) => list.push(item),
            None => groups.push((section, vec![item])),
        }
    }
    let mut out = Vec::new();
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
    out
}

fn short_day(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        _ => day.format("%m-%d").to_string(),
    }
}

pub(crate) fn status(plan: &ItemPlan, today: NaiveDate) -> Option<String> {
    if plan.cut {
        return None;
    }
    let days = plan.passes.len();
    if plan.left {
        return Some(match days {
            n if n >= PASS_DAYS => format!("off the ask-again list: passes on {n} days"),
            n => format!(
                "off the ask-again list: passes on {n} days, as many as the days before the test allow"
            ),
        });
    }
    if !plan.joined {
        return None;
    }
    let due = plan.due?;
    let mut text = format!("on the ask-again list, passes on {days} of {PASS_DAYS} days");
    if plan.new_setting_needed {
        text.push_str(", next one in a new setting");
    }
    if due <= today {
        text.push_str(", due now");
    } else {
        text.push_str(&format!(", next {}", short_day(due, today)));
    }
    Some(text)
}

fn title(view: Option<&RecordView>, item: &str) -> String {
    match view.and_then(|v| v.items.get(item)) {
        Some(title) => format!("{item} ({title})"),
        None => item.to_owned(),
    }
}

fn percent(p: f64) -> String {
    format!("{}%", (p * 100.0).round() as i64)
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
    let schedule = compute(conn, found, sitting_start, now_ms);
    let on_list = schedule.items.values().filter(|p| p.on_list()).count();
    if on_list == 0 {
        return if checks_only {
            vec!["Just the checks: nothing is on the ask-again list yet. Say so in a line, set no task and ask no question.".into()]
        } else {
            Vec::new()
        };
    }
    let sitting = schedule.sitting(
        found,
        view.map(|v| &v.sections),
        pace(conn, now_ms),
        checks_only,
    );
    let due = sitting.checks.len() + sitting.carried.len() + sitting.later.len();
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
    let mut lines = vec![if checks_only {
        format!(
            "Just the checks: {due} due of {on_list} on the ask-again list. This sitting has about {} minutes ({}), about {} minutes a check. Teach nothing new and set no other task; after the last is answered or declined, send end_sitting.",
            sitting.minutes, sitting.minutes_from, sitting.per_check
        )
    } else {
        format!(
            "Ask-again list: {on_list} items, {due} due. This sitting has about {} minutes ({}); checks set on their own get at most {} of them, about {} minutes each.",
            sitting.minutes, sitting.minutes_from, sitting.check_minutes, sitting.per_check
        )
    }];
    if !sitting.carried.is_empty() {
        lines.push(format!(
            "Due, and carried by the plan's next tasks, so ask no separate question; a part done unaided there counts: {}.",
            sitting
                .carried
                .iter()
                .map(|(item, task)| format!("{item} in {task}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !sitting.checks.is_empty() {
        let lines_for = sitting
            .checks
            .iter()
            .map(|item| {
                let plan = &schedule.items[item];
                let mut words = vec![title(view, item)];
                words.push(format!(
                    "passes on {} of {PASS_DAYS} days",
                    plan.passes.len()
                ));
                if plan.new_setting_needed {
                    words.push("pose it in a new setting".into());
                }
                if plan.aside {
                    words.push("set aside last sitting".into());
                }
                if let Some(p) = plan.estimate {
                    words.push(format!("estimate {} on the test day", percent(p)));
                }
                words.join(", ")
            })
            .collect::<Vec<_>>();
        lines.push(format!(
            "Ask these in this order, each posed whole, and never name the method: {}.",
            lines_for.join("; ")
        ));
    }
    if !sitting.later.is_empty() {
        lines.push(format!(
            "Not this sitting, no room; still due, so tell the learner what waits: {}.",
            sitting
                .later
                .iter()
                .map(|item| title(view, item))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    lines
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
    let schedule = compute(conn, found, sitting_start, now_ms);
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
        parts.push(format!(
            "{} to ask on their own (about {} min each)",
            sitting.checks.len(),
            sitting.per_check
        ));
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
    let elapsed = (now_ms - sitting_start).max(0) / 60_000;
    let clock = format!("Sitting: {elapsed} min of about {}.", sitting.minutes);
    if parts.is_empty() {
        return Some(format!(" No check is due. {clock}"));
    }
    Some(format!(" Checks due: {}. {clock}", parts.join(", ")))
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
    let schedule = compute(conn, found, start, now_ms);
    let today = schedule.today;
    let mut statement = conn
        .prepare(
            "SELECT i.item FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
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
            if plan.left {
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
    Some(closing)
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
    let schedule = compute(conn, found, start, now_ms);
    let pace_minutes = pace(conn, now_ms);
    let sitting = schedule.sitting(found, view.map(|v| &v.sections), pace_minutes, false);
    let per_check = sitting.per_check;
    let mut ranked: Vec<&ItemPlan> = schedule.items.values().filter(|p| p.on_list()).collect();
    ranked.sort_by(|a, b| b.gain.total_cmp(&a.gain).then(a.item.cmp(&b.item)));
    let row = |p: &ItemPlan| {
        json!({
            "item": p.item,
            "title": view.and_then(|v| v.items.get(&p.item)),
            "on_list": p.on_list(),
            "due": p.due.filter(|_| p.on_list()).map(|d| d.to_string()),
            "pass_days": p.passes.iter().map(|(d, n)| json!({"day": d.to_string(), "new_setting": n})).collect::<Vec<_>>(),
            "estimate": p.estimate.map(|e| (e * 1000.0).round() / 1000.0),
            "readiness": (p.readiness * 1000.0).round() / 1000.0,
            "gain_per_minute": ((p.gain / per_check) * 10000.0).round() / 10000.0,
            "status": status(p, schedule.today),
        })
    };
    json!({
        "today": schedule.today.to_string(),
        "test_day": schedule.test_day.map(|d| d.to_string()),
        "pace_minutes": pace_minutes,
        "minutes_a_check": per_check,
        "sitting": {
            "minutes": sitting.minutes,
            "from": sitting.minutes_from,
            "check_minutes": sitting.check_minutes,
            "checks": sitting.checks,
            "carried": sitting.carried.iter().map(|(i, t)| json!({"item": i, "by": t})).collect::<Vec<_>>(),
            "later": sitting.later,
        },
        "ranked": ranked.into_iter().map(row).collect::<Vec<_>>(),
        "items": schedule.items.values().map(row).collect::<Vec<_>>(),
    })
}

pub(crate) fn text(value: &Value) -> String {
    if value.get("record").is_some() {
        return "No record yet: no lesson has used turn in this folder.".into();
    }
    let mut out = format!(
        "Today {}. Test day: {}. A check takes about {} minutes.\n",
        value["today"].as_str().unwrap_or(""),
        value["test_day"].as_str().unwrap_or("none"),
        value["minutes_a_check"]
    );
    let sitting = &value["sitting"];
    out.push_str(&format!(
        "This sitting: about {} minutes ({}), checks at most {}.\n",
        sitting["minutes"],
        sitting["from"].as_str().unwrap_or(""),
        sitting["check_minutes"]
    ));
    for (label, key) in [("Ask now", "checks"), ("Not this sitting", "later")] {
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
    out.push_str("Ranked by gain per minute:\n");
    for row in value["ranked"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            row["item"].as_str().unwrap_or(""),
            row["gain_per_minute"],
            row["status"].as_str().unwrap_or("")
        ));
    }
    out
}
