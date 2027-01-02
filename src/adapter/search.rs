use std::collections::BTreeMap;
use std::path::{Component, Path};

use serde_json::{Value, json};

use super::helpers::resolve_workspace;
use super::types::{AnchorKind, SearchRequest};
use crate::retrieval::{
    State, catch_up, is_pdf, list_files, operators, plain_letters, query_words, search,
};
use crate::workspace::source_index_path;

const MOST_HITS: usize = 64;
const MOST_QUERY_CHARS: usize = 1_024;
const SNIPPET_CHARS: usize = 1_200;
const LINE_CHARS: usize = 240;
const SHORTEST_STEM: usize = 4;
const LONGEST_ENDING: usize = 3;

pub(crate) fn handle_search(cwd: &Path, request: &SearchRequest) -> Result<Value, String> {
    let limit = request.limit.unwrap_or(10);
    if !(1..=MOST_HITS).contains(&limit) || request.query.chars().count() > MOST_QUERY_CHARS {
        return Err(format!(
            "limit is 1 to {MOST_HITS} and query up to {MOST_QUERY_CHARS} characters"
        ));
    }
    let folder = request.path_prefix.as_deref().unwrap_or("");
    let inside = |part| matches!(part, Component::Normal(_) | Component::CurDir);
    if !Path::new(folder).components().all(inside) {
        return Err("path_prefix must be workspace-relative".to_owned());
    }
    let workspace = resolve_workspace(cwd)?.ok_or("workspace_not_initialized")?;
    let index = source_index_path(workspace.root());
    catch_up(workspace.root(), None).map_err(|error| error.to_string())?;
    let hits = search(&index, &request.query, Path::new(folder), limit)
        .map_err(|error| error.to_string())?;
    let mut words = query_words(&request.query);
    words.extend(operators(&request.query).into_iter().map(str::to_owned));
    let hits: Vec<_> = hits
        .iter()
        .map(|hit| {
            let page = is_pdf(Path::new(&hit.path));
            json!({
                "path": hit.path,
                "anchor_kind": if page { AnchorKind::Page } else { AnchorKind::Line },
                "anchor_start": hit.first,
                "anchor_end": hit.last,
                "snippet": snippet(&hit.body, &words),
            })
        })
        .collect();
    let mut found = json!({"hits": hits});
    let files = list_files(&index).map_err(|error| error.to_string())?;
    let mut cannot_read: BTreeMap<&str, usize> = BTreeMap::new();
    let mut waiting = 0;
    for file in &files {
        let why = match &file.state {
            State::Waiting => {
                waiting += 1;
                continue;
            }
            State::Read { .. } if file.has_text || !is_pdf(Path::new(&file.path)) => continue,
            State::Read { .. } => "it is a scan with no text: read it by eye",
            State::Failed(_) => "its text could not be extracted: read it by eye",
            State::LeftOut(reason) => reason.why(),
        };
        *cannot_read.entry(why).or_default() += 1;
    }
    found["files_not_searched"] = json!(cannot_read);
    if waiting > 0 {
        found["still_reading"] = json!(format!(
            "{waiting} of this folder's {} files are not read for search yet, so the best passage may be missing here. Search again in a few seconds before you rely on this or say something is not in the course.",
            files.len()
        ));
    }
    let on_the_map = crate::course_map::found_on_the_map(&workspace, &request.query, Some(folder));
    if !on_the_map.is_empty() {
        found["on_the_map"] = json!(on_the_map);
    }
    Ok(found)
}

fn snippet<'a>(body: &'a str, words: &[String]) -> &'a str {
    let stems = words.iter().map(|word| {
        let letters = word.chars().count();
        let kept = letters.saturating_sub(LONGEST_ENDING).max(SHORTEST_STEM);
        word.chars().take(kept).collect::<String>()
    });
    let stems: Vec<_> = stems.collect();
    let from = |start: usize| {
        let end = body[start..].char_indices().nth(SNIPPET_CHARS);
        &body[start..end.map_or(body.len(), |(end, _)| start + end)]
    };
    let held = |start: &usize| {
        let text = plain_letters(from(*start)).to_lowercase();
        stems.iter().filter(|stem| text.contains(*stem)).count()
    };
    let mut starts = vec![0];
    let mut length = 0;
    for (at, letter) in body.char_indices() {
        if body.len() - starts[starts.len() - 1] <= SNIPPET_CHARS {
            break;
        }
        length += 1;
        if letter == '\n' || length >= LINE_CHARS && letter == ' ' {
            starts.push(at + 1);
            length = 0;
        }
    }
    let best = (0..starts.len()).map(|at| (held(&starts[at]), at)).max();
    let line_before = match best {
        Some((1.., at)) => at.saturating_sub(1),
        _ => 0,
    };
    from(starts[line_before])
}

#[cfg(test)]
mod tests {
    use super::{SNIPPET_CHARS, query_words};

    fn snippet<'a>(body: &'a str, query: &str) -> &'a str {
        super::snippet(body, &query_words(query))
    }

    #[test]
    fn the_excerpt_starts_where_the_question_is_answered() {
        let filler = "A line about the course and what you do in it.\n".repeat(40);
        let body = format!(
            "{filler}Tides\nThe moon pulls the ocean into two bulges, so high tides come twice.\n{filler}"
        );
        let excerpt = snippet(&body, "why does the moon cause a high tide twice");
        assert_eq!(excerpt.lines().position(|line| line == "Tides"), Some(0));
        assert!(excerpt.chars().count() <= SNIPPET_CHARS);
    }

    #[test]
    fn the_excerpt_reaches_the_answer_inside_one_very_long_line() {
        let filler = "words about other things entirely ".repeat(120);
        let body = format!("{filler} the glacier carves the valley {filler}");
        let excerpt = snippet(&body, "how do glaciers carve valleys");
        assert!(excerpt.contains("glacier carves the valley"), "{excerpt}");
    }

    #[test]
    fn a_passage_without_the_words_is_shown_from_its_start() {
        assert_eq!(snippet("first\nsecond\n", "absent"), "first\nsecond\n");
        assert_eq!(snippet("", "absent"), "");
        assert_eq!(snippet("first\nsecond\n", "second"), "first\nsecond\n");
    }
}
