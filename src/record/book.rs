use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::LazyLock;

use chrono::NaiveDate;
use rusqlite::{Connection, Result, Transaction};

use super::noticed::{self, Form, Row};
use super::rules;
use super::state::{self, History, ItemState, Moves};
use super::strikes;
use super::turn::{AnswerKind, Choice, ErrorKind, Help, Mark, Posed, SourceState, Sureness};
use crate::course_map::{RecordTarget, RecordView};
use crate::sql::{Sql, rows_of};
use crate::study_day::SITTING_GAP_MS;

rows_of! {
    struct Turn {
        no: i64,
        id: String,
        thread: String,
        target: Option<String>,
        at: i64,
        day: NaiveDate,
        learner_event: Option<String>,
        reply_event: Option<String>,
        reported: bool,
        ended: bool,
    }

    struct Touch {
        turn: i64,
        item: String,
        how: String,
    }

    struct Task {
        no: i64,
        turn: i64,
        thread: String,
        reference: String,
        posed: Posed,
        closed: Option<i64>,
    } and {
        items: BTreeSet<String>,
    }

    struct Answer {
        no: i64,
        id: String,
        turn: i64,
        task: Option<i64>,
        kind: AnswerKind,
        test: Option<String>,
        posed: Posed,
        help: Help,
        sure: Option<Sureness>,
        source: Option<SourceState>,
        at: i64,
        day: NaiveDate,
        reference: Option<String>,
        guess: bool,
    } and {
        parts: Vec<Part>,
    }

    struct Part {
        answer: i64,
        item: String,
        mark: Mark,
        outcome: String,
        error: Option<ErrorKind>,
        note: Option<String>,
        sent: i64,
        fix_note: Option<String>,
        corrected: bool,
    } and {
        home: String,
    }

    struct Chosen {
        item: String,
        target: Option<String>,
        choice: Choice,
        holds: Option<String>,
        at: i64,
    } and {
        home: String,
    }
}

pub(super) static NO_MAP: LazyLock<RecordView> = LazyLock::new(RecordView::default);

pub(crate) struct Rows {
    version: i64,
    pub(crate) moves: Moves,
    pub(crate) mapped_from: Option<i64>,
    pub(crate) turns: Vec<Turn>,
    pub(crate) touches: Vec<Touch>,
    pub(crate) tasks: Vec<Task>,
    pub(crate) answers: Vec<Answer>,
    pub(crate) choices: Vec<Chosen>,
    pub(super) asked: Vec<(String, i64, i64, i64)>,
    pub(super) remarks: Vec<Row>,
    pub(super) told: Vec<Form>,
}

pub(crate) struct Book<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) view: &'a RecordView,
    pub(crate) now: i64,
    pub(crate) today: NaiveDate,
    pub(crate) since: i64,
    rows: &'a Rows,
    histories: OnceCell<BTreeMap<String, History>>,
}

impl Deref for Book<'_> {
    type Target = Rows;

    fn deref(&self) -> &Rows {
        self.rows
    }
}

impl Answer {
    pub(crate) fn is_test(&self) -> bool {
        self.kind == AnswerKind::Test
    }

    pub(crate) fn recalled(&self, part: &Part) -> bool {
        self.help == Help::None && part.mark == Mark::Right
    }

    pub(crate) fn slipped(&self, part: &Part) -> bool {
        self.help == Help::None && part.is_slip()
    }

    pub(crate) fn missed(&self, part: &Part) -> bool {
        !self.guess && !self.recalled(part)
    }
}

impl Part {
    pub(crate) fn is_slip(&self) -> bool {
        self.mark != Mark::Right && self.error == Some(ErrorKind::Slip)
    }

    fn credit(&self) -> u8 {
        match &*self.outcome {
            "pass" => 2,
            "practised" => 1,
            _ => 0,
        }
    }
}

pub(crate) struct Unsure<'a> {
    pub(crate) item: &'a str,
    pub(crate) missed: bool,
}

impl Rows {
    pub(super) fn read(conn: &Connection, of: &str, now: i64) -> Result<Self> {
        let alone = conn.is_autocommit().then(|| conn.unchecked_transaction());
        let alone = alone.transpose()?;
        let rows = Self::read_at_once(conn, of, now)?;
        alone.map_or(Ok(()), Transaction::commit)?;
        Ok(rows)
    }

    fn read_at_once(conn: &Connection, of: &str, now: i64) -> Result<Self> {
        strikes::leave_out(conn)?;
        let mut rows = Self {
            version: version(conn)?,
            moves: Moves::load(conn)?,
            turns: turns(conn, now)?,
            mapped_from: conn
                .row("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'mapped_from_turn'", [])?
                .map(|(turn,)| turn),
            touches: conn.rows(
                "SELECT turn_no AS turn, item, how FROM touches ORDER BY turn_no, item, how",
                [],
            )?,
            tasks: conn.rows(
                &format!(
                    "SELECT task_no AS no, turn_no AS turn, thread, ref AS reference, posed, closed_turn AS closed
                       FROM {of}tasks ORDER BY task_no"
                ),
                [],
            )?,
            answers: answers(conn, of, &format!("a.at_ms <= {now}"))?,
            choices: conn.rows(
                "SELECT item, target, choice, holds, at_ms AS at FROM choices WHERE at_ms <= ?1 ORDER BY choice_no",
                [now],
            )?,
            asked: conn.rows(rules::ASKED, [])?,
            remarks: noticed::remarks(conn, now)?,
            told: noticed::told(conn, now)?,
        };
        let turns = &rows.turns;
        let kept = |no: i64| turns.binary_search_by_key(&no, |turn| turn.no).is_ok();
        rows.touches.retain(|touch| kept(touch.turn));
        rows.tasks.retain(|task| kept(task.turn));
        rows.answers.retain(|answer| kept(answer.turn));
        for (task, item) in
            conn.rows::<(i64, String)>("SELECT task_no, item FROM task_items", [])?
        {
            if let Some(at) = rows.task_at(task) {
                rows.tasks[at].items.insert(item);
            }
        }
        for part in rows.answers.iter_mut().flat_map(|answer| &mut answer.parts) {
            part.home = rows.moves.home(&part.item);
        }
        for chosen in &mut rows.choices {
            chosen.home = rows.moves.home(&chosen.item);
        }
        Ok(rows)
    }

    pub(super) fn still_current(&self, conn: &Connection) -> Result<bool> {
        Ok(version(conn)? == self.version)
    }

    pub(crate) fn turn(&self, no: i64) -> &Turn {
        let at = self.turns.binary_search_by_key(&no, |turn| turn.no);
        &self.turns[at.expect("every row belongs to a turn")]
    }

    fn task_at(&self, no: i64) -> Option<usize> {
        self.tasks.binary_search_by_key(&no, |task| task.no).ok()
    }

    pub(crate) fn task(&self, no: Option<i64>) -> Option<&Task> {
        Some(&self.tasks[self.task_at(no?)?])
    }

    pub(crate) fn answer(&self, no: i64) -> Option<&Answer> {
        let at = self
            .answers
            .binary_search_by_key(&no, |answer| answer.no)
            .ok()?;
        Some(&self.answers[at])
    }

    pub(crate) fn marks(&self) -> impl DoubleEndedIterator<Item = (&Answer, &Part)> {
        self.answers
            .iter()
            .flat_map(|answer| answer.parts.iter().map(move |part| (answer, part)))
    }

    pub(crate) fn marks_by_time(&self) -> Vec<(&Answer, &Part)> {
        let mut marks: Vec<_> = self.marks().collect();
        marks.sort_by_key(|(answer, _)| answer.at);
        marks
    }

    pub(crate) fn on(&self, item: &str) -> impl DoubleEndedIterator<Item = (&Answer, &Part)> {
        self.marks()
            .filter(move |(_, part)| part.home == item || part.item == item)
    }

    pub(crate) fn counted(&self, item: &str) -> Vec<(&Answer, &Part)> {
        let mut counted: Vec<(&Answer, &Part)> = Vec::new();
        for (answer, part) in self.on(item) {
            match counted.last_mut().filter(|(last, _)| last.no == answer.no) {
                Some((_, worst)) if part.credit() < worst.credit() => *worst = part,
                Some(_) => {}
                None => counted.push((answer, part)),
            }
        }
        counted
    }

    pub(crate) fn on_thread(&self, thread: &str) -> impl DoubleEndedIterator<Item = &Turn> {
        self.turns.iter().filter(move |turn| turn.thread == thread)
    }

    pub(crate) fn left_open(&self, thread: &str) -> Option<&Task> {
        let mut tasks = self.tasks.iter();
        tasks.rfind(|task| task.closed.is_none() && task.thread == thread)
    }

    pub(crate) fn open_task(&self, thread: &str) -> Option<&Task> {
        self.open_before(thread, i64::MAX)
    }

    pub(crate) fn open_before(&self, thread: &str, turn: i64) -> Option<&Task> {
        let own = |task: &Task| task.thread == thread;
        let mut before = self.tasks.iter().filter(|task| task.turn < turn);
        let any = !crate::mcp::catalog::window_surface() && !before.clone().any(own);
        before.rfind(|task| task.closed.is_none_or(|closed| closed == turn) && (any || own(task)))
    }
}

fn version(conn: &Connection) -> Result<i64> {
    conn.value("PRAGMA data_version", [])
}

impl<'a> Book<'a> {
    pub(super) fn of(conn: &'a Connection, rows: &'a Rows, view: &'a RecordView, now: i64) -> Self {
        Self {
            conn,
            view,
            now,
            today: crate::study_day::local_day(now),
            since: sitting_start(&rows.turns, now),
            rows,
            histories: OnceCell::new(),
        }
    }

    pub(crate) fn items(&self) -> &BTreeMap<String, History> {
        self.histories.get_or_init(|| state::histories(self))
    }

    pub(crate) fn when(&self, ms: i64) -> String {
        let day = crate::study_day::local_day(ms);
        match (self.today - day).num_days() {
            0 => "today".into(),
            1 => "yesterday".into(),
            _ => day.to_string(),
        }
    }

    pub(crate) fn unsure_under<'b>(
        &self,
        items: impl IntoIterator<Item = &'b str>,
    ) -> Vec<Unsure<'a>> {
        let mut named = BTreeSet::new();
        items
            .into_iter()
            .flat_map(|item| self.view.uses(item))
            .filter_map(|used| {
                let ItemState {
                    missed_since,
                    gap_since,
                    ..
                } = self.items().get(used)?.state;
                (missed_since || gap_since).then_some(Unsure {
                    item: used,
                    missed: missed_since,
                })
            })
            .filter(|unsure| named.insert(unsure.item))
            .collect()
    }
}

pub(super) fn answers(conn: &Connection, of: &str, which: &str) -> Result<Vec<Answer>> {
    let mut answers: Vec<Answer> = conn.rows(
        &format!(
            "SELECT a.answer_no AS no, a.answer_id AS id, a.turn_no AS turn, a.task_no AS task, a.kind, a.test,
                    coalesce(a.posed, 'as_source') AS posed, a.help, a.confidence AS sure,
                    (SELECT m.source FROM {of}marks m WHERE m.answer_no = a.answer_no LIMIT 1) AS source,
                    a.at_ms AS at, a.day, a.ref AS reference, coalesce(a.guess, 0) AS guess
               FROM {of}answers a WHERE {which} ORDER BY a.answer_no"
        ),
        [],
    )?;
    let parts = conn.rows::<Part>(
        &format!(
            "SELECT m.answer_no AS answer, m.item, m.mark, m.outcome, m.error, n.text AS note,
                    (SELECT i.rowid FROM main.answer_items i WHERE i.answer_no = m.answer_no AND i.item = m.item) AS sent,
                    (SELECT c.note FROM {of}corrections c
                      WHERE c.answer_no = m.answer_no AND c.item = m.item AND c.note IS NOT NULL
                      ORDER BY c.correction_no DESC LIMIT 1) AS fix_note,
                    m.corrected_turn IS NOT NULL AS corrected
               FROM {of}marks m LEFT JOIN {of}notes n ON n.answer_no = m.answer_no AND n.item = m.item
              ORDER BY m.answer_no, m.item"
        ),
        [],
    )?;
    for part in parts {
        if let Ok(at) = answers.binary_search_by_key(&part.answer, |answer| answer.no) {
            answers[at].parts.push(part);
        }
    }
    Ok(answers)
}

pub(super) fn turns(conn: &Connection, now: i64) -> Result<Vec<Turn>> {
    conn.rows(
        "SELECT t.turn_no AS no, t.turn_id AS id, t.thread, t.target, t.at_ms AS at, t.day, t.learner_event,
                t.reply_event, t.learner_reported AS reported,
                t.turn_no IN (SELECT turn_no FROM sitting_ends) AS ended
           FROM turns t WHERE t.at_ms <= ?1 ORDER BY t.turn_no",
        [now],
    )
}

pub(super) fn sitting_start(turns: &[Turn], now: i64) -> i64 {
    let mut by_time: Vec<&Turn> = turns.iter().filter(|turn| turn.at <= now).collect();
    by_time.sort_by_key(|turn| std::cmp::Reverse(turn.at));
    let mut start = now;
    for turn in by_time {
        if start - turn.at >= SITTING_GAP_MS || (turn.ended && turn.at < now) {
            break;
        }
        start = turn.at;
    }
    start
}

impl RecordView {
    pub(crate) fn target(&self, slug: Option<&str>) -> Option<&RecordTarget> {
        self.targets
            .iter()
            .find(|target| Some(&*target.slug) == slug)
    }

    pub(crate) fn named(&self, item: &str) -> String {
        match self.items.get(item) {
            Some(title) => format!("{item} ({title})"),
            None => item.to_owned(),
        }
    }

    pub(crate) fn has_no_map(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn uses(&self, item: &str) -> &[String] {
        self.uses.get(item).map_or(&[], Vec::as_slice)
    }
}
