use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::state::{Event, ItemState, Kind, Moves};
use super::store::fail;

const STRUCK: &str = "coalesce((SELECT s.struck FROM observation_strikes s
   WHERE s.observation_no = o.observation_no ORDER BY s.strike_no DESC LIMIT 1), 0)";
const ANSWER_STRUCK: &str = "coalesce((SELECT s.struck FROM answer_strikes s
   WHERE s.answer_no = a.answer_no ORDER BY s.strike_no DESC LIMIT 1), 0)";

const SOURCE: &str = "(SELECT m.source FROM marks m WHERE m.answer_no = a.answer_no LIMIT 1)";

fn marked_instead(conn: &Connection, moves: &Moves) -> Result<BTreeSet<(i64, String)>, String> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT DISTINCT a.turn_no, i.item
               FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
              WHERE a.turn_no IN (SELECT turn_no FROM observations) AND {ANSWER_STRUCK} = 0"
        ))
        .map_err(fail)?;
    statement
        .query_map([], |r| Ok((r.get(0)?, moves.home(&r.get::<_, String>(1)?))))
        .map_err(fail)?
        .collect::<Result<_, _>>()
        .map_err(fail)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Saw {
    Gap,
    Used,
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

fn day_of(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

pub(crate) fn rows(conn: &Connection, moves: &Moves, now_ms: i64) -> BTreeMap<String, Vec<Row>> {
    let mut out: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let Ok(marked) = marked_instead(conn, moves) else {
        return out;
    };
    let Ok(mut statement) = conn.prepare(&format!(
        "SELECT o.observation_no, o.turn_no, o.item, o.kind, o.text, coalesce(a.at_ms, o.at_ms),
                coalesce(a.day, t.day), t.learner_event, t.thread, {STRUCK},
                a.answer_no IS NOT NULL,
                CASE WHEN a.answer_no IS NULL OR a.kind = 'test' THEN NULL
                     WHEN coalesce(a.guess, 0) = 1 THEN 'guess'
                     WHEN a.help <> 'none' THEN 'helped'
                     WHEN a.posed IS 'step_supplied' THEN 'supplied'
                     WHEN {SOURCE} IN ('open', 'peeked') THEN 'open'
                     WHEN {SOURCE} IS NULL THEN 'unsaid' END,
                coalesce(a.at_ms < t.at_ms, 0)
           FROM observations o JOIN turns t ON t.turn_no = o.turn_no
           LEFT JOIN answers a ON a.answer_no = o.answer_no AND {ANSWER_STRUCK} = 0
          WHERE o.at_ms <= ?1 AND (o.answer_no IS NULL OR a.answer_no IS NOT NULL)
          ORDER BY o.turn_no, o.observation_no"
    )) else {
        return out;
    };
    let found = statement.query_map([now_ms], |r| {
        Ok((
            r.get::<_, String>(2)?,
            r.get::<_, String>(6)?,
            Row {
                no: r.get(0)?,
                turn: r.get(1)?,
                saw: if r.get::<_, String>(3)? == "gap" {
                    Saw::Gap
                } else {
                    Saw::Used
                },
                words: r.get(4)?,
                at: r.get(5)?,
                day: NaiveDate::MIN,
                in_an_answer: r.get(10)?,
                barred: r.get(11)?,
                late: r.get(12)?,
                event: r.get(7)?,
                thread: r.get(8)?,
                struck: r.get(9)?,
            },
        ))
    });
    for (item, day, row) in found.into_iter().flatten().flatten() {
        let Some(day) = day_of(&day) else { continue };
        let at_home = (row.turn, moves.home(&item));
        if !marked.contains(&at_home) {
            out.entry(at_home.1).or_default().push(Row { day, ..row });
        }
    }
    out
}

pub(crate) fn open_own_messages(log: &Connection, rows: &mut BTreeMap<String, Vec<Row>>) {
    let Ok(mut statement) = log.prepare(
        "SELECT event_id FROM learning_events
          WHERE host_kind || ':' || host_thread_id = ?1 AND speaker = 'learner' AND kind = 'message'
            AND coalesce(occurred_at_ms, captured_at_ms) = ?2
          ORDER BY event_no DESC LIMIT 1",
    ) else {
        return;
    };
    for row in rows.values_mut().flatten().filter(|row| row.late) {
        if let Ok(event) = statement.query_row(params![row.thread, row.at], |r| r.get(0)) {
            row.event = Some(event);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Seen {
    pub(crate) gap: Option<(i64, NaiveDate)>,
    pub(crate) used: Option<i64>,
    pub(crate) step: Option<(i64, NaiveDate)>,
}

pub(crate) fn seen_in(rows: &[Row]) -> Seen {
    let mut seen = Seen::default();
    for row in rows.iter().filter(|row| !row.struck) {
        match row.saw {
            Saw::Gap => seen.gap = seen.gap.max(Some((row.at, row.day))),
            Saw::Used if row.own_work() => {
                seen.used = seen.used.max(Some(row.at));
                if row.recalled() {
                    seen.step = seen.step.max(Some((row.at, row.day)));
                }
            }
            Saw::Used => {}
        }
    }
    seen
}

pub(crate) fn seen(conn: &Connection, moves: &Moves, now_ms: i64) -> BTreeMap<String, Seen> {
    rows(conn, moves, now_ms)
        .into_iter()
        .map(|(item, rows)| (item, seen_in(&rows)))
        .filter(|(_, seen)| *seen != Seen::default())
        .collect()
}

impl Seen {
    pub(crate) fn open_gap(&self, state: &ItemState) -> Option<(i64, NaiveDate)> {
        let (at, day) = self.gap?;
        let later = |other: Option<i64>| other.is_some_and(|other| other > at);
        let right_on_a_later_day = state.last.as_ref().is_some_and(|last| {
            last.day > day && last.mark == "right" && last.help == "none" && !last.looked
        });
        let closed = later(state.last_gap_at)
            || later(state.last_pass_at)
            || right_on_a_later_day
            || self.step.is_some_and(|(_, step)| step > day);
        (!closed).then_some((at, day))
    }

    pub(crate) fn missed_since(&self, state: Option<&ItemState>) -> bool {
        let missed = state
            .filter(|state| state.passes.is_empty())
            .and_then(|state| state.last_gap_at);
        missed.is_some_and(|at| self.step.is_none_or(|(step, _)| step <= at))
    }

    pub(crate) fn gap_since(&self, state: Option<&ItemState>) -> bool {
        let right = state.and_then(|state| {
            state
                .last
                .as_ref()
                .filter(|last| last.mark == "right" && last.help == "none" && !last.looked)
                .map(|last| last.at)
                .max(state.last_pass_at)
        });
        self.gap
            .is_some_and(|(at, _)| self.used.max(right).is_none_or(|since| since <= at))
    }
}

const MAPPED_FROM: &str = "mapped_from_turn";

pub(crate) fn mark_mapped(tx: &Connection, turn_no: i64) -> Result<(), String> {
    tx.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES(?1, ?2)",
        params![MAPPED_FROM, turn_no.to_string()],
    )
    .map(|_| ())
    .map_err(fail)
}

fn mapped_from(conn: &Connection) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1",
        [MAPPED_FROM],
        |r| r.get(0),
    )
    .optional()
    .map_err(fail)
}

pub(crate) fn steps(
    conn: &Connection,
    moves: &Moves,
    now_ms: i64,
    only: Option<&BTreeSet<String>>,
) -> Result<Vec<(String, Event)>, String> {
    let only = only.map(serde_json::to_string).transpose().map_err(fail)?;
    let marked = marked_instead(conn, moves)?;
    let mapped_from = mapped_from(conn)?;
    let mut statement = conn
        .prepare(&format!(
            "SELECT o.item, a.answer_no, o.turn_no, a.at_ms, a.day, t.at_ms
               FROM observations o JOIN answers a ON a.answer_no = o.answer_no
               JOIN turns t ON t.turn_no = o.turn_no
              WHERE o.kind = 'used' AND a.at_ms <= ?1 AND {STRUCK} = 0 AND {ANSWER_STRUCK} = 0
                AND (?2 IS NULL OR o.item IN (SELECT value FROM json_each(?2)))
              ORDER BY o.turn_no, o.observation_no"
        ))
        .map_err(fail)?;
    let found = statement
        .query_map(params![now_ms, only], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    let mut out = Vec::new();
    for (item, answer, turn, at, day, recorded) in found {
        let Some(day) = day_of(&day) else { continue };
        let own_ids = mapped_from.is_none_or(|from| turn < from);
        if marked.contains(&(turn, moves.home(&item)))
            || !super::turn::step_passes(conn, answer, &item, own_ids)?
        {
            continue;
        }
        out.push((
            item,
            Event {
                at,
                recorded,
                turn,
                answer,
                day,
                kind: Kind::Pass,
                new_setting: false,
                step_supplied: false,
                mark: "right".to_owned(),
                help: "none".to_owned(),
                sure: None,
                slip: false,
                looked: false,
                step: true,
            },
        ));
    }
    Ok(out)
}

pub(crate) fn items_on(conn: &Connection, answer_no: i64) -> Result<Vec<String>, String> {
    conn.prepare("SELECT item FROM observations WHERE answer_no = ?1 ORDER BY item")
        .and_then(|mut statement| statement.query_map([answer_no], |r| r.get(0))?.collect())
        .map_err(fail)
}

pub(crate) fn write(
    tx: &Connection,
    turn_no: i64,
    at_ms: i64,
    found: &[super::turn::Noticed],
    answers: &[(Option<String>, i64)],
) -> Result<BTreeSet<String>, String> {
    let answer_of = |one: &super::turn::Noticed| {
        let named = one.named_answer()?;
        match answers {
            [(_, only)] => Some(*only),
            several => several
                .iter()
                .find(|(question, _)| question.as_deref() == Some(named))
                .map(|(_, answer)| *answer),
        }
    };
    let mut written = BTreeSet::new();
    for wanted in ["gap", "used"] {
        for one in found {
            let kind = super::turn::wire(&one.saw);
            if kind != wanted {
                continue;
            }
            let item = one.item.trim();
            let marked: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM answer_items i JOIN answers a ON a.answer_no = i.answer_no
                                    WHERE a.turn_no = ?1 AND i.item = ?2)",
                    params![turn_no, item],
                    |r| r.get(0),
                )
                .map_err(fail)?;
            if marked {
                continue;
            }
            let added = tx
                .execute(
                    "INSERT OR IGNORE INTO observations(turn_no, answer_no, item, kind, text, at_ms)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                    params![turn_no, answer_of(one), item, kind, one.words.trim(), at_ms],
                )
                .map_err(fail)?;
            if added > 0 {
                written.insert(item.to_owned());
            }
        }
    }
    Ok(written)
}

pub(crate) fn strike(
    conn: &mut Connection,
    observation: i64,
    struck: bool,
    now_ms: i64,
) -> Result<String, String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(fail)?;
    let projected = super::state::projections_current(&tx);
    let found: Option<(String, bool)> = tx
        .query_row(
            &format!("SELECT o.item, {STRUCK} FROM observations o WHERE o.observation_no = ?1"),
            [observation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(fail)?;
    let Some((item, already)) = found else {
        return Err(format!("no line {observation} in this record"));
    };
    if already != struck {
        tx.execute(
            "INSERT INTO observation_strikes(observation_no, struck, at_ms) VALUES(?1, ?2, ?3)",
            params![observation, struck, now_ms],
        )
        .map_err(fail)?;
        super::state::refresh(&tx, &BTreeSet::from([item.clone()]), projected)?;
    }
    tx.commit().map_err(fail)?;
    Ok(item)
}

const FORM_STRUCK: &str = "coalesce((SELECT s.struck FROM explained_strikes s
   WHERE s.turn_no = x.turn_no AND s.item = x.item ORDER BY s.strike_no DESC LIMIT 1), 0)";

pub(crate) fn strike_form(
    conn: &mut Connection,
    turn: i64,
    item: &str,
    struck: bool,
    now_ms: i64,
) -> Result<String, String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(fail)?;
    let already: Option<bool> = tx
        .query_row(
            &format!(
                "SELECT {FORM_STRUCK} FROM explained_as x WHERE x.turn_no = ?1 AND x.item = ?2"
            ),
            params![turn, item],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?;
    let Some(already) = already else {
        return Err(format!(
            "no explanation of {item} in turn {turn} of this record"
        ));
    };
    if already != struck {
        tx.execute(
            "INSERT INTO explained_strikes(turn_no, item, struck, at_ms) VALUES(?1, ?2, ?3, ?4)",
            params![turn, item, struck, now_ms],
        )
        .map_err(fail)?;
    }
    tx.commit().map_err(fail)?;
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
          WHERE a.at_ms <= ?1 AND coalesce(a.guess, 0) = 0 AND {ANSWER_STRUCK} = 0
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
