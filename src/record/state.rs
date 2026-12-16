use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use fsrs::{FSRS, FSRS6_DEFAULT_PARAMETERS, FSRSItem, MemoryState};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::store::fail;

pub(crate) const PROJECTION_VERSION: &str = "3";
const WEIGHTS_KEY: &str = "fsrs_weights";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Pass,
    Reset,
    Neutral,
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub(crate) at: i64,
    pub(crate) recorded: i64,
    pub(crate) turn: i64,
    pub(crate) answer: i64,
    pub(crate) day: NaiveDate,
    pub(crate) kind: Kind,
    pub(crate) new_setting: bool,
    pub(crate) step_supplied: bool,
    pub(crate) mark: String,
    pub(crate) help: String,
    pub(crate) sure: Option<String>,
    pub(crate) slip: bool,
    pub(crate) looked: bool,
    pub(crate) step: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rating {
    Again = 1,
    Hard = 2,
    Good = 3,
}

impl Event {
    pub(crate) fn rating(&self) -> Option<Rating> {
        if self.slip {
            return None;
        }
        if self.step {
            return Some(Rating::Hard);
        }
        if self.help != "none" || self.mark != "right" {
            return Some(Rating::Again);
        }
        if self.kind != Kind::Pass || self.looked || self.step_supplied {
            return None;
        }
        Some(match self.sure.as_deref() {
            Some("unsure" | "guess") => Rating::Hard,
            _ => Rating::Good,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Last {
    pub(crate) day: NaiveDate,
    pub(crate) mark: String,
    pub(crate) help: String,
    pub(crate) sure: Option<String>,
    pub(crate) slip: bool,
    pub(crate) looked: bool,
    pub(crate) at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Memory {
    pub(crate) stability: f32,
    pub(crate) difficulty: f32,
    pub(crate) day: NaiveDate,
    pub(crate) at: i64,
    pub(crate) reviews: u32,
    pub(crate) lapses: u32,
}

impl Memory {
    pub(crate) fn state(&self) -> MemoryState {
        MemoryState {
            stability: self.stability,
            difficulty: self.difficulty,
            stability_fast: self.stability,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ItemState {
    pub(crate) answers: u32,
    pub(crate) passes: Vec<(NaiveDate, bool)>,
    pub(crate) rights: u32,
    pub(crate) reset: bool,
    pub(crate) slips: u32,
    pub(crate) sure_wrong: bool,
    pub(crate) unaided_right: Option<bool>,
    pub(crate) unaided_checks: u32,
    pub(crate) anchor: Option<NaiveDate>,
    pub(crate) last: Option<Last>,
    pub(crate) earlier_at: Option<i64>,
    pub(crate) last_pass_at: Option<i64>,
    pub(crate) last_gap_at: Option<i64>,
    pub(crate) memory: Option<Memory>,
    #[serde(default)]
    pub(crate) answer_passed: Option<NaiveDate>,
    #[serde(default)]
    pub(crate) shown_gap: Option<(i64, NaiveDate)>,
    #[serde(default)]
    pub(crate) gap_since: bool,
    #[serde(default)]
    pub(crate) missed_since: bool,
}

pub(crate) struct Model {
    fsrs: FSRS,
    personal: bool,
}

impl Model {
    pub(crate) fn standard() -> Self {
        Self {
            fsrs: FSRS::new(&FSRS6_DEFAULT_PARAMETERS)
                .expect("the published FSRS-6 weights are valid"),
            personal: false,
        }
    }

    pub(crate) fn with(weights: &[f32]) -> Option<Self> {
        (weights.len() == FSRS6_DEFAULT_PARAMETERS.len())
            .then(|| FSRS::new(weights).ok())
            .flatten()
            .map(|fsrs| Self {
                fsrs,
                personal: true,
            })
    }

    pub(crate) fn load(conn: &Connection) -> Self {
        conn.query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [WEIGHTS_KEY],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Vec<f32>>(&text).ok())
        .and_then(|weights| Self::with(&weights))
        .unwrap_or_else(Self::standard)
    }

    pub(crate) const fn personal(&self) -> bool {
        self.personal
    }

    pub(crate) fn recall(&self, memory: &Memory, on: NaiveDate) -> f64 {
        let days = (on - memory.day).num_days().max(0) as f32;
        f64::from(self.fsrs.current_retrievability(memory.state(), days))
    }

    pub(crate) fn recall_of(&self, stability: f32, days: i64) -> f64 {
        f64::from(self.fsrs.current_retrievability(
            MemoryState {
                stability,
                difficulty: 5.0,
                stability_fast: stability,
            },
            days.max(0) as f32,
        ))
    }

    pub(crate) fn days_until(&self, memory: &Memory, retention: f64) -> i64 {
        let days = self
            .fsrs
            .interval_at_retrievability(memory.state(), retention as f32);
        if days.is_finite() {
            (days.floor() as i64).clamp(1, 36_500)
        } else {
            1
        }
    }

    pub(crate) fn after(&self, memory: Option<&Memory>, days: i64, rating: Rating) -> Option<f32> {
        let next = self
            .fsrs
            .next_states(
                memory.map(Memory::state),
                0.9,
                u32::try_from(days.max(0)).unwrap_or(0),
            )
            .ok()?;
        Some(match rating {
            Rating::Again => next.again.memory.stability,
            Rating::Hard => next.hard.memory.stability,
            Rating::Good => next.good.memory.stability,
        })
    }
}

pub(crate) fn save_weights(conn: &Connection, weights: Option<&[f32]>) -> Result<(), String> {
    match weights {
        Some(weights) => conn
            .execute(
                "INSERT INTO meta(key, value) VALUES(?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![WEIGHTS_KEY, serde_json::to_string(weights).map_err(fail)?],
            )
            .map(|_| ())
            .map_err(fail),
        None => conn
            .execute("DELETE FROM meta WHERE key = ?1", [WEIGHTS_KEY])
            .map(|_| ())
            .map_err(fail),
    }
}

fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

const EVENTS: &str = "SELECT i.item, a.kind, i.mark, i.outcome, coalesce(a.posed, ''), a.help, a.day, a.at_ms, a.turn_no, a.answer_no, a.confidence, i.error, i.source, coalesce(a.guess, 0), t.at_ms
   FROM marks i JOIN answers a ON a.answer_no = i.answer_no JOIN turns t ON t.turn_no = a.turn_no";

type Raw = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
    i64,
);

fn raw(r: &rusqlite::Row<'_>) -> rusqlite::Result<Raw> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
        r.get(11)?,
        r.get(12)?,
        r.get(13)?,
        r.get(14)?,
    ))
}

fn event(row: Raw) -> Option<(String, Event)> {
    let (
        item,
        kind,
        mark,
        outcome,
        posed,
        help,
        day,
        at,
        turn,
        answer,
        sure,
        error,
        source,
        guess,
        recorded,
    ) = row;
    if guess {
        return None;
    }
    let looked = matches!(source.as_deref(), Some("open" | "peeked"));
    let day = day_of(&day)?;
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
    Some((
        item,
        Event {
            at,
            recorded,
            turn,
            answer,
            day,
            kind,
            new_setting,
            step_supplied: posed == "step_supplied",
            mark,
            help,
            sure,
            slip,
            looked,
            step: false,
        },
    ))
}

fn in_order(list: &mut Vec<Event>) {
    list.sort_by_key(|e| (e.turn, e.kind == Kind::Reset, e.answer));
    if list.iter().all(|e| e.at >= e.recorded) {
        return;
    }
    let (mut late, mut kept): (Vec<Event>, Vec<Event>) =
        list.drain(..).partition(|e| e.at < e.recorded);
    late.sort_by_key(|e| (e.at, e.turn, e.kind == Kind::Reset, e.answer));
    for event in late {
        let place = kept
            .iter()
            .position(|e| e.at > event.at)
            .unwrap_or(kept.len());
        kept.insert(place, event);
    }
    *list = kept;
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Moves(BTreeMap<String, Option<String>>);

impl Moves {
    pub(crate) fn load(conn: &Connection) -> Self {
        let Ok(mut statement) =
            conn.prepare("SELECT item, moved_to FROM item_moves ORDER BY move_no")
        else {
            return Self::default();
        };
        let rows = statement.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        });
        Self(rows.into_iter().flatten().flatten().collect())
    }

    fn walk(&self, id: &str) -> Result<String, String> {
        let mut at = id.to_owned();
        let mut seen = BTreeSet::new();
        while let Some(Some(next)) = self.0.get(&at) {
            if !seen.insert(at.clone()) {
                return Err(at);
            }
            at = next.clone();
        }
        Ok(at)
    }

    pub(crate) fn home(&self, id: &str) -> String {
        self.walk(id).unwrap_or_else(|_| id.to_owned())
    }

    pub(crate) fn gone(&self, id: &str) -> bool {
        matches!(self.0.get(&self.home(id)), Some(None))
    }

    pub(crate) fn moved_to(&self, id: &str) -> Option<String> {
        let home = self.home(id);
        (home != id && !self.gone(id)).then_some(home)
    }

    pub(crate) fn from(&self, home: &str) -> BTreeSet<String> {
        let mut ids: BTreeSet<String> = self
            .0
            .keys()
            .filter(|id| self.home(id) == home)
            .cloned()
            .collect();
        ids.insert(home.to_owned());
        ids
    }
}

pub(crate) fn write_moves(
    conn: &Connection,
    rows: &[(String, Option<String>)],
    at_ms: i64,
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut moves = Moves::load(conn);
    for (item, to) in rows {
        if to.as_deref() == Some(item.as_str()) {
            return Err(fail(format!("{item} cannot move into itself")));
        }
        moves.0.insert(item.clone(), to.clone());
    }
    for (item, _) in rows {
        if let Err(at) = moves.walk(item) {
            return Err(fail(format!(
                "moving {item} would make a cycle of moves through {at}"
            )));
        }
    }
    for (item, to) in rows {
        conn.execute(
            "INSERT INTO item_moves(item, moved_to, at_ms) VALUES(?1, ?2, ?3)",
            params![item, to, at_ms],
        )
        .map_err(fail)?;
    }
    rebuild_in(conn)
}

fn worst_first(list: &mut Vec<Event>) {
    let rank = |kind: Kind| match kind {
        Kind::Reset => 0,
        Kind::Neutral => 1,
        Kind::Pass => 2,
    };
    list.sort_by_key(|e| (e.answer, rank(e.kind), e.step));
    list.dedup_by_key(|e| e.answer);
}

fn one_step_a_day(list: &mut Vec<Event>) {
    let mut passed: BTreeSet<NaiveDate> = list
        .iter()
        .filter(|e| !e.step && e.kind == Kind::Pass)
        .map(|e| e.day)
        .collect();
    list.retain(|e| !e.step || passed.insert(e.day));
}

fn arranged(mut list: Vec<Event>) -> Vec<Event> {
    worst_first(&mut list);
    in_order(&mut list);
    one_step_a_day(&mut list);
    list
}

pub(crate) fn events(conn: &Connection, now_ms: i64) -> BTreeMap<String, Vec<Event>> {
    let mut out: BTreeMap<String, Vec<Event>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(&format!(
        "{EVENTS} WHERE a.at_ms <= ?1 ORDER BY a.turn_no, a.answer_no"
    )) else {
        return out;
    };
    let moves = Moves::load(conn);
    let rows = statement.query_map([now_ms], raw);
    for (item, event) in rows.into_iter().flatten().flatten().filter_map(event) {
        out.entry(moves.home(&item)).or_default().push(event);
    }
    for (item, event) in super::noticed::steps(conn, &moves, now_ms, None).unwrap_or_default() {
        out.entry(moves.home(&item)).or_default().push(event);
    }
    out.into_iter()
        .map(|(item, list)| (item, arranged(list)))
        .collect()
}

fn events_of(conn: &Connection, moves: &Moves, item: &str) -> Result<Vec<Event>, String> {
    if moves.home(item) != item {
        return Ok(Vec::new());
    }
    let mut statement = conn
        .prepare(&format!(
            "{EVENTS} WHERE i.item = ?1 ORDER BY a.turn_no, a.answer_no"
        ))
        .map_err(fail)?;
    let ids = moves.from(item);
    let mut list: Vec<Event> = super::noticed::steps(conn, moves, i64::MAX, Some(&ids))?
        .into_iter()
        .map(|(_, event)| event)
        .collect();
    for id in &ids {
        list.extend(
            statement
                .query_map([id], raw)
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail)?
                .into_iter()
                .filter_map(event)
                .map(|(_, event)| event),
        );
    }
    Ok(arranged(list))
}

fn memory_of(list: &[Event], model: &Model) -> Option<Memory> {
    let reviews = super::fit::reviews(list);
    let (_, day, at) = *reviews.last()?;
    let state = model
        .fsrs
        .memory_state(
            FSRSItem {
                reviews: reviews.iter().map(|(review, _, _)| *review).collect(),
            },
            None,
        )
        .ok()?;
    Some(Memory {
        stability: state.stability,
        difficulty: state.difficulty,
        day,
        at,
        reviews: u32::try_from(reviews.len()).unwrap_or(u32::MAX),
        lapses: super::fit::lapses(&reviews),
    })
}

pub(crate) fn fold(list: &[Event], seen: &[super::noticed::Row], model: &Model) -> ItemState {
    let mut state = ItemState::default();
    for event in list {
        let right = event.mark == "right";
        match event.kind {
            Kind::Reset => state.rights = 0,
            _ if right
                && event.help == "none"
                && !event.looked
                && !event.step_supplied
                && !event.step =>
            {
                state.rights += 1;
            }
            _ => {}
        }
        state.answers += u32::from(!event.step);
        if event.help == "none" && !event.step {
            state.unaided_right = Some(right);
            if !event.looked && !event.step_supplied {
                state.unaided_checks += 1;
            }
        }
        if event.sure.as_deref() == Some("sure") && !right && !event.slip {
            state.sure_wrong = true;
        }
        if event.slip {
            state.slips += 1;
        }
        match event.kind {
            Kind::Pass => {
                state.sure_wrong = false;
                state.last_pass_at = Some(event.at);
                if !event.step {
                    state.answer_passed = state.answer_passed.max(Some(event.day));
                }
                match state.passes.iter_mut().find(|(d, _)| *d == event.day) {
                    Some(found) => found.1 |= event.new_setting,
                    None => state.passes.push((event.day, event.new_setting)),
                }
            }
            Kind::Reset => {
                state.reset = true;
                state.passes.clear();
                state.answer_passed = None;
                state.anchor = Some(event.day);
                state.last_gap_at = Some(event.at);
            }
            Kind::Neutral => {
                if state.passes.is_empty() {
                    state.anchor = Some(event.day);
                }
            }
        }
    }
    let marked: Vec<&Event> = list.iter().filter(|event| !event.step).collect();
    if let Some((last, earlier)) = marked.split_last() {
        state.last = Some(Last {
            day: last.day,
            mark: last.mark.clone(),
            help: last.help.clone(),
            sure: last.sure.clone(),
            slip: last.slip,
            looked: last.looked,
            at: last.at,
        });
        state.earlier_at = earlier.iter().map(|event| event.at).max();
    }
    state.memory = memory_of(list, model);
    super::noticed::gaps(seen, list, &mut state);
    state
}

pub(crate) struct Calibration {
    pub(crate) answers: i64,
    pub(crate) right: i64,
}

fn calibration(list: &[Event]) -> BTreeMap<&'static str, Calibration> {
    let mut out = BTreeMap::new();
    for event in list.iter().filter(|event| event.help == "none") {
        let level = match event.sure.as_deref() {
            Some("sure") => "sure",
            Some("unsure") => "unsure",
            Some("guess") => "guess",
            _ => continue,
        };
        let row = out.entry(level).or_insert(Calibration {
            answers: 0,
            right: 0,
        });
        row.answers += 1;
        row.right += i64::from(event.mark == "right");
    }
    out
}

fn worth_keeping(list: &[Event], seen: &[super::noticed::Row], model: &Model) -> Option<ItemState> {
    let state = fold(list, seen, model);
    (!list.is_empty() || state != ItemState::default()).then_some(state)
}

fn put(
    conn: &Connection,
    item: &str,
    list: &[Event],
    seen: &[super::noticed::Row],
    model: &Model,
) -> Result<(), String> {
    conn.execute("DELETE FROM calibration_proj WHERE item = ?1", [item])
        .map_err(fail)?;
    let Some(state) = worth_keeping(list, seen, model) else {
        conn.execute("DELETE FROM item_state_proj WHERE item = ?1", [item])
            .map_err(fail)?;
        return Ok(());
    };
    conn.execute(
        "INSERT INTO item_state_proj(item, state) VALUES(?1, ?2)
         ON CONFLICT(item) DO UPDATE SET state = excluded.state",
        params![item, serde_json::to_string(&state).map_err(fail)?],
    )
    .map_err(fail)?;
    for (confidence, row) in calibration(list) {
        conn.execute(
            "INSERT INTO calibration_proj(item, confidence, answers, right) VALUES(?1, ?2, ?3, ?4)",
            params![item, confidence, row.answers, row.right],
        )
        .map_err(fail)?;
    }
    Ok(())
}

fn log_mark(conn: &Connection) -> Result<String, String> {
    conn.query_row(
        "SELECT (SELECT coalesce(max(answer_no), 0) FROM main.answers) || ':' ||
                (SELECT coalesce(max(rowid), 0) FROM main.answer_items) || ':' ||
                (SELECT coalesce(max(correction_no), 0) FROM main.corrections) || ':' ||
                (SELECT coalesce(max(strike_no), 0) FROM main.answer_strikes) || ':' ||
                (SELECT coalesce(max(move_no), 0) FROM item_moves) || ':' ||
                (SELECT coalesce(max(observation_no), 0) FROM observations) || ':' ||
                (SELECT coalesce(max(strike_no), 0) FROM observation_strikes) || ':' ||
                (SELECT coalesce(max(strike_no), 0) FROM answer_strikes) || ':' ||
                coalesce((SELECT value FROM meta WHERE key = ?1), '')",
        [WEIGHTS_KEY],
        |r| r.get(0),
    )
    .map_err(fail)
}

fn stamp(conn: &Connection) -> Result<(), String> {
    for (key, value) in [
        ("projection_version", PROJECTION_VERSION.to_owned()),
        ("projection_mark", log_mark(conn)?),
    ] {
        conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn refresh(
    conn: &Connection,
    items: &BTreeSet<String>,
    current_before: bool,
) -> Result<(), String> {
    if !current_before {
        return rebuild_in(conn);
    }
    if items.is_empty() {
        return Ok(());
    }
    let model = Model::load(conn);
    let moves = Moves::load(conn);
    let seen = super::noticed::rows(conn, &moves, i64::MAX);
    let touched: BTreeSet<String> = items
        .iter()
        .flat_map(|item| [item.clone(), moves.home(item)])
        .collect();
    for item in &touched {
        let rows = seen.get(item).map_or(&[][..], Vec::as_slice);
        put(conn, item, &events_of(conn, &moves, item)?, rows, &model)?;
    }
    stamp(conn)
}

pub(crate) fn rebuild_projections(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(fail)?;
    rebuild_in(&tx)?;
    tx.commit().map_err(fail)
}

pub(crate) fn rebuild_in(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("DELETE FROM item_state_proj; DELETE FROM calibration_proj;")
        .map_err(fail)?;
    let model = Model::load(conn);
    let (events, seen) = evidence(conn, i64::MAX);
    for item in events.keys().chain(seen.keys()).collect::<BTreeSet<_>>() {
        put(
            conn,
            item,
            events.get(item).map_or(&[][..], Vec::as_slice),
            seen.get(item).map_or(&[][..], Vec::as_slice),
            &model,
        )?;
    }
    stamp(conn)
}

fn kept(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

pub(crate) fn projections_current(conn: &Connection) -> bool {
    kept(conn, "projection_version").is_some_and(|version| version == PROJECTION_VERSION)
        && log_mark(conn).is_ok_and(|mark| kept(conn, "projection_mark") == Some(mark))
}

pub(crate) fn projected(conn: &Connection) -> Result<BTreeMap<String, ItemState>, String> {
    let mut statement = conn
        .prepare("SELECT item, state FROM item_state_proj ORDER BY item")
        .map_err(fail)?;
    let rows = statement
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    rows.into_iter()
        .map(|(item, state)| Ok((item, serde_json::from_str(&state).map_err(fail)?)))
        .collect()
}

#[cfg(test)]
pub(crate) fn projection_text(conn: &Connection) -> Result<String, String> {
    let mut out = String::new();
    for (table, order) in [
        ("item_state_proj", "item"),
        ("calibration_proj", "item, confidence"),
    ] {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(fail)?;
        let mut statement = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY {order}"))
            .map_err(fail)?;
        let mut rows = statement.query([]).map_err(fail)?;
        while let Some(row) = rows.next().map_err(fail)? {
            out.push_str(table);
            for at in 0..columns.len() {
                let value: rusqlite::types::Value = row.get(at).map_err(fail)?;
                out.push_str(&format!("\t{value:?}"));
            }
            out.push('\n');
        }
    }
    Ok(out)
}

type Evidence = (
    BTreeMap<String, Vec<Event>>,
    BTreeMap<String, Vec<super::noticed::Row>>,
);

fn evidence(conn: &Connection, now_ms: i64) -> Evidence {
    (
        events(conn, now_ms),
        super::noticed::rows(conn, &Moves::load(conn), now_ms),
    )
}

pub(crate) fn replay(conn: &Connection, now_ms: i64) -> BTreeMap<String, ItemState> {
    let model = Model::load(conn);
    let (events, seen) = evidence(conn, now_ms);
    events
        .keys()
        .chain(seen.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|item| {
            let list = events.get(item).map_or(&[][..], Vec::as_slice);
            let rows = seen.get(item).map_or(&[][..], Vec::as_slice);
            Some((item.clone(), worth_keeping(list, rows, &model)?))
        })
        .collect()
}

pub(crate) fn states(conn: &Connection, now_ms: i64) -> BTreeMap<String, ItemState> {
    let ahead: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM answers WHERE at_ms > ?1)
                 OR EXISTS(SELECT 1 FROM observations WHERE at_ms > ?1)",
            [now_ms],
            |r| r.get(0),
        )
        .unwrap_or(true);
    if !ahead
        && projections_current(conn)
        && let Ok(found) = projected(conn)
    {
        return found;
    }
    replay(conn, now_ms)
}
