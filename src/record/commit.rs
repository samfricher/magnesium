use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

use super::book::{self, Answer, Book, Rows, Task};
use super::check::{self, Prepared};
use super::rules::{FOREVER, Fix, Past, Verdict};
use super::said::{Captured, Said};
use super::schedule::{Schedule, current_target, only_test_to_come};
use super::shape::{SAT_ON_DAY, check_shape, place_items};
use super::store::{self, Done};
use super::turn::*;
use super::{adapt, facts, log, noticed, standing};
use crate::adapter::{host as hosts, native_capture};
use crate::course_map::{RecordView, record_view};
use crate::mcp::catalog::{guided_by_the_window, window_surface};
use crate::message::{HostContext, MESSAGE, NewMessage, Origin, Speaker};
use crate::sql::Sql;
use crate::workspace::Workspace;

const LOOK_AGAIN: &str = "turn: the learner asked you to look at a mark again, which is no new answer: send correct if that mark was wrong, and no answer for the same work.";
const NO_MESSAGE: &str = "turn: no learner message was captured for this turn. Record one turn per learner message, after they send it; when your host runs no hooks, pass learner_text with their words exactly as written.";
const REPLY_SENT: &str = "turn: the reply to the learner's latest message was sent while this call ran, so nothing more can be added to it";
const REPLAYED: &str =
    "This turn was already recorded exactly as sent, and nothing was added. Do not send it again.";
const NO_REPLY: &str = "This turn records no reply yet. If your reply explains, hints at or works an item, or sets a task other than the open one, send turn again with reply, and with answers for marks not sent yet, before you write it.";
const CLOSING: &str = "Under your reply, Magnesium shows the learner what the record says they earned today and when each item can count next. Do not say it yourself. Set no task and ask no question: close in a line.";
const PLANNER_BY_WINDOW: &str = "The window starts the planning run with this brief and brings its report back to you as a message from the planner. Teach meanwhile, as the guidance says.";
const PLANNER_BY_TUTOR: &str =
    "Start the magnesium:planner agent with this brief, then reply as usual.";

pub(crate) struct Marked {
    pub(crate) item: String,
    pub(crate) mark: Mark,
    pub(crate) verdict: Verdict,
}

pub(crate) struct Answered {
    pub(crate) named: Option<String>,
    pub(crate) answer: Answer,
    pub(crate) marks: Vec<Marked>,
}

pub(crate) struct Disputed {
    pub(crate) answer: String,
    pub(crate) item: String,
    pub(crate) mark: String,
    pub(crate) note: Option<String>,
}

pub(crate) struct Cut {
    item: String,
    target: Option<String>,
    holds: Option<String>,
}

pub(crate) struct Committed {
    pub(crate) thread: String,
    pub(crate) corrected: Vec<(String, Marked)>,
    pub(crate) disputed: Vec<Disputed>,
    pub(crate) turn_no: i64,
    pub(crate) task: Option<i64>,
    pub(crate) turn_id: String,
    pub(crate) first: bool,
    pub(crate) amended: bool,
    pub(crate) answers: Vec<Answered>,
    pub(crate) cuts: Vec<Cut>,
    pub(crate) target: Option<String>,
    pub(crate) standing: Vec<String>,
    pub(crate) warnings: Vec<String>,
    pub(crate) recheck: Option<String>,
}

pub(crate) struct Sent<'a> {
    pub(crate) thread: &'a str,
    pub(crate) request: &'a TurnRequest,
    pub(crate) said: Said,
    pub(crate) target: Option<String>,
    pub(crate) id: String,
    pub(crate) event: Option<&'a str>,
    pub(crate) reported: bool,
    pub(crate) adds_to: Option<i64>,
    pub(crate) now_ms: i64,
}

impl Task {
    pub(super) fn is(&self, thread: &str, reference: &str, posed: Posed) -> bool {
        self.thread == thread && self.reference == reference && self.posed == posed
    }

    pub(super) fn takes(&self, conn: &Connection, named: Option<&str>) -> Done<bool> {
        let Some(named) = named.map(|named| named.trim().to_lowercase()) else {
            return Ok(true);
        };
        let whole = self.reference.trim().to_lowercase();
        let written_with_it = || {
            conn.value(
                "SELECT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?2)
                    AND NOT EXISTS(SELECT 1 FROM openings WHERE turn_no = ?1 AND lower(trim(ref)) = ?3)",
                params![self.turn, named, whole],
            )
        };
        if part_of(&whole, &named) || written_with_it()? {
            return Ok(true);
        }
        let words = conn.row("SELECT text FROM task_words WHERE task_no = ?1", [self.no])?;
        Ok(words.is_some_and(|(words,): (String,)| names_a_part(&words.to_lowercase(), &named)))
    }
}

fn names_a_part(words: &str, named: &str) -> bool {
    !named.is_empty()
        && words.match_indices(named).any(|(at, _)| {
            let before = words[..at].chars().next_back();
            let after = words[at + named.len()..].chars().next();
            !before.into_iter().chain(after).any(char::is_alphanumeric)
        })
}

fn sat_when(
    answer: &AnswerRecord,
    view: &RecordView,
    at_ms: i64,
) -> Result<(i64, NaiveDate), String> {
    let today = crate::study_day::local_day(at_ms);
    if answer.kind != AnswerKind::Test {
        return Ok((at_ms, today));
    }
    let test = answer.test.as_deref().unwrap_or_default().trim();
    let calendar = day_in(&crate::attempts::local_time(at_ms));
    let latest = calendar.map_or(today, |calendar| calendar.max(today));
    let sat = if let Some(text) = &answer.sat_on {
        let sat = day_in(text).ok_or(SAT_ON_DAY)?;
        if sat > latest {
            return Err(format!(
                "turn: sat_on {sat} is after today: a test is marked once it has been sat"
            ));
        }
        sat
    } else {
        let key = |text: &str| {
            let kept = text.chars().filter(char::is_ascii_alphanumeric);
            kept.collect::<String>().to_ascii_lowercase()
        };
        let mut dated = view.targets.iter().filter(|target| target.at.is_some());
        let mapped = dated.find(|t| key(&t.slug) == key(test) || key(&t.label) == key(test));
        let sat = mapped.and_then(|target| day_in(target.at.as_deref()?));
        let sat = sat.ok_or_else(|| {
            format!(
                "turn: say the day {test} was sat in sat_on, as YYYY-MM-DD: the course map gives no date for it"
            )
        })?;
        if sat > latest {
            return Err(format!(
                "turn: the course map dates {test} {sat}, after today, so say the day it was sat in sat_on, as YYYY-MM-DD"
            ));
        }
        sat
    };
    if sat >= today {
        return Ok((at_ms, today));
    }
    let noon = sat
        .and_hms_opt(12, 0, 0)
        .and_then(|t| t.and_local_timezone(chrono::Local).earliest())
        .ok_or(SAT_ON_DAY)?;
    Ok((noon.timestamp_millis().min(at_ms), sat))
}

fn as_said(answer: &AnswerRecord, said: &Said, single: bool) -> AnswerRecord {
    let mut answer = answer.clone();
    if answer.kind != AnswerKind::Test {
        answer.confidence = match single {
            true => said.confidence.or(answer.confidence),
            false => answer.confidence.or(said.confidence),
        };
        if said.source == Some(SourceState::Peeked) || answer.source.is_none() {
            answer.source = said.source;
        }
    }
    answer
}

fn posed_how(answer: &AnswerRecord, open: Option<&Task>, on: Option<&Task>) -> Done<Posed> {
    let test = (answer.kind == AnswerKind::Test).then_some(Posed::AsSource);
    let known = answer.posed.or(on.map(|task| task.posed)).or(test);
    if let Some(posed) = known {
        return Ok(posed);
    }
    let (so, asked) = match (open, answer.question()) {
        (Some(task), Some(q)) => {
            let whole = task.reference.trim();
            let so = format!(
                "the open task is {whole}, and {q} is neither {whole} nor a part of it (a part is named {whole}.{q})"
            );
            (so, q)
        }
        (None, Some(q)) => ("no task is open".to_owned(), q),
        (_, None) => ("no task is open".to_owned(), "this one"),
    };
    Err(format!(
        "turn: {so}, so say how {asked} was posed: posed step_supplied, as_source or new_setting"
    )
    .into())
}

fn capture(
    workspace: &Workspace,
    conn: &Connection,
    host: &HostContext,
    request: &TurnRequest,
    turn_id: &str,
    now_ms: i64,
) -> Done<Captured> {
    let of = |event, others, reported| Captured {
        event: Some(event),
        others,
        reported,
    };
    let learner_text = request.learner_text.as_deref();
    if let Some(ticket) = request.ticket.as_deref() {
        let text = learner_text.ok_or(
            "turn: a ticket comes with learner_text, the learner's message exactly as written",
        )?;
        let event = crate::adapter::start_with_ticket(workspace, conn, host, ticket, text, now_ms)?;
        if log::waiting(conn, host)?.contains(&event) {
            return Ok(of(event, Vec::new(), false));
        }
    }
    let mut waiting = log::waiting(conn, host)?;
    if !waiting.is_empty() {
        let newest = waiting.remove(0);
        let host = Origin::HostObserved.as_str();
        let reported = log::kept(conn, &newest).is_some_and(|kept| kept.origin != host);
        return Ok(of(newest, waiting, reported));
    }
    let text = kept_words(learner_text)
        .and(learner_text)
        .ok_or(NO_MESSAGE)?;
    let words = native_capture::learner_text(host, text);
    let words = kept_words(Some(&words)).map_or(text, |_| &words);
    let message = NewMessage {
        key: format!("turn:{turn_id}"),
        speaker: Speaker::Learner,
        kind: MESSAGE.into(),
        text: words.to_owned(),
        metadata: Default::default(),
    };
    let event = log::capture_opening(conn, host, &message, Origin::ModelReported, now_ms)?;
    Ok(of(event, Vec::new(), true))
}

fn unsent_turn<'a>(book: &'a Book, thread: &str) -> Option<&'a book::Turn> {
    let last = book.on_thread(thread).next_back();
    last.filter(|turn| turn.reply_event.is_none() && !turn.reported)
}

fn write_call(tx: &Connection, book: &Book, sent: &Sent) -> Done<book::Turn> {
    let Sent {
        request, now_ms, ..
    } = sent;
    let kept = serde_json::to_string(request)?;
    let Some(adds_to) = sent.adds_to else {
        let day = crate::study_day::local_day(*now_ms);
        let message = match request.answers.is_empty() {
            true => request.message.unwrap_or(Message::Talk),
            false => Message::Answer,
        };
        tx.execute(
            "INSERT INTO turns(turn_id, thread, target, at_ms, day, message, learner_event, learner_reported, record_json)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![sent.id, sent.thread, sent.target, now_ms, day, message, sent.event, sent.reported, kept],
        )?;
        return Ok(book::Turn {
            no: tx.last_insert_rowid(),
            id: sent.id.clone(),
            thread: sent.thread.to_owned(),
            target: sent.target.clone(),
            at: *now_ms,
            day,
            learner_event: None,
            reply_event: None,
            reported: sent.reported,
            ended: false,
        });
    };
    let turn = unsent_turn(book, sent.thread).filter(|turn| turn.no == adds_to);
    let turn = turn.ok_or(REPLY_SENT)?;
    let answers = book.answers.iter().filter(|answer| answer.turn == turn.no);
    let recorded: Vec<&str> = answers.map(|answer| &*answer.id).collect();
    if !request.answers.is_empty() && !recorded.is_empty() {
        return Err(format!(
            "turn: the marks for the learner's latest message are recorded already, in {}: a message's answers go in one call. Change a mark with correct.",
            recorded.join(", ")
        )
        .into());
    }
    tx.execute(
        "INSERT INTO amendments(turn_no, at_ms, record_json) VALUES(?1, ?2, ?3)",
        params![turn.no, now_ms, kept],
    )?;
    Ok(turn.clone())
}

fn marked_before(book: &Book, said: &Said, answer: &AnswerRecord, on: Option<&Task>) -> bool {
    let question = answer.question().map(str::to_lowercase);
    said.looked_again.iter().any(|mark| {
        let mut answers = book.answers.iter();
        let Some(marked) = answers.find(|marked| Some(&marked.id) == mark.answer.as_ref()) else {
            return false;
        };
        if let Some(task) = on {
            return marked.task == Some(task.no);
        }
        let same =
            question.is_some() && question == marked.reference.as_ref().map(|r| r.to_lowercase());
        let shares = |part: &ItemMark| marked.parts.iter().any(|used| used.item == part.item);
        same || answer.items.iter().any(shares)
    })
}

fn write_answers(
    tx: &Connection,
    book: &Book,
    past: &mut Past,
    turn: &book::Turn,
    sent: &Sent,
) -> Done<Vec<Answered>> {
    let Sent { request, said, .. } = sent;
    let open = book.open_before(sent.thread, turn.no);
    let single = request.answers.len() == 1;
    let sent_ms = said
        .sent_ms
        .filter(|sent| *sent < turn.at)
        .unwrap_or(turn.at);
    let mut answers = Vec::new();
    let mut closes = None;
    for sent_as in &request.answers {
        let marked = as_said(sent_as, said, single);
        let named = marked.question();
        let on = match open {
            Some(task) if task.takes(tx, named)? => Some(task),
            _ => None,
        };
        if marked_before(book, said, &marked, on) {
            return Err(LOOK_AGAIN.into());
        }
        closes = closes.or(on);
        let posed = posed_how(&marked, open, on)?;
        let (at, day) = sat_when(&marked, book.view, sent_ms)?;
        let question = named.or(on.map(|task| task.reference.as_str()));
        let mut answer = Answer {
            no: 0,
            id: crate::ids::new_id("a")?,
            turn: turn.no,
            task: on.map(|task| task.no),
            kind: marked.kind,
            test: marked.test.clone(),
            posed,
            help: marked.help,
            sure: marked.confidence,
            source: marked.source,
            at,
            day,
            reference: question.map(str::to_owned),
            guess: marked.guess,
            parts: Vec::new(),
        };
        tx.execute(
            "INSERT INTO main.answers(answer_id, turn_no, task_no, kind, test, posed, help, confidence, source, at_ms, day, ref, guess)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                answer.id, answer.turn, answer.task, answer.kind, answer.test, posed, answer.help, answer.sure,
                answer.source, at, day, question, marked.guess.then_some(1)
            ],
        )?;
        answer.no = tx.last_insert_rowid();
        past.give(answer.clone());
        let mut marks = Vec::new();
        for part in &marked.items {
            let verdict = past.mark(answer.no, &part.item, part.mark, part.error, sent.now_ms);
            tx.execute(
                "INSERT INTO main.answer_items(answer_no, item, mark, outcome, why, error) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![answer.no, part.item, part.mark, verdict.outcome, verdict.why, verdict.error],
            )?;
            let beside = || request.noticed_beside(part, named.filter(|_| !single));
            if let Some(note) = kept_words(part.note.as_deref()).or_else(beside) {
                tx.execute(
                    "INSERT INTO main.notes(answer_no, item, text) VALUES(?1, ?2, ?3)",
                    params![answer.no, part.item, note],
                )?;
            }
            marks.push(Marked {
                item: part.item.clone(),
                mark: part.mark,
                verdict,
            });
        }
        answers.push(Answered {
            named: named.map(str::to_owned),
            answer,
            marks,
        });
    }
    if let Some(task) = closes {
        tx.execute(
            "UPDATE main.tasks SET closed_turn = ?2 WHERE task_no = ?1 AND closed_turn IS NULL",
            params![task.no, turn.no],
        )?;
    }
    Ok(answers)
}

fn write_reply(tx: &Connection, sent: &Sent, turn_no: i64) -> Done<Option<i64>> {
    let Some(reply) = &sent.request.reply else {
        return Ok(None);
    };
    for explained in reply.explained.iter().flatten() {
        if let Some(form) = kept_words(Some(&explained.form)) {
            tx.execute(
                "INSERT OR IGNORE INTO explained_as(turn_no, item, form) VALUES(?1, ?2, ?3)",
                params![turn_no, explained.item, form],
            )?;
        }
    }
    for (how, items) in [
        ("explained", &reply.explained_items()),
        ("hinted", &reply.hinted),
        ("worked", &reply.worked),
        ("read", &reply.read),
    ] {
        for item in items {
            tx.execute(
                "INSERT OR IGNORE INTO touches(turn_no, item, how) VALUES(?1, ?2, ?3)",
                params![turn_no, item, how],
            )?;
        }
    }
    let Some(task) = &reply.task else {
        return Ok(None);
    };
    let again = tx.row(
        "SELECT task_no FROM tasks WHERE closed_turn IS NULL AND thread = ?1 AND ref = ?2 AND posed = ?3
          ORDER BY task_no DESC LIMIT 1",
        params![sent.thread, task.reference.trim(), task.posed],
    )?;
    let task_no = if let Some((task_no,)) = again {
        task_no
    } else {
        tx.execute(
            "UPDATE main.tasks SET closed_turn = ?1 WHERE closed_turn IS NULL AND thread = ?2",
            params![turn_no, sent.thread],
        )?;
        tx.execute(
            "INSERT INTO main.tasks(turn_no, thread, ref, posed) VALUES(?1, ?2, ?3, ?4)",
            params![turn_no, sent.thread, task.reference.trim(), task.posed],
        )?;
        tx.last_insert_rowid()
    };
    for item in &task.items {
        tx.execute(
            "INSERT OR IGNORE INTO main.task_items(task_no, item) VALUES(?1, ?2)",
            params![task_no, item],
        )?;
    }
    if let Some(text) = kept_words(task.text.as_deref()) {
        tx.execute(
            "INSERT OR IGNORE INTO task_words(task_no, text, at_ms) VALUES(?1, ?2, ?3)",
            params![task_no, text, sent.now_ms],
        )?;
    }
    Ok(Some(task_no))
}

fn correct(
    tx: &Connection,
    book: &Book,
    past: &mut Past,
    turn_no: i64,
    sent: &Sent,
) -> Done<Vec<(String, Marked)>> {
    let mut ids = BTreeMap::new();
    let mut fixes = Vec::new();
    for fix in &sent.request.correct {
        let (id, item) = (fix.answer.trim(), fix.item.trim());
        let Some(answer) = book.answers.iter().find(|answer| answer.id == id) else {
            let struck = "SELECT EXISTS(SELECT 1 FROM main.answers WHERE answer_id = ?1)";
            return Err(match tx.value(struck, [id])? {
                true => format!(
                    "turn: the learner said {} was no answer, so it has no mark to correct",
                    fix.answer
                ),
                false => format!("turn: no answer {} to correct", fix.answer),
            }
            .into());
        };
        if !answer.parts.iter().any(|part| part.item == item) {
            return Err(format!("turn: answer {} did not use {item}", fix.answer).into());
        }
        ids.insert(answer.no, id);
        fixes.push(Fix {
            answer: answer.no,
            item: item.to_owned(),
            mark: fix.mark,
            error: fix.error,
            source: fix.source,
            at_ms: sent.now_ms,
        });
    }
    let notes = sent
        .request
        .correct
        .iter()
        .map(|fix| kept_words(fix.note.as_deref()));
    let notes = notes.chain(std::iter::repeat(None));
    let mut corrected = Vec::new();
    for ((fix, verdict), note) in past.correct(&fixes).into_iter().zip(notes) {
        tx.execute(
            "INSERT INTO main.corrections(answer_no, item, turn_no, mark, outcome, why, note, at_ms, error, source)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                fix.answer, fix.item, turn_no, fix.mark, verdict.outcome, verdict.why, note,
                fix.at_ms, verdict.error, fix.source
            ],
        )?;
        let marked = Marked {
            item: fix.item,
            mark: fix.mark,
            verdict,
        };
        corrected.push((ids[&fix.answer].to_owned(), marked));
    }
    Ok(corrected)
}

fn dispute(tx: &Connection, sent: &Dispute, turn_no: i64, now_ms: i64) -> Done<Option<Disputed>> {
    let item = sent.item.trim();
    let found = tx.row::<(i64, _, _, _)>(
        "SELECT a.answer_no, a.answer_id, m.mark, coalesce(
                  (SELECT c.note FROM corrections c WHERE c.answer_no = a.answer_no AND c.item = m.item
                    ORDER BY c.correction_no DESC LIMIT 1),
                  (SELECT n.text FROM notes n WHERE n.answer_no = a.answer_no AND n.item = m.item))
           FROM marks m JOIN answers a ON a.answer_no = m.answer_no
          WHERE m.item = ?1 AND (?2 IS NULL OR a.answer_id = ?2) ORDER BY a.answer_no DESC LIMIT 1",
        params![item, kept_words(sent.answer.as_deref())],
    )?;
    let Some((answer_no, answer, mark, note)) = found else {
        return Ok(None);
    };
    tx.execute(
        "INSERT INTO main.disputes(turn_no, answer_no, item, at_ms) VALUES(?1, ?2, ?3, ?4)",
        params![turn_no, answer_no, item, now_ms],
    )?;
    Ok(Some(Disputed {
        answer,
        item: item.to_owned(),
        mark,
        note,
    }))
}

fn misplaced(noticed: &Noticed, answers: &[Answered]) -> Option<String> {
    let named = noticed.named_answer()?;
    let refs: Vec<&str> = answers.iter().filter_map(|a| a.named.as_deref()).collect();
    if answers.len() == 1 || refs.contains(&named) {
        return None;
    }
    let (found, beside) = match answers.is_empty() {
        true => ("but this call has no answers".to_owned(), "an answer"),
        false => (
            format!("none of this call's answers ({})", refs.join(", ")),
            "them",
        ),
    };
    let item = &noticed.item;
    Some(format!(
        "noticed on {item} named in_answer {named}, {found}; it is kept as said beside {beside}"
    ))
}

pub(crate) fn write(
    conn: &Connection,
    view: &RecordView,
    read: Rows,
    sent: Sent,
    prepared: Prepared,
) -> Done<Committed> {
    let Sent {
        thread,
        request,
        said,
        now_ms,
        ..
    } = &sent;
    let now_ms = *now_ms;
    if said.only_looked_again && !request.answers.is_empty() {
        return Err(LOOK_AGAIN.into());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let rows = match read.still_current(&tx)? {
        true => read,
        false => Rows::read(&tx, "", FOREVER)?,
    };
    let book = Book::of(&tx, &rows, view, FOREVER);
    let mut past = Past::of(&book);
    let first = book.on_thread(thread).next().is_none();
    let turn = write_call(&tx, &book, &sent)?;
    let answers = write_answers(&tx, &book, &mut past, &turn, &sent)?;
    let recheck = prepared.judge(&tx, &answers, now_ms)?;
    let task = write_reply(&tx, &sent, turn.no)?;
    if let Some(task) = task {
        check::keep(&tx, ("task_no", task), prepared.task, now_ms)?;
    }
    if !view.has_no_map() {
        noticed::mark_mapped(&tx, turn.no)?;
    }
    let mut saw: Vec<&Noticed> = request.noticed.iter().collect();
    saw.retain(|noticed| noticed.saw == Saw::Gap || !said.assent);
    let warned = saw
        .iter()
        .filter_map(|noticed| misplaced(noticed, &answers));
    let mut warnings: Vec<String> = warned.collect();
    let sent_ms = said
        .sent_ms
        .filter(|sent| *sent < turn.at)
        .unwrap_or(turn.at);
    noticed::write(&tx, turn.no, sent_ms, &saw, &answers)?;
    let (mut standing, ended) = standing::from_turn(
        &tx,
        turn.no,
        &request.standing,
        said.message.as_deref(),
        now_ms,
        &mut warnings,
    );
    if let Some(on) = request.answers_only {
        tx.execute(
            "INSERT INTO wishes(turn_no, wish, state, at_ms) VALUES(?1, 'answers_only', ?2, ?3)",
            params![turn.no, on, now_ms],
        )?;
    }
    let mut cuts = Vec::new();
    for leave in &request.leave {
        let holds = kept_words(leave.holds.as_deref());
        let cut = leave.choice == Choice::Cut;
        let only_test = || only_test_to_come(&view.targets, now_ms).filter(|_| cut);
        let target = turn.target.clone().or_else(only_test);
        tx.execute(
            "INSERT INTO choices(turn_no, item, target, choice, holds, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![turn.no, leave.item, target, leave.choice, holds, now_ms],
        )?;
        cuts.extend(cut.then(|| Cut {
            item: leave.item.clone(),
            target,
            holds: holds.map(str::to_owned),
        }));
    }
    let by_window = said.disputes.iter().filter(|chosen| {
        let named = |sent: &Dispute| sent.item.trim() == chosen.item.trim();
        sent.adds_to.is_none() && !request.dispute.iter().any(named)
    });
    let mut disputed = Vec::new();
    for sent in request.dispute.iter().chain(by_window) {
        match dispute(&tx, sent, turn.no, now_ms)? {
            Some(found) => disputed.push(found),
            None => warnings.push(format!(
                "the disputed mark on {} was not recorded: no answer marked on it was found",
                sent.item.trim()
            )),
        }
    }
    let corrected = correct(&tx, &book, &mut past, turn.no, &sent)?;
    if request.end_sitting {
        tx.execute(
            "INSERT INTO sitting_ends(turn_no, at_ms) VALUES(?1, ?2)",
            params![turn.no, now_ms],
        )?;
    }
    for (opening, check) in request.opening.iter().zip(prepared.openings) {
        let Opening {
            reference,
            items,
            text,
            key,
            ..
        } = opening;
        let items = serde_json::to_string(items)?;
        tx.execute(
            "INSERT INTO openings(turn_no, target, ref, items_json, text, key, at_ms) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![turn.no, turn.target, reference.trim(), items, text.trim(), key.trim(), now_ms],
        )?;
        check::keep(&tx, ("opening_no", tx.last_insert_rowid()), check, now_ms)?;
    }
    check::link(&tx, turn.no, task, now_ms)?;
    tx.commit()?;
    standing::finish(ended, now_ms, &mut standing, &mut warnings);
    Ok(Committed {
        first,
        amended: sent.adds_to.is_some(),
        thread: (*thread).to_owned(),
        corrected,
        disputed,
        turn_no: turn.no,
        task,
        turn_id: turn.id,
        answers,
        cuts,
        target: turn.target,
        standing,
        warnings,
        recheck,
    })
}

fn fields_sent(request: &TurnRequest) -> BTreeSet<String> {
    let nothing = json!(TurnRequest::default());
    let Value::Object(sent) = json!(request) else {
        return BTreeSet::new();
    };
    let sent = sent
        .into_iter()
        .filter(|(name, value)| *value != nothing[name]);
    sent.map(|(name, _)| name).collect()
}

fn plan_only(request: &TurnRequest) -> bool {
    let mut sent = fields_sent(request);
    sent.remove("target");
    sent.iter().eq(["plan"])
}

fn adds_to_message(request: &TurnRequest) -> bool {
    let sent = fields_sent(request);
    let any = |names: &[&str]| names.iter().any(|name| sent.contains(*name));
    any(&[
        "reply", "answers", "opening", "noticed", "standing", "correct",
    ]) && !any(&[
        "ticket",
        "answers_only",
        "leave",
        "dispute",
        "end_sitting",
        "just_checks",
    ])
}

fn planning(conn: Option<&Connection>, request: &TurnRequest) -> Option<Value> {
    let plan = request.plan.as_ref()?;
    Some(json!({
        "target": plan.target.trim(),
        "brief": facts::with_standing(conn, plan.brief.trim()),
        "note": if window_surface() { PLANNER_BY_WINDOW } else { PLANNER_BY_TUTOR },
    }))
}

fn replay(book: &Book, thread: &str, request: &TurnRequest) -> Done<Option<Value>> {
    let Some(turn) = book.on_thread(thread).next_back() else {
        return Ok(None);
    };
    let kept = "SELECT record_json FROM turns WHERE turn_no = ?1";
    let kept: String = book.conn.value(kept, [turn.no])?;
    if serde_json::from_str::<Value>(&kept).ok() != Some(serde_json::to_value(request)?) {
        return Ok(None);
    }
    let mut out = json!({"turn": turn.id, "replayed": REPLAYED});
    if let Some(answer) = book.answers.iter().find(|answer| answer.turn == turn.no) {
        out["answer"] = json!(answer.id);
    }
    if turn.ended {
        out["sitting_ended"] = json!("Sitting ended.");
    }
    if let Some(task) = book.open_task(thread) {
        out["open_task"] = json!(facts::task_words(book, task, false));
    }
    if let Some(plan) = planning(Some(book.conn), request) {
        out["planning"] = plan;
    }
    Ok(Some(out))
}

fn cut_from_plans(workspace: &Workspace, committed: &mut Committed) {
    for Cut {
        item,
        target,
        holds,
    } in &committed.cuts
    {
        let Some(target) = target else {
            committed.warnings.push(format!(
                "{item} was not cut from a test's plan: this lesson names no test and the map has no single test to come, so it leaves only the list kept with no test named"
            ));
            continue;
        };
        let reason = match holds {
            Some(holds) => format!("Cut by the learner in a lesson; they keep: {holds}"),
            None => "Cut by the learner in a lesson".to_owned(),
        };
        let cut = crate::course_map::cut_from_lesson(workspace, target, item, &reason);
        let refused = cut
            .err()
            .map(|why| format!("{item} was not cut from the plan: {why}"));
        committed.warnings.extend(refused);
    }
}

pub(crate) fn commit(
    workspace: &Workspace,
    host: &HostContext,
    mut request: TurnRequest,
    now_ms: i64,
) -> Result<Value, String> {
    let problem = request.problem.take();
    let sender = crate::problems::Sender::Tutor;
    let _ = crate::problems::note(workspace, sender, problem.as_deref(), now_ms);
    Ok(record(workspace, host, request, now_ms)?)
}

fn record(
    workspace: &Workspace,
    host: &HostContext,
    mut request: TurnRequest,
    now_ms: i64,
) -> Done<Value> {
    check_shape(&request)?;
    if plan_only(&request) {
        let conn = store::open_read(workspace).ok().flatten();
        return Ok(json!({"planning": planning(conn.as_deref(), &request)}));
    }
    let thread = thread_key(host);
    let conn = store::open(workspace)?;
    let rows = Rows::read(&conn, "", FOREVER)?;
    let marks = adapt::read(&rows, None);
    let view = record_view(workspace, Some(&marks)).unwrap_or_default();
    let book = Book::of(&conn, &rows, &view, now_ms);
    let unplaced = place_items(&book, &mut request)?;
    let request = &request;
    let target = match kept_words(request.target.as_deref()).and(request.target.clone()) {
        Some(target) if view.targets.is_empty() || view.target(Some(&target)).is_some() => {
            Some(target)
        }
        Some(target) => {
            let slugs: Vec<&str> = view.targets.iter().map(|target| &*target.slug).collect();
            return Err(format!(
                "turn: no target {target} on the course map; the map has {}",
                slugs.join(", ")
            )
            .into());
        }
        None => current_target(&book, Some(&thread)),
    };
    let message_waits = !log::waiting(&conn, host)?.is_empty();
    if !message_waits && let Some(out) = replay(&book, &thread, request)? {
        return Ok(out);
    }
    let adds = adds_to_message(request) && !message_waits;
    let unsent = unsent_turn(&book, &thread).filter(|_| adds);
    let until = unsent.map_or(i64::MAX, |turn| turn.no);
    let prepared = check::prepare(&book, book.open_before(&thread, until), request)?;
    let id = crate::ids::new_id("t")?;
    let captured = match unsent.map(|turn| &turn.learner_event) {
        Some(event) => Captured {
            event: event.clone(),
            others: match event {
                Some(event) => log::waiting_before(&conn, host, Some(event))?,
                None => Vec::new(),
            },
            reported: false,
        },
        None => capture(workspace, &conn, host, request, &id, now_ms)?,
    };
    let sent = Sent {
        thread: &thread,
        request,
        said: Said::of(&conn, host, &captured, request),
        target,
        id,
        event: captured.event.as_deref(),
        reported: captured.reported,
        adds_to: unsent.map(|turn| turn.no),
        now_ms,
    };
    let mut committed = write(&conn, &view, rows, sent, prepared)?;
    let carried_on = hosts::process_host_identity()
        .filter(|found| found.stored_session_id() == host.host_thread_id)
        .filter(|found| {
            hosts::still_to_be(workspace, found, hosts::Carried::Taught).unwrap_or(false)
        });
    committed.first |= carried_on.is_some();
    committed.warnings.extend(unplaced);
    cut_from_plans(workspace, &mut committed);
    let closing =
        request.end_sitting && crate::closing::end_sitting(workspace, &host.host_thread_id, now_ms);
    let rows = Rows::read(&conn, "", now_ms)?;
    let Committed {
        answers,
        corrected,
        cuts,
        ..
    } = &committed;
    let view = match answers.is_empty() && corrected.is_empty() && cuts.is_empty() {
        true => view,
        false => record_view(workspace, Some(&adapt::read(&rows, None))).unwrap_or_default(),
    };
    let book = Book::of(&conn, &rows, &view, now_ms);
    let schedule = Schedule::of(&book, committed.target.as_deref());
    let mut out = facts::result(&schedule, &committed, request);
    if let Some(recheck) = &committed.recheck {
        out["recheck"] = json!(recheck);
    }
    let told = carried_on.as_ref().is_some_and(|conversation| {
        hosts::still_told(workspace, conversation, committed.target.as_deref(), now_ms)
    });
    if told && let Some(out) = out.as_object_mut() {
        out.remove("state");
    }
    adapt::after_turn(workspace, &schedule, &committed, request, &mut out);
    if let Some(lines) = out.get_mut("state").and_then(Value::as_array_mut)
        && committed.answers.is_empty()
        && carried_on.is_none()
        && let Some(words) = super::open_task_words(&book, &thread)
    {
        lines.push(json!(words));
    }
    if committed.first && !guided_by_the_window() {
        use crate::workspace::instructions::{InstructionStage, text};
        out["guidance"] = json!(text(match window_surface() {
            true => InstructionStage::Window,
            false => InstructionStage::Lesson,
        }));
    }
    if let Some(conversation) = &carried_on {
        let _ = hosts::mark_carried(workspace, conversation, hosts::Carried::Taught);
    }
    if request.reply.is_none() && !request.end_sitting {
        out["reply"] = json!(NO_REPLY);
    }
    if let Some(plan) = planning(Some(&conn), request) {
        out["planning"] = plan;
    }
    if closing {
        out["closing"] = json!(CLOSING);
    }
    Ok(out)
}
