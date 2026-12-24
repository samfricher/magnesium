use std::collections::BTreeSet;

use rusqlite::Connection;

use super::book::{Book, Task};
use super::facts::phrase;
use super::log::{self, Spoken};
use super::rules::clock;
use super::turn::wire;
use crate::sql::Sql;

const REPLY: usize = 4000;
const ASKED: usize = 1500;
const LAST_WORDS: usize = 600;
const ITEMS: usize = 6;
const NAME: usize = 200;
const NAMES: usize = 1200;
const WAITING: usize = 4;
const LEAST: usize = 120;
const JOIN: usize = 2;

const NOT_RECORDED: &str = "NOT ON THE RECORD YET";
const RECORD_BOTH: &str = "What is marked NOT ON THE RECORD YET was sent and never recorded: this message's turn records both. If it answers the task, mark it now, as it stands.";
const SAID_SINCE: &str = "Said since, oldest first:";
const KEY_LEAD: &str = "The key written before it was posed; mark the answer against it:";
const QUESTION_LEAD: &str = "Your reply that set it:\n";

pub(super) const GOES_ON: &str = "This lesson goes on from an earlier conversation, now closed. The learner sees one unbroken lesson with one tutor, so answer what they just said as you would have there: no recap they did not ask for, no word about a new conversation, and no question the record answers. What was said before is in the log: when they refer to something that is not below, find it with record (search, then read) before you reply.";

fn size(text: &str) -> usize {
    text.encode_utf16().count()
}

fn cost(text: &str) -> usize {
    size(text) + JOIN
}

fn start_of(text: &str, room: usize) -> &str {
    let mut used = 0;
    let over = text.char_indices().find(|(_, c)| {
        used += c.len_utf16();
        used > room
    });
    over.map_or(text, |(at, _)| &text[..at])
}

fn end_within(text: &str, room: usize) -> String {
    let text = text.trim();
    if size(text) <= room {
        return text.to_owned();
    }
    let mut used = 1;
    let over = text.char_indices().rev().find(|(_, c)| {
        used += c.len_utf16();
        used > room
    });
    let start = over.map_or(0, |(at, c)| at + c.len_utf8());
    format!("…{}", &text[start..])
}

fn moment(book: &Book, ms: i64) -> String {
    format!("{} {}", book.when(ms), clock(ms))
}

fn split(room: usize, wants: &[usize]) -> Vec<usize> {
    let mut given = vec![0; wants.len()];
    let mut order: Vec<usize> = (0..wants.len()).collect();
    order.sort_by_key(|at| wants[*at]);
    let mut left = room;
    for (served, at) in order.into_iter().enumerate() {
        given[at] = wants[at].min(left / (wants.len() - served));
        left -= given[at];
    }
    given
}

struct Key {
    opening: Option<i64>,
    line: String,
}

fn keys(conn: &Connection, task: &Task) -> rusqlite::Result<Vec<Key>> {
    let written = conn.rows::<(i64, String, String, Option<String>)>(
        "SELECT o.opening_no, o.ref, o.key,
                (SELECT c.expected FROM checks c WHERE c.opening_no = o.opening_no)
           FROM task_openings l JOIN openings o ON o.opening_no = l.opening_no
          WHERE l.task_no = ?1 ORDER BY o.opening_no DESC",
        [task.no],
    )?;
    let expected =
        conn.row::<(Option<String>,)>("SELECT expected FROM checks WHERE task_no = ?1", [task.no])?;
    let mut taken = BTreeSet::new();
    let mut found = Vec::new();
    for (opening, reference, key, expected) in written {
        let (reference, key) = (reference.trim(), key.trim());
        if taken.insert(reference.to_lowercase()) {
            let expected = expected.map(|value| format!(" (its check expects {value})"));
            let expected = expected.unwrap_or_default();
            found.push(Key {
                opening: Some(opening),
                line: format!("- {}: {key}{expected}", start_of(reference, NAME)),
            });
        }
    }
    found.extend(
        expected
            .and_then(|(expected,)| expected)
            .map(|expected| Key {
                opening: None,
                line: format!(
                    "- {}: its check expects {}",
                    start_of(task.reference.trim(), NAME),
                    start_of(&expected, LAST_WORDS)
                ),
            }),
    );
    found.reverse();
    Ok(found)
}

fn key_lines(keys: &[Key], room: usize) -> Vec<String> {
    let rest = |keys: &[Key]| {
        let openings = keys.iter().filter_map(|key| Some(key.opening?.to_string()));
        format!(
            "The rest of the key is cut here for room. Before you mark what it covers, read it with record (query): SELECT ref, key FROM openings WHERE opening_no IN ({})",
            openings.collect::<Vec<_>>().join(", ")
        )
    };
    if keys.is_empty() {
        return Vec::new();
    }
    let mut left = room.saturating_sub(cost(KEY_LEAD));
    let whole: usize = keys.iter().map(|key| cost(&key.line)).sum();
    if whole > left {
        left = left.saturating_sub(cost(&rest(keys)));
    }
    let mut kept = vec![KEY_LEAD.to_owned()];
    for (at, key) in keys.iter().enumerate() {
        let cost = cost(&key.line);
        if cost > left {
            if left >= LEAST {
                kept.push(format!("{}…", start_of(&key.line, left - JOIN - 1)));
            }
            kept.push(rest(&keys[at..]));
            break;
        }
        left -= cost;
        kept.push(key.line.clone());
    }
    kept
}

fn names_of(task: &Task) -> String {
    let mut left = NAMES;
    let fits = |item: &&String| {
        let fits = cost(item) <= left;
        left = left.saturating_sub(cost(item));
        fits
    };
    let kept: Vec<&str> = task
        .items
        .iter()
        .take_while(fits)
        .map(String::as_str)
        .collect();
    let names = kept.join(", ");
    match task.items.len() - kept.len() {
        0 => names,
        more => format!(
            "{names} and {more} more, in record (query): SELECT item FROM task_items WHERE task_no = {}",
            task.no
        ),
    }
}

struct Line<'a> {
    spoken: &'a Spoken,
    head: String,
    unmarked: bool,
    shown: Option<String>,
}

impl<'a> Line<'a> {
    fn new(book: &Book, spoken: &'a Spoken, unmarked: &[String]) -> Self {
        let unmarked = unmarked.contains(&spoken.event);
        let who = if spoken.tutor { "You" } else { "Learner" };
        let mut head = format!("[{who}, {}", moment(book, spoken.at_ms));
        let said = spoken.said.as_ref();
        if let Some(sure) = said.and_then(|said| said.confidence.as_ref()) {
            head.push_str(&format!(", confidence {}", wire(sure)));
        }
        if let Some(source) = said.and_then(|said| said.source.as_ref()) {
            head.push_str(&format!(", source {}", wire(source)));
        }
        if unmarked {
            head.push_str(&format!(", {NOT_RECORDED}"));
        }
        Self {
            spoken,
            head: head + "]",
            unmarked,
            shown: None,
        }
    }

    fn up_to(&self, words: usize) -> usize {
        size(&self.head) + 1 + words + JOIN
    }

    fn cost(&self) -> usize {
        self.up_to(size(self.spoken.text.trim()))
    }

    fn wanted(&self) -> usize {
        if self.spoken.tutor {
            self.cost().min(self.up_to(ASKED))
        } else {
            self.cost()
        }
    }

    fn taken(&self) -> usize {
        self.shown.as_deref().map_or(0, cost)
    }

    fn show(&mut self, room: usize) {
        let text = self.spoken.text.trim();
        let left = room.saturating_sub(self.up_to(0));
        let rest = format!(
            "… (cut here; record read from {} has it whole)",
            self.spoken.event
        );
        let words = if self.cost() <= room {
            text.to_owned()
        } else if self.spoken.tutor && left > LEAST {
            end_within(text, left)
        } else if !self.spoken.tutor && left > LEAST + size(&rest) {
            format!("{}{rest}", start_of(text, left - size(&rest)))
        } else {
            return;
        };
        self.shown = Some(format!("{}\n{words}", self.head));
    }
}

fn must_be_seen(lines: &[Line]) -> BTreeSet<usize> {
    let last_reply = |lines: &[Line]| lines.iter().rposition(|line| line.spoken.tutor);
    let first_unmarked = lines.iter().position(|line| line.unmarked);
    let asked_before = last_reply(&lines[..first_unmarked.unwrap_or(0)]);
    let waiting = (0..lines.len()).rev().filter(|at| lines[*at].unmarked);
    waiting
        .take(WAITING)
        .chain(asked_before)
        .chain(last_reply(lines))
        .collect()
}

fn left_out(lines: &[Line]) -> Option<String> {
    let out: Vec<&Line> = lines.iter().filter(|line| line.shown.is_none()).collect();
    let first = &out.first()?.spoken.event;
    let (are, them) = match out.len() {
        1 => ("1 message is".to_owned(), "it"),
        more => (format!("{more} messages are"), "them"),
    };
    let unmarked = match out.iter().filter(|line| line.unmarked).count() {
        0 => String::new(),
        unmarked => format!(", {unmarked} {NOT_RECORDED}"),
    };
    Some(format!(
        "({are} left out for room{unmarked}: record read from {first} has {them}.)"
    ))
}

fn its_words(conn: &Connection, task: &Task, set_by: Option<&str>) -> Option<String> {
    let kept = || {
        let words = conn.row("SELECT text FROM task_words WHERE task_no = ?1", [task.no]);
        words.ok().flatten().map(|(text,)| text)
    };
    set_by
        .and_then(|event| log::text(conn, event))
        .or_else(kept)
}

fn no_task_open(book: &Book, thread: &str, recorded: bool) -> Option<String> {
    let spoken = said(book.conn, thread, None);
    let reply = spoken.iter().rfind(|spoken| spoken.tutor)?;
    let (lead, room) = if recorded {
        ("No task is open. Your last reply", LAST_WORDS)
    } else {
        (
            "This lesson has no tasks on the record yet, so one your last reply set may still be open. That reply",
            REPLY,
        )
    };
    let mut turns = book.turns.iter();
    let ended = match turns.rfind(|turn| turn.thread == thread) {
        Some(last) if last.ended => ", and closed that sitting",
        _ => "",
    };
    Some(format!(
        "{lead}, {}{ended}, ended:\n{}",
        moment(book, reply.at_ms),
        end_within(&reply.text, room)
    ))
}

fn last_marked<'a>(book: &'a Book, thread: &str) -> Option<&'a str> {
    let own = book.turns.iter().rev().filter(|turn| turn.thread == thread);
    own.filter_map(|turn| turn.learner_event.as_deref()).next()
}

fn said(conn: &Connection, thread: &str, from: Option<&str>) -> Vec<Spoken> {
    let mut spoken = log::spoken(conn, thread, from);
    let Some(new) = spoken.pop_if(|last| !last.tutor) else {
        return spoken;
    };
    let again = |last: &mut Spoken| !last.tutor && last.text.trim() == new.text.trim();
    while spoken.pop_if(again).is_some() {}
    spoken
}

pub(super) fn text(book: &Book, thread: &str, room: usize) -> String {
    let conn = book.conn;
    let marked = last_marked(book, thread);
    let after = marked
        .map(|event| said(conn, thread, Some(event)))
        .unwrap_or_default();
    let new = after.iter().filter(|spoken| !spoken.tutor);
    let unmarked: Vec<String> = new.map(|spoken| spoken.event.clone()).collect();
    let mut tasks = book.tasks.iter();
    let task = tasks.rfind(|task| task.closed.is_none() && task.thread == thread);
    let mut opening = vec![GOES_ON.to_owned()];
    let (mut question, mut key, mut ask_again) = (None, Vec::new(), None);
    let spoken = match task {
        Some(task) => {
            let set = book.turn(task.turn);
            opening.push(format!(
                "The open task is {} ({}), posed {}, set {}.",
                start_of(task.reference.trim(), NAME),
                names_of(task),
                task.posed.words(),
                moment(book, set.at)
            ));
            key = keys(conn, task).unwrap_or_default();
            question = its_words(conn, task, set.reply_event.as_deref());
            ask_again = (crate::sittings::local_day(set.at) < book.today).then(|| format!(
                "It was set {}. If their new message neither answers it nor asks about it, ask its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
                book.when(set.at)
            ));
            match &set.reply_event {
                Some(event) => said(conn, thread, Some(event)),
                None => after,
            }
        }
        None if !unmarked.is_empty() => after,
        None => {
            opening.extend(no_task_open(book, thread, marked.is_some()));
            Vec::new()
        }
    };
    let line = |spoken| Line::new(book, spoken, &unmarked);
    let mut lines: Vec<Line> = spoken.iter().map(line).collect();

    let most_left_out = left_out(&lines);
    let around = opening.iter().chain(&ask_again).chain(&most_left_out);
    let around =
        around.map(|text| cost(text)).sum::<usize>() + cost(RECORD_BOTH) + cost(SAID_SINCE);
    let mut left = room.saturating_sub(around);

    let seen = must_be_seen(&lines);
    let wants: Vec<usize> = seen.iter().map(|at| lines[*at].wanted()).collect();
    let lead = cost(QUESTION_LEAD);
    let asked = question
        .as_ref()
        .map(|words| lead + size(words.trim()).min(ASKED));
    let whole_key = key.iter().map(|key| cost(&key.line)).sum::<usize>();
    let shares = split(
        left,
        &[
            asked.unwrap_or(0),
            if key.is_empty() {
                0
            } else {
                cost(KEY_LEAD) + whole_key
            },
            wants.iter().sum(),
        ],
    );
    let key = key_lines(&key, shares[1]);
    left = left.saturating_sub(key.iter().map(|line| cost(line)).sum());
    for (at, share) in seen.iter().zip(split(shares[2], &wants)) {
        lines[*at].show(share);
        left = left.saturating_sub(lines[*at].taken());
    }
    let question = question.map(|words| {
        let room = left.saturating_sub(lead).min(REPLY);
        format!("{QUESTION_LEAD}{}", end_within(&words, room))
    });
    left = left.saturating_sub(question.as_deref().map_or(0, cost));
    for at in seen.iter().rev().filter(|at| spoken[**at].tutor) {
        let line = &mut lines[*at];
        left += line.taken();
        line.show(left.min(line.up_to(REPLY)));
        left = left.saturating_sub(line.taken());
    }
    let mut out = opening;
    for item in task.iter().flat_map(|task| &task.items).take(ITEMS) {
        let line = format!("- {}: {}", book.view.named(item), phrase(book, item));
        if cost(&line) > left {
            break;
        }
        left -= cost(&line);
        out.push(line);
    }
    for line in lines.iter_mut().rev().filter(|line| line.shown.is_none()) {
        if line.cost() > left {
            break;
        }
        line.show(left);
        left = left.saturating_sub(line.taken());
    }
    let waits = lines
        .iter()
        .any(|line| line.unmarked && line.shown.is_some());
    out.extend(key);
    out.extend(question);
    let left_out = left_out(&lines);
    let shown = lines.into_iter().filter_map(|line| line.shown);
    let exchanges: Vec<String> = left_out.into_iter().chain(shown).collect();
    if !exchanges.is_empty() {
        out.push(SAID_SINCE.to_owned());
        out.extend(exchanges);
    }
    out.extend(waits.then(|| RECORD_BOTH.to_owned()));
    out.extend(ask_again);
    start_of(&out.join("\n\n"), room).to_owned()
}
