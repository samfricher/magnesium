use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, params};

use super::{ManifestError, json_column, sqlite};
use crate::retrieval::chunking::{SourceImport, SymbolDefinition, SymbolReference};

const MIN_REPEATED_CHUNKS: usize = 4;
const REPEATED_CHUNK_PERCENT: usize = 60;

fn normalized_line(line: &str) -> Option<String> {
    let normalized = line
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!normalized.is_empty()).then_some(normalized)
}

pub(crate) fn navigation_lines(bodies: &[&str]) -> HashSet<String> {
    if bodies.len() < MIN_REPEATED_CHUNKS {
        return HashSet::new();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for body in bodies {
        let mut seen = HashSet::new();
        for line in body.lines() {
            if let Some(normalized) = normalized_line(line)
                && seen.insert(normalized.clone())
            {
                *counts.entry(normalized).or_insert(0) += 1;
            }
        }
    }
    counts
        .into_iter()
        .filter(|(_, count)| {
            *count >= MIN_REPEATED_CHUNKS && *count * 100 >= bodies.len() * REPEATED_CHUNK_PERCENT
        })
        .map(|(line, _)| line)
        .collect()
}

pub(crate) fn ranking_body(body: &str, navigation: &HashSet<String>) -> String {
    body.lines()
        .filter(|line| {
            normalized_line(line).is_none_or(|normalized| !navigation.contains(&normalized))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const LONGEST_TITLE: usize = 120;
const LONGEST_OPERATOR: usize = 4;

pub(crate) struct SearchWords {
    path: String,
    title: Option<String>,
    body: String,
    symbols: String,
}

pub(crate) fn search_words(
    path: &str,
    structural_path: Option<&str>,
    body: &str,
    navigation: &HashSet<String>,
    symbols: &str,
) -> SearchWords {
    let body = ranking_body(body, navigation);
    let body = plain_letters(&if is_web_page(path) {
        without_tags(&body)
    } else {
        body
    })
    .into_owned();
    let title = match structural_path {
        Some(page) if is_page_number(page) => body
            .lines()
            .map(str::trim)
            .find(|line| line.chars().count() > 2)
            .map(|line| line.chars().take(LONGEST_TITLE).collect()),
        other => other.map(|title| plain_letters(title).into_owned()),
    };
    let mut symbols = symbols.to_owned();
    for operator in operator_words(&body) {
        symbols.push(' ');
        symbols.push_str(&operator);
    }
    SearchWords {
        path: path_words(path),
        title,
        body,
        symbols,
    }
}

fn is_web_page(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("html") || extension.eq_ignore_ascii_case("htm")
        })
}

fn without_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        plain.push_str(&rest[..open]);
        let tag = &rest[open..];
        let starts_a_tag = tag[1..]
            .starts_with(|next: char| next.is_ascii_alphabetic() || matches!(next, '/' | '!'));
        match tag.find('>') {
            Some(close) if starts_a_tag => {
                plain.push(' ');
                rest = &tag[close + 1..];
            }
            _ => {
                plain.push('<');
                rest = &tag[1..];
            }
        }
    }
    plain.push_str(rest);
    plain
}

fn is_page_number(title: &str) -> bool {
    title.strip_prefix("page ").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

pub(crate) fn plain_letters(text: &str) -> Cow<'_, str> {
    if !text.contains(|character| ('\u{fb00}'..='\u{fb06}').contains(&character)) {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\u{fb00}' => plain.push_str("ff"),
            '\u{fb01}' => plain.push_str("fi"),
            '\u{fb02}' => plain.push_str("fl"),
            '\u{fb03}' => plain.push_str("ffi"),
            '\u{fb04}' => plain.push_str("ffl"),
            '\u{fb05}' | '\u{fb06}' => plain.push_str("st"),
            other => plain.push(other),
        }
    }
    Cow::Owned(plain)
}

pub(crate) fn path_words(path: &str) -> String {
    let mut words = String::with_capacity(path.len() + 8);
    let mut before = ' ';
    for character in path.chars() {
        let character = if character == '_' { ' ' } else { character };
        let joined = (before.is_alphabetic() && character.is_numeric())
            || (before.is_numeric() && character.is_alphabetic())
            || (before.is_lowercase() && character.is_uppercase());
        if joined {
            words.push(' ');
        }
        words.push(character);
        before = character;
    }
    words
}

fn in_an_operator(character: char) -> bool {
    matches!(
        character,
        '<' | '>'
            | '='
            | '|'
            | '&'
            | '*'
            | '+'
            | '-'
            | '/'
            | '.'
            | ':'
            | '$'
            | '!'
            | '@'
            | '%'
            | '^'
            | '~'
            | '\\'
            | '?'
    )
}

pub(crate) fn operator_words(text: &str) -> BTreeSet<String> {
    text.split(|character| !in_an_operator(character))
        .filter(|operator| {
            (2..=LONGEST_OPERATOR).contains(&operator.len())
                && !operator.trim_start_matches(&operator[..1]).is_empty()
                || matches!(*operator, "==" | "++" | "&&" | "||" | "::" | ">>" | "<<")
        })
        .map(|operator| {
            operator.bytes().fold("operator".to_owned(), |word, byte| {
                format!("{word}{byte:02x}")
            })
        })
        .collect()
}

pub(crate) fn insert_ranked_candidate(
    connection: &Connection,
    index_path: &Path,
    candidate_no: i64,
    words: &SearchWords,
) -> Result<(), ManifestError> {
    connection
        .execute(
            "INSERT INTO source_search_ranked(
                 rowid, path, structural_path, body, symbols
             ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                candidate_no,
                words.path,
                words.title,
                words.body,
                words.symbols
            ],
        )
        .map_err(|error| sqlite(index_path, "index ranked source candidate", error))?;
    Ok(())
}

struct StoredPassage {
    candidate_no: i64,
    path: String,
    title: Option<String>,
    body: String,
    symbols: String,
}

pub(super) fn fill_ranked_table(
    connection: &Connection,
    index_path: &Path,
) -> Result<(), ManifestError> {
    let failed = |error| sqlite(index_path, "rank stored passages again", error);
    let mut statement = connection
        .prepare(
            "SELECT manifest.manifest_id, candidate_no, display_path, structural_path, body,
                    definitions_json, imports_json, references_json
             FROM source_manifest manifest
             JOIN source_candidates candidate ON candidate.manifest_id = manifest.manifest_id
             WHERE candidate.status = 'current' AND body IS NOT NULL
             ORDER BY manifest.manifest_id",
        )
        .map_err(failed)?;
    let mut rows = statement.query([]).map_err(failed)?;
    let mut source = None;
    let mut passages: Vec<StoredPassage> = Vec::new();
    while let Some(row) = rows.next().map_err(failed)? {
        let manifest_id: i64 = row.get(0).map_err(failed)?;
        if source != Some(manifest_id) {
            rank_passages(connection, index_path, &passages)?;
            passages.clear();
            source = Some(manifest_id);
        }
        passages.push(StoredPassage {
            candidate_no: row.get(1).map_err(failed)?,
            path: row.get(2).map_err(failed)?,
            title: row.get(3).map_err(failed)?,
            body: row.get(4).map_err(failed)?,
            symbols: super::publication::symbol_words(
                &json_column::<Vec<SymbolDefinition>>(row, 5).map_err(failed)?,
                &json_column::<Vec<SourceImport>>(row, 6).map_err(failed)?,
                &json_column::<Vec<SymbolReference>>(row, 7).map_err(failed)?,
            ),
        });
    }
    rank_passages(connection, index_path, &passages)
}

fn rank_passages(
    connection: &Connection,
    index_path: &Path,
    passages: &[StoredPassage],
) -> Result<(), ManifestError> {
    let navigation = navigation_lines(
        &passages
            .iter()
            .map(|passage| passage.body.as_str())
            .collect::<Vec<_>>(),
    );
    for passage in passages {
        let words = search_words(
            &passage.path,
            passage.title.as_deref(),
            &passage.body,
            &navigation,
            &passage.symbols,
        );
        insert_ranked_candidate(connection, index_path, passage.candidate_no, &words)?;
        if let Cow::Owned(body) = plain_letters(&passage.body) {
            connection
                .execute(
                    "UPDATE source_search SET body = ?2 WHERE rowid = ?1",
                    params![passage.candidate_no, body],
                )
                .map_err(|error| sqlite(index_path, "index plain letters", error))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        MIN_REPEATED_CHUNKS, navigation_lines, operator_words, path_words, ranking_body,
        search_words,
    };

    #[test]
    fn a_page_is_titled_by_its_first_line_and_a_web_page_by_its_text() {
        let none = std::collections::HashSet::new();
        let page = search_words(
            "slides.pdf",
            Some("page 12"),
            "\n7\nPlate tectonics\nFaults",
            &none,
            "",
        );
        assert_eq!(page.title.as_deref(), Some("Plate tectonics"));
        let note = search_words("notes.md", Some("Faults"), "Plates slip.", &none, "");
        assert_eq!(note.title.as_deref(), Some("Faults"));
        let web = search_words(
            "page.html",
            None,
            "<li class=\"entry\"><a href=\"x\">Faults</a> where 1 < 2</li>",
            &none,
            "",
        );
        assert_eq!(
            web.body.split_whitespace().collect::<Vec<_>>(),
            ["Faults", "where", "1", "<", "2"]
        );
    }

    #[test]
    fn names_and_operators_become_words() {
        assert_eq!(
            path_words("labs/Week3Notes_final.pdf"),
            "labs/Week 3 Notes final.pdf"
        );
        assert_eq!(operator_words("a >>= b, xs ++ ys").len(), 2);
        assert!(operator_words("a - b ... ---- ** // see").is_empty());
    }

    #[test]
    fn repeated_navigation_requires_both_the_chunk_floor_and_share() {
        let footer = "Chapter 7 map: CLT · normal approximation · t distribution";
        let pages = |count: usize| {
            (0..count)
                .map(|index| format!("Body topic {index}\n{footer}\n"))
                .collect::<Vec<_>>()
        };
        let bodies = pages(6);
        let bodies = bodies.iter().map(String::as_str).collect::<Vec<_>>();
        let navigation = navigation_lines(&bodies);
        assert!(navigation.contains(&footer.to_lowercase()));

        let bodies = pages(MIN_REPEATED_CHUNKS - 1);
        let bodies = bodies.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(
            navigation_lines(&bodies).is_empty(),
            "three chunks cannot establish a repeated line"
        );

        let mut bodies = pages(10);
        for (index, body) in bodies.iter_mut().enumerate() {
            if index % 2 == 0 {
                *body = format!("Unique body {index}\n");
            }
        }
        let bodies = bodies.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(
            navigation_lines(&bodies).is_empty(),
            "five of ten chunks is below the sixty-percent share"
        );

        let bodies = pages(10);
        let bodies = bodies.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(
            navigation_lines(&bodies).contains(&footer.to_lowercase()),
            "all ten chunks exceed both bounds"
        );
    }

    #[test]
    fn ranking_body_drops_only_flagged_lines_and_preserves_others() {
        let footer = "chapter 7 map: clt · normal approximation";
        let navigation = std::collections::HashSet::from([footer.to_owned()]);
        let body = "The CLT statement.\n  Chapter 7 map:   CLT · Normal Approximation  \nDetails.";
        let ranked = ranking_body(body, &navigation);
        assert!(!ranked.to_lowercase().contains("normal approximation"));
        assert!(ranked.contains("The CLT statement."));
        assert!(ranked.contains("Details."));
    }
}
