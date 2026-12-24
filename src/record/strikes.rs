use std::collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry};

use serde::Deserialize;
use serde_json::Value;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::store::fail;
use super::turn::{
    self, AnswerKind, AnswerRecord, ErrorKind, Help, Mark, OpenTask, Posed, Posing, SourceState,
    unwire, wire,
};
use crate::sql::Sql;
use crate::study_day::{Rollover, pass_wait};

type Struck = BTreeSet<i64>;
type Marked = (i64, String);

struct Strike {
    answer: i64,
    struck: bool,
    at_ms: i64,
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    conn.prepare(sql)
        .and_then(|mut statement| statement.query_map([], map)?.collect())
        .map_err(fail)
}

fn strikes(conn: &Connection) -> Result<Vec<Strike>, String> {
    rows(
        conn,
        "SELECT answer_no, struck, at_ms FROM main.answer_strikes ORDER BY strike_no",
        |r| {
            Ok(Strike {
                answer: r.get(0)?,
                struck: r.get(1)?,
                at_ms: r.get(2)?,
            })
        },
    )
}

fn standing(strikes: &[Strike], until_ms: i64) -> Struck {
    let mut struck = Struck::new();
    for strike in strikes.iter().filter(|s| s.at_ms <= until_ms) {
        if strike.struck {
            struck.insert(strike.answer);
        } else {
            struck.remove(&strike.answer);
        }
    }
    struck
}

#[derive(Deserialize)]
struct Sent {
    #[serde(default)]
    reply: Option<SentReply>,
    #[serde(default)]
    correct: Vec<SentFix>,
}

#[derive(Deserialize)]
struct SentReply {
    #[serde(default)]
    task: Option<SentTask>,
}

#[derive(Deserialize)]
struct SentTask {
    #[serde(rename = "ref")]
    reference: String,
    #[serde(default)]
    items: Vec<String>,
    posed: Posed,
}

#[derive(Deserialize)]
struct SentFix {
    answer: String,
    item: String,
    #[serde(default)]
    error: Option<ErrorKind>,
}

struct Part {
    item: String,
    mark: Mark,
    said: Option<ErrorKind>,
}

struct Given {
    no: i64,
    turn: i64,
    task: Option<i64>,
    question: Option<String>,
    posed: Posed,
    at_ms: i64,
    record: AnswerRecord,
    parts: Vec<Part>,
}

struct Fix {
    answer: i64,
    follows: bool,
    at_ms: i64,
    part: Part,
    source: Option<SourceState>,
}

#[derive(Default)]
struct Turn {
    thread: String,
    at_ms: i64,
    marked_ms: i64,
    touched: Vec<(String, String)>,
    answers: Vec<i64>,
    tasks: Vec<i64>,
    asked: Vec<Ask>,
    fixes: Vec<Fix>,
}

struct Ask {
    task: i64,
    own: bool,
    items: BTreeSet<String>,
}

struct Set {
    turn: i64,
    thread: String,
    reference: String,
    posed: Posed,
    closed: Option<i64>,
}

struct Log {
    turns: BTreeMap<i64, Turn>,
    answers: BTreeMap<i64, Given>,
    tasks: BTreeMap<i64, Set>,
}

fn said(error: Option<String>, why: &str) -> Result<Option<ErrorKind>, String> {
    if why.ends_with(turn::SECOND_SLIP) {
        return Ok(Some(ErrorKind::Slip));
    }
    error.as_deref().map(unwire).transpose()
}

impl Log {
    fn read(conn: &Connection) -> Result<Self, String> {
        let mut turns: BTreeMap<i64, Turn> =
            rows(conn, "SELECT turn_no, thread, at_ms FROM main.turns", |r| {
                Ok((
                    r.get(0)?,
                    Turn {
                        thread: r.get(1)?,
                        at_ms: r.get(2)?,
                        marked_ms: r.get(2)?,
                        ..Turn::default()
                    },
                ))
            })?
            .into_iter()
            .collect();
        for (turn, at_ms) in rows(
            conn,
            "SELECT turn_no, at_ms FROM main.amendments WHERE json_array_length(record_json, '$.answers') > 0",
            |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)),
        )? {
            turns.entry(turn).or_default().marked_ms = at_ms;
        }
        for (turn, item, how) in rows(
            conn,
            "SELECT turn_no, item, how FROM main.touches ORDER BY turn_no, item, how",
            |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?)),
        )? {
            turns.entry(turn).or_default().touched.push((item, how));
        }
        let mut tasks: BTreeMap<i64, Set> = BTreeMap::new();
        for (task, turn, thread, reference, posed, closed) in rows(
            conn,
            "SELECT task_no, turn_no, thread, ref, posed, closed_turn FROM main.tasks ORDER BY task_no",
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, String>(4)?,
                    r.get(5)?,
                ))
            },
        )? {
            turns.entry(turn).or_default().tasks.push(task);
            tasks.insert(
                task,
                Set {
                    turn,
                    thread,
                    reference,
                    posed: unwire(&posed)?,
                    closed,
                },
            );
        }
        let mut held: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
        for (task, item) in rows(conn, "SELECT task_no, item FROM main.task_items", |r| {
            Ok((r.get::<_, i64>(0)?, r.get(1)?))
        })? {
            held.entry(task).or_default().insert(item);
        }
        let mut asked_for: BTreeMap<i64, Vec<SentFix>> = BTreeMap::new();
        for (turn, text) in rows(
            conn,
            "SELECT turn_no, record_json FROM (
               SELECT turn_no, 0 AS nth, record_json FROM main.turns
               UNION ALL SELECT turn_no, amendment_no, record_json FROM main.amendments)
              WHERE json_extract(record_json, '$.reply.task.ref') IS NOT NULL
                 OR json_array_length(record_json, '$.correct') > 0
              ORDER BY turn_no, nth",
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )? {
            let Ok(sent) = serde_json::from_str::<Sent>(&text) else {
                continue;
            };
            if !sent.correct.is_empty() {
                asked_for.entry(turn).or_default().extend(sent.correct);
            }
            let Some(task) = sent.reply.and_then(|reply| reply.task) else {
                continue;
            };
            let at = turns.entry(turn).or_default();
            let reference = task.reference.trim();
            let same = |row: &i64| {
                let set = &tasks[row];
                set.thread == at.thread && set.reference == reference && set.posed == task.posed
            };
            let asked = |row: &i64| at.asked.iter().any(|ask: &Ask| ask.task == *row);
            let own = at
                .tasks
                .iter()
                .find(|row| same(row) && !asked(row))
                .copied();
            let earlier = || {
                tasks
                    .keys()
                    .rev()
                    .find(|row| tasks[row].turn <= turn && same(row))
                    .copied()
            };
            let Some(row) = own.or_else(earlier) else {
                continue;
            };
            if let Some(left) = held.get_mut(&row) {
                left.retain(|item| !task.items.contains(item));
            }
            at.asked.push(Ask {
                task: row,
                own: own.is_some(),
                items: task.items.into_iter().collect(),
            });
        }
        for turn in turns.values_mut() {
            for task in std::mem::take(&mut turn.tasks) {
                let left = held.remove(&task).unwrap_or_default();
                match turn
                    .asked
                    .iter_mut()
                    .find(|ask| ask.own && ask.task == task)
                {
                    Some(ask) => ask.items.extend(left),
                    None => turn.asked.push(Ask {
                        task,
                        own: true,
                        items: left,
                    }),
                }
            }
        }
        let called = called_slips(conn)?;
        let mut answers: BTreeMap<i64, Given> = BTreeMap::new();
        for (given, kind, posed, help, source) in rows(
            conn,
            "SELECT answer_no, turn_no, task_no, ref, at_ms, test, coalesce(guess, 0), kind,
                    coalesce(posed, 'as_source'), help, source FROM main.answers ORDER BY answer_no",
            |r| {
                Ok((
                    Given {
                        no: r.get(0)?,
                        turn: r.get(1)?,
                        task: r.get(2)?,
                        question: r.get(3)?,
                        posed: Posed::AsSource,
                        at_ms: r.get(4)?,
                        record: AnswerRecord {
                            reference: None,
                            items: Vec::new(),
                            help: Help::None,
                            confidence: None,
                            source: None,
                            kind: AnswerKind::Practice,
                            test: r.get(5)?,
                            sat_on: None,
                            posed: None,
                            guess: r.get(6)?,
                            expr: None,
                        },
                        parts: Vec::new(),
                    },
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, Option<String>>(10)?,
                ))
            },
        )? {
            turns.entry(given.turn).or_default().answers.push(given.no);
            answers.insert(
                given.no,
                Given {
                    posed: unwire(&posed)?,
                    record: AnswerRecord {
                        kind: unwire(&kind)?,
                        help: unwire(&help)?,
                        source: source.as_deref().map(unwire).transpose()?,
                        ..given.record
                    },
                    ..given
                },
            );
        }
        for (answer, item, mark, error, why) in rows(
            conn,
            "SELECT answer_no, item, mark, error, why FROM main.answer_items ORDER BY rowid",
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )? {
            let slip = called.contains(&(answer, item.clone()));
            let part = Part {
                item,
                mark: unwire(&mark)?,
                said: if slip {
                    Some(ErrorKind::Slip)
                } else {
                    said(error, &why)?
                },
            };
            if let Some(given) = answers.get_mut(&answer) {
                given.parts.push(part);
            }
        }
        for (turn, answer, at_ms, item, mark, error, why, source, id) in rows(
            conn,
            "SELECT c.turn_no, c.answer_no, c.at_ms, c.item, c.mark, c.error, c.why, c.source, a.answer_id
               FROM main.corrections c JOIN main.answers a ON a.answer_no = c.answer_no
              ORDER BY c.correction_no",
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                ))
            },
        )? {
            let known = asked_for.contains_key(&turn);
            let sent = asked_for.get_mut(&turn).and_then(|sent| {
                let at = sent
                    .iter()
                    .position(|fix| fix.answer.trim() == id && fix.item.trim() == item)?;
                Some(sent.remove(at).error)
            });
            turns.entry(turn).or_default().fixes.push(Fix {
                answer,
                follows: known && sent.is_none(),
                at_ms,
                part: Part {
                    item,
                    mark: unwire(&mark)?,
                    said: match sent {
                        Some(error) => error,
                        None => said(error, &why)?,
                    },
                },
                source: source.as_deref().map(unwire).transpose()?,
            });
        }
        Ok(Self {
            turns,
            answers,
            tasks,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Decided {
    mark: Mark,
    outcome: &'static str,
    why: String,
    error: Option<ErrorKind>,
}

#[derive(Default)]
struct World {
    first: BTreeMap<Marked, Decided>,
    last: BTreeMap<Marked, Decided>,
    on: BTreeMap<i64, Option<i64>>,
    closed: BTreeMap<i64, Option<i64>>,
    again: BTreeMap<i64, i64>,
    reopened: BTreeSet<i64>,
}

struct Shown {
    turn: i64,
    at_ms: i64,
    task: Option<i64>,
}

type Turns = BTreeMap<(i64, i64), (bool, bool)>;

#[derive(Default)]
struct Seen<'a> {
    shown: BTreeMap<&'a str, Vec<Shown>>,
    answered: BTreeMap<&'a str, i64>,
    marks: BTreeMap<&'a str, Turns>,
}

impl<'a> Seen<'a> {
    fn show(&mut self, item: &'a str, turn: i64, at_ms: i64, task: Option<i64>) {
        self.shown
            .entry(item)
            .or_default()
            .push(Shown { turn, at_ms, task });
    }

    fn last_shown(&self, item: &str, before: i64, except: Option<i64>) -> Option<i64> {
        self.shown
            .get(item)?
            .iter()
            .filter(|s| s.turn < before && (s.task.is_none() || s.task != except))
            .map(|s| s.at_ms)
            .max()
    }

    fn second_slip(&self, item: &str, before: (i64, i64)) -> bool {
        self.marks.get(item).is_some_and(|marks| {
            marks
                .range(..before)
                .fold(false, |open, (_, (pass, slip))| !pass && (open || *slip))
        })
    }

    fn kind(
        &self,
        item: &str,
        at: (i64, i64),
        mark: Mark,
        record: &AnswerRecord,
        said: Option<ErrorKind>,
    ) -> Option<ErrorKind> {
        if record.guess || mark == Mark::Right {
            return None;
        }
        if said != Some(ErrorKind::Slip) || record.help != Help::None {
            return said;
        }
        Some(if self.second_slip(item, at) {
            ErrorKind::Gap
        } else {
            ErrorKind::Slip
        })
    }

    fn keep(&mut self, item: &'a str, at: (i64, i64), record: &AnswerRecord, decided: &Decided) {
        let mark = decided.mark;
        let pass = if record.kind == AnswerKind::Test {
            mark == Mark::Right
        } else {
            decided.outcome == "pass"
        };
        let slip = mark != Mark::Right
            && record.help == Help::None
            && decided.error == Some(ErrorKind::Slip);
        self.marks.entry(item).or_default().insert(at, (pass, slip));
    }
}

impl Log {
    fn beside(
        &self,
        seen: &Seen<'_>,
        own_ids: bool,
        item: &str,
        on: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let posed = self.tasks.get(&on.filter(|_| own_ids)?)?.turn;
        let turn = self.turns.get(&posed)?;
        let (other, how) = turn.touched.iter().find(|(other, _)| other != item)?;
        let met = seen
            .shown
            .get(item)
            .is_some_and(|shown| shown.iter().any(|s| s.turn < posed))
            || seen.answered.get(item).is_some_and(|first| *first <= posed);
        (!met && !pass_wait(Some(turn.at_ms), now_ms, Rollover::current()).is_open())
            .then(|| turn::first_named(turn.at_ms, how, other))
    }

    fn correct<'a>(
        &'a self,
        turn: &'a Turn,
        struck: &Struck,
        own_ids: bool,
        sources: &mut BTreeMap<i64, SourceState>,
        seen: &mut Seen<'a>,
        world: &mut World,
    ) {
        let before = sources.clone();
        let mut whole: BTreeMap<i64, i64> = BTreeMap::new();
        let mut fixed: BTreeSet<(i64, &str)> = BTreeSet::new();
        let sent: Vec<&Fix> = turn
            .fixes
            .iter()
            .filter(|fix| !fix.follows && !struck.contains(&fix.answer))
            .filter(|fix| self.answers.contains_key(&fix.answer))
            .collect();
        for fix in &sent {
            if let Some(source) = fix.source {
                sources.insert(fix.answer, source);
                whole.insert(fix.answer, fix.at_ms);
            }
            fixed.insert((fix.answer, &fix.part.item));
        }
        let decide_again = |answer: i64,
                            item: &str,
                            mark: Mark,
                            said: Option<ErrorKind>,
                            now_ms: i64,
                            sources: &BTreeMap<i64, SourceState>,
                            seen: &Seen<'_>,
                            world: &World| {
            let given = &self.answers[&answer];
            let record = AnswerRecord {
                source: sources.get(&answer).copied().or(given.record.source),
                ..given.record.clone()
            };
            let on = world.on.get(&answer).copied().flatten();
            let posing = Posing {
                posed: given.posed,
                shown: seen.last_shown(item, given.turn, on),
                beside: self.beside(seen, own_ids, item, on, given.at_ms),
                at_ms: given.at_ms,
                now_ms,
            };
            let said = said.or_else(|| {
                world
                    .last
                    .get(&(answer, item.to_owned()))
                    .filter(|last| last.mark == mark)
                    .and_then(|last| last.error)
            });
            let error = seen.kind(item, (given.at_ms, answer), mark, &record, said);
            decided(mark, said, &record, &posing, error)
        };
        let mut follow = Vec::new();
        for (answer, now_ms) in whole {
            for part in &self.answers[&answer].parts {
                let right = world
                    .last
                    .get(&(answer, part.item.clone()))
                    .is_some_and(|last| last.mark == Mark::Right);
                if !right || fixed.contains(&(answer, part.item.as_str())) {
                    continue;
                }
                let [was, now] = [&before, &*sources].map(|sources| {
                    decide_again(
                        answer,
                        &part.item,
                        Mark::Right,
                        None,
                        now_ms,
                        sources,
                        seen,
                        world,
                    )
                });
                if was.why != now.why {
                    follow.push((answer, &part.item, now));
                }
            }
        }
        for fix in sent {
            let decided = decide_again(
                fix.answer,
                &fix.part.item,
                fix.part.mark,
                fix.part.said,
                fix.at_ms,
                sources,
                seen,
                world,
            );
            self.settle(fix.answer, &fix.part.item, decided, seen, world);
        }
        for (answer, item, decided) in follow {
            self.settle(answer, item, decided, seen, world);
        }
    }

    fn settle<'a>(
        &self,
        answer: i64,
        item: &'a str,
        decided: Decided,
        seen: &mut Seen<'a>,
        world: &mut World,
    ) {
        let given = &self.answers[&answer];
        seen.keep(item, (given.at_ms, answer), &given.record, &decided);
        world.last.insert((answer, item.to_owned()), decided);
    }

    fn without(&self, conn: &Connection, own_ids: bool, struck: &Struck) -> Result<World, String> {
        let mut world = World::default();
        let mut seen = Seen::default();
        let mut open: Vec<i64> = Vec::new();
        let mut threads: BTreeSet<&str> = BTreeSet::new();
        let mut sources: BTreeMap<i64, SourceState> = BTreeMap::new();
        for (no, turn) in &self.turns {
            let at_hand = open.iter().rev().copied().find(|task| {
                !threads.contains(turn.thread.as_str()) || self.tasks[task].thread == turn.thread
            });
            let mut answered = false;
            for given in turn
                .answers
                .iter()
                .filter(|answer| !struck.contains(answer))
                .filter_map(|answer| self.answers.get(answer))
            {
                let on = match at_hand {
                    Some(task)
                        if OpenTask::of(
                            task,
                            self.tasks[&task].turn,
                            &self.tasks[&task].reference,
                            self.tasks[&task].posed,
                        )
                        .takes(conn, given.question.as_deref())? =>
                    {
                        Some(task)
                    }
                    _ => None,
                };
                answered |= on.is_some();
                world.on.insert(given.no, on);
                let at = (given.at_ms, given.no);
                for part in &given.parts {
                    let posing = Posing {
                        posed: given.posed,
                        shown: seen.last_shown(&part.item, *no, on),
                        beside: self.beside(&seen, own_ids, &part.item, on, given.at_ms),
                        at_ms: given.at_ms,
                        now_ms: turn.marked_ms,
                    };
                    let error = seen.kind(&part.item, at, part.mark, &given.record, part.said);
                    let decided = decided(part.mark, part.said, &given.record, &posing, error);
                    seen.keep(&part.item, at, &given.record, &decided);
                    world
                        .first
                        .insert((given.no, part.item.clone()), decided.clone());
                    world.last.insert((given.no, part.item.clone()), decided);
                }
                for part in &given.parts {
                    seen.answered.entry(&part.item).or_insert(*no);
                    if given.record.kind == AnswerKind::Practice {
                        seen.show(&part.item, *no, given.at_ms, None);
                    }
                }
            }
            if let Some(task) = at_hand.filter(|_| answered) {
                world.closed.insert(task, Some(*no));
                open.retain(|other| *other != task);
            }
            for (item, _) in &turn.touched {
                seen.show(item, *no, turn.at_ms, None);
            }
            for ask in &turn.asked {
                let set = &self.tasks[&ask.task];
                let again = open.iter().rev().copied().find(|other| {
                    let other = &self.tasks[other];
                    other.thread == set.thread
                        && other.reference == set.reference
                        && other.posed == set.posed
                });
                let root = again.unwrap_or(ask.task);
                if again.is_some() {
                    if ask.own {
                        world.again.insert(ask.task, root);
                    }
                } else {
                    open.retain(|other| {
                        let stays = self.tasks[other].thread != set.thread;
                        if !stays {
                            world.closed.insert(*other, Some(*no));
                        }
                        stays
                    });
                    if !ask.own {
                        world.reopened.insert(root);
                    }
                    open.push(root);
                    threads.insert(set.thread.as_str());
                    world.closed.insert(root, None);
                }
                let posed = self.tasks[&root].turn;
                let posed_ms = self.turns[&posed].at_ms;
                for item in &ask.items {
                    seen.show(item, posed, posed_ms, Some(root));
                }
            }
            self.correct(turn, struck, own_ids, &mut sources, &mut seen, &mut world);
        }
        Ok(world)
    }
}

fn decided(
    mark: Mark,
    said: Option<ErrorKind>,
    record: &AnswerRecord,
    posing: &Posing,
    error: Option<ErrorKind>,
) -> Decided {
    let mut outcome = turn::decide(mark, record, posing);
    outcome.say_kind(said, error);
    Decided {
        mark,
        outcome: outcome.outcome,
        why: outcome.why,
        error,
    }
}

const SETTLED: &str = r#"
CREATE TEMP TABLE IF NOT EXISTS struck(answer_no INTEGER PRIMARY KEY);
CREATE TEMP TABLE IF NOT EXISTS settled_answers(answer_no INTEGER PRIMARY KEY, task_no INTEGER, ref TEXT);
CREATE TEMP TABLE IF NOT EXISTS settled_tasks(task_no INTEGER PRIMARY KEY, closed_turn INTEGER, again_of INTEGER);
CREATE TEMP TABLE IF NOT EXISTS settled_marks(
  answer_no INTEGER NOT NULL, item TEXT NOT NULL,
  first_outcome TEXT NOT NULL, first_why TEXT NOT NULL, first_error TEXT,
  outcome TEXT NOT NULL, why TEXT NOT NULL, error TEXT,
  PRIMARY KEY(answer_no, item)
) WITHOUT ROWID;
DELETE FROM temp.struck;
DELETE FROM temp.settled_answers;
DELETE FROM temp.settled_tasks;
DELETE FROM temp.settled_marks;
"#;

const SPECIAL: &str = r#"
CREATE TEMP VIEW IF NOT EXISTS task_items AS
SELECT i.task_no AS task_no, i.item AS item FROM main.task_items i
 WHERE NOT EXISTS(SELECT 1 FROM temp.settled_tasks s WHERE s.task_no = i.task_no AND s.again_of IS NOT NULL)
UNION
SELECT s.again_of, i.item FROM temp.settled_tasks s JOIN main.task_items i ON i.task_no = s.task_no
 WHERE s.again_of IS NOT NULL;
CREATE TEMP VIEW IF NOT EXISTS turn_kinds AS
SELECT k.turn_no AS turn_no, k.at_ms AS at_ms,
       CASE WHEN k.message <> 'answer' OR EXISTS(SELECT 1 FROM main.answers a WHERE a.turn_no = k.turn_no
                   AND NOT EXISTS(SELECT 1 FROM temp.struck x WHERE x.answer_no = a.answer_no)) THEN k.message
            ELSE 'talk' END AS message
  FROM main.turn_kinds k;
"#;

struct Shadow {
    table: &'static str,
    settled: Option<(&'static str, &'static [(&'static str, &'static str)])>,
    by_answer: bool,
}

const SHADOWS: [Shadow; 8] = [
    Shadow {
        table: "answers",
        settled: Some((
            "settled_answers s ON s.answer_no = t.answer_no",
            &[("task_no", "task_no"), ("ref", "ref")],
        )),
        by_answer: true,
    },
    Shadow {
        table: "answer_items",
        settled: Some((
            "settled_marks s ON s.answer_no = t.answer_no AND s.item = t.item",
            &[
                ("outcome", "first_outcome"),
                ("why", "first_why"),
                ("error", "first_error"),
            ],
        )),
        by_answer: true,
    },
    Shadow {
        table: "marks",
        settled: Some((
            "settled_marks s ON s.answer_no = t.answer_no AND s.item = t.item",
            &[("outcome", "outcome"), ("why", "why"), ("error", "error")],
        )),
        by_answer: true,
    },
    Shadow {
        table: "tasks",
        settled: Some((
            "settled_tasks s ON s.task_no = t.task_no",
            &[("closed_turn", "closed_turn")],
        )),
        by_answer: false,
    },
    Shadow {
        table: "notes",
        settled: None,
        by_answer: true,
    },
    Shadow {
        table: "corrections",
        settled: None,
        by_answer: true,
    },
    Shadow {
        table: "disputes",
        settled: None,
        by_answer: true,
    },
    Shadow {
        table: "answer_checks",
        settled: None,
        by_answer: true,
    },
];

impl Shadow {
    fn sql(&self, conn: &Connection) -> Result<String, String> {
        let table = self.table;
        let columns = rows(
            conn,
            &format!("SELECT name FROM pragma_table_info('{table}', 'main')"),
            |r| r.get::<_, String>(0),
        )?;
        let (join, over) = self
            .settled
            .map_or((String::new(), &[][..]), |(join, over)| {
                (format!(" LEFT JOIN temp.{join}"), over)
            });
        let key = if self.by_answer {
            "answer_no"
        } else {
            "task_no"
        };
        let list = columns
            .iter()
            .map(
                |column| match over.iter().find(|(name, _)| *name == column) {
                    Some((_, settled)) => format!(
                        "CASE WHEN s.{key} IS NULL THEN t.{column} ELSE s.{settled} END AS {column}"
                    ),
                    None => format!("t.{column} AS {column}"),
                },
            )
            .collect::<Vec<_>>()
            .join(", ");
        let kept = if self.by_answer {
            "NOT EXISTS(SELECT 1 FROM temp.struck x WHERE x.answer_no = t.answer_no)"
        } else {
            "s.again_of IS NULL"
        };
        Ok(format!(
            "CREATE TEMP VIEW IF NOT EXISTS {table} AS SELECT {list} FROM main.{table} t{join} WHERE {kept};"
        ))
    }
}

pub(super) fn leave_out(conn: &Connection, own_ids: impl FnOnce() -> bool) -> Result<(), String> {
    let strikes = strikes(conn)?;
    if strikes.is_empty() {
        return Ok(());
    }
    let fresh = !active(conn);
    conn.execute_batch(SETTLED).map_err(fail)?;
    settle(conn, &strikes, own_ids())?;
    if fresh {
        for shadow in &SHADOWS {
            conn.execute_batch(&shadow.sql(conn)?).map_err(fail)?;
        }
        conn.execute_batch(SPECIAL).map_err(fail)?;
    }
    Ok(())
}

fn settle(conn: &Connection, strikes: &[Strike], own_ids: bool) -> Result<(), String> {
    let log = Log::read(conn)?;
    let now = standing(strikes, i64::MAX);
    for answer in &now {
        conn.execute("INSERT INTO temp.struck(answer_no) VALUES(?1)", [answer])
            .map_err(fail)?;
    }
    let mut written: BTreeMap<i64, i64> = BTreeMap::new();
    let mut decided_at: BTreeMap<Marked, i64> = BTreeMap::new();
    for given in log.answers.values() {
        written.insert(given.no, log.turns[&given.turn].marked_ms);
    }
    for fix in log.turns.values().flat_map(|turn| &turn.fixes) {
        decided_at.insert((fix.answer, fix.part.item.clone()), fix.at_ms);
    }
    let mut worlds: BTreeMap<Struck, World> = BTreeMap::new();
    for struck in [now.clone(), Struck::new()].into_iter().chain(
        written
            .values()
            .chain(decided_at.values())
            .map(|at| standing(strikes, *at)),
    ) {
        if let Entry::Vacant(place) = worlds.entry(struck) {
            let world = log.without(conn, own_ids, place.key())?;
            place.insert(world);
        }
    }
    let today = &worlds[&now];
    for (key, last) in &today.last {
        let (Some(first), Some(at)) = (today.first.get(key), written.get(&key.0)) else {
            continue;
        };
        let then = &worlds[&standing(strikes, *at)];
        let since = decided_at.get(key).unwrap_or(at);
        let latest = &worlds[&standing(strikes, *since)];
        if then.first.get(key) == Some(first) && latest.last.get(key) == Some(last) {
            continue;
        }
        conn.execute(
            "INSERT INTO temp.settled_marks(answer_no, item, first_outcome, first_why, first_error, outcome, why, error)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                key.0,
                key.1,
                first.outcome,
                first.why,
                first.error.as_ref().map(wire),
                last.outcome,
                last.why,
                last.error.as_ref().map(wire)
            ],
        )
        .map_err(fail)?;
    }
    for given in log
        .answers
        .values()
        .filter(|given| !now.contains(&given.no))
    {
        let on = today.on.get(&given.no).copied().flatten();
        let moved = worlds
            .values()
            .filter_map(|world| world.on.get(&given.no))
            .any(|other| *other != on);
        if !moved || on == given.task {
            continue;
        }
        let question = given
            .question
            .clone()
            .or_else(|| on.map(|task| log.tasks[&task].reference.clone()));
        conn.execute(
            "INSERT INTO temp.settled_answers(answer_no, task_no, ref) VALUES(?1, ?2, ?3)",
            params![given.no, on, question],
        )
        .map_err(fail)?;
    }
    for (task, set) in &log.tasks {
        let place = |world: &World| {
            (
                world.closed.get(task).copied().flatten(),
                world.again.get(task).copied(),
            )
        };
        let here = place(today);
        let moved = worlds
            .values()
            .any(|world| place(world) != here || world.reopened.contains(task));
        if !moved || here == (set.closed, None) {
            continue;
        }
        conn.execute(
            "INSERT INTO temp.settled_tasks(task_no, closed_turn, again_of) VALUES(?1, ?2, ?3)",
            params![task, here.0, here.1],
        )
        .map_err(fail)?;
    }
    Ok(())
}

fn active(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM temp.sqlite_master WHERE name = 'settled_tasks')",
        [],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

pub(super) fn close_task(conn: &Connection, task: i64, turn: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE main.tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
        params![task, turn],
    )
    .map_err(fail)?;
    if active(conn) {
        conn.execute(
            "UPDATE temp.settled_tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
            params![task, turn],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(super) fn close_thread(conn: &Connection, thread: &str, turn: i64) -> Result<(), String> {
    conn.execute(
        "UPDATE main.tasks SET closed_turn = ?1 WHERE closed_turn IS NULL AND thread = ?2",
        params![turn, thread],
    )
    .map_err(fail)?;
    if active(conn) {
        conn.execute(
            "UPDATE temp.settled_tasks SET closed_turn = ?1 WHERE closed_turn IS NULL
                AND task_no IN (SELECT k.task_no FROM main.tasks k WHERE k.thread = ?2)",
            params![turn, thread],
        )
        .map_err(fail)?;
    }
    Ok(())
}

pub(crate) fn strike(
    conn: &mut Connection,
    answer: &str,
    struck: bool,
    own_ids: bool,
    now_ms: i64,
) -> Result<bool, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    let answer_no: i64 = tx
        .query_row(
            "SELECT answer_no FROM main.answers WHERE answer_id = ?1",
            [answer.trim()],
            |r| r.get(0),
        )
        .optional()
        .map_err(fail)?
        .ok_or_else(|| format!("record: no answer {} to strike", answer.trim()))?;
    let earlier = strikes(&tx)?;
    if standing(&earlier, i64::MAX).contains(&answer_no) == struck {
        return Ok(false);
    }
    let at_ms = earlier
        .last()
        .map_or(now_ms, |last| now_ms.max(last.at_ms + 1));
    tx.execute(
        "INSERT INTO main.answer_strikes(answer_no, struck, at_ms) VALUES(?1, ?2, ?3)",
        params![answer_no, struck, at_ms],
    )
    .map_err(fail)?;
    leave_out(&tx, || own_ids)?;
    super::state::rebuild_in(&tx)?;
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
    if !active(conn) {
        return Ok(Vec::new());
    }
    rows(
        conn,
        "SELECT a.answer_id, m.item, a.at_ms, a.day, CASE a.kind WHEN 'test' THEN coalesce(a.test, '') END,
                a.ref, a.help, a.confidence, m.source, m.mark
           FROM temp.struck s JOIN main.answers a ON a.answer_no = s.answer_no
           JOIN main.marks m ON m.answer_no = a.answer_no
          ORDER BY a.at_ms, a.answer_no, m.item",
        |r| {
            Ok(StruckRow {
                answer: r.get(0)?,
                item: r.get(1)?,
                at_ms: r.get(2)?,
                day: r.get(3)?,
                test: r.get(4)?,
                reference: r.get(5)?,
                help: r.get(6)?,
                confidence: r.get(7)?,
                source: r.get(8)?,
                mark: r.get(9)?,
            })
        },
    )
}

pub(super) fn is_struck(conn: &Connection, answer: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT coalesce((SELECT s.struck FROM main.answer_strikes s JOIN main.answers a ON a.answer_no = s.answer_no
                           WHERE a.answer_id = ?1 ORDER BY s.strike_no DESC LIMIT 1), 0)",
        [answer.trim()],
        |r| r.get(0),
    )
    .map_err(fail)
}

pub(super) fn news(conn: &Connection, thread: &str) -> Option<String> {
    let strikes = strikes(conn).ok().filter(|strikes| !strikes.is_empty())?;
    let last: i64 = conn
        .query_row(
            "SELECT coalesce(max(at_ms), 0) FROM turns WHERE thread = ?1",
            [thread],
            |r| r.get(0),
        )
        .ok()?;
    let (before, now) = (standing(&strikes, last), standing(&strikes, i64::MAX));
    let mut name = conn
        .prepare(
            "SELECT a.answer_id || ' on ' || coalesce(a.ref || ', ', '') || group_concat(i.item || ' ' || i.mark, ', ')
               FROM main.answers a JOIN main.turns t ON t.turn_no = a.turn_no
               JOIN main.marks i ON i.answer_no = a.answer_no
              WHERE a.answer_no = ?1 AND t.thread = ?2",
        )
        .ok()?;
    let mut list = |answers: BTreeSet<i64>| {
        answers
            .into_iter()
            .filter_map(|no| {
                name.query_row(params![no, thread], |r| r.get::<_, Option<String>>(0))
                    .ok()
                    .flatten()
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let struck = list(now.difference(&before).copied().collect());
    let back = list(before.difference(&now).copied().collect());
    let mut said = String::new();
    if !struck.is_empty() {
        said.push_str(&format!(
            " The learner says these marks were no answer, and they count for nothing: {struck}."
        ));
    }
    if !back.is_empty() {
        said.push_str(&format!(" The learner put these marks back: {back}."));
    }
    (!said.is_empty()).then_some(said)
}

fn called_slips(conn: &Connection) -> Result<BTreeSet<Marked>, String> {
    let mut answers: BTreeMap<i64, VecDeque<i64>> = BTreeMap::new();
    for (turn, answer) in conn
        .rows::<(i64, i64)>(
            "SELECT turn_no, answer_no FROM main.answers ORDER BY answer_no",
            [],
        )
        .map_err(fail)?
    {
        answers.entry(turn).or_default().push_back(answer);
    }
    let said = conn
        .rows::<(i64, String)>(
            "SELECT turn_no, record_json FROM (
               SELECT turn_no, 0 AS nth, record_json FROM turns
               UNION ALL SELECT turn_no, amendment_no, record_json FROM amendments)
              WHERE turn_no IN (SELECT turn_no FROM main.answers)
              ORDER BY turn_no, nth",
            [],
        )
        .map_err(fail)?;
    let mut called = BTreeSet::new();
    for (turn, text) in said {
        let record: Value = serde_json::from_str(&text).unwrap_or_default();
        for answer in record["answers"].as_array().into_iter().flatten() {
            let Some(answer_no) = answers.get_mut(&turn).and_then(VecDeque::pop_front) else {
                break;
            };
            if answer["help"].as_str().is_some_and(|help| help != "none") {
                continue;
            }
            for part in answer["items"].as_array().into_iter().flatten() {
                if part["error"] == "slip"
                    && part["mark"] != "right"
                    && let Some(item) = part["item"].as_str()
                {
                    called.insert((answer_no, item.trim().to_owned()));
                }
            }
        }
    }
    Ok(called)
}

#[cfg(test)]
mod tests;
