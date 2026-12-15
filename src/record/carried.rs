use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension};

use super::facts::{phrase, rows, sitting_start, when};
use super::search::{self, Spoken};
use super::turn::PART_MARKS;
use crate::course_map::RecordView;
use crate::workspace::Workspace;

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

pub(super) const GOES_ON: &str = "This lesson goes on from an earlier conversation, now closed. The learner sees one unbroken lesson with one tutor, so answer what they just said as you would have there: no recap they did not ask for, no word about a new conversation, and no question the record answers. What was said before is in the log: when they refer to something that is not below, find it with record (search, then read) before you reply.";

struct Task {
    turn_no: i64,
    task_no: i64,
    reference: String,
    posed: String,
    thread: String,
    at_ms: i64,
    set_by: Option<String>,
}

fn open_task(conn: &Connection, thread: &str) -> Option<Task> {
    conn.query_row(
        "SELECT k.turn_no, k.task_no, k.ref, k.posed, k.thread, t.at_ms, t.reply_event
           FROM tasks k JOIN turns t ON t.turn_no = k.turn_no
          WHERE k.closed_turn IS NULL
            AND (k.thread = ?1 OR NOT EXISTS(SELECT 1 FROM tasks m WHERE m.thread = ?1))
          ORDER BY k.task_no DESC LIMIT 1",
        [thread],
        |r| {
            Ok(Task {
                turn_no: r.get(0)?,
                task_no: r.get(1)?,
                reference: r.get(2)?,
                posed: r.get(3)?,
                thread: r.get(4)?,
                at_ms: r.get(5)?,
                set_by: r.get(6)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn size(text: &str) -> usize {
    text.encode_utf16().count()
}

fn start_of(text: &str, room: usize) -> &str {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        used += c.len_utf16();
        if used > room {
            return &text[..at];
        }
    }
    text
}

fn end_of(text: &str, room: usize) -> &str {
    let mut used = 0;
    for (at, c) in text.char_indices().rev() {
        used += c.len_utf16();
        if used > room {
            return &text[at + c.len_utf8()..];
        }
    }
    text
}

fn moment(ms: i64, now_ms: i64) -> String {
    let clock = chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default();
    format!("{} {clock}", when(ms, now_ms))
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

fn keys(conn: &Connection, task: &Task) -> Vec<Key> {
    let reference = task.reference.trim();
    let whole = reference.to_lowercase();
    let written = rows(
        conn,
        "SELECT o.opening_no, o.ref, o.key, o.turn_no = ?1,
                EXISTS(SELECT 1 FROM json_each(o.items_json) i JOIN task_items k ON k.item = i.value
                        WHERE k.task_no = ?2),
                (SELECT c.expected FROM checks c WHERE c.opening_no = o.opening_no)
           FROM openings o
          WHERE o.turn_no <= ?1 AND o.at_ms >= ?3
            AND NOT (?4 AND EXISTS(SELECT 1 FROM tasks k WHERE k.ref = o.ref COLLATE NOCASE
                                      AND k.turn_no >= o.turn_no AND k.turn_no < ?1))
          ORDER BY o.opening_no DESC",
        rusqlite::params![
            task.turn_no,
            task.task_no,
            sitting_start(conn, task.at_ms),
            task.posed == "new_setting"
        ],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, bool>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        },
    );
    let named = |reference: &str| {
        let reference = reference.trim().to_lowercase();
        reference == whole
            || reference
                .strip_prefix(&whole)
                .is_some_and(|rest| rest.starts_with(PART_MARKS))
    };
    let by_name = written
        .iter()
        .any(|(_, reference, _, with_task, shared, _)| named(reference) && (*with_task || *shared));
    let mut taken = BTreeSet::new();
    let mut found = Vec::new();
    for (opening, reference, key, with_task, shared, expected) in written {
        let its_own = if by_name {
            named(&reference) && (with_task || shared)
        } else {
            with_task && shared
        };
        if !its_own || !taken.insert(reference.trim().to_lowercase()) {
            continue;
        }
        let expected = expected
            .map(|value| format!(" (its check expects {value})"))
            .unwrap_or_default();
        found.push(Key {
            opening: Some(opening),
            line: format!(
                "- {}: {}{expected}",
                start_of(reference.trim(), NAME),
                key.trim()
            ),
        });
    }
    let expected: Option<String> = conn
        .query_row(
            "SELECT expected FROM checks WHERE task_no = ?1",
            [task.task_no],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    found.extend(expected.map(|expected| Key {
        opening: None,
        line: format!(
            "- {}: its check expects {}",
            start_of(reference, NAME),
            start_of(&expected, LAST_WORDS)
        ),
    }));
    found.reverse();
    found
}

const KEY_LEAD: &str = "The key written before it was posed; mark the answer against it:";

fn key_lines(keys: &[Key], room: usize) -> Vec<String> {
    let whole = |keys: &[Key]| keys.iter().map(|key| size(&key.line) + JOIN).sum::<usize>();
    let rest = |keys: &[Key]| {
        let openings = keys
            .iter()
            .filter_map(|key| key.opening)
            .map(|no| no.to_string())
            .collect::<Vec<_>>();
        format!(
            "The rest of the key is cut here for room. Before you mark what it covers, read it with record (query): SELECT ref, key FROM record.openings WHERE opening_no IN ({})",
            openings.join(", ")
        )
    };
    let mut left = room.saturating_sub(size(KEY_LEAD) + JOIN);
    if keys.is_empty() {
        return Vec::new();
    }
    let mut kept = vec![KEY_LEAD.to_owned()];
    if whole(keys) <= left {
        kept.extend(keys.iter().map(|key| key.line.clone()));
        return kept;
    }
    left = left.saturating_sub(size(&rest(keys)) + JOIN);
    for (at, key) in keys.iter().enumerate() {
        let cost = size(&key.line) + JOIN;
        if cost <= left {
            left -= cost;
            kept.push(key.line.clone());
            continue;
        }
        if left >= LEAST {
            kept.push(format!("{}…", start_of(&key.line, left - JOIN - 1)));
        }
        kept.push(rest(&keys[at..]));
        break;
    }
    kept
}

fn items_of(conn: &Connection, task: &Task) -> Vec<String> {
    rows(
        conn,
        "SELECT item FROM task_items WHERE task_no = ?1 ORDER BY item",
        [task.task_no],
        |r| r.get::<_, String>(0),
    )
}

fn names_of(items: &[String], task: &Task) -> String {
    let mut left = NAMES;
    let kept = items
        .iter()
        .take_while(|item| {
            let cost = size(item) + JOIN;
            let fits = cost <= left;
            left = left.saturating_sub(cost);
            fits
        })
        .map(String::as_str)
        .collect::<Vec<_>>();
    let more = items.len() - kept.len();
    if more == 0 {
        return kept.join(", ");
    }
    format!(
        "{} and {more} more, in record (query): SELECT item FROM record.task_items WHERE task_no = {}",
        kept.join(", "),
        task.task_no
    )
}

fn about(
    conn: &Connection,
    view: Option<&RecordView>,
    items: &[String],
    now_ms: i64,
) -> Vec<String> {
    items
        .iter()
        .take(ITEMS)
        .map(|item| {
            let title = view
                .and_then(|v| v.items.get(item))
                .map(|title| format!(" ({title})"))
                .unwrap_or_default();
            format!("- {item}{title}: {}", phrase(conn, item, now_ms))
        })
        .collect()
}

fn end_within(text: &str, room: usize) -> String {
    let whole = text.trim();
    if size(whole) <= room {
        return whole.to_owned();
    }
    format!("…{}", end_of(whole, room.saturating_sub(1)))
}

fn chosen(spoken: &Spoken) -> String {
    let Some(said) = &spoken.said else {
        return String::new();
    };
    let mut words = String::new();
    if let Some(sure) = &said.confidence {
        words.push_str(&format!(", confidence {}", super::turn::wire(sure)));
    }
    if let Some(source) = &said.source {
        words.push_str(&format!(", source {}", super::turn::wire(source)));
    }
    words
}

struct Line<'a> {
    spoken: &'a Spoken,
    head: String,
    unmarked: bool,
    shown: Option<String>,
}

impl<'a> Line<'a> {
    fn new(spoken: &'a Spoken, unmarked: &[String], now_ms: i64) -> Self {
        let unmarked = unmarked.contains(&spoken.event);
        let head = format!(
            "[{}, {}{}{}]",
            if spoken.tutor { "You" } else { "Learner" },
            moment(spoken.at_ms, now_ms),
            chosen(spoken),
            if unmarked {
                format!(", {NOT_RECORDED}")
            } else {
                String::new()
            }
        );
        Self {
            spoken,
            head,
            unmarked,
            shown: None,
        }
    }

    fn cost(&self) -> usize {
        size(&self.head) + 1 + size(self.spoken.text.trim()) + JOIN
    }

    fn up_to(&self, words: usize) -> usize {
        size(&self.head) + 1 + words + JOIN
    }

    fn wanted(&self) -> usize {
        if self.spoken.tutor {
            self.cost().min(self.up_to(ASKED))
        } else {
            self.cost()
        }
    }

    fn taken(&self) -> usize {
        self.shown.as_deref().map_or(0, |shown| size(shown) + JOIN)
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

fn must_be_seen(lines: &[Line]) -> Vec<usize> {
    let first_unmarked = lines.iter().position(|line| line.unmarked);
    let asked_before = lines[..first_unmarked.unwrap_or(0)]
        .iter()
        .rposition(|line| line.spoken.tutor);
    let last_reply = lines.iter().rposition(|line| line.spoken.tutor);
    let mut found: BTreeSet<usize> = asked_before.into_iter().chain(last_reply).collect();
    found.extend(
        (0..lines.len())
            .rev()
            .filter(|at| lines[*at].unmarked)
            .take(WAITING),
    );
    found.into_iter().collect()
}

fn left_out(lines: &[Line]) -> Option<String> {
    let out = lines
        .iter()
        .filter(|line| line.shown.is_none())
        .collect::<Vec<_>>();
    let first = out.first()?;
    let unmarked = out.iter().filter(|line| line.unmarked).count();
    Some(format!(
        "({} left out for room{}: record read from {} has {}.)",
        if out.len() == 1 {
            "1 message is".to_owned()
        } else {
            format!("{} messages are", out.len())
        },
        if unmarked == 0 {
            String::new()
        } else {
            format!(", {unmarked} {NOT_RECORDED}")
        },
        first.spoken.event,
        if out.len() == 1 { "it" } else { "them" },
    ))
}

fn last_marked(conn: &Connection, thread: &str) -> Option<String> {
    conn.query_row(
        "SELECT learner_event FROM turns WHERE thread = ?1 AND learner_event IS NOT NULL
          ORDER BY turn_no DESC LIMIT 1",
        [thread],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn ended_since(conn: &Connection, thread: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sitting_ends
                        WHERE turn_no = (SELECT max(turn_no) FROM turns WHERE thread = ?1))",
        [thread],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

fn its_words(workspace: &Workspace, conn: &Connection, task: &Task) -> Option<String> {
    task.set_by
        .as_deref()
        .and_then(|event| search::event_text(workspace, event))
        .or_else(|| {
            conn.query_row(
                "SELECT text FROM task_words WHERE task_no = ?1",
                [task.task_no],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        })
}

fn no_task_open(
    workspace: &Workspace,
    conn: &Connection,
    thread: &str,
    recorded: bool,
    now_ms: i64,
) -> Option<String> {
    let last = said(workspace, &[thread], None)
        .into_iter()
        .rev()
        .find(|spoken| spoken.tutor)?;
    let (lead, room) = if recorded {
        ("No task is open. Your last reply", LAST_WORDS)
    } else {
        (
            "This lesson has no tasks on the record yet, so one your last reply set may still be open. That reply",
            REPLY,
        )
    };
    let ended = if ended_since(conn, thread) {
        ", and closed that sitting"
    } else {
        ""
    };
    Some(format!(
        "{lead}, {}{ended}, ended:\n{}",
        moment(last.at_ms, now_ms),
        end_within(&last.text, room)
    ))
}

fn said(workspace: &Workspace, threads: &[&str], from: Option<&str>) -> Vec<Spoken> {
    let mut spoken = search::spoken(workspace, threads, from);
    let Some(new) = spoken.pop_if(|last| !last.tutor) else {
        return spoken;
    };
    while spoken
        .pop_if(|last| !last.tutor && last.text.trim() == new.text.trim())
        .is_some()
    {}
    spoken
}

pub(super) fn text(
    workspace: &Workspace,
    conn: &Connection,
    view: Option<&RecordView>,
    thread: &str,
    now_ms: i64,
    room: usize,
) -> String {
    let marked = last_marked(conn, thread);
    let after = marked
        .as_deref()
        .map(|event| said(workspace, &[thread], Some(event)))
        .unwrap_or_default();
    let unmarked: Vec<String> = after
        .iter()
        .filter(|spoken| !spoken.tutor)
        .map(|spoken| spoken.event.clone())
        .collect();
    let task = open_task(conn, thread);
    let mut opening = vec![GOES_ON.to_owned()];
    let (mut question, mut key, mut items) = (None, Vec::new(), Vec::new());
    let mut ask_again = None;
    let spoken = match &task {
        Some(task) => {
            items = items_of(conn, task);
            let posed = match task.posed.as_str() {
                "step_supplied" => "with a step supplied",
                "new_setting" => "in a new setting",
                _ => "as the source poses it",
            };
            opening.push(format!(
                "The open task is {} ({}), posed {posed}, set {}.",
                start_of(task.reference.trim(), NAME),
                names_of(&items, task),
                moment(task.at_ms, now_ms)
            ));
            key = keys(conn, task);
            question = its_words(workspace, conn, task);
            if crate::sittings::local_day(task.at_ms) < crate::sittings::local_day(now_ms) {
                ask_again = Some(format!(
                    "It was set {}. If their new message neither answers it nor asks about it, ask its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
                    when(task.at_ms, now_ms)
                ));
            }
            let mut threads = vec![task.thread.as_str()];
            if task.thread != thread {
                threads.push(thread);
            }
            match task.set_by.as_deref() {
                Some(event) => said(workspace, &threads, Some(event)),
                None => after,
            }
        }
        None if !unmarked.is_empty() => after,
        None => {
            opening.extend(no_task_open(
                workspace,
                conn,
                thread,
                marked.is_some(),
                now_ms,
            ));
            Vec::new()
        }
    };
    let mut lines = spoken
        .iter()
        .map(|spoken| Line::new(spoken, &unmarked, now_ms))
        .collect::<Vec<_>>();

    const QUESTION_LEAD: &str = "Your reply that set it:\n";
    let cost = |text: &str| size(text) + JOIN;
    let around = opening
        .iter()
        .map(String::as_str)
        .chain(ask_again.as_deref())
        .chain([RECORD_BOTH, SAID_SINCE])
        .map(cost)
        .sum::<usize>()
        + left_out(&lines).as_deref().map_or(0, cost);
    let mut left = room.saturating_sub(around);

    let seen = must_be_seen(&lines);
    let wants = seen
        .iter()
        .map(|at| lines[*at].wanted())
        .collect::<Vec<_>>();
    let lead = cost(QUESTION_LEAD);
    let shares = split(
        left,
        &[
            question
                .as_deref()
                .map_or(0, |words| lead + size(words.trim()).min(ASKED)),
            if key.is_empty() {
                0
            } else {
                cost(KEY_LEAD) + key.iter().map(|key| cost(&key.line)).sum::<usize>()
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
    let mut known = Vec::new();
    for line in about(conn, view, &items, now_ms) {
        if cost(&line) > left {
            break;
        }
        left -= cost(&line);
        known.push(line);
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
    let mut out = opening;
    out.extend(known);
    out.extend(key);
    out.extend(question);
    let mut exchanges = left_out(&lines).into_iter().collect::<Vec<_>>();
    exchanges.extend(lines.into_iter().filter_map(|line| line.shown));
    if !exchanges.is_empty() {
        out.push(SAID_SINCE.to_owned());
        out.extend(exchanges);
    }
    out.extend(waits.then(|| RECORD_BOTH.to_owned()));
    out.extend(ask_again);
    start_of(&out.join("\n\n"), room).to_owned()
}
