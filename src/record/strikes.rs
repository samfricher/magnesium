use std::collections::{BTreeMap, BTreeSet};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;

use super::noticed::mapped_from;
use super::rules::{Fix, Given, Met, Past, Verdict};
use super::store::fail;
use super::turn::{ErrorKind, Mark, OpenTask, Posed, SourceState};
use crate::sql::Sql;

const LATEST: &str = "SELECT s.answer_no FROM main.answer_strikes s WHERE s.struck = 1
   AND s.strike_no = (SELECT max(l.strike_no) FROM main.answer_strikes l WHERE l.answer_no = s.answer_no)";

const OF_AN_ANSWER: [&str; 7] = [
    "answers",
    "answer_items",
    "marks",
    "notes",
    "corrections",
    "disputes",
    "answer_checks",
];

const WITHOUT_THEM: &str = "
CREATE TEMP VIEW IF NOT EXISTS tasks AS
SELECT * FROM main.tasks WHERE closed_turn IS NOT turn_no;
CREATE TEMP VIEW IF NOT EXISTS turn_kinds AS
SELECT k.turn_no, k.at_ms,
       CASE WHEN k.message = 'answer' AND NOT EXISTS(SELECT 1 FROM temp.answers a WHERE a.turn_no = k.turn_no)
            THEN 'talk' ELSE k.message END AS message
  FROM main.turn_kinds k;";

pub(super) fn leave_out(conn: &Connection) -> Result<(), String> {
    let hide = || {
        if !conn.value("SELECT EXISTS(SELECT 1 FROM main.answer_strikes)", [])? {
            return Ok(());
        }
        for table in OF_AN_ANSWER {
            conn.execute_batch(&format!(
                "CREATE TEMP VIEW IF NOT EXISTS {table} AS
                 SELECT * FROM main.{table} WHERE answer_no NOT IN ({LATEST})"
            ))?;
        }
        conn.execute_batch(WITHOUT_THEM)
    };
    hide().map_err(fail)
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Sent {
    answers: Vec<SentAnswer>,
    reply: Option<SentReply>,
    correct: Vec<SentFix>,
}

#[derive(Deserialize)]
struct SentAnswer {
    #[serde(rename = "ref")]
    reference: Option<String>,
    items: Vec<SentMark>,
}

#[derive(Deserialize)]
struct SentMark {
    item: String,
    error: Option<ErrorKind>,
}

#[derive(Deserialize)]
struct SentReply {
    task: Option<SentTask>,
}

#[derive(Deserialize)]
struct SentTask {
    #[serde(rename = "ref")]
    reference: String,
    items: Vec<String>,
    posed: Posed,
}

#[derive(Deserialize)]
struct SentFix {
    answer: String,
    item: String,
    mark: Mark,
    error: Option<ErrorKind>,
    source: Option<SourceState>,
}

struct Turn {
    thread: String,
    at_ms: i64,
    marked_ms: i64,
    answers: Vec<i64>,
    tasks: Vec<Set>,
    fixes: Vec<Fix>,
}

struct Set {
    task: i64,
    new: bool,
    items: Vec<String>,
}

struct Answer {
    given: Given,
    question: Option<String>,
    parts: BTreeMap<String, (Mark, Option<ErrorKind>)>,
}

struct Log {
    turns: BTreeMap<i64, Turn>,
    answers: BTreeMap<i64, Answer>,
    tasks: BTreeMap<i64, OpenTask>,
    mapped_from: Option<i64>,
}

#[derive(Default)]
struct World {
    on: BTreeMap<i64, Option<i64>>,
    marks: BTreeMap<(i64, String), Verdict>,
    tasks: BTreeMap<i64, Place>,
}

#[derive(Default, PartialEq)]
struct Place {
    closed: Option<i64>,
    items: BTreeSet<String>,
}

impl Log {
    fn read(conn: &Connection) -> rusqlite::Result<Self> {
        let mut turns = BTreeMap::new();
        for (no, thread, at_ms) in
            conn.rows::<(i64, _, i64)>("SELECT turn_no, thread, at_ms FROM main.turns", [])?
        {
            turns.insert(
                no,
                Turn {
                    thread,
                    at_ms,
                    marked_ms: at_ms,
                    answers: Vec::new(),
                    tasks: Vec::new(),
                    fixes: Vec::new(),
                },
            );
        }
        let mut tasks = BTreeMap::new();
        for (task_no, turn_no, thread, reference, posed) in conn.rows::<(i64, _, _, _, _)>(
            "SELECT task_no, turn_no, thread, ref, posed FROM main.tasks",
            [],
        )? {
            tasks.insert(
                task_no,
                OpenTask {
                    task_no,
                    turn_no,
                    thread,
                    reference,
                    posed,
                },
            );
        }
        let mut ids = BTreeMap::new();
        let mut answers = BTreeMap::new();
        for (no, id, turn, posed, at_ms, kind, test, help, source, guess) in
            conn.rows::<(i64, String, i64, _, _, _, _, _, _, _)>(
                "SELECT answer_no, answer_id, turn_no, coalesce(posed, 'as_source'), at_ms, kind, test, help,
                        source, coalesce(guess, 0) FROM main.answers ORDER BY answer_no",
                [],
            )?
        {
            turns.get_mut(&turn).expect("its turn").answers.push(no);
            ids.insert(id, no);
            answers.insert(
                no,
                Answer {
                    given: Given {
                        turn,
                        task: None,
                        posed,
                        at_ms,
                        kind,
                        test,
                        help,
                        source,
                        guess,
                    },
                    question: None,
                    parts: BTreeMap::new(),
                },
            );
        }
        for (no, item, mark, error) in conn.rows::<(i64, _, _, _)>(
            "SELECT answer_no, item, mark, error FROM main.answer_items",
            [],
        )? {
            let answer = answers.get_mut(&no).expect("its answer");
            answer.parts.insert(item, (mark, error));
        }
        let mut log = Self {
            turns,
            answers,
            tasks,
            mapped_from: mapped_from(conn)?,
        };
        for (turn, at_ms, sent) in conn.rows::<(i64, i64, String)>(
            "SELECT turn_no, at_ms, record_json FROM (
               SELECT turn_no, 0 AS nth, at_ms, record_json FROM main.turns
               UNION ALL SELECT turn_no, amendment_no, at_ms, record_json FROM main.amendments)
              ORDER BY turn_no, nth",
            [],
        )? {
            log.call(
                turn,
                at_ms,
                serde_json::from_str(&sent).unwrap_or_default(),
                &ids,
            );
        }
        Ok(log)
    }

    fn call(&mut self, no: i64, at_ms: i64, sent: Sent, ids: &BTreeMap<String, i64>) {
        let turn = self.turns.get_mut(&no).expect("a call belongs to a turn");
        if !sent.answers.is_empty() {
            turn.marked_ms = at_ms;
        }
        for (answer, sent) in turn.answers.iter().zip(sent.answers) {
            let answer = self.answers.get_mut(answer).expect("its answer");
            answer.question = sent.reference;
            for part in sent.items {
                if let Some((_, error)) = answer.parts.get_mut(part.item.trim()) {
                    *error = part.error;
                }
            }
        }
        if let Some(task) = sent.reply.and_then(|reply| reply.task) {
            let same = |found: &OpenTask| {
                found.is(&turn.thread, task.reference.trim(), task.posed) && found.turn_no <= no
            };
            let taken = |found: &OpenTask| turn.tasks.iter().any(|set| set.task == found.task_no);
            let row = self.tasks.values().rev().find(|found| same(found));
            turn.tasks.extend(row.map(|row| Set {
                task: row.task_no,
                new: row.turn_no == no && !taken(row),
                items: task.items,
            }));
        }
        turn.fixes
            .extend(sent.correct.into_iter().filter_map(|fix| {
                Some(Fix {
                    answer: *ids.get(fix.answer.trim())?,
                    item: fix.item.trim().to_owned(),
                    mark: fix.mark,
                    error: fix.error,
                    source: fix.source,
                    at_ms,
                })
            }));
    }

    fn without(&self, conn: &Connection, struck: &BTreeSet<i64>) -> Result<World, String> {
        let mut past = Past::taught(conn).map_err(fail)?;
        let mut world = World::default();
        let mut open: Vec<&OpenTask> = Vec::new();
        let mut threads = BTreeSet::new();
        for (no, turn) in &self.turns {
            past.own_ids = self.mapped_from.is_none_or(|from| *no < from);
            let at_hand =
                open.iter().rev().copied().find(|task| {
                    task.thread == turn.thread || !threads.contains(turn.thread.as_str())
                });
            let mut closes = false;
            for no in turn.answers.iter().filter(|no| !struck.contains(no)) {
                let answer = &self.answers[no];
                let on = match at_hand {
                    Some(task) if task.takes(conn, answer.question())? => Some(task.task_no),
                    _ => None,
                };
                closes |= on.is_some();
                world.on.insert(*no, on);
                past.give(
                    *no,
                    Given {
                        task: on,
                        ..answer.given.clone()
                    },
                );
                for (item, (mark, said)) in &answer.parts {
                    let verdict = past.mark(*no, item, *mark, *said, turn.marked_ms);
                    past.meet(
                        item,
                        answer.given.turn,
                        answer.given.at_ms,
                        Met::by(answer.given.kind),
                    );
                    world.marks.insert((*no, item.clone()), verdict);
                }
            }
            if let Some(task) = at_hand.filter(|_| closes) {
                world.close(&mut open, *no, |other| other.task_no == task.task_no);
            }
            for set in &turn.tasks {
                let task = &self.tasks[&set.task];
                let same = |other: &&OpenTask| other.is(&task.thread, &task.reference, task.posed);
                let again = open.iter().rev().copied().find(same);
                if again.is_none() {
                    world.close(&mut open, *no, |other| other.thread == task.thread);
                    world.tasks.entry(set.task).or_default().closed = None;
                    threads.insert(task.thread.as_str());
                    open.push(task);
                } else if set.new {
                    world.tasks.entry(set.task).or_default().closed = Some(*no);
                }
                let root = again.unwrap_or(task).task_no;
                for item in &set.items {
                    let place = world.tasks.entry(root).or_default();
                    if place.items.insert(item.clone()) || again.is_none() {
                        past.meet(item, *no, turn.at_ms, Met::Asked(root));
                    }
                }
            }
            let fixes: Vec<Fix> = turn
                .fixes
                .iter()
                .filter(|fix| past.has(fix.answer, &fix.item))
                .cloned()
                .collect();
            for (fix, verdict) in past.correct(&fixes) {
                world.marks.insert((fix.answer, fix.item), verdict);
            }
        }
        Ok(world)
    }
}

impl Answer {
    fn question(&self) -> Option<&str> {
        self.question
            .as_deref()
            .map(str::trim)
            .filter(|question| !question.is_empty())
    }
}

impl World {
    fn close(&mut self, open: &mut Vec<&OpenTask>, turn: i64, done: impl Fn(&OpenTask) -> bool) {
        for task in open.extract_if(.., |task| done(task)) {
            self.tasks.entry(task.task_no).or_default().closed = Some(turn);
        }
    }

    fn replace(&self, was: &Self, log: &Log, conn: &Connection) -> rusqlite::Result<()> {
        for (key @ (answer, item), verdict) in &self.marks {
            if was.marks.get(key) == Some(verdict) {
                continue;
            }
            let correction: Option<i64> = conn.value(
                "SELECT max(correction_no) FROM main.corrections WHERE answer_no = ?1 AND item = ?2",
                params![answer, item],
            )?;
            let row = match correction {
                Some(_) => {
                    "main.corrections SET outcome = ?3, why = ?4, error = ?5 WHERE correction_no = ?6 AND"
                }
                None => {
                    "main.answer_items SET outcome = ?3, why = ?4, error = ?5 WHERE ?6 IS NULL AND"
                }
            };
            conn.execute(
                &format!("UPDATE {row} answer_no = ?1 AND item = ?2"),
                params![
                    answer,
                    item,
                    verdict.outcome,
                    verdict.why,
                    verdict.error,
                    correction
                ],
            )?;
        }
        for (answer, on) in &self.on {
            if was.on.get(answer) != Some(on) {
                let reference = log.answers[answer]
                    .question()
                    .or_else(|| Some(log.tasks.get(on.as_ref()?)?.reference.as_str()));
                conn.execute(
                    "UPDATE main.answers SET task_no = ?2, ref = ?3 WHERE answer_no = ?1",
                    params![answer, on, reference],
                )?;
            }
        }
        for (task, place) in &self.tasks {
            if was.tasks.get(task) == Some(place) {
                continue;
            }
            conn.execute(
                "UPDATE main.tasks SET closed_turn = ?2 WHERE task_no = ?1",
                params![task, place.closed],
            )?;
            conn.execute("DELETE FROM main.task_items WHERE task_no = ?1", [task])?;
            for item in &place.items {
                conn.execute(
                    "INSERT INTO main.task_items(task_no, item) VALUES(?1, ?2)",
                    params![task, item],
                )?;
            }
        }
        Ok(())
    }
}

fn struck_now(conn: &Connection) -> Result<BTreeSet<i64>, String> {
    let struck = conn.values(LATEST, []).map_err(fail)?;
    Ok(struck.into_iter().collect())
}

pub(crate) fn strike(
    conn: &mut Connection,
    answer: &str,
    struck: bool,
    now_ms: i64,
) -> Result<bool, String> {
    let answer = answer.trim();
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    let (no,) = tx
        .row::<(i64,)>(
            "SELECT answer_no FROM main.answers WHERE answer_id = ?1",
            [answer],
        )
        .map_err(fail)?
        .ok_or_else(|| format!("record: no answer {answer} to strike"))?;
    let before = struck_now(&tx)?;
    if before.contains(&no) == struck {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO main.answer_strikes(answer_no, struck, at_ms) VALUES(?1, ?2, ?3)",
        params![no, struck, now_ms],
    )
    .map_err(fail)?;
    let log = Log::read(&tx).map_err(fail)?;
    let was = log.without(&tx, &before)?;
    let now = log.without(&tx, &struck_now(&tx)?)?;
    let written_once = |on| tx.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, on);
    written_once(false).map_err(fail)?;
    let replaced = now.replace(&was, &log, &tx);
    written_once(true).map_err(fail)?;
    replaced.map_err(fail)?;
    leave_out(&tx)?;
    tx.commit().map_err(fail)?;
    Ok(true)
}

pub(super) struct StruckRow {
    pub(super) answer: String,
    pub(super) item: String,
    pub(super) at_ms: i64,
    pub(super) day: String,
    pub(super) test: Option<String>,
    pub(super) reference: Option<String>,
    pub(super) help: String,
    pub(super) confidence: Option<String>,
    pub(super) source: Option<String>,
    pub(super) mark: String,
}

pub(super) fn struck(conn: &Connection) -> Result<Vec<StruckRow>, String> {
    let rows = conn.rows(
        &format!(
            "SELECT a.answer_id, m.item, a.at_ms, a.day, CASE a.kind WHEN 'test' THEN coalesce(a.test, '') END,
                    a.ref, a.help, a.confidence, m.source, m.mark
               FROM main.answers a JOIN main.marks m ON m.answer_no = a.answer_no
              WHERE a.answer_no IN ({LATEST})
              ORDER BY a.at_ms, a.answer_no, m.item"
        ),
        [],
    );
    Ok(rows
        .map_err(fail)?
        .into_iter()
        .map(
            |(answer, item, at_ms, day, test, reference, help, confidence, source, mark)| {
                StruckRow {
                    answer,
                    item,
                    at_ms,
                    day,
                    test,
                    reference,
                    help,
                    confidence,
                    source,
                    mark,
                }
            },
        )
        .collect())
}

pub(super) fn news(conn: &Connection, thread: &str) -> Option<String> {
    let latest = |until: &str| {
        format!(
            "coalesce((SELECT s.struck FROM main.answer_strikes s
                        WHERE s.answer_no = a.answer_no {until} ORDER BY s.strike_no DESC LIMIT 1), 0)"
        )
    };
    let sql = format!(
        "SELECT a.answer_id || ' on ' || coalesce(a.ref || ', ', '') ||
                (SELECT group_concat(i.item || ' ' || i.mark, ', ') FROM main.marks i WHERE i.answer_no = a.answer_no)
           FROM main.answers a JOIN turns t ON t.turn_no = a.turn_no
          WHERE t.thread = ?1 AND {} = ?2 AND {} <> ?2 ORDER BY a.answer_no",
        latest(""),
        latest("AND s.at_ms <= (SELECT max(at_ms) FROM turns WHERE thread = ?1)")
    );
    let list = |struck: bool| conn.values::<String>(&sql, params![thread, struck]).ok();
    let mut said = String::new();
    let struck = list(true)?;
    if !struck.is_empty() {
        said.push_str(&format!(
            " The learner says these marks were no answer, and they count for nothing: {}.",
            struck.join("; ")
        ));
    }
    let back = list(false)?;
    if !back.is_empty() {
        said.push_str(&format!(
            " The learner put these marks back: {}.",
            back.join("; ")
        ));
    }
    (!said.is_empty()).then_some(said)
}

#[cfg(test)]
mod tests;
