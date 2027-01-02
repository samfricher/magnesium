use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::Result;
use super::index::Index;
use super::text::{operator_word, operators, plain_letters};
use crate::sql::{Sql, rows_of};
use crate::workspace::shown_path;

const MOST_WORDS: usize = 32;

const RANKED: &str = "
WITH scores(id, score) AS (
    SELECT rowid, -bm25(words, 1.0, 4.0, 1.0) FROM words WHERE words MATCH ?1
    UNION ALL
    SELECT rowid, -0.5 * bm25(words, 1.0, 4.0, 1.0) FROM words WHERE words MATCH ?2
)
SELECT passages.id
FROM scores JOIN passages USING (id) JOIN files ON files.id = file
WHERE ?3 = '' OR lower(path) = lower(?3) OR substr(lower(path), 1, length(?3) + 1) = lower(?3) || '/'
GROUP BY passages.id
ORDER BY sum(score) * iif(
    path GLOB 'Study/*' AND path NOT GLOB '*/materials/*' AND path NOT GLOB '*/past-papers/*',
    0.6, 1.0
) * iif(lists_pages, 0.3, 1.0) DESC, path, first";

const FILLER_WORDS: &str =
    "a about am an and are aren as at be been being but by can could couldn did didn do does doesn
 doing don for from get got had hadn has hasn have haven he her here his how i if in into is
 isn it its just know may me might must my need no not of on one only onto or our shall she
 should shouldn so still than that the their them then there these they this those to use used
 using was wasn we were weren what when where which who whom whose why will with without won
 would wouldn you your";

static SHORT_ENDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\w)['’](?:t|s|re|ll|ve|d|m)\b").expect("the pattern is valid")
});

rows_of! {
    struct Hit {
        path: String,
        first: u32,
        last: u32,
        title: Option<String>,
        body: String,
    }
}

impl Hit {
    fn says(&self, phrases: &[String]) -> bool {
        if phrases.is_empty() {
            return true;
        }
        let title = self.title.as_deref().unwrap_or_default();
        let said = all_words(&format!("{} {title} {}", self.path, self.body));
        let said = format!(" {} ", said.join(" "));
        let mut phrases = phrases.iter();
        phrases.all(|phrase| said.contains(&format!(" {phrase} ")))
    }
}

pub(crate) fn search(index: &Path, query: &str, folder: &Path, limit: usize) -> Result<Vec<Hit>> {
    let quotes = in_quotes(query);
    let spoken = quotes
        .iter()
        .filter(|part| part.contains(char::is_alphanumeric));
    let phrases: Vec<_> = spoken
        .clone()
        .map(|part| all_words(part).join(" "))
        .collect();
    let required: Vec<_> = spoken
        .map(|part| format!("\"{part}\""))
        .chain(quotes.iter().flat_map(|part| operator_words(part)))
        .collect();
    let (mut words, mut pairs) = asked(query);
    words.extend(operator_words(query).into_iter().chain(required.clone()));
    if words.is_empty() {
        return Err("the query has no words to look for".into());
    }
    if pairs.is_empty() {
        pairs.clone_from(&words);
    }
    let [words, pairs] = [words, pairs].map(|any| {
        let any = format!("({})", any.join(" OR "));
        required
            .iter()
            .fold(any, |wanted, part| format!("{wanted} AND {part}"))
    });
    let folder = folder.components();
    let folder = folder.filter(|part| matches!(part, Component::Normal(_)));
    let folder = shown_path(&folder.collect::<PathBuf>());
    Index::with(index, |index| {
        let ranked: Vec<i64> = index.values(RANKED, [&words, &pairs, &folder])?;
        let mut hits = Vec::new();
        let mut shown = HashSet::new();
        for id in ranked {
            let hit: Option<Hit> = index.row(
                "SELECT path, first, last, title, body FROM passages JOIN files ON files.id = file
                 WHERE passages.id = ?1",
                [id],
            )?;
            hits.extend(hit.filter(|hit| hit.says(&phrases) && shown.insert(hit.body.clone())));
            if hits.len() == limit {
                break;
            }
        }
        Ok(hits)
    })
}

fn all_words(query: &str) -> Vec<String> {
    let query = plain_letters(query).to_lowercase();
    let query = SHORT_ENDING.replace_all(&query, "$1");
    let words = query.split(|letter: char| !letter.is_alphanumeric());
    words
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn in_quotes(query: &str) -> Vec<String> {
    let query = plain_letters(query).replace(['“', '”'], "\"");
    let parts = query.split('"').collect::<Vec<_>>();
    let closed = parts.windows(3).step_by(2);
    closed.map(|around| around[1].to_owned()).collect()
}

fn operator_words(query: &str) -> Vec<String> {
    let found = operators(query).into_iter();
    found
        .map(|operator| format!("\"{}\"", operator_word(operator)))
        .collect()
}

fn asked_places(query: &str, words: &[String]) -> Vec<usize> {
    let is_filler = |at: &usize| {
        FILLER_WORDS
            .split_whitespace()
            .any(|word| word == words[*at])
    };
    let asked: Vec<_> = (0..words.len()).filter(|at| !is_filler(at)).collect();
    if asked.is_empty() && operators(query).is_empty() {
        (0..words.len()).collect()
    } else {
        asked
    }
}

fn asked(query: &str) -> (Vec<String>, Vec<String>) {
    let all = all_words(query);
    let mut places = asked_places(query, &all);
    places.truncate(MOST_WORDS);
    let quoted = |from: usize, to: usize| format!("\"{}\"", all[from..=to].join(" "));
    let words = places.iter().map(|at| quoted(*at, *at)).collect();
    let near = places.windows(2).filter(|pair| pair[1] - pair[0] <= 2);
    (words, near.map(|pair| quoted(pair[0], pair[1])).collect())
}

pub(crate) fn query_words(query: &str) -> Vec<String> {
    let all = all_words(query);
    let mut words: Vec<String> = Vec::new();
    for at in asked_places(query, &all) {
        if !words.contains(&all[at]) {
            words.push(all[at].clone());
        }
    }
    words
}
