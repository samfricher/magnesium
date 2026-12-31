use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};

use super::book::{Answer, Book, Part};
use super::memory::{Memory, Rating};
use super::noticed::{self, Row};
use super::store::{Done, fail};
use super::turn::{Help, Mark, Outcome, Posed, SourceState, Sureness};
use crate::sql::Sql;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Practice {
    Recalled,
    Supplied,
    Looked,
    Helped,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Gap,
    Slip,
    Practised(Practice),
    Pass { new_setting: bool, how: Practice },
    StepPass,
}

impl Kind {
    fn of(answer: &Answer, part: &Part) -> Self {
        let how = match answer.source {
            _ if answer.help != Help::None => Practice::Helped,
            Some(SourceState::Open | SourceState::Peeked) => Practice::Looked,
            _ if answer.posed == Posed::StepSupplied => Practice::Supplied,
            _ => Practice::Recalled,
        };
        if part.passed() {
            return Self::Pass {
                new_setting: answer.is_test() || answer.posed == Posed::NewSetting,
                how,
            };
        }
        match part.outcome {
            _ if answer.slipped(part) => Self::Slip,
            Outcome::Practised => Self::Practised(how),
            _ => Self::Gap,
        }
    }

    pub(crate) fn passed(self) -> bool {
        matches!(self, Self::Pass { .. } | Self::StepPass)
    }

    pub(crate) fn recalled(self) -> bool {
        match self {
            Self::Gap | Self::Slip => false,
            Self::Practised(how) | Self::Pass { how, .. } => {
                matches!(how, Practice::Recalled | Practice::Supplied)
            }
            Self::StepPass => true,
        }
    }

    fn order(self) -> u8 {
        match self {
            Self::Gap => 0,
            Self::Slip | Self::Practised(_) => 1,
            Self::Pass { .. } => 2,
            Self::StepPass => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Event {
    pub(crate) at: i64,
    pub(crate) recorded: i64,
    pub(crate) turn: i64,
    pub(crate) answer: i64,
    pub(crate) day: NaiveDate,
    pub(crate) kind: Kind,
    pub(crate) mark: Mark,
    pub(crate) help: Help,
    pub(crate) sure: Option<Sureness>,
}

impl Event {
    fn of(book: &Book, answer: &Answer, part: &Part) -> Self {
        Self {
            kind: Kind::of(answer, part),
            mark: part.mark,
            help: answer.help,
            sure: answer.sure,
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
            kind: Kind::StepPass,
            mark: Mark::Right,
            help: Help::None,
            sure: None,
        }
    }

    fn rating(&self) -> Option<Rating> {
        match (self.kind, self.sure) {
            (Kind::Slip | Kind::Practised(_), _) => None,
            (Kind::Gap, _)
            | (
                Kind::Pass {
                    how: Practice::Helped,
                    ..
                },
                _,
            ) => Some(Rating::Again),
            (Kind::Pass { how, .. }, _) if how != Practice::Recalled => None,
            (Kind::StepPass, _) | (Kind::Pass { .. }, Some(Sureness::Unsure | Sureness::Guess)) => {
                Some(Rating::Hard)
            }
            (Kind::Pass { .. }, _) => Some(Rating::Good),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ItemState {
    pub(crate) passes: Vec<(NaiveDate, bool)>,
    pub(crate) rights: u32,
    pub(crate) reset: bool,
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

impl ItemState {
    fn pass(&mut self, event: &Event, new_setting: bool) {
        self.sure_wrong = false;
        self.last_pass_at = Some(event.at);
        match self.passes.iter_mut().find(|(day, _)| *day == event.day) {
            Some(found) => found.1 |= new_setting,
            None => self.passes.push((event.day, new_setting)),
        }
    }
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
) -> Done {
    let mut moves = Moves::load(conn)?;
    for (item, to) in rows {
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
        )?;
    }
    Ok(())
}

fn arranged(mut list: Vec<Event>) -> Vec<Event> {
    list.sort_by_key(|e| (e.answer, e.kind.order()));
    list.dedup_by_key(|e| e.answer);
    let place = |e: &Event| (e.turn, e.kind == Kind::Gap, e.answer);
    list.sort_by_key(place);
    let (mut late, mut list): (Vec<Event>, Vec<Event>) =
        list.into_iter().partition(|e| e.at < e.recorded);
    late.sort_by_key(|e| (e.at, place(e)));
    for event in late {
        let next = list.iter().position(|e| e.at > event.at);
        list.insert(next.unwrap_or(list.len()), event);
    }
    let whole = |e: &&Event| matches!(e.kind, Kind::Pass { .. });
    let mut passed: BTreeSet<NaiveDate> = list.iter().filter(whole).map(|e| e.day).collect();
    list.retain(|e| e.kind != Kind::StepPass || passed.insert(e.day));
    list
}

fn fold(list: &[Event], seen: &[Row]) -> ItemState {
    let mut state = ItemState::default();
    for event in list {
        let right = event.mark == Mark::Right;
        if event.kind != Kind::StepPass && event.help == Help::None {
            state.unaided_right = Some(right);
        }
        state.sure_wrong |= event.sure == Some(Sureness::Sure) && event.kind == Kind::Gap && !right;
        match event.kind {
            Kind::Pass { new_setting, how } => {
                state.rights += u32::from(how == Practice::Recalled);
                state.answer_passed = state.answer_passed.max(Some(event.day));
                state.pass(event, new_setting);
            }
            Kind::StepPass => state.pass(event, false),
            Kind::Gap => {
                state.reset = true;
                state.rights = 0;
                state.passes.clear();
                state.answer_passed = None;
                state.anchor = Some(event.day);
                state.last_gap_at = Some(event.at);
            }
            Kind::Slip | Kind::Practised(_) => {
                state.rights += u32::from(event.kind == Kind::Practised(Practice::Recalled));
                if state.passes.is_empty() {
                    state.anchor = Some(event.day);
                }
            }
        }
    }
    let mut marked = list.iter().filter(|event| event.kind != Kind::StepPass);
    state.last = marked.next_back().cloned();
    state.earlier_at = marked.map(|event| event.at).max();
    let rated = |event: &Event| Some((event.rating()?, event.day));
    state.memory = Memory::after(list.iter().filter_map(rated));
    noticed::gaps(seen, list, &mut state);
    state
}

pub(super) fn histories(book: &Book) -> BTreeMap<String, History> {
    let seen = noticed::rows(book);
    let mut items: BTreeMap<String, History> = BTreeMap::new();
    let marks = book.marks().filter(|(answer, _)| !answer.guess);
    let marks = marks.map(|(answer, part)| (part.home.clone(), Event::of(book, answer, part)));
    for (home, event) in marks.chain(noticed::steps(book, &seen)) {
        items.entry(home).or_default().events.push(event);
    }
    for (home, rows) in seen {
        items.entry(home).or_default().seen = rows;
    }
    for history in items.values_mut() {
        history.events = arranged(std::mem::take(&mut history.events));
        history.state = fold(&history.events, &history.seen);
    }
    items
}
