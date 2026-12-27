use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const FIRST_READ: u64 = 8 * 1024 * 1024;
const MOST_READ: u64 = 512 * 1024 * 1024;
const MOST_KEPT: usize = 60_000;
const RECORDED: &str = "Recorded.";
const GO_ON: &str = "<study-window>Go on.</study-window>";
const SENT_AS: &str = "sentAs";

pub(crate) struct Said {
    pub(crate) prompt: String,
    pub(crate) words: String,
    pub(crate) at_ms: Option<i64>,
}

pub(crate) struct Reply {
    pub(crate) prompt: String,
    pub(crate) earlier: Option<String>,
}

pub(crate) fn only_goes_on(words: &str) -> bool {
    [GO_ON, "Go on."].contains(&words.trim())
}

pub(crate) fn goes_on(prompt: &str) -> bool {
    let prompt = prompt.trim();
    prompt == GO_ON || (prompt == RECORDED && crate::mcp::catalog::guided_by_the_window())
}

pub(crate) fn reply(transcript: &Path, prompt: &str, last: Option<&str>) -> Option<Reply> {
    let whole = read_back(transcript, |entries| {
        let prompt = learners(entries, prompt);
        prompts(entries)
            .position(|one| one == prompt)
            .is_some_and(|at| at > 0)
    })?;
    let prompt = learners(&whole, prompt).to_owned();
    let earlier = said_to(&whole, &prompt, last).map(|said| said.words);
    Some(Reply { prompt, earlier })
}

pub(crate) fn said_to_earlier_prompts(
    transcript: &Path,
    now: Option<&str>,
) -> (Option<String>, Vec<Said>) {
    let whole = read_back(transcript, |entries| {
        let now = now.map(|now| learners(entries, now));
        let earlier: Vec<&str> = prompts(entries).filter(|one| Some(*one) != now).collect();
        earlier.last().is_some_and(|last| earlier[0] != *last)
    })
    .unwrap_or_default();
    let now = now.map(|now| learners(&whole, now));
    let earlier: BTreeSet<&str> = prompts(&whole).filter(|one| Some(*one) != now).collect();
    let said = earlier
        .into_iter()
        .filter_map(|prompt| said_to(&whole, prompt, None))
        .collect();
    (now.map(str::to_owned), said)
}

fn is_prompt(entry: &Value) -> bool {
    entry["type"] == "user" && entry["isSidechain"] != true && entry["promptId"].is_string()
}

fn prompts(entries: &[Value]) -> impl Iterator<Item = &str> {
    entries
        .iter()
        .filter(|entry| is_prompt(entry))
        .filter_map(|entry| entry["promptId"].as_str())
}

fn read_back(transcript: &Path, enough: impl Fn(&[Value]) -> bool) -> Option<Vec<Value>> {
    let length = std::fs::metadata(transcript).ok()?.len();
    let mut read = FIRST_READ;
    loop {
        let found = entries(&tail(transcript, length, read)?);
        if enough(&found) || read >= length.min(MOST_READ) {
            return Some(found);
        }
        read *= 8;
    }
}

fn tail(transcript: &Path, length: u64, read: u64) -> Option<String> {
    let mut file = File::open(transcript).ok()?;
    file.seek(SeekFrom::Start(length.saturating_sub(read)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(read).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn entries(transcript: &str) -> Vec<Value> {
    let mut entries: Vec<Value> = transcript
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let (mut learners, mut window) = (Value::Null, Value::Null);
    for entry in entries.iter_mut().filter(|entry| is_prompt(entry)) {
        if entry["message"]["content"].as_str().is_some_and(goes_on) {
            window = entry["promptId"].clone();
            entry[SENT_AS] = window.clone();
        }
        if entry["promptId"] == window {
            entry["promptId"] = learners.clone();
        } else {
            learners = entry["promptId"].clone();
        }
    }
    entries
}

fn learners<'a>(entries: &'a [Value], prompt: &'a str) -> &'a str {
    entries
        .iter()
        .find(|entry| entry[SENT_AS] == prompt)
        .and_then(|entry| entry["promptId"].as_str())
        .unwrap_or(prompt)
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

fn said_to(entries: &[Value], prompt: &str, last: Option<&str>) -> Option<Said> {
    let mut answering = None;
    let mut at_ms = None;
    let mut said: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|entry| entry["isSidechain"] != true) {
        if entry["type"] == "user" {
            answering = entry["promptId"].as_str().or(answering);
            continue;
        }
        let by_the_tutor = entry["type"] == "assistant" && entry["isApiErrorMessage"] != true;
        if !by_the_tutor || answering != Some(prompt) {
            continue;
        }
        for part in entry["message"]["content"].as_array().into_iter().flatten() {
            let words = match part["type"].as_str() {
                Some("text") => part["text"].as_str().map(|text| text.trim().to_owned()),
                _ => asked_in_a_box(part),
            };
            if let Some(words) = words.filter(|words| !matches!(words.as_str(), "" | RECORDED)) {
                said.push(words);
                at_ms = entry["timestamp"].as_str().and_then(when).or(at_ms);
            }
        }
    }
    if last.is_some() && said.last().map(String::as_str) == last.map(str::trim) {
        said.pop();
    }
    let mut words = said.join("\n\n");
    words.truncate(words.floor_char_boundary(MOST_KEPT));
    (!words.is_empty()).then(|| Said {
        prompt: prompt.to_owned(),
        words,
        at_ms,
    })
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
        let said = reply(&file, "p1", Some("Now try it.")).unwrap();
        assert_eq!(said.earlier.as_deref(), Some("Swap the order first."));
        std::fs::remove_file(file).unwrap();
    }
}
