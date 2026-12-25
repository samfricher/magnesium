use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::book::{Answer, Book};
use super::commit::Answered;
use super::rules::Past;
use super::state::{Event, History, ItemState, Kind};
use super::turn::{Help, Noticed, Posed, SourceState};
use crate::sql::{Sql, rows_of};

pub(crate) use super::turn::Saw;

rows_of! {
    struct Row {
        no: i64,
        turn: i64,
        answer: Option<i64>,
        item: String,
        saw: Saw,
        words: String,
        at: i64,
    } and {
        day: NaiveDate,
        barred: Option<&'static str>,
    }

    struct Form {
        turn: i64,
        item: String,
        form: String,
    } and {
        after: &'static str,
    }
}

impl Row {
    fn own_work(&self) -> bool {
        matches!(self.barred, None | Some("unsaid"))
    }

    fn credit(&self, events: &[Event]) -> Option<&'static str> {
        if self.saw == Saw::Gap || self.answer.is_none() {
            return None;
        }
        let passes = || events.iter().filter(|event| event.kind == Kind::Pass);
        Some(match self.barred {
            Some(why) => why,
            None if passes().any(|event| event.step && event.turn == self.turn) => "pass",
            None if passes().any(|event| event.day == self.day) => "once",
            None => "soon",
        })
    }
}

fn barred(answer: &Answer) -> Option<&'static str> {
    match answer.source {
        _ if answer.is_test() => None,
        _ if answer.guess => Some("guess"),
        _ if answer.help != Help::None => Some("helped"),
        _ if answer.posed == Posed::StepSupplied => Some("supplied"),
        None => Some("unsaid"),
        Some(SourceState::Closed) => None,
        Some(_) => Some("open"),
    }
}

pub(super) fn remarks(conn: &Connection, now: i64) -> rusqlite::Result<Vec<Row>> {
    conn.rows(
        "SELECT o.observation_no AS no, o.turn_no AS turn, o.answer_no AS answer, o.item, o.kind AS saw,
                o.text AS words, o.at_ms AS at
           FROM observations o JOIN turns t ON t.turn_no = o.turn_no WHERE t.at_ms <= ?1 ORDER BY o.turn_no, o.observation_no",
        [now],
    )
}

pub(super) fn told(conn: &Connection, now: i64) -> rusqlite::Result<Vec<Form>> {
    conn.rows(
        "SELECT x.turn_no AS turn, x.item, x.form
           FROM explained_as x JOIN turns t ON t.turn_no = x.turn_no
          WHERE t.at_ms <= ?1 ORDER BY x.turn_no",
        [now],
    )
}

pub(super) fn rows(book: &Book) -> BTreeMap<String, Vec<Row>> {
    let marks = book.marks();
    let marked: BTreeSet<(i64, &str)> = marks.map(|(a, part)| (a.turn, &*part.home)).collect();
    let mut out: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for mut row in book.remarks.iter().cloned() {
        let home = book.moves.home(&row.item);
        let answer = row.answer.and_then(|no| book.answer(no));
        if marked.contains(&(row.turn, &*home)) || answer.is_some() != row.answer.is_some() {
            continue;
        }
        row.day = book.turn(row.turn).day;
        if let Some(answer) = answer {
            (row.at, row.day, row.barred) = (answer.at, answer.day, barred(answer));
        }
        out.entry(home).or_default().push(row);
    }
    out
}

pub(super) fn steps(book: &Book, rows: &BTreeMap<String, Vec<Row>>) -> Vec<(String, Event)> {
    let mut used: Vec<(&String, &Row, &Answer)> = Vec::new();
    for (home, rows) in rows {
        let kept = rows.iter().filter(|row| row.saw == Saw::Used);
        used.extend(kept.filter_map(|row| Some((home, row, book.answer(row.answer?)?))));
    }
    if used.is_empty() {
        return Vec::new();
    }
    let mut past = Past::of(book);
    used.retain(|(_, row, answer)| {
        past.own_ids = book.mapped_from.is_none_or(|from| row.turn < from);
        past.step_passes(answer.no, &row.item)
    });
    let step = |(home, _, answer): (&String, _, _)| (home.clone(), Event::step(book, answer));
    used.into_iter().map(step).collect()
}

pub(super) fn gaps(rows: &[Row], events: &[Event], state: &mut ItemState) {
    let kept = |saw: Saw| rows.iter().filter(move |row| row.saw == saw);
    let used = || kept(Saw::Used);
    let recalled = || used().filter(|row| row.answer.is_some() && row.barred.is_none());
    let gap = kept(Saw::Gap).map(|row| (row.at, row.day)).max();
    state.shown_gap = gap.filter(|(at, day)| {
        let mended =
            |event: &Event| event.kind != Kind::Neutral || (event.day > *day && event.recalled());
        !events.iter().any(|event| event.at > *at && mended(event))
            && !recalled().any(|row| row.day > *day)
    });
    state.gap_since = gap.is_some_and(|(at, _)| {
        let mended = |event: &Event| event.kind == Kind::Pass || event.recalled();
        !used().any(|row| row.own_work() && row.at > at)
            && !events.iter().any(|event| event.at > at && mended(event))
    });
    state.missed_since = state.passes.is_empty()
        && state
            .last_gap_at
            .is_some_and(|at| !recalled().any(|row| row.at > at));
}

pub(super) fn mark_mapped(tx: &Connection, turn_no: i64) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES('mapped_from_turn', ?1)",
        [turn_no.to_string()],
    )
}

pub(super) fn write(
    tx: &Connection,
    turn_no: i64,
    at_ms: i64,
    found: &[&Noticed],
    answers: &[Answered],
) -> rusqlite::Result<Vec<String>> {
    let mut told = Vec::new();
    for saw in [Saw::Gap, Saw::Used] {
        for one in found.iter().filter(|one| one.saw == saw) {
            let named = one.named_answer();
            let answer = answers.iter().find(|answer| {
                named.is_some() && (answers.len() == 1 || answer.named.as_deref() == named)
            });
            let kept = tx.execute(
                "INSERT OR IGNORE INTO observations(turn_no, answer_no, item, kind, text, at_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    turn_no,
                    answer.map(|one| one.answer.no),
                    one.item.trim(),
                    saw,
                    one.words.trim(),
                    at_ms
                ],
            )?;
            let item = one.item.trim();
            let before = "SELECT EXISTS(SELECT 1 FROM observations WHERE turn_no = ?1 AND item = ?2 AND kind = 'used')";
            if kept == 0 && saw == Saw::Gap && tx.value(before, params![turn_no, item])? {
                told.push(format!(
                    "the gap noticed on {item} was not kept: an earlier call for this message noted it as used, and that stays; send the gap again with the next turn"
                ));
            }
        }
    }
    Ok(told)
}

pub(crate) fn forms(book: &Book) -> BTreeMap<String, Vec<Form>> {
    let mut out: BTreeMap<String, Vec<Form>> = BTreeMap::new();
    for form in &book.told {
        out.entry(book.moves.home(&form.item))
            .or_default()
            .push(form.clone());
    }
    for (item, list) in &mut out {
        let marks = book
            .marks()
            .filter(|(answer, part)| part.home == *item && !answer.guess && !answer.slipped(part));
        let mut evidence: Vec<(i64, bool)> = marks
            .map(|(answer, part)| (answer.turn, answer.recalled(part)))
            .collect();
        let seen = book
            .items()
            .get(item)
            .map_or(&[][..], |history| &history.seen);
        let counts = |row: &&Row| row.saw == Saw::Gap || row.own_work();
        evidence.extend(
            seen.iter()
                .filter(counts)
                .map(|row| (row.turn, row.saw == Saw::Used)),
        );
        evidence.sort_unstable();
        let turns: Vec<i64> = list.iter().map(|form| form.turn).collect();
        for form in list {
            let next = turns.iter().copied().find(|turn| *turn > form.turn);
            let shown = evidence.iter().find(|(turn, _)| *turn > form.turn);
            form.after = match shown.filter(|(turn, _)| next.is_none_or(|next| *turn <= next)) {
                Some((_, true)) => "right",
                Some((_, false)) => "broke",
                None if next.is_some() => "again",
                None => "nothing",
            };
        }
    }
    out
}

pub(crate) fn to_json(book: &Book, history: &History, forms: &[Form]) -> Value {
    let seen = history.seen.iter().map(|row| {
        let turn = book.turn(row.turn);
        let own_message = || {
            let sent = book.conn.row::<(String,)>(
                "SELECT event_id FROM messages
                  WHERE thread = ?1 AND speaker = 'learner' AND kind = 'message'
                    AND coalesce(occurred_ms, captured_ms) = ?2
                  ORDER BY message_no DESC LIMIT 1",
                params![turn.thread, row.at],
            );
            sent.ok().flatten().map(|(event,)| event)
        };
        let late = row.answer.is_some() && row.at < turn.at;
        let line = json!({
            "line": row.no,
            "saw": row.saw,
            "words": row.words,
            "day": row.day.to_string(),
            "at_ms": row.at,
            "in_an_answer": row.answer.is_some(),
            "credit": row.credit(&history.events),
            "thread": turn.thread,
            "event": late.then(own_message).flatten().or_else(|| turn.learner_event.clone()),
        });
        (row.turn, 0, line)
    });
    let told = forms.iter().map(|form| {
        let turn = book.turn(form.turn);
        let line = json!({
            "turn": form.turn,
            "item": form.item,
            "saw": "explained",
            "words": form.form,
            "day": turn.day.to_string(),
            "at_ms": turn.at,
            "after": form.after,
            "thread": turn.thread,
            "event": turn.reply_event.as_ref().or(turn.learner_event.as_ref()),
        });
        (form.turn, 1, line)
    });
    let mut out: Vec<(i64, u8, Value)> = seen.chain(told).collect();
    out.sort_by_key(|(turn, told, _)| std::cmp::Reverse((*turn, *told)));
    out.into_iter().map(|(_, _, value)| value).collect()
}
