use std::collections::{BTreeMap, BTreeSet};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;

use super::book::{self, Answer, Book, NO_MAP, Task};
use super::rules::{FOREVER, Fix, Given, Met, Past, Verdict};
use super::store::fail;
use super::turn::{ErrorKind, Mark, Posed, SourceState};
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
SELECT * FROM main.tasks WHERE closed_turn IS NULL OR closed_turn >= turn_no;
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

#[derive(Default, Deserialize)]
#[serde(default)]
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
    mark: Mark,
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

#[derive(Default)]
struct Calls {
    marked_ms: i64,
    answers: Vec<(i64, SentAnswer)>,
    tasks: Vec<Set>,
    fixes: Vec<Fix>,
}

struct Set {
    task: i64,
    new: bool,
    items: Vec<String>,
}

struct Log<'a> {
    book: Book<'a>,
    calls: BTreeMap<i64, Calls>,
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

impl SentAnswer {
    fn question(&self) -> Option<&str> {
        let question = self.reference.as_deref().map(str::trim);
        question.filter(|question| !question.is_empty())
    }
}

impl<'a> Log<'a> {
    fn read(conn: &'a Connection) -> rusqlite::Result<Self> {
        let mut log = Self {
            book: Book::read(conn, "main.", &NO_MAP, FOREVER)?,
            calls: BTreeMap::new(),
        };
        for (turn, at_ms, sent) in conn.rows::<(i64, i64, String)>(
            "SELECT turn_no, at_ms, record_json FROM (
               SELECT turn_no, 0 AS nth, at_ms, record_json FROM main.turns
               UNION ALL SELECT turn_no, amendment_no, at_ms, record_json FROM main.amendments)
              ORDER BY turn_no, nth",
            [],
        )? {
            log.call(turn, at_ms, serde_json::from_str(&sent).unwrap_or_default());
        }
        Ok(log)
    }

    fn call(&mut self, no: i64, at_ms: i64, sent: Sent) {
        let Book { tasks, answers, .. } = &self.book;
        let thread = &self.book.turn(no).thread;
        let calls = self.calls.entry(no).or_default();
        if !sent.answers.is_empty() {
            calls.marked_ms = at_ms;
            let own = answers.iter().filter(|answer| answer.turn == no);
            calls.answers = own.map(|answer| answer.no).zip(sent.answers).collect();
        }
        if let Some(task) = sent.reply.and_then(|reply| reply.task) {
            let same = |found: &&Task| {
                found.is(thread, task.reference.trim(), task.posed) && found.turn <= no
            };
            let taken = |found: &Task| calls.tasks.iter().any(|set| set.task == found.no);
            let row = tasks
                .iter()
                .rfind(same)
                .map(|row| (row.no, row.turn == no && !taken(row)));
            calls.tasks.extend(row.map(|(task_no, new)| Set {
                task: task_no,
                new,
                items: task.items,
            }));
        }
        calls
            .fixes
            .extend(sent.correct.into_iter().filter_map(|fix| {
                let answer = answers
                    .iter()
                    .find(|answer| answer.id == fix.answer.trim())?;
                Some(Fix {
                    answer: answer.no,
                    item: fix.item.trim().to_owned(),
                    mark: fix.mark,
                    error: fix.error,
                    source: fix.source,
                    at_ms,
                })
            }));
    }

    fn without(&self, conn: &Connection, struck: &BTreeSet<i64>) -> Result<World, String> {
        let book = &self.book;
        let mut past = Past::taught(book);
        let mut world = World::default();
        let mut open: Vec<&Task> = Vec::new();
        let mut threads = BTreeSet::new();
        for (no, calls) in &self.calls {
            let turn = book.turn(*no);
            past.own_ids = book.mapped_from.is_none_or(|from| *no < from);
            let at_hand =
                open.iter().rev().copied().find(|task| {
                    task.thread == turn.thread || !threads.contains(turn.thread.as_str())
                });
            let mut closes = false;
            for (no, sent) in calls.answers.iter().filter(|(no, _)| !struck.contains(no)) {
                let answer = book.answer(*no).expect("it was read with the log");
                let on = match at_hand {
                    Some(task) if task.takes(conn, sent.question())? => Some(task.no),
                    _ => None,
                };
                closes |= on.is_some();
                world.on.insert(*no, on);
                past.give(
                    *no,
                    Given {
                        task: on,
                        ..Given::of(answer)
                    },
                );
                for part in &sent.items {
                    let verdict =
                        past.mark(*no, &part.item, part.mark, part.error, calls.marked_ms);
                    past.meet(&part.item, answer.turn, answer.at, Met::by(answer.kind));
                    world.marks.insert((*no, part.item.clone()), verdict);
                }
            }
            if let Some(task) = at_hand.filter(|_| closes) {
                world.close(&mut open, *no, |other| other.no == task.no);
            }
            for set in &calls.tasks {
                let task = book.task(Some(set.task)).expect("it was read with the log");
                let same = |other: &&Task| other.is(&task.thread, &task.reference, task.posed);
                let again = open.iter().rev().copied().find(same);
                if let Some(before) = again.filter(|_| set.new) {
                    world.tasks.entry(set.task).or_default().closed = Some(before.turn);
                } else if again.is_none() {
                    world.close(&mut open, *no, |other| other.thread == task.thread);
                    world.tasks.entry(set.task).or_default().closed = None;
                    threads.insert(task.thread.as_str());
                    open.push(task);
                }
                let root = again.unwrap_or(task);
                let posed_at = book.turn(root.turn).at;
                for item in &set.items {
                    let place = world.tasks.entry(root.no).or_default();
                    if place.items.insert(item.clone()) || again.is_none() {
                        past.meet(item, *no, posed_at, Met::Asked(root.no));
                    }
                }
            }
            let mut fixes = calls.fixes.clone();
            fixes.retain(|fix| past.has(fix.answer, &fix.item));
            for (fix, verdict) in past.correct(&fixes) {
                world.marks.insert((fix.answer, fix.item), verdict);
            }
        }
        Ok(world)
    }
}

impl World {
    fn close(&mut self, open: &mut Vec<&Task>, turn: i64, done: impl Fn(&Task) -> bool) {
        for task in open.extract_if(.., |task| done(task)) {
            self.tasks.entry(task.no).or_default().closed = Some(turn);
        }
    }

    fn replace(&self, was: &Self, log: &Log, conn: &Connection) -> rusqlite::Result<()> {
        for (key @ (answer, item), verdict) in &self.marks {
            if was.marks.get(key) == Some(verdict) {
                continue;
            }
            let Verdict {
                outcome,
                why,
                error,
                ..
            } = verdict;
            let latest = conn.execute(
                "UPDATE main.corrections SET outcome = ?3, why = ?4, error = ?5
                  WHERE correction_no = (SELECT max(correction_no) FROM main.corrections
                                          WHERE answer_no = ?1 AND item = ?2)",
                params![answer, item, outcome, why, error],
            )?;
            if latest == 0 {
                conn.execute(
                    "UPDATE main.answer_items SET outcome = ?3, why = ?4, error = ?5
                      WHERE answer_no = ?1 AND item = ?2",
                    params![answer, item, outcome, why, error],
                )?;
            }
        }
        for (answer, sent) in log.calls.values().flat_map(|calls| &calls.answers) {
            let Some(on) = self
                .on
                .get(answer)
                .filter(|on| was.on.get(answer) != Some(on))
            else {
                continue;
            };
            let task = log.book.task(*on).map(|task| task.reference.as_str());
            conn.execute(
                "UPDATE main.answers SET task_no = ?2, ref = ?3 WHERE answer_no = ?1",
                params![answer, on, sent.question().or(task)],
            )?;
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

pub(super) fn struck(conn: &Connection) -> rusqlite::Result<Vec<Answer>> {
    book::answers(conn, "main.", &format!("a.answer_no IN ({LATEST})"))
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
