use rusqlite::{Connection, OptionalExtension};

use super::facts::{phrase, rows, when};
use super::search::{self, Spoken};
use super::turn::PART_MARKS;
use crate::course_map::RecordView;
use crate::workspace::Workspace;

pub(super) const ROOM: usize = 8800;
const SETTING: usize = 4000;
const KEYS: usize = 2400;
const ITEMS: usize = 6;
const LAST_WORDS: usize = 600;
const LEAST: usize = 400;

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

fn keys(conn: &Connection, task: &Task) -> Vec<String> {
    let whole = task.reference.trim().to_lowercase();
    let written = rows(
        conn,
        "SELECT o.ref, o.key, o.turn_no = ?1, (SELECT c.expected FROM checks c WHERE c.opening_no = o.opening_no)
           FROM openings o
          WHERE o.turn_no <= ?1
            AND o.opening_no = (SELECT max(p.opening_no) FROM openings p WHERE p.ref = o.ref AND p.turn_no <= ?1)
          ORDER BY o.opening_no",
        [task.turn_no],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, Option<String>>(3)?,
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
    let by_name = written.iter().any(|(reference, ..)| named(reference));
    let mut lines = Vec::new();
    for (reference, key, with_task, expected) in &written {
        if !(named(reference) || (!by_name && *with_task)) {
            continue;
        }
        let expected = expected
            .as_ref()
            .map(|value| format!(" (its check expects {value})"))
            .unwrap_or_default();
        lines.push(format!("- {}: {}{expected}", reference.trim(), key.trim()));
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
    if let Some(expected) = expected {
        lines.push(format!(
            "- {}: its check expects {expected}",
            task.reference.trim()
        ));
    }
    if lines.is_empty() {
        return lines;
    }
    let mut kept =
        vec!["The key written before it was posed; mark the answer against it:".to_owned()];
    let mut room = KEYS;
    for line in lines {
        if size(&line) > room {
            if room >= LEAST {
                kept.push(format!("{}…", start_of(&line, room)));
            }
            kept.push(format!(
                "The rest of the key is cut here for room. Read it with record (query): SELECT ref, key FROM record.openings WHERE turn_no <= {} ORDER BY opening_no DESC LIMIT 12",
                task.turn_no
            ));
            break;
        }
        room -= size(&line);
        kept.push(line);
    }
    kept
}

fn items(
    conn: &Connection,
    view: Option<&RecordView>,
    task: &Task,
    now_ms: i64,
) -> (Vec<String>, Vec<String>) {
    let named = rows(
        conn,
        "SELECT item FROM task_items WHERE task_no = ?1 ORDER BY item",
        [task.task_no],
        |r| r.get::<_, String>(0),
    );
    let lines = named
        .iter()
        .take(ITEMS)
        .map(|item| {
            let title = view
                .and_then(|v| v.items.get(item))
                .map(|title| format!(" ({title})"))
                .unwrap_or_default();
            format!("- {item}{title}: {}", phrase(conn, item, now_ms))
        })
        .collect();
    (named, lines)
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

fn exchanges(spoken: &[Spoken], unmarked: &[String], room: usize, now_ms: i64) -> Vec<String> {
    let mut kept = Vec::new();
    let mut left = room;
    let mut out = spoken.len();
    for (at, said) in spoken.iter().enumerate().rev() {
        let waiting = if unmarked.contains(&said.event) {
            ", NOT ON THE RECORD YET"
        } else {
            ""
        };
        let head = format!(
            "[{}, {}{}{waiting}]",
            if said.tutor { "You" } else { "Learner" },
            moment(said.at_ms, now_ms),
            chosen(said),
        );
        let text = said.text.trim();
        let cost = size(&head) + size(text) + 2;
        if cost <= left {
            left -= cost;
            out = at;
            kept.push(format!("{head}\n{text}"));
            continue;
        }
        let spare = left.saturating_sub(size(&head) + 80);
        if spare >= LEAST && (kept.is_empty() || !waiting.is_empty()) {
            out = at;
            kept.push(if said.tutor {
                format!("{head}\n…{}", end_of(text, spare))
            } else {
                format!(
                    "{head}\n{}… (cut here; record read from {} has it whole)",
                    start_of(text, spare),
                    said.event
                )
            });
        }
        break;
    }
    if out > 0 && out <= spoken.len() && !spoken.is_empty() {
        kept.push(format!(
            "({} earlier {} left out for room: record read from {} has {}.)",
            out,
            if out == 1 {
                "message is"
            } else {
                "messages are"
            },
            spoken[0].event,
            if out == 1 { "it" } else { "them" },
        ));
    }
    kept.reverse();
    kept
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

pub(super) fn text(
    workspace: &Workspace,
    conn: &Connection,
    view: Option<&RecordView>,
    thread: &str,
    now_ms: i64,
) -> String {
    let mut lines = vec![GOES_ON.to_owned()];
    let said = |threads: &[&str], from: Option<&str>| {
        let mut spoken = search::spoken(workspace, threads, from);
        if spoken.last().is_some_and(|last| !last.tutor) {
            spoken.pop();
        }
        spoken
    };
    let marked = last_marked(conn, thread);
    let after = marked
        .as_deref()
        .map(|event| said(&[thread], Some(event)))
        .unwrap_or_default();
    let unmarked: Vec<String> = after
        .iter()
        .filter(|spoken| !spoken.tutor)
        .map(|spoken| spoken.event.clone())
        .collect();
    let mut closing = Vec::new();
    if !unmarked.is_empty() {
        closing.push("What is marked NOT ON THE RECORD YET was sent and never recorded: this message's turn records both. If it answers the task, mark it now, as it stands.".to_owned());
    }
    let spoken = match open_task(conn, thread) {
        Some(task) => {
            let (named, about) = items(conn, view, &task, now_ms);
            let posed = match task.posed.as_str() {
                "step_supplied" => "with a step supplied",
                "new_setting" => "in a new setting",
                _ => "as the source poses it",
            };
            lines.push(format!(
                "The open task is {} ({}), posed {posed}, set {}.",
                task.reference,
                named.join(", "),
                moment(task.at_ms, now_ms)
            ));
            lines.extend(about);
            lines.extend(keys(conn, &task));
            let setting = task
                .set_by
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
                });
            if let Some(setting) = setting {
                let whole = setting.trim();
                let kept = end_of(whole, SETTING);
                let cut = if kept.len() < whole.len() { "…" } else { "" };
                lines.push(format!("Your reply that set it:\n{cut}{kept}"));
            }
            if crate::sittings::local_day(task.at_ms) < crate::sittings::local_day(now_ms) {
                closing.push(format!(
                    "It was set {}. If their new message neither answers it nor asks about it, ask its question again as it stands, with no recap, rule or reminder before it: what comes back unaided shows what stayed.",
                    when(task.at_ms, now_ms)
                ));
            }
            let mut threads = vec![task.thread.as_str()];
            if task.thread != thread {
                threads.push(thread);
            }
            task.set_by
                .as_deref()
                .map(|event| said(&threads, Some(event)))
                .unwrap_or(after)
        }
        None if !unmarked.is_empty() => after
            .into_iter()
            .skip_while(|spoken| spoken.tutor)
            .collect(),
        None => {
            let last = said(&[thread], None)
                .into_iter()
                .rev()
                .find(|spoken| spoken.tutor);
            if let Some(last) = last {
                let whole = last.text.trim();
                let kept = end_of(
                    whole,
                    if marked.is_some() {
                        LAST_WORDS
                    } else {
                        SETTING
                    },
                );
                let cut = if kept.len() < whole.len() { "…" } else { "" };
                let ended = if ended_since(conn, thread) {
                    ", and closed that sitting"
                } else {
                    ""
                };
                let lead = if marked.is_some() {
                    "No task is open. Your last reply"
                } else {
                    "This lesson has no tasks on the record yet, so one your last reply set may still be open. That reply"
                };
                lines.push(format!(
                    "{lead}, {}{ended}, ended:\n{cut}{kept}",
                    moment(last.at_ms, now_ms)
                ));
            }
            Vec::new()
        }
    };
    if !spoken.is_empty() {
        let used: usize = lines
            .iter()
            .chain(&closing)
            .map(|line| size(line) + 2)
            .sum();
        lines.push("Said since, oldest first:".to_owned());
        lines.extend(exchanges(
            &spoken,
            &unmarked,
            ROOM.saturating_sub(used + 200),
            now_ms,
        ));
    }
    lines.extend(closing);
    lines.join("\n\n")
}
