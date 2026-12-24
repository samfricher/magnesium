use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};

use super::book::{Answer, Book, Part};
use super::memory::{Memory, Rating};
use super::noticed::{self, Row};
use super::store::fail;
use super::turn::{Help, Mark, Posed, SourceState, Sureness};
use crate::sql::Sql;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Pass,
    Reset,
    Neutral,
}

#[derive(Clone, Debug, PartialEq)]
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
    fn of(book: &Book, answer: &Answer, part: &Part) -> Self {
        let test = answer.is_test();
        let slip = answer.slipped(part);
        let passed = if test {
            part.mark == Mark::Right
        } else {
            part.outcome == "pass"
        };
        let missed = test || matches!(&*part.outcome, "helped" | "missed");
        Self {
            kind: match () {
                () if passed => Kind::Pass,
                () if missed && !slip => Kind::Reset,
                () => Kind::Neutral,
            },
            new_setting: passed && (test || answer.posed == Posed::NewSetting),
            step_supplied: answer.posed == Posed::StepSupplied,
            mark: part.mark,
            help: answer.help,
            sure: answer.sure,
            slip,
            looked: matches!(answer.source, Some(SourceState::Open | SourceState::Peeked)),
            step: false,
            ..Self::step(book, answer)
        }
    }

    pub(super) fn step(book: &Book, answer: &Answer) -> Self {
        Self {
            at: answer.at,
            recorded: book.turn(answer.turn).at,
            turn: answer.turn,
            answer: answer.no,
            day: answer.day,
            kind: Kind::Pass,
            new_setting: false,
            step_supplied: false,
            mark: Mark::Right,
            help: Help::None,
            sure: None,
            slip: false,
            looked: false,
            step: true,
        }
    }

    fn rating(&self) -> Option<Rating> {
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

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ItemState {
    pub(crate) passes: Vec<(NaiveDate, bool)>,
    pub(crate) rights: u32,
    pub(crate) reset: bool,
    pub(crate) slips: u32,
    pub(crate) sure_wrong: bool,
    pub(crate) unaided_right: Option<bool>,
    pub(crate) anchor: Option<NaiveDate>,
    pub(crate) last: Option<Event>,
    pub(crate) earlier_at: Option<i64>,
    pub(crate) last_pass_at: Option<i64>,
    pub(crate) last_gap_at: Option<i64>,
    pub(crate) memory: Option<Memory>,
    pub(crate) answer_passed: Option<NaiveDate>,
    pub(crate) shown_gap: Option<(i64, NaiveDate)>,
    pub(crate) gap_since: bool,
    pub(crate) missed_since: bool,
}

#[derive(Debug, Default)]
pub(crate) struct History {
    pub(crate) events: Vec<Event>,
    pub(crate) seen: Vec<Row>,
    pub(crate) state: ItemState,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Moves(BTreeMap<String, Option<String>>);

impl Moves {
    pub(crate) fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let rows = conn.rows("SELECT item, moved_to FROM item_moves ORDER BY move_no", [])?;
        Ok(Self(rows.into_iter().collect()))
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
}

pub(crate) fn write_moves(
    conn: &Connection,
    rows: &[(String, Option<String>)],
    at_ms: i64,
) -> Result<(), String> {
    let mut moves = Moves::load(conn).map_err(fail)?;
    for (item, to) in rows {
        if to.as_deref() == Some(item.as_str()) {
            return Err(fail(format!("{item} cannot move into itself")));
        }
        moves.0.insert(item.clone(), to.clone());
    }
    for (item, to) in rows {
        moves.walk(item).map_err(|at| {
            fail(format!(
                "moving {item} would make a cycle of moves through {at}"
            ))
        })?;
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

fn fold(list: &[Event], seen: &[Row]) -> ItemState {
    let mut state = ItemState::default();
    for event in list {
        let right = event.mark == Mark::Right;
        let whole = !event.step && event.help == Help::None;
        if whole {
            state.unaided_right = Some(right);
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
                match state.passes.iter_mut().find(|(day, _)| *day == event.day) {
                    Some(found) => found.1 |= event.new_setting,
                    None => state.passes.push((event.day, event.new_setting)),
                }
            }
            Kind::Reset => {
                state.reset = true;
                state.rights = 0;
                state.passes.clear();
                state.answer_passed = None;
                state.anchor = Some(event.day);
                state.last_gap_at = Some(event.at);
            }
            Kind::Neutral if state.passes.is_empty() => state.anchor = Some(event.day),
            Kind::Neutral => {}
        }
        if event.kind != Kind::Reset && right && whole && !event.looked && !event.step_supplied {
            state.rights += 1;
        }
    }
    let mut marked = list.iter().filter(|event| !event.step);
    state.last = marked.next_back().cloned();
    state.earlier_at = marked.map(|event| event.at).max();
    state.memory = Memory::after(
        list.iter()
            .filter_map(|event| Some((event.rating()?, event.day, event.at))),
    );
    noticed::gaps(seen, list, &mut state);
    state
}

pub(super) fn histories(
    book: &Book,
    seen: BTreeMap<String, Vec<Row>>,
) -> rusqlite::Result<BTreeMap<String, History>> {
    let mut items: BTreeMap<String, History> = BTreeMap::new();
    let marks = book.marks().filter(|(answer, _)| !answer.guess);
    let marks = marks.map(|(answer, part)| (part.home.clone(), Event::of(book, answer, part)));
    for (home, event) in marks.chain(noticed::steps(book, &seen)?) {
        items.entry(home).or_default().events.push(event);
    }
    for (home, rows) in seen {
        items.entry(home).or_default().seen = rows;
    }
    for history in items.values_mut() {
        history.events = arranged(std::mem::take(&mut history.events));
        history.state = fold(&history.events, &history.seen);
    }
    Ok(items)
}
