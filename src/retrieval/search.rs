use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, params};

use super::SourceError;
use super::index::Index;
use super::policy::Policy;
use super::ranking::{operator_words, plain_letters};
use super::refresh::{Stamp, read_pending, refresh_folder};
use crate::request::OperationCancellation;
use crate::sql::Sql;
use crate::workspace::{decode_native_path, source_index_path};

const MAX_QUERY_CHARS: usize = 1_024;
const MAX_QUERY_TERMS: usize = 32;
const SHORTEST_PREFIX: usize = 3;
pub(crate) const MAX_RESULTS: usize = 64;
const DEFINITIONS_FIRST: usize = 3;

const WALK_LIMIT: Duration = Duration::from_millis(100);
const PREPARE_LIMIT: Duration = Duration::from_millis(150);
const QUERY_LIMIT: Duration = Duration::from_secs(1);
const LAST_START: Duration = Duration::from_millis(75);
const ALWAYS_READ: usize = 4;
const MOST_READ: usize = 32;

const PAIR_SHARE: f64 = 0.5;
const NEIGHBOUR_SHARE: f64 = 0.4;
const OWN_WORK_SHARE: f64 = 0.6;
const NEXT_FROM_SAME_FILE: f64 = 0.95;
const TWIN_SHARE: f64 = 0.8;
const SHORTEST_TWIN: usize = 8;

const WORDS_SQL: &str = "SELECT rowid, -bm25(source_search, 1.0, 3.0, 1.0, 1.0)
    FROM source_search WHERE source_search MATCH ?1";

const STEMS_SQL: &str = "SELECT rowid, -bm25(source_search_ranked, 1.0, 3.0, 1.0, 1.0)
    FROM source_search_ranked WHERE source_search_ranked MATCH ?1";

const FILES_SQL: &str = r"SELECT manifest_id, path_key, display_path, content_sha256, file_size,
           modified_unix_ns
    FROM source_manifest WHERE index_status = 'indexed'
      AND (?1 = '' OR display_path = ?1 OR display_path LIKE ?2 ESCAPE '\')";

const PASSAGES_SQL: &str = "SELECT candidate_no, manifest_id, anchor_start
    FROM source_candidates ORDER BY manifest_id, anchor_start, candidate_no";

const NAMED_SQL: &str = "SELECT candidate_no,
           coalesce(structural_path = ?2 COLLATE NOCASE, 0),
           EXISTS(SELECT 1 FROM json_each(defined_names_json) WHERE value = ?2 COLLATE NOCASE)
    FROM source_candidates
    WHERE candidate_no IN (SELECT rowid FROM source_search WHERE source_search MATCH ?1)";

const HIT_SQL: &str = "SELECT candidate_id, anchor_kind, anchor_start, anchor_end, body
    FROM source_candidates WHERE candidate_no = ?1";

const BEFORE_AN_AVERAGE: &[&str] = &[
    "the",
    "a",
    "an",
    "its",
    "sample",
    "population",
    "true",
    "arithmetic",
    "geometric",
    "harmonic",
    "weighted",
    "trimmed",
    "conditional",
    "prior",
    "posterior",
    "grand",
    "group",
];

pub(crate) struct SourceSearchRequest {
    pub(crate) query: String,
    pub(crate) path_prefix: Option<PathBuf>,
    pub(crate) limit: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceSearchHit {
    pub(crate) candidate_id: String,
    pub(crate) path: String,
    pub(crate) content_sha256: String,
    pub(crate) anchor_kind: String,
    pub(crate) anchor_start: u32,
    pub(crate) anchor_end: u32,
    pub(crate) body: String,
}

pub(crate) struct SourceSearchReport {
    pub(crate) generation: i64,
    pub(crate) coverage: &'static str,
    pub(crate) deferred: Option<&'static str>,
    pub(crate) walked: bool,
    pub(crate) hits: Vec<SourceSearchHit>,
}

pub(crate) fn search_sources(
    root: &Path,
    request: &SourceSearchRequest,
) -> Result<SourceSearchReport, SourceError> {
    let plan = check_request(request)?;
    let policy = Policy::read(root)?;
    let path = source_index_path(&policy.root);
    let prepared = prepare(&policy, &path, &wanted_paths(&policy.root, request))?;
    let caller = OperationCancellation::none();
    let within = caller.with_earlier_deadline(Instant::now() + QUERY_LIMIT);
    let answered = Index::open(&path, &within).and_then(|index| {
        let _snapshot = index.unchecked_transaction()?;
        let (hits, all_current) = answer(&policy, &index, request, &plan)?;
        let unread: bool = index.value(
            "SELECT EXISTS(SELECT 1 FROM source_manifest
                 WHERE index_status IN ('pending', 'failed'))",
            [],
        )?;
        Ok(SourceSearchReport {
            generation: index.generation()?,
            coverage: if prepared.deferred.is_some() || !all_current {
                "partial"
            } else if prepared.read > 0 {
                "indexing_on_demand"
            } else if unread {
                "partial"
            } else {
                "complete"
            },
            deferred: prepared.deferred,
            walked: prepared.walked,
            hits,
        })
    });
    match answered {
        Err(SourceError::Cancelled) if !caller.is_cancelled() => Err(SourceError::BudgetExhausted),
        answered => answered,
    }
}

#[derive(Default)]
struct Prepared {
    walked: bool,
    read: usize,
    deferred: Option<&'static str>,
}

fn prepare(policy: &Policy, path: &Path, wanted: &[PathBuf]) -> Result<Prepared, SourceError> {
    let started = Instant::now();
    let caller = OperationCancellation::none();
    let walking = caller.with_earlier_deadline(started + WALK_LIMIT);
    let within = caller.with_earlier_deadline(started + PREPARE_LIMIT);
    let mut prepared = Prepared::default();
    let done = Index::open(path, &within).and_then(|index| {
        prepared.walked = refresh_folder(policy, &index, &walking)?;
        let may_start =
            |read| read < ALWAYS_READ || read < MOST_READ && started.elapsed() < LAST_START;
        (prepared.read, _) = read_pending(policy, &index, wanted, &within, may_start)?;
        Ok(())
    });
    prepared.deferred = match done {
        Ok(()) if prepared.walked => None,
        Ok(()) | Err(SourceError::Cancelled) => Some("deferred_budget"),
        Err(SourceError::Index(error))
            if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) =>
        {
            Some("deferred_concurrent_update")
        }
        Err(error) => return Err(error),
    };
    Ok(prepared)
}

fn check_request(request: &SourceSearchRequest) -> Result<QueryPlan, SourceError> {
    if let Some(prefix) = &request.path_prefix
        && !is_inside(prefix)
    {
        return Err(SourceError::Invalid(format!(
            "source search path prefix {} must be workspace-relative",
            prefix.display()
        )));
    }
    if request.query.trim().is_empty()
        || request.query.chars().count() > MAX_QUERY_CHARS
        || request
            .query
            .chars()
            .any(|character| character.is_control() && !character.is_whitespace())
    {
        return Err(SourceError::Invalid(
            "source search query must be bounded printable text".to_owned(),
        ));
    }
    compile_query_plan(&request.query)
}

fn is_inside(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, Component::Normal(_)))
}

fn wanted_paths(root: &Path, request: &SourceSearchRequest) -> Vec<PathBuf> {
    let named = PathBuf::from(request.query.trim().trim_matches('"'));
    let named = (is_inside(&named) && root.join(&named).is_file()).then_some(named);
    let prefix = request.path_prefix.clone();
    let prefix = prefix.filter(|prefix| !prefix.as_os_str().is_empty());
    named.into_iter().chain(prefix).collect()
}

struct IndexedSource {
    relative: PathBuf,
    path: String,
    content_sha256: String,
    stamp: Stamp,
}

fn sources_under(
    index: &Index,
    prefix: Option<&Path>,
) -> Result<HashMap<i64, IndexedSource>, SourceError> {
    let prefix = prefix.map(Path::to_string_lossy).unwrap_or_default();
    let rows: Vec<(i64, Vec<u8>, String, String, i64, i64)> =
        index.rows(FILES_SQL, params![prefix, descendant_pattern(&prefix)])?;
    rows.into_iter()
        .map(|(manifest_id, key, path, content_sha256, size, modified)| {
            let source = IndexedSource {
                relative: decode_native_path(&key).map_err(SourceError::Invalid)?,
                path,
                content_sha256,
                stamp: Stamp { size, modified },
            };
            Ok((manifest_id, source))
        })
        .collect()
}

fn answer(
    policy: &Policy,
    index: &Index,
    request: &SourceSearchRequest,
    plan: &QueryPlan,
) -> Result<(Vec<SourceSearchHit>, bool), SourceError> {
    let raw_query = request.query.trim().trim_matches('"');
    let sources = sources_under(index, request.path_prefix.as_deref())?;
    let mut fetch = index.prepare(HIT_SQL)?;
    let mut answer = Answer::new(request.limit);
    let mut all_current = true;
    for passage in rank_passages(index, plan, raw_query, &sources)? {
        let source = passage.source;
        if Stamp::at(&policy.root.join(&source.relative)) != Some(source.stamp)
            || policy.exclusion(&source.relative)?.is_some()
        {
            all_current = false;
            continue;
        }
        let hit = fetch.query_row([passage.candidate_no], |row| {
            Ok(SourceSearchHit {
                candidate_id: row.get(0)?,
                path: source.path.clone(),
                content_sha256: source.content_sha256.clone(),
                anchor_kind: row.get(1)?,
                anchor_start: row.get(2)?,
                anchor_end: row.get(3)?,
                body: row.get(4)?,
            })
        })?;
        if answer.offer(hit) {
            break;
        }
    }
    Ok((answer.hits(), all_current))
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Tier {
    Path,
    Name,
    Words,
}

struct RankedPassage<'a> {
    candidate_no: i64,
    source: &'a IndexedSource,
    anchor_start: i64,
    tier: Tier,
    score: f64,
}

fn word_scores(
    connection: &Connection,
    sql: &str,
    words: &str,
) -> rusqlite::Result<HashMap<i64, f64>> {
    let scores: Vec<(i64, f64)> = connection.rows(sql, [words])?;
    Ok(scores.into_iter().collect())
}

fn rank_passages<'a>(
    connection: &Connection,
    plan: &QueryPlan,
    raw_query: &str,
    sources: &'a HashMap<i64, IndexedSource>,
) -> rusqlite::Result<Vec<RankedPassage<'a>>> {
    let exact = word_scores(connection, WORDS_SQL, &plan.words)?;
    let mut scores = word_scores(connection, STEMS_SQL, &plan.words)?;
    if plan.exact {
        scores.retain(|candidate_no, _| exact.contains_key(candidate_no));
    }
    for (candidate_no, score) in exact {
        *scores.entry(candidate_no).or_default() += score;
    }
    scores.values_mut().for_each(|score| *score /= 2.0);
    if let Some(pairs) = &plan.pairs {
        for (candidate_no, score) in word_scores(connection, STEMS_SQL, pairs)? {
            *scores.entry(candidate_no).or_default() += score * PAIR_SHARE;
        }
    }

    let mut named = BTreeSet::new();
    let mut defining = BTreeSet::new();
    let phrase = quoted(raw_query);
    let names: Vec<(i64, bool, bool)> = connection.rows(
        NAMED_SQL,
        params![format!("{{structural_path symbols}} : {phrase}"), raw_query],
    )?;
    for (candidate_no, is_titled, is_defined) in names {
        if is_titled {
            named.insert(candidate_no);
        } else if is_defined {
            defining.insert(candidate_no);
        }
    }

    let layout: Vec<(i64, i64, i64)> = connection.rows(PASSAGES_SQL, [])?;
    let score_at = |place: Option<usize>, manifest_id: i64| {
        place
            .and_then(|place| layout.get(place))
            .filter(|(_, neighbour, _)| *neighbour == manifest_id)
            .and_then(|(candidate_no, ..)| scores.get(candidate_no))
            .copied()
            .unwrap_or_default()
    };
    let mut passages = Vec::with_capacity(scores.len());
    for (place, &(candidate_no, manifest_id, anchor_start)) in layout.iter().enumerate() {
        let (Some(&own), Some(source)) = (scores.get(&candidate_no), sources.get(&manifest_id))
        else {
            continue;
        };
        let beside = score_at(place.checked_sub(1), manifest_id)
            .max(score_at(place.checked_add(1), manifest_id));
        let share = if is_magnesiums_own_work(&source.path) {
            OWN_WORK_SHARE
        } else {
            1.0
        };
        passages.push(RankedPassage {
            candidate_no,
            source,
            anchor_start,
            tier: if is_named_by(&source.path, raw_query) {
                Tier::Path
            } else if named.contains(&candidate_no) {
                Tier::Name
            } else {
                Tier::Words
            },
            score: share * (own + NEIGHBOUR_SHARE * beside.min(2.0 * own)),
        });
    }
    let in_order = |left: &RankedPassage, right: &RankedPassage| {
        left.tier
            .cmp(&right.tier)
            .then_with(|| right.score.total_cmp(&left.score))
            .then_with(|| left.source.path.cmp(&right.source.path))
            .then_with(|| left.anchor_start.cmp(&right.anchor_start))
            .then_with(|| left.candidate_no.cmp(&right.candidate_no))
    };
    passages.sort_unstable_by(in_order);
    if !defining.is_empty() {
        passages
            .iter_mut()
            .filter(|passage| {
                passage.tier == Tier::Words && defining.contains(&passage.candidate_no)
            })
            .take(DEFINITIONS_FIRST)
            .for_each(|passage| passage.tier = Tier::Name);
        passages.sort_unstable_by(in_order);
    }
    let mut earlier: HashMap<&str, i32> = HashMap::new();
    for passage in &mut passages {
        let before = earlier.entry(&passage.source.path).or_default();
        passage.score *= NEXT_FROM_SAME_FILE.powi(*before);
        *before += 1;
    }
    passages.sort_unstable_by(in_order);
    Ok(passages)
}

fn is_named_by(path: &str, query: &str) -> bool {
    path == query
        || path
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|name| name.contains('.') && name.eq_ignore_ascii_case(query))
}

fn is_magnesiums_own_work(path: &str) -> bool {
    let mut folders = path.split(['/', '\\']);
    folders.next() == Some("Study")
        && folders.all(|folder| folder != "materials" && folder != "past-papers")
}

struct Answer {
    limit: usize,
    first: Vec<(SourceSearchHit, Vec<u64>)>,
    after: Vec<SourceSearchHit>,
}

impl Answer {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            first: Vec::with_capacity(limit),
            after: Vec::new(),
        }
    }

    fn offer(&mut self, hit: SourceSearchHit) -> bool {
        let words = different_words(&hit.body);
        if is_book_index(&hit.body) || self.first.iter().any(|(_, given)| are_twins(given, &words))
        {
            self.after.push(hit);
        } else {
            self.first.push((hit, words));
        }
        self.first.len() == self.limit || self.first.len() + self.after.len() >= self.limit * 4
    }

    fn hits(self) -> Vec<SourceSearchHit> {
        let first = self.first.into_iter().map(|(hit, _)| hit);
        first.chain(self.after).take(self.limit).collect()
    }
}

fn different_words(text: &str) -> Vec<u64> {
    let mut words: Vec<u64> = words_of(text)
        .map(|word| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            word.hash(&mut hasher);
            hasher.finish()
        })
        .collect();
    words.sort_unstable();
    words.dedup();
    words
}

fn are_twins(left: &[u64], right: &[u64]) -> bool {
    let (few, many) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    if few.len() < SHORTEST_TWIN || many.len() > 2 * few.len() {
        return false;
    }
    let shared = few
        .iter()
        .filter(|word| many.binary_search(word).is_ok())
        .count();
    shared as f64 >= TWIN_SHARE * few.len() as f64
}

fn is_book_index(text: &str) -> bool {
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let (mut all, mut entries) = (0_usize, 0_usize);
    for line in lines {
        all += 1;
        let words = line.trim_end_matches(|character: char| {
            character.is_ascii_digit() || matches!(character, '–' | '-' | ',' | ' ')
        });
        let ends_in_a_page = line.ends_with(|character: char| character.is_ascii_digit())
            && line.len() > words.len()
            && line[words.len()..].starts_with([',', ' ']);
        if ends_in_a_page
            && words
                .chars()
                .filter(|character| character.is_alphabetic())
                .count()
                >= 3
        {
            entries += 1;
        }
    }
    all >= 12 && entries * 2 >= all
}

const FILLER_WORDS: &[&str] = &[
    "a", "about", "am", "an", "and", "are", "as", "at", "be", "been", "being", "but", "by", "can",
    "could", "did", "do", "does", "doing", "don", "for", "from", "get", "got", "had", "has",
    "have", "he", "her", "here", "his", "how", "i", "if", "in", "into", "is", "isn", "it", "its",
    "just", "know", "may", "me", "might", "must", "my", "need", "no", "not", "of", "on", "one",
    "only", "onto", "or", "our", "shall", "she", "should", "so", "still", "than", "that", "the",
    "their", "them", "then", "there", "these", "they", "this", "those", "to", "use", "used",
    "using", "was", "we", "were", "what", "when", "where", "which", "who", "whom", "whose", "why",
    "will", "with", "without", "won", "would", "you", "your",
];
const CONTRACTED: &[&str] = &["t", "s", "re", "ll", "ve", "d", "m"];

struct QueryPlan {
    words: String,
    pairs: Option<String>,
    exact: bool,
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn words_of(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character| !is_word_character(character))
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

fn quoted(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

fn push_new(terms: &mut Vec<String>, term: String) {
    if !terms.contains(&term) {
        terms.push(term);
    }
}

fn asks_what_it_means(words: &[String], place: usize) -> bool {
    let asked = &words[..place];
    place + 1 == words.len()
        && words[place] == "mean"
        && asked.iter().any(|word| word == "what")
        && asked
            .iter()
            .any(|word| matches!(word.as_str(), "do" | "does" | "did"))
        && !asked
            .last()
            .is_some_and(|before| BEFORE_AN_AVERAGE.contains(&before.as_str()))
}

fn words_asked(text: &str) -> (Vec<String>, Vec<usize>) {
    let mut all = Vec::new();
    for token in text.split_whitespace() {
        let mut words = words_of(token).collect::<Vec<_>>();
        if token.contains(['\'', '’'])
            && words.len() > 1
            && words
                .last()
                .is_some_and(|end| CONTRACTED.contains(&end.as_str()))
        {
            words.pop();
        }
        all.extend(words);
    }
    let mut asked = (0..all.len())
        .filter(|place| !FILLER_WORDS.contains(&all[*place].as_str()))
        .filter(|place| !asks_what_it_means(&all, *place))
        .collect::<Vec<_>>();
    if asked.is_empty() {
        asked = (0..all.len()).collect();
    }
    (all, asked)
}

pub(crate) fn query_words(query: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (all, asked) = words_asked(&plain_letters(query));
    for place in asked {
        push_new(&mut words, all[place].clone());
    }
    words
}

fn words_and_operators(query: &str) -> (Vec<String>, Vec<usize>, Vec<String>) {
    let (all, mut asked) = words_asked(query);
    let operators = operator_words(query);
    if !operators.is_empty()
        && asked
            .iter()
            .all(|place| FILLER_WORDS.contains(&all[*place].as_str()))
    {
        asked.clear();
    }
    let mut terms = Vec::new();
    for &place in &asked {
        push_new(&mut terms, quoted(&all[place]));
    }
    for operator in operators {
        push_new(&mut terms, quoted(&operator));
    }
    (all, asked, terms)
}

fn plain_plan(query: &str) -> Option<QueryPlan> {
    let (all, asked, mut words) = words_and_operators(query);
    let mut pairs = Vec::new();
    for pair in asked.windows(2) {
        if pair[1] - pair[0] <= 2 {
            push_new(&mut pairs, quoted(&all[pair[0]..=pair[1]].join(" ")));
        }
    }
    for token in query.split_whitespace() {
        let parts = words_of(token).collect::<Vec<_>>();
        if parts.len() > 1 && !token.contains(['\'', '’']) {
            push_new(&mut pairs, quoted(&parts.join(" ")));
        }
    }
    words.truncate(MAX_QUERY_TERMS);
    pairs.truncate(MAX_QUERY_TERMS);
    (!words.is_empty()).then(|| QueryPlan {
        words: words.join(" OR "),
        pairs: (!pairs.is_empty()).then(|| pairs.join(" OR ")),
        exact: false,
    })
}

fn is_a_prefix(token: &str) -> bool {
    token.ends_with('*')
        && words_of(token)
            .last()
            .is_some_and(|word| word.chars().count() >= SHORTEST_PREFIX)
}

fn compile_query_plan(query: &str) -> Result<QueryPlan, SourceError> {
    let none = || {
        SourceError::Invalid(format!(
            "source search query must contain one to {MAX_QUERY_TERMS} terms"
        ))
    };
    let query = plain_letters(query);
    let query = query.as_ref();
    if !query.contains('"') && !query.split_whitespace().any(is_a_prefix) {
        return plain_plan(query).ok_or_else(none);
    }
    if !query.matches('"').count().is_multiple_of(2) {
        return Err(SourceError::Invalid(
            "source search query contains an unterminated phrase".to_owned(),
        ));
    }
    let mut phrases = Vec::new();
    let mut others = Vec::new();
    let mut plain = Vec::new();
    for (place, part) in query.split('"').enumerate() {
        if place % 2 == 1 {
            if words_of(part).next().is_some() {
                push_new(&mut phrases, quoted(part.trim()));
            } else {
                plain.push(part);
            }
            continue;
        }
        for token in part.split_whitespace() {
            if is_a_prefix(token) {
                let start = quoted(token.trim_end_matches('*'));
                push_new(&mut others, format!("{start}*"));
            } else {
                plain.push(token);
            }
        }
    }
    let (_, _, words) = words_and_operators(&plain.join(" "));
    others.extend(words);
    if phrases.len() > MAX_QUERY_TERMS || phrases.is_empty() && others.is_empty() {
        return Err(none());
    }
    others.truncate(MAX_QUERY_TERMS - phrases.len());
    let any = phrases
        .iter()
        .chain(&others)
        .cloned()
        .collect::<Vec<_>>()
        .join(" OR ");
    Ok(QueryPlan {
        exact: !phrases.is_empty(),
        pairs: None,
        words: if phrases.is_empty() {
            any
        } else {
            format!("({any}) AND {}", phrases.join(" AND "))
        },
    })
}

fn descendant_pattern(prefix: &str) -> String {
    if prefix.is_empty() {
        return String::new();
    }
    let escaped = prefix
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let separator = std::path::MAIN_SEPARATOR_STR.replace('\\', "\\\\");
    format!("{escaped}{separator}%")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_file_that_changed_after_the_last_look_at_the_folder_is_not_answered_from() {
        let root = std::env::temp_dir().join(crate::ids::new_id("search-test").unwrap());
        fs::create_dir_all(root.join(".magnesium/index")).unwrap();
        for name in ["changed.md", "deleted.md", "ignored.md", "kept.md"] {
            fs::write(root.join(name), "an otter\n").unwrap();
        }
        let none = OperationCancellation::none();
        let policy = Policy::read(&root).unwrap();
        let index = Index::open(&source_index_path(&policy.root), &none).unwrap();
        refresh_folder(&policy, &index, &none).unwrap();
        read_pending(&policy, &index, &[], &none, |_| true).unwrap();
        let request = SourceSearchRequest {
            query: "otter".to_owned(),
            path_prefix: None,
            limit: 10,
        };
        let plan = check_request(&request).unwrap();
        let found = |policy: &Policy| {
            let (hits, all_current) = answer(policy, &index, &request, &plan).unwrap();
            let paths = hits.into_iter().map(|hit| hit.path).collect::<Vec<_>>();
            (
                paths.len(),
                paths.contains(&"kept.md".to_owned()),
                all_current,
            )
        };
        assert_eq!(found(&policy), (4, true, true));
        fs::write(root.join("changed.md"), "a beaver\n").unwrap();
        fs::remove_file(root.join("deleted.md")).unwrap();
        fs::write(root.join(".magnesium/magnesiumignore"), "ignored.md\n").unwrap();
        assert_eq!(found(&Policy::read(&root).unwrap()), (1, true, false));
        let report = search_sources(&root, &request).unwrap();
        assert_eq!(report.hits.len(), 1);
        assert_ne!(report.coverage, "complete");
        fs::remove_dir_all(root).unwrap();
    }
}
