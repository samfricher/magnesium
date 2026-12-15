use super::helpers::resolve_workspace;
use super::types::SearchRequest;
use crate::retrieval::{
    CoordinatorBudget, FolderFiles, RetrievalRequest, SourceSearchRequest, folder_files,
    retrieve_workspace_sources,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) fn handle_search(cwd: &Path, request: &SearchRequest) -> Result<Value, String> {
    if request.query.is_empty()
        || request.query.len() > 4096
        || request
            .limit
            .is_some_and(|n| n == 0 || n > crate::retrieval::MAX_SEARCH_RESULTS)
    {
        return Err("invalid source search bounds".into());
    }
    let resolved = resolve_workspace(cwd)?.ok_or("workspace_not_initialized")?;
    let root = resolved.workspace().root();
    let workspace_id = resolved.workspace_id().to_owned();
    let index_path = crate::workspace::source_index_path(root);
    let report = retrieve_workspace_sources(
        root,
        &index_path,
        Path::new(""),
        &RetrievalRequest {
            active_workspace_id: workspace_id.clone(),
            lexical: SourceSearchRequest {
                query: request.query.clone(),
                path_prefix: request.path_prefix.as_deref().map(PathBuf::from),
                limit: request.limit.unwrap_or(10),
            },
        },
        CoordinatorBudget::for_search(&index_path),
    )
    .map_err(|e| e.to_string())?;
    let hits:Vec<_>=report.hits.iter().map(|hit|json!({
        "candidate_id":hit.candidate.candidate_id,"path":hit.candidate.path,
        "content_sha256":hit.candidate.content_sha256,"anchor_kind":hit.candidate.anchor_kind.as_str(),
        "anchor_start":hit.candidate.anchor_start,"anchor_end":hit.candidate.anchor_end,
        "snippet":source_snippet(&hit.candidate.body,&request.query),"workspace_id":workspace_id,
        "authority":"original_source"
    })).collect();
    let files = folder_files(&index_path)
        .ok()
        .map(|files| files_view(&files));
    let on_the_map = crate::course_map::found_on_the_map(
        resolved.workspace(),
        &request.query,
        request.path_prefix.as_deref(),
    );
    let mut found = json!({"schema":"learner-model/v2","workspace_id":workspace_id,"generation":report.generation,"coverage":report.coverage.as_str(),"reconciliation":report.reconciliation.diagnostic(),"hits":hits,"coverage_meaning":"bounded source indexing, not semantic completeness","files":files});
    if !on_the_map.is_empty() {
        found["on_the_map"] = json!(on_the_map);
    }
    Ok(found)
}

fn count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn plural(value: usize, one: &str, many: &str) -> String {
    format!("{} {}", count(value), if value == 1 { one } else { many })
}

fn kind_words(kind: &str) -> &'static str {
    match kind {
        "image" => "images, which search cannot read; read them by eye",
        "document" => "office documents, which search cannot read; open them, or save them as PDF",
        "scan" => "PDFs with no text layer, such as scans; read them by eye",
        "no_titles" => {
            "PDFs with text but no section titles the runtime can find; read them by eye to name their sections"
        }
        "failed" => "files whose text could not be extracted",
        "name_word" => {
            "files left out because a word in the name looks like a password or key file"
        }
        "password_like" => "files left out because their text looks like it holds a password",
        "too_large" => "files too large to read",
        "link" => "links, which search does not follow",
        "unreadable" => "files that could not be opened",
        _ => "files of a kind search does not read",
    }
}

pub(super) fn indexed_summary(files: &FolderFiles) -> String {
    let mut summary = if files.first_scan_done {
        format!(
            "{} of {} are indexed",
            count(files.indexed),
            plural(files.readable, "readable file", "readable files")
        )
    } else {
        format!(
            "The first look through this folder is still running: {} of the {} found so far are indexed",
            count(files.indexed),
            plural(files.readable, "readable file", "readable files")
        )
    };
    if files.waiting > 0 {
        summary.push_str(&format!("; {} waiting to be read", count(files.waiting)));
    }
    if files.rechecking && files.first_scan_done {
        summary.push_str("; the folder is being rechecked for changes");
    }
    summary.push('.');
    summary
}

fn files_view(files: &FolderFiles) -> Value {
    let cannot = files
        .unreadable
        .iter()
        .filter(|group| !matches!(group.kind, "no_titles"))
        .map(|group| group.count)
        .sum::<usize>();
    let mut summary = indexed_summary(files);
    if cannot > 0 {
        summary.push_str(&format!(
            " {} cannot be read as text.",
            plural(cannot, "file", "files")
        ));
    }
    json!({
        "summary": summary,
        "indexed": files.indexed,
        "readable": files.readable,
        "waiting": files.waiting,
        "first_scan_done": files.first_scan_done,
        "rechecking": files.rechecking,
        "left_out_by_ignore_list": files.ignored,
        "cannot_read": files.unreadable.iter().map(|group| json!({
            "kind": group.kind,
            "what": kind_words(group.kind),
            "count": group.count,
            "folders": group.folders.iter().map(|(folder, files)| json!({"folder": folder, "files": files})).collect::<Vec<_>>(),
            "examples": group.examples,
        })).collect::<Vec<_>>(),
        "page_code": files.page_code.iter().map(|(folder, files)| json!({"folder": folder, "files": files})).collect::<Vec<_>>(),
        "page_code_meaning": "folders of web-page code and styles saved with the course pages, not course text; a folder listed in .magnesium/magnesiumignore is left out of search",
    })
}

const SNIPPET_CHARS: usize = 1200;
const STRETCH_CHARS: usize = 240;

fn same_word(left: &str, right: &str) -> bool {
    let shared = left
        .chars()
        .zip(right.chars())
        .take_while(|(left, right)| left == right)
        .count();
    let longest = left.chars().count().max(right.chars().count());
    shared == longest || shared >= 4 && shared + 3 >= longest
}

fn stretches(body: &str) -> Vec<(usize, &str)> {
    let mut stretches = Vec::new();
    let mut start = 0;
    let mut space = None;
    let mut length = 0;
    for (place, character) in body.char_indices() {
        length += 1;
        let next = place + character.len_utf8();
        if character.is_whitespace() {
            space = Some(next);
        }
        if character == '\n' || length >= STRETCH_CHARS {
            let end = if character == '\n' {
                next
            } else {
                space.unwrap_or(next)
            };
            stretches.push((start, &body[start..end]));
            length = body[end..next].chars().count();
            start = end;
            space = None;
        }
    }
    if start < body.len() {
        stretches.push((start, &body[start..]));
    }
    stretches
}

fn source_snippet(body: &str, query: &str) -> String {
    let asked = crate::retrieval::query_words(query);
    let stretches = stretches(body);
    let found = stretches
        .iter()
        .map(|(_, stretch)| {
            let stretch = crate::retrieval::plain_letters(stretch).to_lowercase();
            let words = stretch
                .split(|character: char| !character.is_alphanumeric() && character != '_')
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>();
            (0..asked.len())
                .filter(|ask| words.iter().any(|word| same_word(word, &asked[*ask])))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut best = (0, 0, 0);
    for start in (0..stretches.len()).filter(|start| !found[*start].is_empty()) {
        let mut seen = vec![false; asked.len()];
        let (mut length, mut total) = (0, 0);
        for place in start..stretches.len() {
            length += stretches[place].1.chars().count();
            if length > SNIPPET_CHARS {
                break;
            }
            total += found[place].len();
            found[place].iter().for_each(|ask| seen[*ask] = true);
        }
        let different = seen.iter().filter(|seen| **seen).count();
        if (different, total) > (best.0, best.1) {
            best = (different, total, start);
        }
    }
    let start = stretches
        .get(best.2.saturating_sub(1))
        .map_or(0, |(start, _)| *start);
    body[start..].chars().take(SNIPPET_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::{SNIPPET_CHARS, source_snippet};

    #[test]
    fn the_excerpt_starts_where_the_question_is_answered() {
        let filler = "A line about the course and what you do in it.\n".repeat(40);
        let body = format!(
            "{filler}Tides\nThe moon pulls the ocean into two bulges, so high tides come twice.\n{filler}"
        );
        let excerpt = source_snippet(&body, "why does the moon cause a high tide twice");
        assert_eq!(excerpt.lines().position(|line| line == "Tides"), Some(1));
        assert!(excerpt.chars().count() <= SNIPPET_CHARS);
    }

    #[test]
    fn the_excerpt_reaches_the_answer_inside_one_very_long_line() {
        let filler = "words about other things entirely ".repeat(120);
        let body = format!("{filler} the glacier carves the valley {filler}");
        let excerpt = source_snippet(&body, "how do glaciers carve valleys");
        assert!(excerpt.contains("glacier carves the valley"), "{excerpt}");
    }

    #[test]
    fn a_passage_without_the_words_is_shown_from_its_start() {
        assert_eq!(
            source_snippet("first\nsecond\n", "absent"),
            "first\nsecond\n"
        );
        assert_eq!(source_snippet("", "absent"), "");
    }
}
