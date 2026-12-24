use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::rules::Past;
use super::state::{Event, ItemState, Kind, Moves, day_of};
use super::store::fail;
use super::turn::{Answered, Help, Mark, Noticed};
use crate::sql::Sql;

pub(crate) use super::turn::Saw;

const STRUCK: &str = "coalesce((SELECT s.struck FROM observation_strikes s
   WHERE s.observation_no = o.observation_no ORDER BY s.strike_no DESC LIMIT 1), 0)";

fn marked_instead(conn: &Connection, moves: &Moves) -> rusqlite::Result<BTreeSet<(i64, String)>> {
    let marked = conn.rows::<(i64, String)>(
        "SELECT DISTINCT a.turn_no, i.item FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
          WHERE a.turn_no IN (SELECT turn_no FROM observations)",
        [],
    )?;
    Ok(marked
        .into_iter()
        .map(|(turn, item)| (turn, moves.home(&item)))
        .collect())
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub(crate) no: i64,
    pub(crate) turn: i64,
    pub(crate) saw: Saw,
    pub(crate) words: String,
    pub(crate) at: i64,
    pub(crate) day: NaiveDate,
    pub(crate) in_an_answer: bool,
    pub(crate) late: bool,
    pub(crate) barred: Option<String>,
    pub(crate) event: Option<String>,
    pub(crate) thread: String,
    pub(crate) struck: bool,
}

impl Row {
    fn own_work(&self) -> bool {
        matches!(self.barred.as_deref(), None | Some("unsaid"))
    }

    fn recalled(&self) -> bool {
        self.in_an_answer && self.barred.is_none()
    }

    fn credit(&self, events: &[Event]) -> Option<&str> {
        if self.saw == Saw::Gap || self.struck || !self.in_an_answer {
            return None;
        }
        let passes = || events.iter().filter(|event| event.kind == Kind::Pass);
        Some(match self.barred.as_deref() {
            Some(why) => why,
            None if passes().any(|event| event.step && event.turn == self.turn) => "pass",
            None if passes().any(|event| event.day == self.day) => "once",
            None => "soon",
        })
    }
}

pub(crate) fn rows(conn: &Connection, moves: &Moves, now_ms: i64) -> BTreeMap<String, Vec<Row>> {
    read(conn, moves, now_ms).unwrap_or_default()
}

fn read(
    conn: &Connection,
    moves: &Moves,
    now_ms: i64,
) -> rusqlite::Result<BTreeMap<String, Vec<Row>>> {
    let mut out: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let marked = marked_instead(conn, moves)?;
    let found = conn.rows::<(i64, i64, String, Saw, _, i64, String, _, _, bool, bool, _, bool)>(
        &format!(
            "SELECT o.observation_no, o.turn_no, o.item, o.kind, o.text, coalesce(a.at_ms, o.at_ms),
                    coalesce(a.day, t.day), t.learner_event, t.thread, {STRUCK},
                    a.answer_no IS NOT NULL,
                    CASE WHEN a.answer_no IS NULL OR a.kind = 'test' THEN NULL
                         WHEN coalesce(a.guess, 0) = 1 THEN 'guess'
                         WHEN a.help <> 'none' THEN 'helped'
                         WHEN a.posed IS 'step_supplied' THEN 'supplied'
                         ELSE (SELECT CASE WHEN m.source IS NULL THEN 'unsaid' WHEN m.source <> 'closed' THEN 'open' END
                                 FROM marks m WHERE m.answer_no = a.answer_no LIMIT 1) END,
                    coalesce(a.at_ms < t.at_ms, 0)
               FROM observations o JOIN turns t ON t.turn_no = o.turn_no
               LEFT JOIN answers a ON a.answer_no = o.answer_no
              WHERE o.at_ms <= ?1 AND (o.answer_no IS NULL OR a.answer_no IS NOT NULL)
              ORDER BY o.turn_no, o.observation_no"
        ),
        [now_ms],
    )?;
    for (no, turn, item, saw, words, at, day, event, thread, struck, in_an_answer, barred, late) in
        found
    {
        let home = (turn, moves.home(&item));
        let Some(day) = day_of(&day).filter(|_| !marked.contains(&home)) else {
            continue;
        };
        out.entry(home.1).or_default().push(Row {
            no,
            turn,
            saw,
            words,
            at,
            day,
            in_an_answer,
            late,
            barred,
            event,
            thread,
            struck,
        });
    }
    Ok(out)
}

pub(crate) fn open_own_messages(conn: &Connection, rows: &mut BTreeMap<String, Vec<Row>>) {
    for row in rows.values_mut().flatten().filter(|row| row.late) {
        let own = conn.row(
            "SELECT event_id FROM messages
              WHERE thread = ?1 AND speaker = 'learner' AND kind = 'message'
                AND coalesce(occurred_ms, captured_ms) = ?2
              ORDER BY message_no DESC LIMIT 1",
            params![row.thread, row.at],
        );
        if let Ok(Some((event,))) = own {
            row.event = Some(event);
        }
    }
}

pub(crate) fn gaps(rows: &[Row], events: &[Event], state: &mut ItemState) {
    let kept = || rows.iter().filter(|row| !row.struck);
    let steps: Vec<(i64, NaiveDate)> = kept()
        .filter(|row| row.saw == Saw::Used && row.recalled())
        .map(|row| (row.at, row.day))
        .collect();
    let gap = kept()
        .filter(|row| row.saw == Saw::Gap)
        .map(|row| (row.at, row.day))
        .max();
    state.shown_gap = gap.filter(|(at, day)| {
        !events.iter().any(|event| {
            event.at > *at
                && (event.kind != Kind::Neutral || (event.day > *day && event.recalled()))
        }) && !steps.iter().any(|(_, step)| step > day)
    });
    state.gap_since = gap.is_some_and(|(at, _)| {
        !kept().any(|row| row.saw == Saw::Used && row.own_work() && row.at > at)
            && !events
                .iter()
                .any(|event| event.at > at && (event.kind == Kind::Pass || event.recalled()))
    });
    state.missed_since = state.passes.is_empty()
        && state
            .last_gap_at
            .is_some_and(|at| !steps.iter().any(|(step, _)| *step > at));
}

const MAPPED_FROM: &str = "mapped_from_turn";

pub(crate) fn mark_mapped(tx: &Connection, turn_no: i64) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES(?1, ?2)",
        params![MAPPED_FROM, turn_no.to_string()],
    )
}

pub(super) fn mapped_from(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    let from = conn.row(
        "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1",
        [MAPPED_FROM],
    )?;
    Ok(from.map(|(from,)| from))
}

pub(crate) fn steps(
    conn: &Connection,
    moves: &Moves,
    now_ms: i64,
) -> Result<Vec<(String, Event)>, String> {
    let found = conn
        .rows::<(String, i64, i64, i64, String, i64)>(
            &format!(
                "SELECT o.item, a.answer_no, o.turn_no, a.at_ms, a.day, t.at_ms
                   FROM observations o JOIN answers a ON a.answer_no = o.answer_no
                   JOIN turns t ON t.turn_no = o.turn_no
                  WHERE o.kind = 'used' AND a.at_ms <= ?1 AND {STRUCK} = 0
                  ORDER BY o.turn_no, o.observation_no"
            ),
            [now_ms],
        )
        .map_err(fail)?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let marked = marked_instead(conn, moves).map_err(fail)?;
    let mapped_from = mapped_from(conn).map_err(fail)?;
    let items = found.iter().map(|(item, ..)| item.clone()).collect();
    let answers = found.iter().map(|(_, answer, ..)| *answer).collect();
    let mut past = Past::of(conn, false, &items, &answers)?;
    let mut out = Vec::new();
    for (item, answer, turn, at, day, recorded) in found {
        past.own_ids = mapped_from.is_none_or(|from| turn < from);
        let Some(day) = day_of(&day) else { continue };
        if !marked.contains(&(turn, moves.home(&item))) && past.step_passes(answer, &item) {
            let event = Event {
                at,
                recorded,
                turn,
                answer,
                day,
                kind: Kind::Pass,
                new_setting: false,
                step_supplied: false,
                mark: Mark::Right,
                help: Help::None,
                sure: None,
                slip: false,
                looked: false,
                step: true,
            };
            out.push((item, event));
        }
    }
    Ok(out)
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

const FORM_STRUCK: &str = "coalesce((SELECT s.struck FROM explained_strikes s
   WHERE s.turn_no = x.turn_no AND s.item = x.item ORDER BY s.strike_no DESC LIMIT 1), 0)";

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    Right,
    Broke,
    Again,
    Nothing,
}

impl After {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Broke => "broke",
            Self::Again => "again",
            Self::Nothing => "nothing",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Form {
    pub(crate) turn: i64,
    pub(crate) named: String,
    pub(crate) form: String,
    pub(crate) at: i64,
    pub(crate) day: NaiveDate,
    pub(crate) event: Option<String>,
    pub(crate) thread: String,
    pub(crate) struck: bool,
    pub(crate) after: After,
}

pub(crate) fn forms(
    conn: &Connection,
    moves: &Moves,
    rows: &BTreeMap<String, Vec<Row>>,
    now_ms: i64,
) -> BTreeMap<String, Vec<Form>> {
    let mut out: BTreeMap<String, Vec<Form>> = BTreeMap::new();
    let Ok(mut statement) = conn.prepare(&format!(
        "SELECT x.item, x.turn_no, x.form, t.at_ms, t.day, coalesce(t.reply_event, t.learner_event), t.thread, {FORM_STRUCK}
           FROM explained_as x JOIN turns t ON t.turn_no = x.turn_no
          WHERE t.at_ms <= ?1 ORDER BY x.turn_no"
    )) else {
        return out;
    };
    let found = statement.query_map([now_ms], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(4)?,
            Form {
                turn: r.get(1)?,
                named: r.get(0)?,
                form: r.get(2)?,
                at: r.get(3)?,
                day: NaiveDate::MIN,
                event: r.get(5)?,
                thread: r.get(6)?,
                struck: r.get(7)?,
                after: After::Nothing,
            },
        ))
    });
    for (item, day, form) in found.into_iter().flatten().flatten() {
        let Some(day) = day_of(&day) else { continue };
        out.entry(moves.home(&item))
            .or_default()
            .push(Form { day, ..form });
    }
    if out.is_empty() {
        return out;
    }
    let mut marks: BTreeMap<String, Vec<(i64, bool)>> = BTreeMap::new();
    if let Ok(mut statement) = conn.prepare(&format!(
        "SELECT m.item, a.turn_no, m.mark = 'right' AND a.help = 'none'
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE a.at_ms <= ?1 AND coalesce(a.guess, 0) = 0
            AND NOT (m.mark <> 'right' AND a.help = 'none' AND coalesce(m.error, '') = 'slip')
          ORDER BY a.turn_no"
    )) {
        let found = statement.query_map([now_ms], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, bool>(2)?,
            ))
        });
        for (item, turn, right) in found.into_iter().flatten().flatten() {
            marks
                .entry(moves.home(&item))
                .or_default()
                .push((turn, right));
        }
    }
    for (item, list) in &mut out {
        let mut evidence = marks.remove(item).unwrap_or_default();
        evidence.extend(
            rows.get(item)
                .into_iter()
                .flatten()
                .filter(|row| !row.struck && (row.saw == Saw::Gap || row.own_work()))
                .map(|row| (row.turn, row.saw == Saw::Used)),
        );
        evidence.sort_by_key(|(turn, right)| (*turn, *right));
        let turns: Vec<i64> = list
            .iter()
            .filter(|form| !form.struck)
            .map(|form| form.turn)
            .collect();
        for form in list.iter_mut() {
            let next = turns.iter().copied().find(|turn| *turn > form.turn);
            form.after = match evidence.iter().find(|(turn, _)| *turn > form.turn) {
                Some((turn, right)) if next.is_none_or(|next| *turn <= next) => {
                    if *right {
                        After::Right
                    } else {
                        After::Broke
                    }
                }
                _ if next.is_some() => After::Again,
                _ => After::Nothing,
            };
        }
    }
    out
}

pub(crate) fn to_json(rows: &[Row], forms: &[Form], events: &[Event]) -> Value {
    let mut out: Vec<(i64, u8, Value)> = rows
        .iter()
        .map(|row| {
            (
                row.turn,
                1,
                json!({
                    "line": row.no,
                    "saw": match row.saw { Saw::Gap => "gap", Saw::Used => "used" },
                    "words": row.words,
                    "day": row.day.to_string(),
                    "at_ms": row.at,
                    "in_an_answer": row.in_an_answer,
                    "credit": row.credit(events),
                    "thread": row.thread,
                    "event": row.event,
                    "struck": row.struck,
                }),
            )
        })
        .collect();
    out.extend(forms.iter().map(|form| {
        (
            form.turn,
            0,
            json!({
                "turn": form.turn,
                "item": form.named,
                "saw": "explained",
                "words": form.form,
                "day": form.day.to_string(),
                "at_ms": form.at,
                "after": form.after.as_str(),
                "thread": form.thread,
                "event": form.event,
                "struck": form.struck,
            }),
        )
    }));
    out.sort_by_key(|(turn, kind, _)| std::cmp::Reverse((*turn, 1 - *kind)));
    Value::Array(out.into_iter().map(|(_, _, value)| value).collect())
}
