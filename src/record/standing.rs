use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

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
    pub(crate) no_checks: bool,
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
                no_checks: line["no_checks"] == true,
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
    let kept = |no_checks: &str| {
        conn.prepare(&format!(
            "SELECT standing_no, text, at_ms, {no_checks} FROM standing s
              WHERE NOT EXISTS (SELECT 1 FROM standing_ends e WHERE e.standing_no = s.standing_no)
              ORDER BY standing_no"
        ))
    };
    let Ok(mut statement) = kept("s.no_checks").or_else(|_| kept("0")) else {
        return Vec::new();
    };
    statement
        .query_map([], |r| {
            Ok(Wish {
                id: format!("s{}", r.get::<_, i64>(0)?),
                words: r.get(1)?,
                every_course: false,
                no_checks: r.get(3)?,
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

pub(crate) fn no_checks(conn: &Connection) -> bool {
    all(Some(conn)).iter().any(|wish| wish.no_checks)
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
    no_checks: bool,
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
    let says_it_all = |wish: &Wish| wish.no_checks || !no_checks;
    let full = || format!("{AT_MOST} standing requests are kept already: remove one first");
    if every_course {
        let lines = add_line(MAX_FILE_BYTES, |lines| {
            let kept = live(lines);
            let before = kept.iter().find(same);
            if before.is_some_and(says_it_all) {
                return Ok(None);
            }
            if before.is_none() && kept.len() >= AT_MOST {
                return Err(full());
            }
            let no = lines
                .iter()
                .filter_map(|line| line["no"].as_i64())
                .max()
                .unwrap_or(0)
                + 1;
            let mut line = json!({"no": no, "words": words, "at_ms": now_ms});
            if no_checks {
                line["no_checks"] = json!(true);
            }
            if let Some(ends) = before.and_then(|wish| number_of(wish, 'e')) {
                line["ends"] = json!(ends);
            }
            Ok(Some(line))
        })?;
        return live(&lines)
            .iter()
            .find(same)
            .cloned()
            .ok_or_else(|| unread("the request was not written"));
    }
    let kept = of_course(conn);
    let before = kept.iter().find(same);
    if let Some(wish) = before.filter(|wish| says_it_all(wish)) {
        return Ok(wish.clone());
    }
    if before.is_none() && kept.len() >= AT_MOST {
        return Err(full());
    }
    conn.execute(
        "INSERT INTO standing(turn_no, text, at_ms, no_checks) VALUES(?1, ?2, ?3, ?4)",
        params![turn_no, words, now_ms, no_checks],
    )
    .map_err(fail)?;
    let id = format!("s{}", conn.last_insert_rowid());
    if let Some(ends) = before.and_then(|wish| number_of(wish, 's')) {
        conn.execute(
            "INSERT INTO standing_ends(standing_no, at_ms) VALUES(?1, ?2)",
            params![ends, now_ms],
        )
        .map_err(fail)?;
    }
    Ok(Wish {
        id,
        words,
        every_course: false,
        no_checks,
        at_ms: now_ms,
    })
}

fn number_of(wish: &Wish, kind: char) -> Option<i64> {
    wish.id.strip_prefix(kind)?.parse().ok()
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
        let no = number_of(&wish, 'e').ok_or_else(|| none_called(&wish.id))?;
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
    let no = number_of(&wish, 's').ok_or_else(|| none_called(&id))?;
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
    let moved = add(
        conn,
        None,
        &wish.words,
        every_course,
        wish.no_checks,
        now_ms,
    )?;
    let (_, ending) = end(conn, &wish.id, now_ms)?;
    Ok((moved, ending))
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
    let own = super::turn::own_words(message);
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
            let words = match message.map(|message| sentences_holding(words, message)) {
                Some(Ok(words)) => words,
                Some(Err(why)) => {
                    warnings.push(format!("the standing request was not kept: {why}"));
                    continue;
                }
                None => {
                    warnings.push("the standing request was not kept: send the learner's own words, copied from this message".to_owned());
                    continue;
                }
            };
            match add(
                tx,
                Some(turn_no),
                &words,
                wish.every_course,
                wish.no_checks,
                now_ms,
            ) {
                Ok(kept) => told.push(format!(
                    "kept for {}, until they remove it: {}{}",
                    if kept.every_course {
                        "every course"
                    } else {
                        "this course"
                    },
                    quoted(&kept),
                    if kept.no_checks {
                        "; nothing that was right last time is lined up while it stands"
                    } else {
                        ""
                    }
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
                    "no_checks": wish.no_checks,
                    "day": crate::sittings::local_day(wish.at_ms).to_string(),
                    "at_ms": wish.at_ms,
                    "event": said.as_ref().and_then(|(event, _)| event.clone()),
                    "thread": said.map(|(_, thread)| thread),
                })
            })
            .collect::<Vec<_>>()
    )
}
