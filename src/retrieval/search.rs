use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::Result;
use super::index::Index;
use super::text::plain_letters;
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

const FILLER_WORDS: &str = "a about am an and are as at be been being but by can could did do does
 doing don for from get got had has have he her here his how i if in into is isn it its just know
 may me might must my need no not of on one only onto or our shall she should so still than that
 the their them then there these they this those to use used using was we were what when where
 which who whom whose why will with without won would you your";

static SHORT_ENDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\w)['’](?:t|s|re|ll|ve|d|m)\b").expect("the pattern is valid")
});

rows_of! {
    struct Hit {
        path: String,
        first: u32,
        last: u32,
        body: String,
    }
}

pub(crate) fn search(index: &Path, query: &str, folder: &Path, limit: usize) -> Result<Vec<Hit>> {
    let (words, pairs) = asked(query);
    if words.is_empty() {
        return Err("the query has no words to look for".into());
    }
    let words = words.join(" OR ");
    let pairs = if pairs.is_empty() {
        words.clone()
    } else {
        pairs.join(" OR ")
    };
    let folder = shown_path(&folder.components().collect::<std::path::PathBuf>());
    Index::with(index, |index| {
        let ranked: Vec<i64> = index.values(RANKED, [&words, &pairs, &folder])?;
        let mut hits = Vec::new();
        let mut shown = HashSet::new();
        for id in ranked {
            let hit: Option<Hit> = index.row(
                "SELECT path, first, last, body FROM passages JOIN files ON files.id = file
                 WHERE passages.id = ?1",
                [id],
            )?;
            hits.extend(hit.filter(|hit| shown.insert(hit.body.clone())));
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

fn asked_places(words: &[String]) -> Vec<usize> {
    let is_filler = |at: &usize| {
        FILLER_WORDS
            .split_whitespace()
            .any(|word| word == words[*at])
    };
    let asked: Vec<_> = (0..words.len()).filter(|at| !is_filler(at)).collect();
    if asked.is_empty() {
        (0..words.len()).collect()
    } else {
        asked
    }
}

fn asked(query: &str) -> (Vec<String>, Vec<String>) {
    let all = all_words(query);
    let mut places = asked_places(&all);
    places.truncate(MOST_WORDS);
    let quoted = |from: usize, to: usize| format!("\"{}\"", all[from..=to].join(" "));
    let words = places.iter().map(|at| quoted(*at, *at)).collect();
    let near = places.windows(2).filter(|pair| pair[1] - pair[0] <= 2);
    (words, near.map(|pair| quoted(pair[0], pair[1])).collect())
}

pub(crate) fn query_words(query: &str) -> Vec<String> {
    let all = all_words(query);
    let mut words: Vec<String> = Vec::new();
    for at in asked_places(&all) {
        if !words.contains(&all[at]) {
            words.push(all[at].clone());
        }
    }
    words
}
