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
pub(crate) const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const ROOM_TO_END: u64 = 64 * 1024;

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
        crate::workspace::create_private_dir_all(&folder).map_err(unread)?;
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

fn text_of(file: &File) -> Result<String, String> {
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + ROOM_TO_END)
        .read_to_end(&mut bytes)
        .map_err(unread)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn lines_of(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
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
    let Ok(Some(file)) = open_shared(false) else {
        return Vec::new();
    };
    let _ = file.lock_shared();
    text_of(&file)
        .map(|text| live(&lines_of(&text)))
        .unwrap_or_default()
}

fn add_line(
    largest: u64,
    then: impl FnOnce(&[Value]) -> Result<Option<Value>, String>,
) -> Result<Vec<Value>, String> {
    let Some(mut file) = open_shared(true)? else {
        return Err(unread("no file"));
    };
    file.lock().map_err(unread)?;
    if file.metadata().map_err(unread)?.len() >= largest {
        return Err(unread("it is full"));
    }
    let text = text_of(&file)?;
    let mut lines = lines_of(&text);
    if let Some(line) = then(&lines)? {
        let cut_short = !text.is_empty() && !text.ends_with('\n');
        let before = if cut_short { "\n" } else { "" };
        file.write_all(format!("{before}{line}\n").as_bytes())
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

const QUOTES: [(char, char); 5] = [
    ('"', '"'),
    ('\'', '\''),
    ('\u{201c}', '\u{201d}'),
    ('\u{2018}', '\u{2019}'),
    ('\u{ab}', '\u{bb}'),
];

fn unquoted(words: &str) -> &str {
    let words = words.trim();
    let one_quote = |inside: &str, marks: [char; 2]| {
        let within_a_word = |at: usize, mark: char| {
            inside[..at].ends_with(char::is_alphanumeric)
                && inside[at + mark.len_utf8()..].starts_with(char::is_alphanumeric)
        };
        inside
            .char_indices()
            .all(|(at, c)| !marks.contains(&c) || within_a_word(at, c))
    };
    QUOTES
        .iter()
        .find_map(|(open, close)| {
            words
                .strip_prefix(*open)?
                .strip_suffix(*close)
                .filter(|inside| one_quote(inside, [*open, *close]))
        })
        .unwrap_or(words)
}

fn one_line(words: &str) -> String {
    unquoted(words)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
        let lines = add_line(MAX_FILE_BYTES, |lines| {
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

#[must_use]
#[derive(Debug, Default)]
pub(crate) struct Ending(Option<Wish>);

impl Ending {
    pub(crate) fn finish(self, now_ms: i64) -> Result<(), String> {
        let Some(wish) = self.0 else {
            return Ok(());
        };
        let no: i64 = wish
            .id
            .strip_prefix('e')
            .and_then(|no| no.parse().ok())
            .ok_or_else(|| none_called(&wish.id))?;
        add_line(u64::MAX, |lines| {
            let kept = live(lines).iter().any(|kept| kept.id == wish.id);
            Ok(kept.then(|| json!({"ends": no, "at_ms": now_ms})))
        })
        .map(|_| ())
        .map_err(|why| format!("{} is still kept for every course: {why}", quoted(&wish)))
    }
}

pub(crate) fn end(conn: &Connection, id: &str, now_ms: i64) -> Result<(Wish, Ending), String> {
    let id = id.trim().to_lowercase();
    let wish = all(Some(conn))
        .into_iter()
        .find(|wish| wish.id == id)
        .ok_or_else(|| none_called(&id))?;
    if wish.every_course {
        return Ok((wish.clone(), Ending(Some(wish))));
    }
    let no: i64 = id
        .strip_prefix('s')
        .and_then(|no| no.parse().ok())
        .ok_or_else(|| none_called(&id))?;
    conn.execute(
        "INSERT INTO standing_ends(standing_no, at_ms) VALUES(?1, ?2)",
        params![no, now_ms],
    )
    .map_err(fail)?;
    Ok((wish, Ending::default()))
}

pub(crate) fn rescope(
    conn: &Connection,
    id: &str,
    every_course: bool,
    now_ms: i64,
) -> Result<(Wish, Ending), String> {
    let wish = all(Some(conn))
        .into_iter()
        .find(|wish| wish.id == id.trim().to_lowercase())
        .ok_or_else(|| none_called(id))?;
    if wish.every_course == every_course {
        return Ok((wish, Ending::default()));
    }
    let moved = add(conn, None, &wish.words, every_course, now_ms)?;
    let (_, ending) = end(conn, &wish.id, now_ms)?;
    Ok((moved, ending))
}

fn word_of(text: &str) -> Option<String> {
    let word = text.trim_matches(['\'', '\u{2019}']);
    (!word.is_empty()).then(|| word.to_lowercase().replace('\u{2019}', "'"))
}

fn ends_a_sentence(text: &str, at: usize, c: char) -> bool {
    if c != '.' {
        return "?!\n".contains(c);
    }
    let after = text[at + 1..].chars().next();
    let before: String = text[..at]
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '.')
        .collect();
    after.is_none_or(char::is_whitespace)
        && !(before.chars().count() == 1 && before.chars().all(char::is_alphabetic))
        && !before.contains('.')
}

fn words_of(text: &str) -> (Vec<(String, usize)>, Vec<&str>) {
    let mut words = Vec::new();
    let mut sentences = Vec::new();
    let (mut word_from, mut sentence_from) = (None, 0);
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_alphanumeric() || c == '\'' || c == '\u{2019}' {
            word_from.get_or_insert(at);
            continue;
        }
        if let Some(from) = word_from.take()
            && let Some(word) = word_of(&text[from..at])
        {
            words.push((word, sentences.len()));
        }
        if at < text.len() && ends_a_sentence(text, at, c) {
            let to = if c == '\n' { at } else { at + c.len_utf8() };
            sentences.push(&text[sentence_from..to]);
            sentence_from = at + c.len_utf8();
        }
    }
    sentences.push(&text[sentence_from..]);
    (words, sentences)
}

fn sentences_holding(words: &str, message: &str) -> Option<String> {
    let wanted: Vec<String> = words_of(words)
        .0
        .into_iter()
        .map(|(word, _)| word)
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let (said, sentences) = words_of(super::turn::own_words(message));
    let held: BTreeSet<usize> = said
        .windows(wanted.len())
        .filter(|run| run.iter().map(|(word, _)| word).eq(&wanted))
        .flat_map(|run| run[0].1..=run[run.len() - 1].1)
        .collect();
    (!held.is_empty()).then(|| {
        held.iter()
            .map(|at| sentences[*at].trim())
            .collect::<Vec<_>>()
            .join(" ")
    })
}

pub(crate) fn from_turn(
    tx: &Connection,
    turn_no: i64,
    sent: &[super::turn::StandingWish],
    message: Option<&str>,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> (Vec<String>, Vec<(Wish, Ending)>) {
    let mut told = Vec::new();
    let mut ended = Vec::new();
    for wish in sent {
        let words = wish.words.as_deref().map(str::trim).unwrap_or_default();
        if !words.is_empty() {
            let Some(words) = message.and_then(|message| sentences_holding(words, message)) else {
                warnings.push("the standing request was not kept: send the learner's own words, copied from this message".to_owned());
                continue;
            };
            if one_line(&words).len() > WORDS_BYTES {
                warnings.push(format!("the standing request was not kept: the sentence of theirs that holds it is longer than {WORDS_BYTES} bytes; ask them for it in a shorter one"));
                continue;
            }
            match add(tx, Some(turn_no), &words, wish.every_course, now_ms) {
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
                Ok(ending) => ended.push(ending),
                Err(why) => warnings.push(why),
            }
        }
    }
    (told, ended)
}

pub(crate) fn finish(
    ended: Vec<(Wish, Ending)>,
    now_ms: i64,
    told: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    for (wish, ending) in ended {
        match ending.finish(now_ms) {
            Ok(()) => told.push(format!("no longer kept: {}", quoted(&wish))),
            Err(why) => warnings.push(why),
        }
    }
}

fn quoted(wish: &Wish) -> String {
    format!("{} \"{}\"", wish.id, wish.words)
}

fn newest_first(conn: Option<&Connection>) -> Vec<Wish> {
    let mut found = all(conn);
    found.reverse();
    found.sort_by_key(|wish| std::cmp::Reverse(wish.at_ms));
    found
}

fn named(found: &[Wish]) -> String {
    found.iter().map(quoted).collect::<Vec<_>>().join("; ")
}

fn newest_within(found: &[Wish], room: usize, where_older: &str) -> (String, usize) {
    let told = |shown: usize| {
        let more = match found.len() - shown {
            0 => String::new(),
            older => format!("; and {older} older, {where_older}"),
        };
        format!(
            "Standing requests, in the learner's words, to follow until they end them: {}{more}.",
            named(&found[..shown])
        )
    };
    let shown = (1..=found.len())
        .rev()
        .find(|shown| told(*shown).len() <= room)
        .unwrap_or(1);
    (told(shown), shown)
}

pub(crate) fn line(conn: Option<&Connection>, room: usize) -> Option<String> {
    let found = newest_first(conn);
    (!found.is_empty()).then(|| newest_within(&found, room, "listed when the conversation began").0)
}

pub(crate) fn opening(conn: &Connection) -> (Option<String>, Vec<String>) {
    let found = newest_first(Some(conn));
    if found.is_empty() {
        return (None, Vec::new());
    }
    let (first, shown) = newest_within(&found, MESSAGE_BYTES, "further down");
    let older = &found[shown..];
    let head = (!older.is_empty())
        .then(|| "Older standing requests, to follow in the same way:".to_owned());
    let each = older.iter().map(|wish| format!("- {}", quoted(wish)));
    (Some(first), head.into_iter().chain(each).collect())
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
    found.reverse();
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
