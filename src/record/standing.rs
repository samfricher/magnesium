use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::store::fail;

pub(crate) const FILE: &str = "standing.jsonl";
pub(crate) const WORDS_BYTES: usize = 300;
pub(crate) const AT_MOST: usize = 12;
pub(crate) const MESSAGE_BYTES: usize = 900;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) id: String,
    pub(crate) words: String,
    pub(crate) every_course: bool,
    pub(crate) at_ms: i64,
}

#[cfg(test)]
thread_local! {
    static SHARED: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn share_in(folder: Option<&std::path::Path>) {
    SHARED.with(|shared| *shared.borrow_mut() = folder.map(std::path::Path::to_owned));
}

fn shared_folder() -> Option<PathBuf> {
    #[cfg(test)]
    {
        SHARED.with(|shared| shared.borrow().clone())
    }
    #[cfg(not(test))]
    {
        crate::workspace::GlobalPaths::resolve()
            .ok()
            .map(|paths| paths.root().to_owned())
    }
}

fn unread(error: impl std::fmt::Display) -> String {
    format!("the requests kept for every course could not be opened: {error}")
}

fn open_shared(write: bool) -> Result<Option<File>, String> {
    let Some(folder) = shared_folder() else {
        return if write {
            Err(unread("this computer gave no folder for them"))
        } else {
            Ok(None)
        };
    };
    let path = folder.join(FILE);
    crate::workspace::reject_symlink_components(&path, &folder).map_err(unread)?;
    let mut options = OpenOptions::new();
    options.read(true);
    if write {
        std::fs::create_dir_all(&folder).map_err(unread)?;
        options.append(true).create(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    match options.open(&path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if !write && error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(unread(error)),
    }
}

fn lines_of(file: &File) -> Result<Vec<Value>, String> {
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 64 * 1024)
        .read_to_string(&mut text)
        .map_err(unread)?;
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

fn live(lines: &[Value]) -> Vec<Wish> {
    let ended: BTreeSet<i64> = lines
        .iter()
        .filter_map(|line| line["ends"].as_i64())
        .collect();
    lines
        .iter()
        .filter_map(|line| {
            let no = line["no"].as_i64()?;
            let words = line["words"].as_str()?.trim();
            (!ended.contains(&no) && !words.is_empty()).then(|| Wish {
                id: format!("e{no}"),
                words: words.to_owned(),
                every_course: true,
                at_ms: line["at_ms"].as_i64().unwrap_or(0),
            })
        })
        .collect()
}

fn shared() -> Vec<Wish> {
    open_shared(false)
        .ok()
        .flatten()
        .and_then(|file| lines_of(&file).ok())
        .map(|lines| live(&lines))
        .unwrap_or_default()
}

fn add_line(
    then: impl FnOnce(&[Value]) -> Result<Option<Value>, String>,
) -> Result<Vec<Value>, String> {
    let Some(mut file) = open_shared(true)? else {
        return Err(unread("no file"));
    };
    file.lock().map_err(unread)?;
    if file.metadata().map_err(unread)?.len() >= MAX_FILE_BYTES {
        return Err(unread("it is full"));
    }
    let mut lines = lines_of(&file)?;
    if let Some(line) = then(&lines)? {
        file.write_all(format!("{line}\n").as_bytes())
            .and_then(|()| crate::workspace::sync_to_disk(&file))
            .map_err(unread)?;
        lines.push(line);
    }
    Ok(lines)
}

fn of_course(conn: &Connection) -> Vec<Wish> {
    let Ok(mut statement) = conn.prepare(
        "SELECT standing_no, text, at_ms FROM standing s
          WHERE NOT EXISTS (SELECT 1 FROM standing_ends e WHERE e.standing_no = s.standing_no)
          ORDER BY standing_no",
    ) else {
        return Vec::new();
    };
    statement
        .query_map([], |r| {
            Ok(Wish {
                id: format!("s{}", r.get::<_, i64>(0)?),
                words: r.get(1)?,
                every_course: false,
                at_ms: r.get(2)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

pub(crate) fn all(conn: Option<&Connection>) -> Vec<Wish> {
    let mut found = conn.map(of_course).unwrap_or_default();
    found.extend(shared());
    found
}

fn one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn add(
    conn: &Connection,
    turn_no: Option<i64>,
    words: &str,
    every_course: bool,
    now_ms: i64,
) -> Result<Wish, String> {
    let words = one_line(words);
    if words.is_empty() {
        return Err("a standing request needs its words".to_owned());
    }
    if words.len() > WORDS_BYTES {
        return Err(format!(
            "a standing request is a sentence or two, at most {WORDS_BYTES} bytes"
        ));
    }
    let same = |wish: &&Wish| wish.words.to_lowercase() == words.to_lowercase();
    let full = || format!("{AT_MOST} standing requests are kept already: remove one first");
    if every_course {
        let lines = add_line(|lines| {
            let kept = live(lines);
            if kept.iter().find(same).is_some() {
                return Ok(None);
            }
            if kept.len() >= AT_MOST {
                return Err(full());
            }
            let no = lines
                .iter()
                .filter_map(|line| line["no"].as_i64())
                .max()
                .unwrap_or(0)
                + 1;
            Ok(Some(json!({"no": no, "words": words, "at_ms": now_ms})))
        })?;
        return live(&lines)
            .iter()
            .find(same)
            .cloned()
            .ok_or_else(|| unread("the request was not written"));
    }
    let kept = of_course(conn);
    if let Some(wish) = kept.iter().find(same) {
        return Ok(wish.clone());
    }
    if kept.len() >= AT_MOST {
        return Err(full());
    }
    conn.execute(
        "INSERT INTO standing(turn_no, text, at_ms) VALUES(?1, ?2, ?3)",
        params![turn_no, words, now_ms],
    )
    .map_err(fail)?;
    Ok(Wish {
        id: format!("s{}", conn.last_insert_rowid()),
        words,
        every_course: false,
        at_ms: now_ms,
    })
}

fn none_called(id: &str) -> String {
    format!("no standing request {id} is kept now")
}

pub(crate) fn end(conn: &Connection, id: &str, now_ms: i64) -> Result<Wish, String> {
    let id = id.trim().to_lowercase();
    if let Some(no) = id.strip_prefix('e').and_then(|no| no.parse::<i64>().ok()) {
        let mut ended = None;
        add_line(|lines| {
            ended = live(lines).into_iter().find(|wish| wish.id == id);
            Ok(ended
                .is_some()
                .then(|| json!({"ends": no, "at_ms": now_ms})))
        })?;
        return ended.ok_or_else(|| none_called(&id));
    }
    let wish = of_course(conn)
        .into_iter()
        .find(|wish| wish.id == id)
        .ok_or_else(|| none_called(&id))?;
    let no: i64 = id
        .strip_prefix('s')
        .and_then(|no| no.parse().ok())
        .ok_or_else(|| none_called(&id))?;
    conn.execute(
        "INSERT INTO standing_ends(standing_no, at_ms) VALUES(?1, ?2)",
        params![no, now_ms],
    )
    .map_err(fail)?;
    Ok(wish)
}

pub(crate) fn rescope(
    conn: &Connection,
    id: &str,
    every_course: bool,
    now_ms: i64,
) -> Result<Wish, String> {
    let wish = all(Some(conn))
        .into_iter()
        .find(|wish| wish.id == id.trim().to_lowercase())
        .ok_or_else(|| none_called(id))?;
    if wish.every_course == every_course {
        return Ok(wish);
    }
    let moved = add(conn, None, &wish.words, every_course, now_ms)?;
    end(conn, &wish.id, now_ms)?;
    Ok(moved)
}

fn words_in(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn copied_from(words: &str, message: &str) -> bool {
    let said: BTreeSet<String> = words_in(message).into_iter().collect();
    let words = words_in(words);
    !words.is_empty() && words.iter().all(|word| said.contains(word))
}

pub(crate) fn from_turn(
    tx: &Connection,
    turn_no: i64,
    sent: &[super::turn::StandingWish],
    message: Option<&str>,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let mut told = Vec::new();
    for wish in sent {
        let words = wish.words.as_deref().map(str::trim).unwrap_or_default();
        if !words.is_empty() {
            if !message.is_some_and(|message| copied_from(words, message)) {
                warnings.push("the standing request was not kept: send the learner's own sentence, copied from this message".to_owned());
                continue;
            }
            match add(tx, Some(turn_no), words, wish.every_course, now_ms) {
                Ok(kept) => told.push(format!(
                    "kept for {}, until they remove it: {}",
                    if kept.every_course {
                        "every course"
                    } else {
                        "this course"
                    },
                    quoted(&kept)
                )),
                Err(why) => {
                    warnings.push(format!("the standing request was not kept: {why}"));
                    continue;
                }
            }
        }
        if let Some(id) = wish.ends.as_deref().filter(|id| !id.trim().is_empty()) {
            match end(tx, id, now_ms) {
                Ok(ended) => told.push(format!("no longer kept: {}", quoted(&ended))),
                Err(why) => warnings.push(why),
            }
        }
    }
    told
}

fn quoted(wish: &Wish) -> String {
    format!("{} \"{}\"", wish.id, wish.words)
}

pub(crate) fn line(conn: Option<&Connection>, room: Option<usize>) -> Option<String> {
    let mut found = all(conn);
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|wish| std::cmp::Reverse(wish.at_ms));
    let total = found.len();
    let mut used = 0;
    let shown: Vec<String> = found
        .iter()
        .map(quoted)
        .take_while(|words| {
            used += words.len() + 2;
            room.is_none_or(|room| used <= room)
        })
        .collect();
    let more = match total - shown.len() {
        0 => String::new(),
        older => format!("; and {older} older, listed when the conversation began"),
    };
    Some(format!(
        "Standing requests, in the learner's words, to follow until they end them: {}{more}.",
        shown.join("; ")
    ))
}

pub(crate) fn to_json(conn: Option<&Connection>) -> Value {
    let turn = |id: &str| -> Option<(Option<String>, String)> {
        let no: i64 = id.strip_prefix('s')?.parse().ok()?;
        conn?
            .query_row(
                "SELECT t.learner_event, t.thread FROM standing s JOIN turns t ON t.turn_no = s.turn_no
                  WHERE s.standing_no = ?1",
                [no],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    };
    let mut found = all(conn);
    found.sort_by_key(|wish| std::cmp::Reverse(wish.at_ms));
    json!(
        found
            .iter()
            .map(|wish| {
                let said = turn(&wish.id);
                json!({
                    "id": wish.id,
                    "words": wish.words,
                    "every_course": wish.every_course,
                    "day": crate::sittings::local_day(wish.at_ms).to_string(),
                    "at_ms": wish.at_ms,
                    "event": said.as_ref().and_then(|(event, _)| event.clone()),
                    "thread": said.map(|(_, thread)| thread),
                })
            })
            .collect::<Vec<_>>()
    )
}
