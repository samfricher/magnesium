use std::collections::BTreeMap;

use chrono::{Duration, Local, NaiveDate, NaiveTime, TimeZone};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::course_map::{RecordTarget, RecordView};

const SETTLED_NEVER_MISSED: usize = 2;
const SETTLED_AFTER_A_MISS: usize = 3;
const GAPS: [i64; 5] = [1, 3, 7, 16, 35];
const LAST_DAYS: i64 = 3;
const NO_PACE_MINUTES: f64 = 8.0;
const PACE_ANSWERS: usize = 3;
const SITTING_WITH_NOTHING: i64 = 60;
const HOURS_AT_MOST: i64 = 12;
const CHECK_SHARE: f64 = 1.0 / 3.0;
const LAST_DAY_REST_MS: i64 = 2 * 60 * 60 * 1000;
const RECHECK: &str = "asked again today because the test is close: a right answer now is practice, not a pass, and it is not asked again today";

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
    mark: String,
    help: String,
    sure: Option<String>,
    slip: bool,
    looked: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Last {
    pub(crate) day: NaiveDate,
    pub(crate) mark: String,
    pub(crate) help: String,
    pub(crate) sure: Option<String>,
    pub(crate) slip: bool,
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
    pub(crate) last: Option<Last>,
    pub(crate) last_at: i64,
    pub(crate) share: f64,
    pub(crate) recheck: bool,
}

impl ItemPlan {
    pub(crate) fn on_list(&self) -> bool {
        !self.cut
    }

    pub(crate) fn due_on(&self, today: NaiveDate) -> bool {
        self.on_list() && self.due.is_some_and(|d| d <= today)
    }

    pub(crate) fn rank(&self) -> u8 {
        match (self.sure_wrong, self.passes.len(), self.unaided_right) {
            (true, _, _) => 0,
            (false, 0, Some(true)) => 1,
            (false, 0, _) => 2,
            (false, 1, _) => 3,
            _ => 4,
        }
    }

    pub(crate) fn why(&self) -> &'static str {
        match self.rank() {
            0 => "sure and wrong, no pass since",
            1 => "no pass yet, last unaided work right",
            2 => "no pass yet",
            3 => "one pass",
            _ => "two or more passes",
        }
    }
}

pub(crate) fn order(a: &ItemPlan, b: &ItemPlan) -> std::cmp::Ordering {
    a.rank()
        .cmp(&b.rank())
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
    pub(crate) pace: Option<f64>,
    pub(crate) checks: Vec<String>,
    pub(crate) carried: Vec<(String, String)>,
    pub(crate) tasks: Vec<(String, Vec<String>)>,
    pub(crate) later: Vec<String>,
    pub(crate) unchecked: Option<Unchecked>,
}

pub(crate) struct Schedule {
    pub(crate) today: NaiveDate,
    pub(crate) test_day: Option<NaiveDate>,
    pub(crate) items: BTreeMap<String, ItemPlan>,
}

fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

fn time_of(text: &str) -> Option<NaiveTime> {
    let rest = text.get(10..)?.trim_start_matches(['T', ' ']);
    NaiveTime::parse_from_str(rest.get(..5)?, "%H:%M").ok()
}

fn gap(passes: usize) -> i64 {
    GAPS[passes.clamp(1, GAPS.len()) - 1]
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

fn events(conn: &Connection, now_ms: i64) -> BTreeMap<String, Vec<Event>> {
    let mut out: BTreeMap<String, Vec<Event>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(
        "SELECT i.item, a.kind, i.mark, i.outcome, coalesce(a.posed, ''), a.help, a.day, a.at_ms, a.turn_no, a.answer_no, a.confidence, i.error, a.source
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
            r.get::<_, Option<String>>(10)?,
            r.get::<_, Option<String>>(11)?,
            r.get::<_, Option<String>>(12)?,
        ))
    });
    for (item, kind, mark, outcome, posed, help, day, at, turn, answer, sure, error, source) in
        rows.into_iter().flatten().flatten()
    {
        let looked = matches!(source.as_deref(), Some("open" | "peeked"));
        let Some(day) = day_of(&day) else { continue };
        let slip = mark != "right" && help == "none" && error.as_deref() == Some("slip");
        let (kind, new_setting) = if kind == "test" {
            if mark == "right" {
                (Kind::Pass, true)
            } else if slip {
                (Kind::Neutral, false)
            } else {
                (Kind::Reset, false)
            }
        } else {
            match outcome.as_str() {
                "pass" => (Kind::Pass, posed == "new_setting"),
                "missed" if slip => (Kind::Neutral, false),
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
            mark,
            help,
            sure,
            slip,
            looked,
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

fn rested_and_right(list: &[Event], shown: Option<&Vec<i64>>, today: NaiveDate) -> bool {
    let Some((last, earlier)) = list.split_last() else {
        return false;
    };
    if last.day != today || last.mark != "right" || last.help != "none" || last.looked {
        return false;
    }
    let before = earlier
        .iter()
        .map(|event| event.at)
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
    let last_day = test.is_some_and(|test| (test - today).num_days() <= 1);
    let chosen = choices(conn, target.map(|t| t.slug.as_str()), now_ms);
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
    for (item, list) in events(conn, now_ms) {
        let mut passes: Vec<(NaiveDate, bool)> = Vec::new();
        let mut anchor = None;
        let mut reset = false;
        let mut slips = 0;
        let mut sure_wrong = false;
        let mut unaided_right = None;
        for event in &list {
            let right = event.mark == "right";
            if event.help == "none" {
                unaided_right = Some(right);
            }
            if event.sure.as_deref() == Some("sure") && !right && !event.slip {
                sure_wrong = true;
            }
            if event.slip {
                slips += 1;
            }
            match event.kind {
                Kind::Pass => {
                    sure_wrong = false;
                    match passes.iter_mut().find(|(d, _)| *d == event.day) {
                        Some(found) => found.1 |= event.new_setting,
                        None => passes.push((event.day, event.new_setting)),
                    }
                }
                Kind::Reset => {
                    reset = true;
                    passes.clear();
                    anchor = Some(event.day);
                }
                Kind::Neutral => {
                    if passes.is_empty() {
                        anchor = Some(event.day);
                    }
                }
            }
        }
        let last_at = list.last().map_or(0, |e| e.at);
        let last = list.last().map(|e| Last {
            day: e.day,
            mark: e.mark.clone(),
            help: e.help.clone(),
            sure: e.sure.clone(),
            slip: e.slip,
        });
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
        let worked = last.as_ref().map_or(today, |l| l.day);
        let rest = worked + Duration::days(1);
        let mut due = match last_pass {
            Some(day) => day + Duration::days(gap(k)),
            None => anchor.unwrap_or(today) + Duration::days(1),
        }
        .max(rest);
        let on_map = view.is_some_and(|v| v.items.contains_key(&item));
        let own = target
            .zip(test)
            .filter(|(t, _)| covers(t, &item, on_map, true));
        if let Some((_, test)) = own
            && !settled
        {
            due = due.min(test - Duration::days(1)).max(rest);
        }
        if let Some(day) = last_pass {
            let tests = own.into_iter().chain(
                others
                    .iter()
                    .copied()
                    .filter(|(t, _)| covers(t, &item, on_map, false)),
            );
            for (_, test) in tests {
                let window = test - Duration::days(LAST_DAYS);
                if day < window {
                    let wait = (test - day).num_days() / 3 + 1;
                    due = due.min((day + Duration::days(wait)).max(window)).max(rest);
                }
            }
        }
        let recheck = last_day
            && k == 0
            && due > today
            && now_ms - last_at >= LAST_DAY_REST_MS
            && !rested_and_right(&list, shown.get(&item), today);
        if recheck {
            due = today;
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
        let share = target
            .and_then(|t| t.shares.get(&item))
            .copied()
            .unwrap_or(0.0);
        items.insert(
            item.clone(),
            ItemPlan {
                item,
                passes,
                needed,
                settled,
                slips,
                cut,
                aside,
                due: Some(due),
                new_setting_needed,
                sure_wrong,
                unaided_right,
                last,
                last_at,
                share,
                recheck,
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
                None => alone.push(plan),
            }
        }
        tasks.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.len().cmp(&a.2.len())));
        let fit = ((check_minutes as f64) / per_check).floor().max(0.0) as usize;
        let later = alone
            .split_off(fit.min(alone.len()))
            .into_iter()
            .map(|plan| plan.item.clone())
            .collect();
        let checks = mixed(alone, sections);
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
            pace: pace_minutes,
            checks,
            carried,
            tasks: tasks
                .into_iter()
                .map(|(_, task, items)| (task, items))
                .collect(),
            later,
            unchecked,
        }
    }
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
        _ => day.format("%m-%d").to_string(),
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
    if due <= today {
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

fn pass_words(plan: &ItemPlan, today: NaiveDate) -> String {
    let count = if plan.settled {
        format!("settled, passes on {} days", plan.passes.len())
    } else {
        format!("passes on {} of {} days", plan.passes.len(), plan.needed)
    };
    if plan.passes.is_empty() {
        return count;
    }
    let days = plan
        .passes
        .iter()
        .map(|(day, _)| short_day(*day, today))
        .collect::<Vec<_>>();
    format!("{count} ({})", days.join(", "))
}

fn last_words(plan: &ItemPlan, today: NaiveDate) -> Option<String> {
    let last = plan.last.as_ref()?;
    let mut text = format!("last answer {} {}", last.mark, short_day(last.day, today));
    if last.slip {
        text.push_str(" (a slip)");
    }
    if last.help != "none" {
        text.push_str(&format!(", with help ({})", last.help));
    }
    if plan.sure_wrong {
        text.push_str(", said sure and got it wrong");
    }
    Some(text)
}

fn unchecked_line(view: Option<&RecordView>, sitting: &Sitting) -> Option<String> {
    let unchecked = sitting.unchecked.as_ref()?;
    Some(format!(
        "Never passed and still on the list: {}. At about {} minutes of checks a sitting, one sitting a day, {} can be checked before the test, so {} cannot: {}. Tell the learner this as a fact; what to cut and how long to sit are theirs to decide.",
        unchecked.never_passed,
        sitting.check_minutes,
        unchecked.fit,
        unchecked.cannot.len(),
        unchecked
            .cannot
            .iter()
            .map(|item| title(view, item))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn plain(minutes: f64) -> String {
    let rounded = (minutes * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

fn minutes_words(minutes: f64) -> String {
    match plain(minutes).as_str() {
        "1" => "a minute".to_owned(),
        other => format!("{other} minutes"),
    }
}

fn minutes_line(checks: usize, pace: Option<f64>) -> String {
    let those = if checks == 1 {
        "the one to ask on its own".to_owned()
    } else {
        format!("the {checks} to ask on their own")
    };
    match pace {
        Some(pace) => format!(
            "About {} for {those}: the median of this learner's timed checks is {} each.",
            minutes_words((checks as f64 * pace).round().max(1.0)),
            minutes_words(pace)
        ),
        None => format!(
            "No time is measured for {those}: fewer than {PACE_ANSWERS} of this learner's checks have been timed."
        ),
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
            "Just the checks: {due} due of {on_list} on the ask-again list. This sitting has about {} minutes ({}). Teach nothing new and set no other task; after the last is answered or declined, send end_sitting.",
            sitting.minutes, sitting.minutes_from
        )
    } else {
        format!(
            "Ask-again list: {on_list} items, {due} due. This sitting has about {} minutes ({}); checks set on their own get at most {} of them.",
            sitting.minutes, sitting.minutes_from, sitting.check_minutes
        )
    }];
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
                format!(" {top} carries what most needs a check, should the sitting run short.")
            }
            _ => String::new(),
        };
        lines.push(format!(
            "Due, and carried by the plan's next tasks, so ask no separate question; a part done unaided there counts. The tasks, in the plan's order: {}.{neediest}",
            planned
                .iter()
                .map(|(task, items)| format!("{task} carries {}", items.join(", ")))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if !sitting.checks.is_empty() {
        lines.push(minutes_line(sitting.checks.len(), sitting.pace));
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
                words.extend(view.and_then(|v| v.knowledge(item)).map(str::to_owned));
                if let Some(task) = task_for(item) {
                    words.push(format!("its task and key are written as {task}"));
                }
                words.push(pass_words(plan, schedule.today));
                if plan.new_setting_needed {
                    words.push("pose it in a new setting".into());
                }
                if plan.aside {
                    words.push("set aside last sitting".into());
                }
                if plan.recheck {
                    words.push(RECHECK.into());
                }
                if let Some(last) = last_words(plan, schedule.today) {
                    words.push(last);
                }
                words.join(", ")
            })
            .collect::<Vec<_>>();
        let write_first = match unwritten {
            0 => "",
            _ if unwritten == sitting.checks.len() => {
                " For each one you will ask on its own, write its task and its key and send them in `opening`, in a turn call for this message, before you pose the first."
            }
            _ => {
                " For each one with none written that you will ask on its own, write its task and its key and send them in `opening`, in a turn call for this message, before you pose it."
            }
        };
        lines.push(format!(
            "Ask these in this order, each posed whole, and never name the method: {}. Where a larger task you are about to set asks one whole, name it in that task's items and ask no separate question; a question of its own is the last resort.{write_first}",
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
    lines.extend(unchecked_line(view, &sitting));
    lines.extend(super::evidence::errors_line(conn, view));
    lines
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
        parts.push(match sitting.pace {
            Some(pace) => format!(
                "{} to ask on their own (about {} min each)",
                sitting.checks.len(),
                plain(pace)
            ),
            None => format!("{} to ask on their own", sitting.checks.len()),
        });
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
        settled: true,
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
            "last": p.last.as_ref().map(|l| json!({"day": l.day.to_string(), "mark": l.mark, "help": l.help, "confidence": l.sure, "error": l.slip.then_some("slip")})),
            "status": status(p, schedule.today),
        })
    };
    json!({
        "today": schedule.today.to_string(),
        "test_day": schedule.test_day.map(|d| d.to_string()),
        "pace_minutes": pace_minutes,
        "minutes_a_check": per_check,
        "sitting": {
            "begins": start == now_ms,
            "minutes": sitting.minutes,
            "from": sitting.minutes_from,
            "check_minutes": sitting.check_minutes,
            "checks": sitting.checks,
            "carried": sitting.carried.iter().map(|(i, t)| json!({"item": i, "by": t})).collect::<Vec<_>>(),
            "tasks": sitting.tasks.iter().map(|(t, items)| json!({"task": t, "carries": items})).collect::<Vec<_>>(),
            "later": sitting.later,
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
            "Never passed: {}. Before the test {} can be checked at this sitting's minutes, so {} cannot: {}.\n",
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
