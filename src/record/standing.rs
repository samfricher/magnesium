use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use super::store::{Done, fail};
use super::turn::{StandingWish, kept_words};
use crate::sql::Sql;

pub(crate) const FILE: &str = "standing.jsonl";
pub(crate) const WORDS_BYTES: usize = 300;
pub(crate) const AT_MOST: usize = 12;
pub(crate) const MESSAGE_BYTES: usize = 900;
pub(crate) const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const ROOM_TO_END: u64 = 64 * 1024;
const UNREAD_HERE: &str = "This course's standing requests could not be read from its record, so ask the learner before you go against one.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wish {
    no: i64,
    pub(crate) words: String,
    pub(crate) every_course: bool,
    pub(crate) no_checks: bool,
    at_ms: i64,
}

impl Wish {
    pub(crate) fn id(&self) -> String {
        format!("{}{}", if self.every_course { "e" } else { "s" }, self.no)
    }

    fn quoted(&self) -> String {
        format!("{} \"{}\"", self.id(), self.words)
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Line {
    #[serde(skip_serializing_if = "Option::is_none")]
    no: Option<i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    words: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_checks: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ends: Option<i64>,
    at_ms: i64,
}

fn shared_folder() -> Option<PathBuf> {
    let paths = crate::workspace::GlobalPaths::resolve().ok();
    let paths = paths.filter(|_| !cfg!(test));
    paths.map(|paths| paths.root().to_owned())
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
    let mut within = file.take(MAX_FILE_BYTES + ROOM_TO_END);
    within.read_to_end(&mut bytes).map_err(unread)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn lines_of(text: &str) -> Vec<Line> {
    let lines = text.lines().map(serde_json::from_str);
    lines.filter_map(Result::ok).collect()
}

fn live(lines: &[Line]) -> Vec<Wish> {
    let ended: BTreeSet<i64> = lines.iter().filter_map(|line| line.ends).collect();
    let live = lines.iter().filter_map(|line| {
        let no = line.no.filter(|no| !ended.contains(no))?;
        Some(Wish {
            no,
            words: kept_words(Some(&line.words))?.to_owned(),
            every_course: true,
            no_checks: line.no_checks,
            at_ms: line.at_ms,
        })
    });
    live.collect()
}

fn shared() -> Vec<Wish> {
    let Ok(Some(file)) = open_shared(false) else {
        return Vec::new();
    };
    let _ = file.lock_shared();
    let text = text_of(&file).unwrap_or_default();
    live(&lines_of(&text))
}

fn add_line(
    largest: u64,
    then: impl FnOnce(&[Line]) -> Result<Option<Line>, String>,
) -> Result<Vec<Line>, String> {
    let mut file = open_shared(true)?.ok_or_else(|| unread("no file"))?;
    file.lock().map_err(unread)?;
    if file.metadata().map_err(unread)?.len() >= largest {
        return Err(unread("it is full"));
    }
    let text = text_of(&file)?;
    let mut lines = lines_of(&text);
    if let Some(line) = then(&lines)? {
        let cut_short = !text.is_empty() && !text.ends_with('\n');
        let before = if cut_short { "\n" } else { "" };
        let written = format!("{before}{}\n", json!(line));
        file.write_all(written.as_bytes())
            .and_then(|()| crate::workspace::sync_to_disk(&file))
            .map_err(unread)?;
        lines.push(line);
    }
    Ok(lines)
}

fn lacks_no_checks(conn: &Connection) -> rusqlite::Result<bool> {
    conn.value(
        "SELECT NOT EXISTS(SELECT 1 FROM pragma_table_info('standing') WHERE name = 'no_checks')",
        [],
    )
}

fn of_course(conn: &Connection) -> Result<Vec<Wish>, String> {
    let no_checks = match lacks_no_checks(conn).map_err(fail)? {
        true => "0",
        false => "no_checks",
    };
    let kept = conn.rows::<(i64, String, bool, i64)>(
        &format!(
            "SELECT standing_no, text, {no_checks}, at_ms FROM standing s
              WHERE NOT EXISTS (SELECT 1 FROM standing_ends e WHERE e.standing_no = s.standing_no)
              ORDER BY standing_no"
        ),
        [],
    );
    let wish = |(no, words, no_checks, at_ms)| Wish {
        no,
        words,
        every_course: false,
        no_checks,
        at_ms,
    };
    let kept = kept.map_err(fail)?;
    Ok(kept.into_iter().map(wish).collect())
}

pub(crate) fn all(conn: Option<&Connection>) -> Result<Vec<Wish>, String> {
    let mut found = conn.map(of_course).transpose()?.unwrap_or_default();
    found.extend(shared());
    Ok(found)
}

pub(crate) fn no_checks(conn: &Connection) -> bool {
    let kept = all(Some(conn)).unwrap_or_else(|_| shared());
    kept.iter().any(|wish| wish.no_checks)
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
    let words = unquoted(words).split_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

pub(crate) fn add(
    conn: &Connection,
    turn_no: Option<i64>,
    words: &str,
    every_course: bool,
    no_checks: bool,
    now_ms: i64,
) -> Done<Wish> {
    let words = one_line(words);
    if words.is_empty() {
        return Err("a standing request needs its words".into());
    }
    if words.len() > WORDS_BYTES {
        return Err(format!(
            "a standing request is a sentence or two, at most {WORDS_BYTES} bytes"
        )
        .into());
    }
    let same = |wish: &Wish| wish.words.to_lowercase() == words.to_lowercase();
    let says_it_all = |wish: &Wish| wish.no_checks || !no_checks;
    let replaced = |kept: &[Wish]| match kept.iter().find(|wish| same(wish)) {
        None if kept.len() >= AT_MOST => Err(format!(
            "{AT_MOST} standing requests are kept already: remove one first"
        )),
        found => Ok(found.cloned()),
    };
    if every_course {
        let lines = add_line(MAX_FILE_BYTES, |lines| {
            let before = replaced(&live(lines))?;
            if before.as_ref().is_some_and(says_it_all) {
                return Ok(None);
            }
            let last = lines.iter().filter_map(|line| line.no).max();
            Ok(Some(Line {
                no: Some(last.unwrap_or(0) + 1),
                words: words.clone(),
                no_checks,
                ends: before.map(|wish| wish.no),
                at_ms: now_ms,
            }))
        })?;
        let written = live(&lines).into_iter().find(same);
        return Ok(written.ok_or_else(|| unread("the request was not written"))?);
    }
    let before = replaced(&of_course(conn)?)?;
    if let Some(wish) = before.clone().filter(says_it_all) {
        return Ok(wish);
    }
    if lacks_no_checks(conn)? {
        conn.execute_batch(
            "ALTER TABLE standing ADD COLUMN no_checks INTEGER NOT NULL DEFAULT 0 CHECK (no_checks IN (0,1))",
        )?;
    }
    conn.execute(
        "INSERT INTO standing(turn_no, text, at_ms, no_checks) VALUES(?1, ?2, ?3, ?4)",
        params![turn_no, words, now_ms, no_checks],
    )?;
    let no = conn.last_insert_rowid();
    if let Some(before) = before {
        end_in_course(conn, before.no, now_ms)?;
    }
    Ok(Wish {
        no,
        words,
        every_course,
        no_checks,
        at_ms: now_ms,
    })
}

fn end_in_course(conn: &Connection, no: i64, now_ms: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO standing_ends(standing_no, at_ms) VALUES(?1, ?2)",
        [no, now_ms],
    )
}

fn called(conn: &Connection, id: &str) -> Result<Wish, String> {
    let id = id.trim().to_lowercase();
    let named = |kept: Vec<Wish>| kept.into_iter().find(|wish| wish.id() == id);
    match named(shared()) {
        Some(wish) => Ok(wish),
        None => {
            named(of_course(conn)?).ok_or_else(|| format!("no standing request {id} is kept now"))
        }
    }
}

#[must_use]
#[derive(Debug, Default)]
pub(crate) struct Ending(Option<Wish>);

impl Ending {
    pub(crate) fn finish(self, now_ms: i64) -> Result<(), String> {
        let Some(wish) = self.0 else {
            return Ok(());
        };
        let ended = add_line(u64::MAX, |lines| {
            let kept = live(lines).iter().any(|kept| kept.no == wish.no);
            Ok(kept.then(|| Line {
                ends: Some(wish.no),
                at_ms: now_ms,
                ..Line::default()
            }))
        });
        ended
            .map(drop)
            .map_err(|why| format!("{} is still kept for every course: {why}", wish.quoted()))
    }
}

pub(crate) fn end(conn: &Connection, id: &str, now_ms: i64) -> Done<(Wish, Ending)> {
    let wish = called(conn, id)?;
    if wish.every_course {
        return Ok((wish.clone(), Ending(Some(wish))));
    }
    end_in_course(conn, wish.no, now_ms)?;
    Ok((wish, Ending::default()))
}

pub(crate) fn rescope(
    conn: &Connection,
    id: &str,
    every_course: bool,
    now_ms: i64,
) -> Done<Ending> {
    let wish = called(conn, id)?;
    if wish.every_course == every_course {
        return Ok(Ending::default());
    }
    add(
        conn,
        None,
        &wish.words,
        every_course,
        wish.no_checks,
        now_ms,
    )?;
    Ok(end(conn, id, now_ms)?.1)
}

fn word_of(text: &str) -> Option<String> {
    let word = text.trim_matches(['\'', '\u{2019}']);
    (!word.is_empty()).then(|| word.to_lowercase().replace('\u{2019}', "'"))
}

struct Said<'a> {
    words: Vec<(String, usize, std::ops::Range<usize>)>,
    sentences: Vec<(usize, &'a str)>,
}

fn words_of(text: &str) -> Said<'_> {
    let mut said = Said {
        words: Vec::new(),
        sentences: Vec::new(),
    };
    for (from, sentence) in text.split_sentence_bound_indices() {
        for (at, word) in sentence.unicode_word_indices() {
            if let Some(found) = word_of(word) {
                let at = from + at;
                said.words
                    .push((found, said.sentences.len(), at..at + word.len()));
            }
        }
        said.sentences.push((from, sentence));
    }
    said
}

fn fits(words: &str) -> bool {
    one_line(words).len() <= WORDS_BYTES
}

fn around(own: &str, said: &Said, run: std::ops::RangeInclusive<usize>) -> Option<String> {
    let (first, last) = (said.words[*run.start()].1, said.words[*run.end()].1);
    let within: Vec<usize> = (0..said.words.len())
        .filter(|at| (first..=last).contains(&said.words[*at].1))
        .collect();
    let (start, end) = (within[0], within[within.len() - 1]);
    let text = |lo: usize, hi: usize| {
        format!(
            "{}{}{}",
            if lo > start { "\u{2026}" } else { "" },
            &own[said.words[lo].2.start..said.words[hi].2.end],
            if hi < end { "\u{2026}" } else { "" }
        )
    };
    let (mut lo, mut hi) = (*run.start(), *run.end());
    if !fits(&text(lo, hi)) {
        return None;
    }
    loop {
        let before = (lo > start && fits(&text(lo - 1, hi))).then(|| lo -= 1);
        let after = (hi < end && fits(&text(lo, hi + 1))).then(|| hi += 1);
        if before.is_none() && after.is_none() {
            return Some(text(lo, hi));
        }
    }
}

fn sentences_holding(words: &str, message: &str) -> Result<String, String> {
    let not_theirs = || "send the learner's own words, copied from this message".to_owned();
    let wanted: Vec<String> = words_of(words)
        .words
        .into_iter()
        .map(|(word, _, _)| word)
        .collect();
    if wanted.is_empty() {
        return Err(not_theirs());
    }
    let own = super::said::own_words(message);
    let said = words_of(own);
    let runs: Vec<std::ops::RangeInclusive<usize>> = said
        .words
        .windows(wanted.len())
        .enumerate()
        .filter(|(_, run)| run.iter().map(|(word, _, _)| word).eq(&wanted))
        .map(|(at, _)| at..=at + wanted.len() - 1)
        .collect();
    let Some(first) = runs.first() else {
        return Err(not_theirs());
    };
    let held: BTreeSet<usize> = runs
        .iter()
        .flat_map(|run| said.words[*run.start()].1..=said.words[*run.end()].1)
        .collect();
    let whole = held
        .iter()
        .map(|at| said.sentences[*at].1.trim())
        .collect::<Vec<_>>()
        .join(" ");
    if fits(&whole) {
        return Ok(whole);
    }
    around(own, &said, first.clone()).ok_or_else(|| {
        format!("the words sent are longer than {WORDS_BYTES} bytes; send the part of theirs that is the request")
    })
}

pub(crate) fn from_turn(
    tx: &Connection,
    turn_no: i64,
    sent: &[StandingWish],
    message: Option<&str>,
    now_ms: i64,
    warnings: &mut Vec<String>,
) -> (Vec<String>, Vec<(Wish, Ending)>) {
    let mut told = Vec::new();
    let mut ended = Vec::new();
    let keep = |wish: &StandingWish, words: &str| -> Done<String> {
        let words = sentences_holding(words, message.unwrap_or_default())?;
        let StandingWish {
            every_course,
            no_checks,
            ..
        } = *wish;
        let kept = add(tx, Some(turn_no), &words, every_course, no_checks, now_ms)?;
        let course = if kept.every_course {
            "every course"
        } else {
            "this course"
        };
        let checks = match kept.no_checks {
            true => "; nothing that was right last time is lined up while it stands",
            false => "",
        };
        let quoted = kept.quoted();
        Ok(format!(
            "kept for {course}, until they remove it: {quoted}{checks}"
        ))
    };
    for wish in sent {
        match kept_words(wish.words.as_deref()).map(|words| keep(wish, words)) {
            None => {}
            Some(Ok(kept)) => told.push(kept),
            Some(Err(why)) => {
                let why = String::from(why);
                warnings.push(format!("the standing request was not kept: {why}"));
                continue;
            }
        }
        if let Some(id) = kept_words(wish.ends.as_deref()) {
            match end(tx, id, now_ms) {
                Ok(ending) => ended.push(ending),
                Err(why) => warnings.push(why.into()),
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
            Ok(()) => told.push(format!("no longer kept: {}", wish.quoted())),
            Err(why) => warnings.push(why),
        }
    }
}

fn newest_first(mut found: Vec<Wish>) -> Vec<Wish> {
    found.reverse();
    found.sort_by_key(|wish| std::cmp::Reverse(wish.at_ms));
    found
}

fn told(conn: Option<&Connection>) -> (Vec<Wish>, Option<&'static str>) {
    match all(conn) {
        Ok(found) => (newest_first(found), None),
        Err(_) => (newest_first(shared()), Some(UNREAD_HERE)),
    }
}

fn newest_within(found: &[Wish], room: usize, where_older: &str) -> (String, usize) {
    let told = |shown: usize| {
        let more = match found.len() - shown {
            0 => String::new(),
            older => format!("; and {older} older, {where_older}"),
        };
        let named: Vec<String> = found[..shown].iter().map(Wish::quoted).collect();
        format!(
            "Standing requests, in the learner's words, to follow until they end them: {}{more}.",
            named.join("; ")
        )
    };
    let shown = (1..=found.len())
        .rev()
        .find(|shown| told(*shown).len() <= room)
        .unwrap_or(1);
    (told(shown), shown)
}

pub(crate) fn line(conn: Option<&Connection>, room: usize) -> Option<String> {
    let (found, unread) = told(conn);
    let room = room.saturating_sub(unread.map_or(0, |unread| unread.len() + 1));
    let kept = (!found.is_empty())
        .then(|| newest_within(&found, room, "listed when the conversation began").0);
    let lines: Vec<String> = kept.into_iter().chain(unread.map(str::to_owned)).collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

pub(crate) fn opening(conn: &Connection) -> (Option<String>, Vec<String>) {
    let (found, unread) = told(Some(conn));
    let unread = unread.map(str::to_owned);
    if found.is_empty() {
        return (unread, Vec::new());
    }
    let (first, shown) = newest_within(&found, MESSAGE_BYTES, "further down");
    let older = &found[shown..];
    let head = (!older.is_empty())
        .then(|| "Older standing requests, to follow in the same way:".to_owned());
    let each = older.iter().map(|wish| format!("- {}", wish.quoted()));
    (
        Some(first),
        unread.into_iter().chain(head).chain(each).collect(),
    )
}

pub(crate) fn to_json(conn: Option<&Connection>) -> Result<Value, String> {
    let said_in = |wish: &Wish| {
        let turn = conn.filter(|_| !wish.every_course)?.row(
            "SELECT t.learner_event, t.thread FROM standing s JOIN turns t ON t.turn_no = s.turn_no
              WHERE s.standing_no = ?1",
            [wish.no],
        );
        turn.ok().flatten()
    };
    let told = newest_first(all(conn)?).into_iter().map(|wish| {
        let (event, thread): (Option<String>, Option<String>) = said_in(&wish).unwrap_or_default();
        json!({
            "id": wish.id(),
            "words": wish.words,
            "every_course": wish.every_course,
            "no_checks": wish.no_checks,
            "day": crate::study_day::local_day(wish.at_ms).to_string(),
            "at_ms": wish.at_ms,
            "event": event,
            "thread": thread,
        })
    });
    Ok(told.collect())
}
