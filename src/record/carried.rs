use std::collections::BTreeSet;

use rusqlite::Connection;

use super::book::{Book, Task};
use super::facts::phrase;
use super::log::{self, Spoken};
use super::rules::clock;
use super::turn::wire;
use crate::sql::Sql;

const QUESTION: usize = 2500;
const KEYS: usize = 2500;
const LAST_WORDS: usize = 600;
const ITEMS: usize = 6;
const NAME: usize = 200;
const NAMES: usize = 1200;
const LEAST: usize = 120;

const NOT_RECORDED: &str = "NOT ON THE RECORD YET";
const RECORD_BOTH: &str = "What is marked NOT ON THE RECORD YET was sent and never recorded: this message's turn records both. If it answers the task, mark it now, as it stands.";
const KEY_LEAD: &str = "The key written before it was posed; mark the answer against it:";

pub(super) const GOES_ON: &str = "This lesson goes on from an earlier conversation, now closed. The learner sees one unbroken lesson with one tutor, so answer what they just said as you would have there: no recap they did not ask for, no word about a new conversation, and no question the record answers. What was said before is in the log: when they refer to something that is not below, find it with record (search, then read) before you reply.";

fn size(text: &str) -> usize {
    text.encode_utf16().count()
}

fn start_of(text: &str, room: usize) -> &str {
    let mut used = 0;
    let over = text.char_indices().find(|(_, c)| {
        used += c.len_utf16();
        used > room
    });
    over.map_or(text, |(at, _)| &text[..at])
}

pub(super) fn end_within(text: &str, room: usize) -> String {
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

pub(super) fn ask_again(book: &Book, set_ms: i64, ask: &str) -> Option<String> {
    (crate::study_day::local_day(set_ms) < book.today).then(|| {
        format!(
            "It was set {}. {ask} its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
            book.when(set_ms)
        )
    })
}

fn keys(conn: &Connection, task: &Task) -> rusqlite::Result<Vec<(i64, String)>> {
    let written = conn.rows::<(i64, String, String)>(
        "SELECT o.opening_no, o.ref, o.key
           FROM task_openings l JOIN openings o ON o.opening_no = l.opening_no
          WHERE l.task_no = ?1 ORDER BY o.opening_no DESC",
        [task.no],
    )?;
    let mut taken = BTreeSet::new();
    let mut found = Vec::new();
    for (opening, reference, key) in written {
        let (reference, key) = (reference.trim(), key.trim());
        if taken.insert(reference.to_lowercase()) {
            found.push((opening, format!("- {}: {key}", start_of(reference, NAME))));
        }
    }
    found.reverse();
    Ok(found)
}

fn key_text(keys: &[(i64, String)]) -> Option<String> {
    let whole: Vec<&str> = keys.iter().map(|(_, line)| &**line).collect();
    let whole = whole.join("\n");
    if size(&whole) <= KEYS {
        return (!keys.is_empty()).then(|| format!("{KEY_LEAD}\n{whole}"));
    }
    let openings: Vec<String> = keys
        .iter()
        .map(|(opening, _)| opening.to_string())
        .collect();
    Some(format!(
        "{KEY_LEAD}\n{}\u{2026}\nThe rest of the key is cut here for room. Before you mark what it covers, read it with record (query): SELECT ref, key FROM openings WHERE opening_no IN ({})",
        start_of(&whole, KEYS),
        openings.join(", ")
    ))
}

fn shown(book: &Book, spoken: &Spoken, unmarked: bool, room: usize) -> String {
    let who = if spoken.tutor { "You" } else { "Learner" };
    let source = spoken.said.as_ref().and_then(|said| said.source.as_ref());
    let source = source.map(|source| format!(", source {}", wire(source)));
    let mark = if unmarked {
        format!(", {NOT_RECORDED}")
    } else {
        String::new()
    };
    let text = spoken.text.trim();
    let words = if spoken.tutor {
        end_within(text, room)
    } else if size(text) <= room {
        text.to_owned()
    } else {
        format!(
            "{}\u{2026} (cut here; record read from {} has it whole)",
            start_of(text, room),
            spoken.event
        )
    };
    format!(
        "[{who}, {}{}{mark}]\n{words}",
        moment(book, spoken.at_ms),
        source.unwrap_or_default()
    )
}

fn exchanges(book: &Book, spoken: &[Spoken], unmarked: &[String], mut room: usize) -> Vec<String> {
    let waits = |one: &Spoken| unmarked.contains(&one.event);
    let mut out = Vec::new();
    let mut left = spoken.len();
    while left > 0 && room > 2 * LEAST {
        let one = &spoken[left - 1];
        let whole = size(one.text.trim()) + LEAST;
        let words = if whole <= room { whole } else { room / 2 };
        let line = shown(book, one, waits(one), words);
        room = room.saturating_sub(size(&line) + 2);
        out.push(line);
        left -= 1;
    }
    if let Some(first) = spoken[..left].first() {
        let unmarked = spoken[..left].iter().filter(|one| waits(one)).count();
        out.push(format!(
            "({left} earlier left out for room, {unmarked} of them {NOT_RECORDED}: record read from {} has them.)",
            first.event
        ));
    }
    if !out.is_empty() {
        out.push("Said since, oldest first:".to_owned());
    }
    out.reverse();
    out
}

fn its_words(conn: &Connection, task: &Task, set_by: Option<&str>) -> Option<String> {
    let kept = || {
        let words = "SELECT text FROM task_words WHERE task_no = ?1";
        conn.value(words, [task.no]).ok()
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
            QUESTION,
        )
    };
    let last = book.on_thread(thread).next_back();
    let ended = if last.is_some_and(|last| last.ended) {
        ", and closed that sitting"
    } else {
        ""
    };
    Some(format!(
        "{lead}, {}{ended}, ended:\n{}",
        moment(book, reply.at_ms),
        end_within(&reply.text, room)
    ))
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

fn the_task(book: &Book, task: &Task) -> Vec<String> {
    let set = book.turn(task.turn);
    let items: Vec<&str> = task.items.iter().map(String::as_str).collect();
    let mut out = vec![format!(
        "The open task is {} ({}), posed {}, set {}.",
        start_of(task.reference.trim(), NAME),
        start_of(&items.join(", "), NAMES),
        task.posed.words(),
        moment(book, set.at)
    )];
    let known =
        |item: &String| format!("- {}: {}", book.course.map.named(item), phrase(book, item));
    out.extend(task.items.iter().take(ITEMS).map(known));
    out.extend(key_text(&keys(book.conn, task).unwrap_or_default()));
    let words = its_words(book.conn, task, set.reply_event.as_deref());
    out.extend(
        words.map(|words| format!("Your reply that set it:\n{}", end_within(&words, QUESTION))),
    );
    out
}

pub(super) fn text(book: &Book, thread: &str, room: usize) -> String {
    let conn = book.conn;
    let mut turns = book.on_thread(thread).rev();
    let marked = turns.find_map(|turn| turn.learner_event.as_deref());
    let mut after = said(conn, thread, marked);
    if marked.is_none() {
        let last_reply = after.iter().rposition(|spoken| spoken.tutor);
        after.drain(..last_reply.unwrap_or(0));
    }
    let new = after.iter().filter(|spoken| !spoken.tutor);
    let unmarked: Vec<String> = new.map(|spoken| spoken.event.clone()).collect();
    let mut out = vec![GOES_ON.to_owned()];
    let mut end = Vec::new();
    if !unmarked.is_empty() {
        end.push(RECORD_BOTH.to_owned());
    }
    let spoken = match book.left_open(thread) {
        Some(task) => {
            let set = book.turn(task.turn);
            out.extend(the_task(book, task));
            let unless_taken_up = "If their new message neither answers it nor asks about it, ask";
            end.extend(ask_again(book, set.at, unless_taken_up));
            match &set.reply_event {
                Some(event) => said(conn, thread, Some(event)),
                None => after,
            }
        }
        None if !unmarked.is_empty() => after,
        None => {
            out.extend(no_task_open(book, thread, marked.is_some()));
            Vec::new()
        }
    };
    let end = end.join("\n\n");
    let room = room.saturating_sub(size(&end) + 3 * LEAST);
    let mut out = vec![start_of(&out.join("\n\n"), room).to_owned()];
    let left = room.saturating_sub(size(&out[0]));
    out.extend(exchanges(book, &spoken, &unmarked, left));
    out.push(end);
    out.join("\n\n").trim_end().to_owned()
}
