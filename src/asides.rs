use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::mcp::catalog::OWN;

const FIRST_READ: u64 = 8 * 1024 * 1024;
const MOST_READ: u64 = 512 * 1024 * 1024;
const MOST_KEPT: usize = 60_000;

pub(crate) struct Said {
    pub(crate) prompt: String,
    pub(crate) words: String,
    pub(crate) at_ms: Option<i64>,
}

pub(crate) fn said_besides(transcript: &Path, prompt: &str, reply: Option<&str>) -> Option<String> {
    let whole = back_to(transcript, prompt)?;
    let said = said_to(&whole, |one| one == prompt, reply).pop()?;
    Some(said.words)
}

pub(crate) fn reply_to(transcript: &Path, prompt: &str) -> Option<String> {
    let whole = back_to(transcript, prompt)?;
    let refused: HashSet<&str> = whole
        .iter()
        .flat_map(parts)
        .filter(|part| part["is_error"] == true)
        .filter_map(|part| part["tool_use_id"].as_str())
        .collect();
    written(&whole)
        .into_iter()
        .filter(|(to, ..)| *to == prompt)
        .filter(|(.., part)| !part["id"].as_str().is_some_and(|id| refused.contains(id)))
        .filter_map(|(.., part)| sent_with_say(part))
        .next_back()
        .map(str::to_owned)
}

pub(crate) fn said_to_earlier_prompts(transcript: &Path, now: Option<&str>) -> Vec<Said> {
    let whole = read_back(transcript, |entries| {
        let earlier: Vec<&str> = prompts(entries).filter(|one| Some(*one) != now).collect();
        earlier.last().is_some_and(|last| earlier[0] != *last)
    })
    .unwrap_or_default();
    said_to(&whole, |one| Some(one) != now, None)
}

fn back_to(transcript: &Path, prompt: &str) -> Option<Vec<Value>> {
    read_back(transcript, |entries| {
        prompts(entries)
            .position(|one| one == prompt)
            .is_some_and(|at| at > 0)
    })
}

fn prompts(entries: &[Value]) -> impl Iterator<Item = &str> {
    entries
        .iter()
        .filter(|entry| entry["type"] == "user" && entry["isSidechain"] != true)
        .filter_map(|entry| entry["promptId"].as_str())
}

fn read_back(transcript: &Path, enough: impl Fn(&[Value]) -> bool) -> Option<Vec<Value>> {
    let length = std::fs::metadata(transcript).ok()?.len();
    let mut read = FIRST_READ;
    loop {
        let found = entries(&String::from_utf8_lossy(&tail(transcript, length, read)?));
        if enough(&found) || read >= length.min(MOST_READ) {
            return Some(found);
        }
        read *= 8;
    }
}

fn tail(transcript: &Path, length: u64, read: u64) -> Option<Vec<u8>> {
    let mut file = File::open(transcript).ok()?;
    file.seek(SeekFrom::Start(length.saturating_sub(read)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(read).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn entries(transcript: &str) -> Vec<Value> {
    transcript
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn asked_in_a_box(part: &Value) -> Option<String> {
    if part["type"] != "tool_use" || part["name"] != "AskUserQuestion" {
        return None;
    }
    let mut lines = Vec::new();
    for asked in part["input"]["questions"].as_array()? {
        lines.extend(asked["question"].as_str().map(str::to_owned));
        for option in asked["options"].as_array().into_iter().flatten() {
            let words = ["label", "description", "preview"].map(|name| option[name].as_str());
            lines.push(format!(
                "- {}",
                words.into_iter().flatten().collect::<Vec<_>>().join(": ")
            ));
        }
    }
    (!lines.is_empty()).then(|| format!("[A question box]\n{}", lines.join("\n")))
}

fn sent_with_say(part: &Value) -> Option<&str> {
    let tool = part["name"].as_str()?.strip_prefix(OWN)?;
    part["input"]["reply"].as_str().filter(|_| tool == "say")
}

fn parts(entry: &Value) -> impl Iterator<Item = &Value> {
    let parts = entry["message"]["content"].as_array();
    parts.into_iter().flatten()
}

fn written(entries: &[Value]) -> Vec<(&str, &Value, &Value)> {
    let mut answering = None;
    let mut written = Vec::new();
    for entry in entries.iter().filter(|entry| entry["isSidechain"] != true) {
        if entry["type"] == "user" {
            answering = entry["promptId"].as_str().or(answering);
        } else if entry["type"] == "assistant"
            && let Some(prompt) = answering
        {
            written.extend(parts(entry).map(|part| (prompt, entry, part)));
        }
    }
    written
}

fn said_to(entries: &[Value], wanted: impl Fn(&str) -> bool, reply: Option<&str>) -> Vec<Said> {
    let mut found: BTreeMap<&str, (Vec<String>, Option<i64>)> = BTreeMap::new();
    for (prompt, entry, part) in written(entries) {
        if !wanted(prompt) {
            continue;
        }
        let words = match part["type"].as_str() {
            Some("text") => part["text"].as_str().map(|text| text.trim().to_owned()),
            _ => sent_with_say(part)
                .map(|text| text.trim().to_owned())
                .or_else(|| asked_in_a_box(part)),
        };
        if let Some(words) = words.filter(|words| !words.is_empty()) {
            let (said, at_ms) = found.entry(prompt).or_default();
            said.push(words);
            *at_ms = entry["timestamp"].as_str().and_then(when).or(*at_ms);
        }
    }
    let kept = found.into_iter().filter_map(|(prompt, (mut said, at_ms))| {
        if let Some(at) = reply.and_then(|reply| said.iter().rposition(|one| one == reply.trim())) {
            said.remove(at);
        }
        let mut words = said.join("\n\n");
        words.truncate(words.floor_char_boundary(MOST_KEPT));
        (!words.is_empty()).then(|| Said {
            prompt: prompt.to_owned(),
            words,
            at_ms,
        })
    });
    kept.collect()
}

fn when(timestamp: &str) -> Option<i64> {
    let at = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
    let ahead = crate::study_day::now_ms() - chrono::Utc::now().timestamp_millis();
    Some((at.timestamp_millis() + ahead).min(crate::study_day::now_ms()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn line(kind: &str, prompt: &str, text: &str) -> String {
        json!({"type": kind, "promptId": prompt, "message": {"content": [{"type": "text", "text": text}]}})
            .to_string()
    }

    #[test]
    fn what_was_said_before_a_long_run_of_pages_is_found_past_the_first_read() {
        let page = line("user", "p1", &"x".repeat(FIRST_READ as usize));
        let whole = [
            line("user", "p1", "hello"),
            line("assistant", "", "Swap the order first."),
            page,
            line("assistant", "", "Now try it."),
        ];
        let file = std::env::temp_dir().join(crate::ids::new_id("asides").unwrap());
        std::fs::write(&file, whole.join("\n")).unwrap();
        let said = said_besides(&file, "p1", Some("Now try it."));
        assert_eq!(said.as_deref(), Some("Swap the order first."));
        std::fs::remove_file(file).unwrap();
    }
}
