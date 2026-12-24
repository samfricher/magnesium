use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::book::{Answer, Book};
use super::commit::Answered;
use super::rules::Past;
use super::state::{Event, History, ItemState, Kind};
use super::store::fail;
use super::turn::{Help, Noticed, Posed, SourceState};
use crate::sql::{Sql, rows_of};

pub(crate) use super::turn::Saw;

const STRUCK: &str = "coalesce((SELECT s.struck FROM observation_strikes s
   WHERE s.observation_no = o.observation_no ORDER BY s.strike_no DESC LIMIT 1), 0)";
const FORM_STRUCK: &str = "coalesce((SELECT s.struck FROM explained_strikes s
   WHERE s.turn_no = x.turn_no AND s.item = x.item ORDER BY s.strike_no DESC LIMIT 1), 0)";

rows_of! {
    struct Row {
        no: i64,
        turn: i64,
        answer: Option<i64>,
        item: String,
        saw: Saw,
        words: String,
        at: i64,
        struck: bool,
    } and {
        day: NaiveDate,
        barred: Option<&'static str>,
    }

    struct Form {
        turn: i64,
        item: String,
        form: String,
        struck: bool,
    } and {
        after: &'static str,
    }
}

impl Row {
    fn own_work(&self) -> bool {
        matches!(self.barred, None | Some("unsaid"))
    }

    fn credit(&self, events: &[Event]) -> Option<&'static str> {
        if self.saw == Saw::Gap || self.struck || self.answer.is_none() {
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

pub(super) fn rows(book: &Book) -> rusqlite::Result<BTreeMap<String, Vec<Row>>> {
    let marks = book.marks();
    let marked: BTreeSet<(i64, &str)> = marks.map(|(a, part)| (a.turn, &*part.home)).collect();
    let found = book.conn.rows::<Row>(
        &format!(
            "SELECT o.observation_no AS no, o.turn_no AS turn, o.answer_no AS answer, o.item, o.kind AS saw,
                    o.text AS words, o.at_ms AS at, {STRUCK} AS struck
               FROM observations o JOIN turns t ON t.turn_no = o.turn_no WHERE t.at_ms <= ?1 ORDER BY o.turn_no, o.observation_no"
        ),
        [book.now],
    )?;
    let mut out: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for mut row in found {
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
    Ok(out)
}

pub(super) fn steps(
    book: &Book,
    rows: &BTreeMap<String, Vec<Row>>,
) -> rusqlite::Result<Vec<(String, Event)>> {
    let mut used: Vec<(&String, &Row, &Answer)> = Vec::new();
    for (home, rows) in rows {
        let kept = rows
            .iter()
            .filter(|row| row.saw == Saw::Used && !row.struck);
        used.extend(kept.filter_map(|row| Some((home, row, book.answer(row.answer?)?))));
    }
    if used.is_empty() {
        return Ok(Vec::new());
    }
    let mut past = Past::of(book)?;
    used.retain(|(_, row, answer)| {
        past.own_ids = book.mapped_from.is_none_or(|from| row.turn < from);
        past.step_passes(answer.no, &row.item)
    });
    let step = |(home, _, answer): (&String, _, _)| (home.clone(), Event::step(book, answer));
    Ok(used.into_iter().map(step).collect())
}

pub(super) fn gaps(rows: &[Row], events: &[Event], state: &mut ItemState) {
    let kept = |saw: Saw| rows.iter().filter(move |row| !row.struck && row.saw == saw);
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
) -> rusqlite::Result<()> {
    for saw in [Saw::Gap, Saw::Used] {
        for one in found.iter().filter(|one| one.saw == saw) {
            let named = one.named_answer();
            let answer = answers.iter().find(|answer| {
                named.is_some() && (answers.len() == 1 || answer.named.as_deref() == named)
            });
            tx.execute(
                "INSERT OR IGNORE INTO observations(turn_no, answer_no, item, kind, text, at_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    turn_no,
                    answer.map(|answer| answer.no),
                    one.item.trim(),
                    saw,
                    one.words.trim(),
                    at_ms
                ],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn strike(
    conn: &Connection,
    observation: i64,
    struck: bool,
    now_ms: i64,
) -> Result<String, String> {
    let found = conn.row::<(String, bool)>(
        &format!("SELECT o.item, {STRUCK} FROM observations o WHERE o.observation_no = ?1"),
        [observation],
    );
    let Some((item, already)) = found.map_err(fail)? else {
        return Err(format!("no line {observation} in this record"));
    };
    if already != struck {
        conn.execute(
            "INSERT INTO observation_strikes(observation_no, struck, at_ms) VALUES(?1, ?2, ?3)",
            params![observation, struck, now_ms],
        )
        .map_err(fail)?;
    }
    Ok(item)
}

pub(crate) fn strike_form(
    conn: &Connection,
    turn: i64,
    item: &str,
    struck: bool,
    now_ms: i64,
) -> Result<String, String> {
    let already = conn.row::<(bool,)>(
        &format!("SELECT {FORM_STRUCK} FROM explained_as x WHERE x.turn_no = ?1 AND x.item = ?2"),
        params![turn, item],
    );
    let Some((already,)) = already.map_err(fail)? else {
        return Err(format!(
            "no explanation of {item} in turn {turn} of this record"
        ));
    };
    if already != struck {
        conn.execute(
            "INSERT INTO explained_strikes(turn_no, item, struck, at_ms) VALUES(?1, ?2, ?3, ?4)",
            params![turn, item, struck, now_ms],
        )
        .map_err(fail)?;
    }
    Ok(item.to_owned())
}

pub(crate) fn forms(book: &Book) -> rusqlite::Result<BTreeMap<String, Vec<Form>>> {
    let found = book.conn.rows::<Form>(
        &format!(
            "SELECT x.turn_no AS turn, x.item, x.form, {FORM_STRUCK} AS struck
               FROM explained_as x JOIN turns t ON t.turn_no = x.turn_no
              WHERE t.at_ms <= ?1 ORDER BY x.turn_no"
        ),
        [book.now],
    )?;
    let mut out: BTreeMap<String, Vec<Form>> = BTreeMap::new();
    for form in found {
        out.entry(book.moves.home(&form.item))
            .or_default()
            .push(form);
    }
    for (item, list) in &mut out {
        let marks = book
            .marks()
            .filter(|(answer, part)| part.home == *item && !answer.guess && !answer.slipped(part));
        let mut evidence: Vec<(i64, bool)> = marks
            .map(|(answer, part)| (answer.turn, answer.recalled(part)))
            .collect();
        let seen = book
            .items
            .get(item)
            .map_or(&[][..], |history| &history.seen);
        let counts = |row: &&Row| !row.struck && (row.saw == Saw::Gap || row.own_work());
        evidence.extend(
            seen.iter()
                .filter(counts)
                .map(|row| (row.turn, row.saw == Saw::Used)),
        );
        evidence.sort_unstable();
        let kept = list.iter().filter(|form| !form.struck);
        let turns: Vec<i64> = kept.map(|form| form.turn).collect();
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
    Ok(out)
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
            "struck": row.struck,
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
            "struck": form.struck,
        });
        (form.turn, 1, line)
    });
    let mut out: Vec<(i64, u8, Value)> = seen.chain(told).collect();
    out.sort_by_key(|(turn, told, _)| std::cmp::Reverse((*turn, *told)));
    out.into_iter().map(|(_, _, value)| value).collect()
}
