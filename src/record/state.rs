use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};

use super::memory::{Memory, Rating};
use super::noticed;
use super::store::fail;
use super::turn::{AnswerKind, ErrorKind, Help, Mark, Posed, SourceState, Sureness};
use crate::sql::Sql;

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
    pub(crate) mark: Mark,
    pub(crate) help: Help,
    pub(crate) sure: Option<Sureness>,
    pub(crate) slip: bool,
    pub(crate) looked: bool,
    pub(crate) step: bool,
}

impl Event {
    pub(crate) fn rating(&self) -> Option<Rating> {
        if self.slip {
            return None;
        }
        if self.step {
            return Some(Rating::Hard);
        }
        if self.help != Help::None || self.mark != Mark::Right {
            return Some(Rating::Again);
        }
        if self.kind != Kind::Pass || self.looked || self.step_supplied {
            return None;
        }
        Some(match self.sure {
            Some(Sureness::Unsure | Sureness::Guess) => Rating::Hard,
            _ => Rating::Good,
        })
    }

    pub(crate) fn recalled(&self) -> bool {
        self.mark == Mark::Right && self.help == Help::None && !self.looked
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Last {
    pub(crate) day: NaiveDate,
    pub(crate) mark: Mark,
    pub(crate) help: Help,
    pub(crate) sure: Option<Sureness>,
    pub(crate) slip: bool,
    pub(crate) looked: bool,
    pub(crate) at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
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
    pub(crate) answer_passed: Option<NaiveDate>,
    pub(crate) shown_gap: Option<(i64, NaiveDate)>,
    pub(crate) gap_since: bool,
    pub(crate) missed_since: bool,
}

pub(super) fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim().get(..10)?, "%Y-%m-%d").ok()
}

fn marks(conn: &Connection, now_ms: i64) -> rusqlite::Result<Vec<(String, Event)>> {
    let marks = conn.each(
        "SELECT m.item, a.kind, m.mark, m.outcome, coalesce(a.posed, 'as_source') AS posed, a.help, a.day, a.at_ms,
                a.turn_no, a.answer_no, a.confidence, m.error, m.source, t.at_ms AS recorded
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no JOIN turns t ON t.turn_no = a.turn_no
          WHERE coalesce(a.guess, 0) = 0 AND a.at_ms <= ?1 ORDER BY a.turn_no, a.answer_no",
        [now_ms],
        |row| {
            let test = row.get::<_, AnswerKind>("kind")? == AnswerKind::Test;
            let (mark, help): (Mark, Help) = (row.get("mark")?, row.get("help")?);
            let (outcome, posed): (String, Posed) = (row.get("outcome")?, row.get("posed")?);
            let (error, source) = (row.get("error")?, row.get("source")?);
            let right = mark == Mark::Right;
            let slip = !right && help == Help::None && matches!(error, Some(ErrorKind::Slip));
            let passed = if test { right } else { outcome == "pass" };
            let missed = test || matches!(outcome.as_str(), "helped" | "missed");
            let event = Event {
                at: row.get("at_ms")?,
                recorded: row.get("recorded")?,
                turn: row.get("turn_no")?,
                answer: row.get("answer_no")?,
                day: NaiveDate::MIN,
                kind: match (passed, missed && !slip) {
                    (true, _) => Kind::Pass,
                    (false, true) => Kind::Reset,
                    (false, false) => Kind::Neutral,
                },
                new_setting: passed && (test || posed == Posed::NewSetting),
                step_supplied: posed == Posed::StepSupplied,
                mark,
                help,
                sure: row.get("confidence")?,
                slip,
                looked: matches!(source, Some(SourceState::Open | SourceState::Peeked)),
                step: false,
            };
            Ok((row.get("item")?, day_of(&row.get::<_, String>("day")?), event))
        },
    )?;
    let dated = |(item, day, event): (String, Option<NaiveDate>, Event)| {
        Some((item, Event { day: day?, ..event }))
    };
    Ok(marks.into_iter().filter_map(dated).collect())
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Moves(BTreeMap<String, Option<String>>);

impl Moves {
    pub(crate) fn load(conn: &Connection) -> Self {
        let rows = conn.rows("SELECT item, moved_to FROM item_moves ORDER BY move_no", []);
        Self(rows.unwrap_or_default().into_iter().collect())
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
    Ok(())
}

fn arranged(mut list: Vec<Event>) -> Vec<Event> {
    let rank = |kind: Kind| match kind {
        Kind::Reset => 0,
        Kind::Neutral => 1,
        Kind::Pass => 2,
    };
    list.sort_by_key(|e| (e.answer, rank(e.kind), e.step));
    list.dedup_by_key(|e| e.answer);
    let place = |e: &Event| (e.turn, e.kind == Kind::Reset, e.answer);
    list.sort_by_key(place);
    let (mut late, mut list): (Vec<Event>, Vec<Event>) =
        list.into_iter().partition(|e| e.at < e.recorded);
    late.sort_by_key(|e| (e.at, place(e)));
    for event in late {
        let next = list.iter().position(|e| e.at > event.at);
        list.insert(next.unwrap_or(list.len()), event);
    }
    let mut passed: BTreeSet<NaiveDate> = list
        .iter()
        .filter(|e| !e.step && e.kind == Kind::Pass)
        .map(|e| e.day)
        .collect();
    list.retain(|e| !e.step || passed.insert(e.day));
    list
}

pub(crate) fn events(conn: &Connection, now_ms: i64) -> BTreeMap<String, Vec<Event>> {
    let moves = Moves::load(conn);
    let mut out: BTreeMap<String, Vec<Event>> = BTreeMap::new();
    let marks = marks(conn, now_ms).unwrap_or_default();
    let steps = noticed::steps(conn, &moves, now_ms).unwrap_or_default();
    for (item, event) in marks.into_iter().chain(steps) {
        out.entry(moves.home(&item)).or_default().push(event);
    }
    for list in out.values_mut() {
        *list = arranged(std::mem::take(list));
    }
    out
}

fn fold(list: &[Event], seen: &[noticed::Row]) -> ItemState {
    let mut state = ItemState::default();
    for event in list {
        let right = event.mark == Mark::Right;
        let whole = !event.step && event.help == Help::None;
        let unaided = whole && !event.looked && !event.step_supplied;
        if event.kind == Kind::Reset {
            state.rights = 0;
        } else if right && unaided {
            state.rights += 1;
        }
        state.answers += u32::from(!event.step);
        if whole {
            state.unaided_right = Some(right);
            state.unaided_checks += u32::from(unaided);
        }
        state.sure_wrong |= event.sure == Some(Sureness::Sure) && !right && !event.slip;
        state.slips += u32::from(event.slip);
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
            mark: last.mark,
            help: last.help,
            sure: last.sure,
            slip: last.slip,
            looked: last.looked,
            at: last.at,
        });
        state.earlier_at = earlier.iter().map(|event| event.at).max();
    }
    state.memory = Memory::after(
        list.iter()
            .filter_map(|event| Some((event.rating()?, event.day, event.at))),
    );
    noticed::gaps(seen, list, &mut state);
    state
}

pub(crate) fn states(conn: &Connection, now_ms: i64) -> BTreeMap<String, ItemState> {
    let mut events = events(conn, now_ms);
    let mut seen = noticed::rows(conn, &Moves::load(conn), now_ms);
    let items: BTreeSet<String> = events.keys().chain(seen.keys()).cloned().collect();
    let mut states = BTreeMap::new();
    for item in items {
        let list = events.remove(&item).unwrap_or_default();
        let state = fold(&list, &seen.remove(&item).unwrap_or_default());
        if !list.is_empty() || state != ItemState::default() {
            states.insert(item, state);
        }
    }
    states
}
