use std::path::Path;

use super::chunking::{ChunkDraft, plain_text};
use super::policy::key_word_in_note_name;

const SHORTEST_KEY: usize = 24;

const TOKEN_MARKS: &[&str] = &[
    "aws_secret_access_key=",
    "github_token=",
    "github_pat_",
    "ghp_",
    "xoxb-",
    "xoxp-",
    "authorization: bearer ",
];

const ASSIGNED_NAMES: &[&str] = &[
    "password",
    "passwd",
    "api_key",
    "api-key",
    "secret",
    "secret_key",
    "secret-key",
    "access_token",
    "access-token",
    "client_secret",
    "client-secret",
    "token",
];

pub(super) fn has_secret(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    let is_given_a_value = |rest: &str| {
        rest.trim_start()
            .strip_prefix([':', '='])
            .is_some_and(|value| !value.trim().is_empty())
    };
    if text.contains("-----begin ") && text.contains(" private key-----")
        || TOKEN_MARKS.iter().any(|mark| text.contains(mark))
    {
        return true;
    }
    ASSIGNED_NAMES.iter().any(|name| {
        let quoted = format!("\"{name}\"");
        text.match_indices(&quoted)
            .any(|(at, _)| is_given_a_value(&text[at + quoted.len()..]))
    }) || text.lines().map(str::trim_start).any(|line| {
        ASSIGNED_NAMES
            .iter()
            .any(|name| line.strip_prefix(name).is_some_and(is_given_a_value))
    })
}

pub(super) fn has_real_key(path: &Path, text: &str) -> bool {
    key_word_in_note_name(path).is_some() && text.lines().any(looks_like_a_key)
}

fn looks_like_a_key(line: &str) -> bool {
    let line = line.trim().trim_matches(['`', '"', '\'']);
    let signed = line.starts_with("eyJ") && line.split('.').count() == 3;
    line.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'+' | b'/' | b'=')
            || (signed && byte == b'.')
    }) && line.bytes().filter(u8::is_ascii_alphanumeric).count() >= SHORTEST_KEY
}

pub(super) fn text_has_secret(path: &Path, text: &str, passages: &[ChunkDraft]) -> bool {
    has_secret(text.as_bytes())
        || has_real_key(path, text)
        || passages_have_secret(passages)
        || plain_text(path, text).is_some_and(|plain| has_secret(plain.as_bytes()))
}

pub(super) fn passages_have_secret(passages: &[ChunkDraft]) -> bool {
    passages.iter().any(|passage| {
        has_secret(passage.body.as_bytes())
            || passage
                .structural_path
                .as_deref()
                .is_some_and(|titles| has_secret(titles.replace(" > ", "\n").as_bytes()))
    })
}
