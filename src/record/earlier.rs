use std::collections::BTreeMap;

use rusqlite::{Connection, Row, params};
use serde_json::{Value, json};

use super::store::{self, fail};
use crate::workspace::Workspace;

#[derive(Clone, Debug, PartialEq)]
struct State {
    mark: String,
    marks: Option<f64>,
    help: String,
    cold: bool,
    slow: bool,
    kind: Option<String>,
    no_start: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Older {
    pub(super) answer: String,
    answered_ms: i64,
    question: String,
    paper: Option<String>,
    paper_question: Option<String>,
    label: String,
    out_of: Option<f64>,
    confidence: Option<String>,
    seconds: Option<i64>,
    learner_event: Option<String>,
    observation: Option<String>,
    session: Option<String>,
    state: State,
}

const ATTEMPT_COLUMNS: [(&str, &str); 19] = [
    ("attempt_id", "NULL"),
    ("answered_at_ms", "NULL"),
    ("question", "NULL"),
    ("paper", "NULL"),
    ("paper_question", "NULL"),
    ("label", "NULL"),
    ("mark", "NULL"),
    ("marks", "NULL"),
    ("out_of", "NULL"),
    ("help", "NULL"),
    ("confidence", "NULL"),
    ("cold", "0"),
    ("slow", "0"),
    ("seconds", "NULL"),
    ("problem_kind", "NULL"),
    ("no_start", "0"),
    ("response_event_id", "NULL"),
    ("observation_id", "NULL"),
    ("session_id", "NULL"),
];

pub(super) fn attempts_sql(found: &[String]) -> String {
    let columns = ATTEMPT_COLUMNS
        .iter()
        .map(|(column, absent)| {
            if found.iter().any(|name| name == column) {
                *column
            } else {
                *absent
            }
        })
        .collect::<Vec<_>>();
    format!("SELECT {} FROM attempts", columns.join(", "))
}

pub(super) fn older(r: &Row<'_>) -> rusqlite::Result<Older> {
    Ok(Older {
        answer: r.get(0)?,
        answered_ms: r.get(1)?,
        question: r.get(2)?,
        paper: r.get(3)?,
        paper_question: r.get(4)?,
        label: r.get(5)?,
        out_of: r.get(8)?,
        confidence: r.get(10)?,
        seconds: r.get(13)?,
        learner_event: r.get(16)?,
        observation: r.get(17)?,
        session: r.get(18)?,
        state: State {
            mark: r.get(6)?,
            marks: r.get(7)?,
            help: r.get(9)?,
            cold: r.get(11)?,
            slow: r.get(12)?,
            kind: r.get(14)?,
            no_start: r.get(15)?,
        },
    })
}

impl Older {
    pub(super) fn to_json(&self) -> Value {
        json!([
            self.answer,
            self.answered_ms,
            self.question,
            self.paper,
            self.paper_question,
            self.label,
            self.state.mark,
            self.state.marks,
            self.out_of,
            self.state.help,
            self.confidence,
            self.state.cold,
            self.state.slow,
            self.seconds,
            self.state.kind,
            self.state.no_start,
            self.learner_event,
            self.observation,
            self.session,
        ])
    }
}

const AS_IT_STANDS: &str = "
  FROM earlier_answers a
  LEFT JOIN earlier_corrections c ON c.answer = a.answer
   AND c.correction_no = (SELECT max(d.correction_no) FROM earlier_corrections d WHERE d.answer = a.answer)";

pub(super) fn held(conn: &Connection) -> Result<BTreeMap<String, Older>, String> {
    conn.prepare(&format!(
        "SELECT a.answer, a.answered_ms, a.question, a.paper, a.paper_question, a.label,
                coalesce(c.mark, a.mark), CASE WHEN c.correction_no IS NULL THEN a.marks ELSE c.marks END,
                a.out_of, coalesce(c.help, a.help), a.confidence, coalesce(c.cold, a.cold),
                coalesce(c.slow, a.slow), a.seconds,
                CASE WHEN c.correction_no IS NULL THEN a.kind ELSE c.kind END,
                coalesce(c.no_start, a.no_start), a.learner_event, a.observation, a.session{AS_IT_STANDS}"
    ))
    .and_then(|mut statement| {
        statement
            .query_map([], |r| older(r).map(|row| (row.answer.clone(), row)))?
            .collect()
    })
    .map_err(fail)
}

pub(super) fn keep(tx: &Connection, rows: &[Older], now_ms: i64) -> Result<(), String> {
    let held = held(tx)?;
    for row in rows {
        let state = &row.state;
        match held.get(&row.answer) {
            None => {
                tx.execute(
                    "INSERT INTO earlier_answers(answer, answered_ms, question, paper, paper_question, label,
                            mark, marks, out_of, help, confidence, cold, slow, seconds, kind, no_start,
                            learner_event, observation, session, imported_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
                    params![
                        row.answer,
                        row.answered_ms,
                        row.question,
                        row.paper,
                        row.paper_question,
                        row.label,
                        state.mark,
                        state.marks,
                        row.out_of,
                        state.help,
                        row.confidence,
                        state.cold,
                        state.slow,
                        row.seconds,
                        state.kind,
                        state.no_start,
                        row.learner_event,
                        row.observation,
                        row.session,
                        now_ms
                    ],
                )
                .map_err(fail)?;
            }
            Some(standing) if standing.state != *state => {
                tx.execute(
                    "INSERT INTO earlier_corrections(answer, mark, marks, help, cold, slow, kind, no_start, imported_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        row.answer,
                        state.mark,
                        state.marks,
                        state.help,
                        state.cold,
                        state.slow,
                        state.kind,
                        state.no_start,
                        now_ms
                    ],
                )
                .map_err(fail)?;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

pub(crate) fn read(conn: &Connection) -> Result<Vec<Value>, String> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT a.answer, a.answered_ms, a.question, a.paper, a.paper_question, coalesce(c.mark, a.mark),
                    CASE WHEN c.correction_no IS NULL THEN a.marks ELSE c.marks END, a.out_of,
                    coalesce(c.help, a.help), a.confidence, coalesce(c.cold, a.cold), a.seconds, a.label,
                    a.observation, a.learner_event, a.session,
                    CASE WHEN c.correction_no IS NULL THEN a.kind ELSE c.kind END,
                    coalesce(c.no_start, a.no_start){AS_IT_STANDS}
              WHERE a.learner_event IS NULL
                 OR a.learner_event NOT IN (SELECT learner_event FROM turns WHERE learner_event IS NOT NULL)
              ORDER BY a.answered_ms, a.rowid"
        ))
        .map_err(fail)?;
    statement
        .query_map([], |r| {
            Ok(json!({
                "attempt_id": r.get::<_, String>(0)?,
                "answered_at": crate::attempts::local_time(r.get(1)?),
                "question": r.get::<_, String>(2)?,
                "paper": r.get::<_, Option<String>>(3)?,
                "paper_question": r.get::<_, Option<String>>(4)?,
                "mark": r.get::<_, String>(5)?,
                "marks": r.get::<_, Option<f64>>(6)?,
                "out_of": r.get::<_, Option<f64>>(7)?,
                "help": r.get::<_, String>(8)?,
                "confidence": r.get::<_, Option<String>>(9)?,
                "cold": r.get::<_, bool>(10)?,
                "seconds": r.get::<_, Option<i64>>(11)?,
                "label": r.get::<_, String>(12)?,
                "observation_id": r.get::<_, Option<String>>(13)?,
                "response_event_id": r.get::<_, Option<String>>(14)?,
                "session_id": r.get::<_, Option<String>>(15)?,
                "kind": r.get::<_, Option<String>>(16)?,
                "no_start": r.get::<_, bool>(17)?,
            }))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)
}

pub(crate) fn rows(workspace: &Workspace) -> Result<Vec<Value>, String> {
    match store::open_read(workspace)? {
        Some(conn) => read(&conn),
        None => Ok(Vec::new()),
    }
}
