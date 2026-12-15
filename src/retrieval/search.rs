use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};

use rusqlite::params;

use super::chunking::ChunkKind;
#[cfg(test)]
use super::coordinator::prepare_source_query_with_allowlist_and_cancellation;
use super::coordinator::{
    CoordinatorBudget, IndexCoverage, OperationCancellation, ReconciliationOutcome,
    prepare_search_query,
};
use super::manifest::ranking::{operator_words, plain_letters};
use super::manifest::{AnchorKind, ManifestError, SourceCandidate, json_column, sqlite};

const MAX_QUERY_CHARS: usize = 1_024;
const MAX_QUERY_TERMS: usize = 32;
pub(crate) const MAX_RESULTS: usize = 64;
const DEFINITIONS_FIRST: usize = 3;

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

const SOURCES_SQL: &str = r#"SELECT manifest_id, display_path FROM source_manifest
             WHERE present = 1 AND index_status = 'indexed'
               AND (?1 = '' OR display_path = ?1 OR display_path LIKE ?2 ESCAPE '\')
               AND (?3 = '' OR display_path = ?3 OR display_path LIKE ?4 ESCAPE '\')
               AND (?5 = 0 OR display_path IN (SELECT value FROM json_each(?6)))"#;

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

const PASSAGES_SQL: &str = "SELECT candidate_no, manifest_id, anchor_start
             FROM source_candidates INDEXED BY source_candidates_current_by_manifest
             WHERE status = 'current'
             ORDER BY manifest_id, content_sha256, anchor_start, candidate_id";

const NAMED_SQL: &str = r#"SELECT candidate_no,
                    coalesce((structural_path = ?2 COLLATE NOCASE
                     OR (imports_json != '[]' AND EXISTS(
                         SELECT 1 FROM json_each(imports_json) AS source_import
                         WHERE json_extract(source_import.value, '$.module') = ?2 COLLATE NOCASE
                            OR EXISTS(
                                SELECT 1 FROM json_each(source_import.value, '$.names')
                                WHERE value = ?2 COLLATE NOCASE
                            )
                     ))
                     OR (references_json != '[]' AND EXISTS(
                         SELECT 1 FROM json_each(references_json)
                         WHERE json_extract(value, '$.name') = ?2 COLLATE NOCASE
                     ))), 0) AS named,
                    (definitions_json != '[]' AND EXISTS(
                         SELECT 1 FROM json_each(definitions_json)
                         WHERE json_extract(value, '$.name') = ?2 COLLATE NOCASE
                     )) AS defines
             FROM source_candidates
             WHERE candidate_no IN (
                 SELECT rowid FROM source_search WHERE source_search MATCH ?1
             )"#;

const SOURCE_FETCH_SQL: &str = r#"SELECT candidate_id, content_sha256, anchor_kind, anchor_start, anchor_end,
                    body, chunk_kind, structural_path, language,
                    definitions_json, imports_json, references_json
             FROM source_candidates WHERE candidate_no = ?1"#;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceSearchRequest {
    pub(crate) query: String,
    pub(crate) path_prefix: Option<PathBuf>,
    pub(crate) limit: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LexicalMatchSignals {
    pub(crate) exact_path: bool,
    pub(crate) exact_identifier: bool,
    pub(crate) lexical_rank: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceSearchHit {
    pub(crate) candidate: SourceCandidate,
    pub(crate) signals: LexicalMatchSignals,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceSearchReport {
    pub(crate) generation: i64,
    pub(crate) coverage: IndexCoverage,
    pub(crate) reconciliation: ReconciliationOutcome,
    pub(crate) hits: Vec<SourceSearchHit>,
}

#[cfg(test)]
pub(crate) fn search_workspace_sources(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
    budget: CoordinatorBudget,
) -> Result<SourceSearchReport, ManifestError> {
    search_workspace_sources_with_allowlist(
        workspace_root,
        index_path,
        query_scope,
        request,
        budget,
        None,
    )
}

#[cfg(test)]
pub(crate) fn search_workspace_sources_with_allowlist(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
    budget: CoordinatorBudget,
    allowed_source_paths: Option<&BTreeSet<PathBuf>>,
) -> Result<SourceSearchReport, ManifestError> {
    search_workspace_sources_with_allowlist_and_cancellation(
        workspace_root,
        index_path,
        query_scope,
        request,
        budget,
        allowed_source_paths,
        &super::coordinator::OperationCancellation::none(),
    )
}

pub(crate) fn search_workspace_sources_with_allowlist_and_cancellation(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
    budget: CoordinatorBudget,
    allowed_source_paths: Option<&BTreeSet<PathBuf>>,
    cancellation: &super::coordinator::OperationCancellation,
) -> Result<SourceSearchReport, ManifestError> {
    validate_request(workspace_root, index_path, query_scope, request)?;
    cancellation.check()?;
    let likely_paths = if allowed_source_paths.is_some() {
        Vec::new()
    } else {
        let mut likely = likely_path(workspace_root, query_scope, &request.query);
        if let Some(prefix) = &request.path_prefix
            && !prefix.as_os_str().is_empty()
            && !likely.contains(prefix)
        {
            likely.push(prefix.clone());
        }
        likely
    };
    let prepared = prepare_search_query(
        workspace_root,
        index_path,
        query_scope,
        &likely_paths,
        budget,
        allowed_source_paths,
        cancellation,
    )?;
    Ok(SourceSearchReport {
        generation: prepared.generation,
        coverage: prepared.coverage,
        reconciliation: prepared.reconciliation,
        hits: query_index_with_cancellation(
            workspace_root,
            index_path,
            query_scope,
            request,
            allowed_source_paths,
            cancellation,
        )?,
    })
}

fn validate_request(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
) -> Result<(), ManifestError> {
    let root = std::fs::canonicalize(workspace_root).map_err(|source| ManifestError::Io {
        action: "resolve search workspace",
        path: workspace_root.to_path_buf(),
        source,
    })?;
    let expected_index = crate::workspace::source_index_path(&root);
    let index_parent = index_path.parent().ok_or_else(|| {
        ManifestError::Invalid(format!(
            "source search index {} has no parent directory",
            index_path.display()
        ))
    })?;
    let index_parent = std::fs::canonicalize(index_parent).map_err(|source| ManifestError::Io {
        action: "resolve source-search index directory",
        path: index_parent.to_path_buf(),
        source,
    })?;
    if index_parent != root.join(crate::workspace::CONTROL_DIR).join("index")
        || index_path.file_name() != expected_index.file_name()
    {
        return Err(ManifestError::Invalid(format!(
            "source search index {} is not the active workspace index {}",
            index_path.display(),
            expected_index.display()
        )));
    }
    validate_relative(query_scope, "query scope")?;
    if let Some(prefix) = &request.path_prefix {
        validate_relative(prefix, "path prefix")?;
        if !query_scope.as_os_str().is_empty() && !prefix.starts_with(query_scope) {
            return Err(ManifestError::Invalid(format!(
                "source search path prefix {} is outside query scope {}",
                prefix.display(),
                query_scope.display()
            )));
        }
    }
    if request.query.trim().is_empty()
        || request.query.chars().count() > MAX_QUERY_CHARS
        || request
            .query
            .chars()
            .any(|character| character.is_control() && !character.is_whitespace())
    {
        return Err(ManifestError::Invalid(
            "source search query must be bounded printable text".to_owned(),
        ));
    }
    if request.limit == 0 || request.limit > MAX_RESULTS {
        return Err(ManifestError::Invalid(format!(
            "source search limit must be between one and {MAX_RESULTS}"
        )));
    }
    compile_query_plan(&request.query)?;
    Ok(())
}

fn validate_relative(path: &Path, label: &str) -> Result<(), ManifestError> {
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(ManifestError::Invalid(format!(
            "source search {label} {} must be workspace-relative",
            path.display()
        )));
    }
    Ok(())
}

fn likely_path(workspace_root: &Path, query_scope: &Path, query: &str) -> Vec<PathBuf> {
    let raw = query.trim().trim_matches('"');
    if raw.is_empty() || raw.contains(char::is_whitespace) || raw.ends_with('*') {
        return Vec::new();
    }
    let relative = PathBuf::from(raw);
    if validate_relative(&relative, "query path").is_ok()
        && (query_scope.as_os_str().is_empty() || relative.starts_with(query_scope))
        && workspace_root.join(&relative).is_file()
    {
        vec![relative]
    } else {
        Vec::new()
    }
}

fn query_index_with_cancellation(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
    allowed_source_paths: Option<&BTreeSet<PathBuf>>,
    cancellation: &OperationCancellation,
) -> Result<Vec<SourceSearchHit>, ManifestError> {
    query_index_with_budget(
        workspace_root,
        index_path,
        query_scope,
        request,
        allowed_source_paths,
        cancellation,
        std::time::Duration::from_secs(1),
    )
}

fn query_index_with_budget(
    workspace_root: &Path,
    index_path: &Path,
    query_scope: &Path,
    request: &SourceSearchRequest,
    allowed_source_paths: Option<&BTreeSet<PathBuf>>,
    cancellation: &OperationCancellation,
    budget: std::time::Duration,
) -> Result<Vec<SourceSearchHit>, ManifestError> {
    let plan = compile_query_plan(&request.query)?;
    let raw_query = request.query.trim().trim_matches('"');
    let scope = query_scope.to_string_lossy();
    let scope_like = descendant_pattern(&scope);
    let path_prefix = request
        .path_prefix
        .as_deref()
        .map(Path::to_string_lossy)
        .unwrap_or_default();
    let path_prefix_like = descendant_pattern(&path_prefix);
    let allowed_paths = serde_json::to_string(
        &allowed_source_paths
            .into_iter()
            .flatten()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
    )
    .map_err(|error| ManifestError::Invalid(error.to_string()))?;
    cancellation.check()?;
    let deadline = std::time::Instant::now() + budget;
    if std::time::Instant::now() >= deadline {
        return Err(ManifestError::BudgetExhausted);
    }
    let connection =
        super::manifest::schema::open_index_with_budget(index_path, budget, cancellation).map_err(
            |error| {
                if cancellation.is_cancelled() {
                    ManifestError::Cancelled
                } else if std::time::Instant::now() >= deadline {
                    ManifestError::BudgetExhausted
                } else {
                    error
                }
            },
        )?;
    let _snapshot = connection
        .unchecked_transaction()
        .map_err(|source| sqlite(index_path, "begin lexical source search snapshot", source))?;
    cancellation.check()?;
    let reason = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    {
        let flag = cancellation.clone();
        let interrupted = reason.clone();
        let _ = connection.progress_handler(
            1000,
            Some(move || {
                let cause = if flag.is_cancelled() {
                    1
                } else if std::time::Instant::now() >= deadline {
                    2
                } else {
                    0
                };
                if cause != 0 {
                    interrupted.store(cause, std::sync::atomic::Ordering::Relaxed);
                }
                cause != 0
            }),
        );
    }
    #[cfg(test)]
    crate::request::test_checkpoint("source_query_ranking");
    let failed =
        |source| sqlite_or_interrupted(index_path, "query lexical source search", source, &reason);
    let sources: HashMap<i64, String> = connection
        .prepare(SOURCES_SQL)
        .and_then(|mut statement| {
            statement
                .query_map(
                    params![
                        scope.as_ref(),
                        scope_like,
                        path_prefix.as_ref(),
                        path_prefix_like,
                        allowed_source_paths.is_some(),
                        allowed_paths,
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?
                .collect()
        })
        .map_err(failed)?;
    let passages = rank_passages(&connection, &plan, raw_query, &sources).map_err(failed)?;
    let mut fetch = connection.prepare(SOURCE_FETCH_SQL).map_err(failed)?;
    let mut answer = Answer::new(request.limit);
    for passage in passages {
        cancellation.check()?;
        if std::time::Instant::now() >= deadline {
            return Err(ManifestError::BudgetExhausted);
        }
        let path = passage.path;
        if super::source_relative_path_is_excluded(workspace_root, Path::new(path))? {
            continue;
        }
        cancellation.check()?;
        if std::time::Instant::now() >= deadline {
            return Err(ManifestError::BudgetExhausted);
        }
        let candidate = fetch
            .query_row([passage.candidate_no], |row| {
                let anchor_kind = row.get::<_, String>(2)?;
                let chunk_kind = row.get::<_, String>(6)?;
                Ok(SourceCandidate {
                    candidate_id: row.get(0)?,
                    path: path.to_owned(),
                    content_sha256: row.get(1)?,
                    anchor_kind: if anchor_kind == "page" {
                        AnchorKind::Page
                    } else {
                        AnchorKind::Line
                    },
                    anchor_start: row.get(3)?,
                    anchor_end: row.get(4)?,
                    body: row.get(5)?,
                    chunk_kind: ChunkKind::parse(&chunk_kind).ok_or_else(|| {
                        rusqlite::Error::InvalidColumnType(
                            6,
                            "chunk_kind".to_owned(),
                            rusqlite::types::Type::Text,
                        )
                    })?,
                    structural_path: row.get(7)?,
                    language: row.get(8)?,
                    definitions: json_column(row, 9)?,
                    imports: json_column(row, 10)?,
                    references: json_column(row, 11)?,
                })
            })
            .map_err(|source| {
                sqlite_or_interrupted(index_path, "fetch ranked source candidate", source, &reason)
            })?;
        if answer.offer(candidate, passage.tier) {
            break;
        }
    }
    cancellation.check()?;
    if std::time::Instant::now() >= deadline {
        return Err(ManifestError::BudgetExhausted);
    }
    answer.hits()
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Tier {
    Path,
    Name,
    Words,
}

struct RankedPassage<'a> {
    candidate_no: i64,
    path: &'a str,
    anchor_start: i64,
    tier: Tier,
    score: f64,
}

fn word_scores(
    connection: &rusqlite::Connection,
    sql: &str,
    words: &str,
) -> rusqlite::Result<HashMap<i64, f64>> {
    connection
        .prepare(sql)?
        .query_map([words], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

fn rank_passages<'a>(
    connection: &rusqlite::Connection,
    plan: &QueryPlan,
    raw_query: &str,
    sources: &'a HashMap<i64, String>,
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
    let mut statement = connection.prepare(NAMED_SQL)?;
    let mut rows = statement.query(params![
        format!("{{structural_path symbols}} : {phrase}"),
        raw_query
    ])?;
    while let Some(row) = rows.next()? {
        let candidate_no: i64 = row.get(0)?;
        if row.get(1)? {
            named.insert(candidate_no);
        } else if row.get(2)? {
            defining.insert(candidate_no);
        }
    }

    let layout = connection
        .prepare(PASSAGES_SQL)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(i64, i64, i64)>>>()?;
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
        let (Some(&own), Some(path)) = (scores.get(&candidate_no), sources.get(&manifest_id))
        else {
            continue;
        };
        let beside = score_at(place.checked_sub(1), manifest_id)
            .max(score_at(place.checked_add(1), manifest_id));
        let share = if is_magnesiums_own_work(path) {
            OWN_WORK_SHARE
        } else {
            1.0
        };
        passages.push(RankedPassage {
            candidate_no,
            path,
            anchor_start,
            tier: if is_named_by(path, raw_query) {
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
            .then_with(|| left.path.cmp(right.path))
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
        let before = earlier.entry(passage.path).or_default();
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
    first: Vec<(SourceCandidate, Tier, Vec<u64>)>,
    after: Vec<(SourceCandidate, Tier)>,
}

impl Answer {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            first: Vec::with_capacity(limit),
            after: Vec::new(),
        }
    }

    fn offer(&mut self, candidate: SourceCandidate, tier: Tier) -> bool {
        let words = different_words(&candidate.body);
        if is_book_index(&candidate.body)
            || self
                .first
                .iter()
                .any(|(_, _, given)| are_twins(given, &words))
        {
            self.after.push((candidate, tier));
        } else {
            self.first.push((candidate, tier, words));
        }
        self.first.len() == self.limit
            || self.first.len() + self.after.len() >= self.limit.saturating_mul(4)
    }

    fn hits(self) -> Result<Vec<SourceSearchHit>, ManifestError> {
        self.first
            .into_iter()
            .map(|(candidate, tier, _)| (candidate, tier))
            .chain(self.after)
            .take(self.limit)
            .enumerate()
            .map(|(place, (candidate, tier))| {
                Ok(SourceSearchHit {
                    candidate,
                    signals: LexicalMatchSignals {
                        exact_path: tier == Tier::Path,
                        exact_identifier: tier == Tier::Name,
                        lexical_rank: u32::try_from(place + 1).map_err(|_| {
                            ManifestError::Invalid("source search rank overflow".to_owned())
                        })?,
                    },
                })
            })
            .collect()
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

fn sqlite_or_interrupted(
    index_path: &Path,
    action: &'static str,
    source: rusqlite::Error,
    reason: &std::sync::atomic::AtomicU8,
) -> ManifestError {
    if source.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted) {
        match reason.load(std::sync::atomic::Ordering::Relaxed) {
            1 => return ManifestError::Cancelled,
            2 => return ManifestError::BudgetExhausted,
            _ => {}
        }
    }
    sqlite(index_path, action, source)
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

fn plain_plan(query: &str) -> Option<QueryPlan> {
    let (all, mut asked) = words_asked(query);
    let operators = operator_words(query);
    if !operators.is_empty()
        && asked
            .iter()
            .all(|place| FILLER_WORDS.contains(&all[*place].as_str()))
    {
        asked.clear();
    }
    let mut words = Vec::new();
    let mut pairs = Vec::new();
    for &place in &asked {
        push_new(&mut words, quoted(&all[place]));
    }
    for operator in operators {
        push_new(&mut words, quoted(&operator));
    }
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

fn compile_query_plan(query: &str) -> Result<QueryPlan, ManifestError> {
    #[cfg(test)]
    crate::request::test_checkpoint("source_query_compilation");
    let none = || {
        ManifestError::Invalid(format!(
            "source search query must contain one to {MAX_QUERY_TERMS} terms"
        ))
    };
    let query = plain_letters(query);
    let query = query.as_ref();
    if !query.contains(['"', '*']) {
        return plain_plan(query).ok_or_else(none);
    }
    let mut phrases = Vec::new();
    let mut others = Vec::new();
    for (place, part) in query.split('"').enumerate() {
        if place % 2 == 1 {
            if words_of(part).next().is_some() {
                push_new(&mut phrases, quoted(part.trim()));
            }
            continue;
        }
        let (prefixes, plain): (Vec<_>, Vec<_>) = part
            .split_whitespace()
            .partition(|token| token.ends_with('*') && words_of(token).next().is_some());
        for token in prefixes {
            push_new(
                &mut others,
                format!("{}*", quoted(token.trim_end_matches('*'))),
            );
        }
        let (all, asked) = words_asked(&plain.join(" "));
        for place in asked {
            push_new(&mut others, quoted(&all[place]));
        }
    }
    if query.matches('"').count() % 2 == 1 {
        return Err(ManifestError::Invalid(
            "source search query contains an unterminated phrase".to_owned(),
        ));
    }
    if phrases.len() + others.len() > MAX_QUERY_TERMS || phrases.is_empty() && others.is_empty() {
        return Err(none());
    }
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
mod tests;
