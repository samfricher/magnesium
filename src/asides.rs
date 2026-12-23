use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const FIRST_READ: u64 = 8 * 1024 * 1024;
const MOST_READ: u64 = 512 * 1024 * 1024;
const LONGEST_LINE: usize = 1024 * 1024;
const MOST_KEPT: usize = 60_000;

pub(crate) struct Said {
    pub(crate) prompt: String,
    pub(crate) words: String,
    pub(crate) at_ms: Option<i64>,
}

pub(crate) fn said_before(transcript: &Path, prompt: &str, last: Option<&str>) -> Option<String> {
    let whole = read_back(transcript, |entries| {
        prompts(entries)
            .position(|one| one == prompt)
            .is_some_and(|at| at > 0)
    })?;
    said_to(&whole, prompt, last).map(|said| said.words)
}

pub(crate) fn said_to_earlier_prompts(transcript: &Path, now: Option<&str>) -> Vec<Said> {
    let whole = read_back(transcript, |entries| {
        let earlier: Vec<&str> = prompts(entries).filter(|one| Some(*one) != now).collect();
        earlier.last().is_some_and(|last| earlier[0] != *last)
    })
    .unwrap_or_default();
    let earlier: BTreeSet<&str> = prompts(&whole).filter(|one| Some(*one) != now).collect();
    earlier
        .into_iter()
        .filter_map(|prompt| said_to(&whole, prompt, None))
        .collect()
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

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    r#type: String,
    prompt_id: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
}

fn entries(transcript: &str) -> Vec<Value> {
    transcript
        .lines()
        .filter_map(|line| {
            if line.len() <= LONGEST_LINE {
                serde_json::from_str(line).ok()
            } else {
                serde_json::to_value(serde_json::from_str::<Head>(line).ok()?).ok()
            }
        })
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

fn said_to(entries: &[Value], prompt: &str, last: Option<&str>) -> Option<Said> {
    let mut answering = None;
    let mut at_ms = None;
    let mut said: Vec<String> = Vec::new();
    for entry in entries.iter().filter(|entry| entry["isSidechain"] != true) {
        if entry["type"] == "user" {
            answering = entry["promptId"].as_str().or(answering);
            continue;
        }
        if entry["type"] != "assistant" || answering != Some(prompt) {
            continue;
        }
        for part in entry["message"]["content"].as_array().into_iter().flatten() {
            let words = match part["type"].as_str() {
                Some("text") => part["text"].as_str().map(|text| text.trim().to_owned()),
                _ => asked_in_a_box(part),
            };
            if let Some(words) = words.filter(|words| !words.is_empty()) {
                said.push(words);
                at_ms = entry["timestamp"].as_str().and_then(when).or(at_ms);
            }
        }
    }
    if last.is_some() && said.last().map(String::as_str) == last.map(str::trim) {
        said.pop();
    }
    let mut words = said.join("\n\n");
    if words.len() > MOST_KEPT {
        let end = (0..=MOST_KEPT)
            .rev()
            .find(|at| words.is_char_boundary(*at))
            .unwrap_or(0);
        words.truncate(end);
    }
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

    fn line(kind: &str, prompt: &str, text: &str, side: bool) -> String {
        json!({"type": kind, "promptId": prompt, "isSidechain": side,
               "message": {"content": [{"type": "text", "text": text}, {"type": "tool_use", "id": "x"}]}})
        .to_string()
    }

    #[test]
    fn words_said_before_a_tool_call_are_found_and_no_other_reply_or_helper_is() {
        let whole = [
            line("user", "p1", "hello", false),
            line("assistant", "", "An older reply.", false),
            line("user", "p2", "back", false),
            line("assistant", "", "The trick is to swap the order.", false),
            line("assistant", "", "A helper's notes.", true),
            "a line cut off by the size limit".to_owned(),
            line("user", "p2", "a tool's result", false),
            line("assistant", "", "Now try it.", false),
        ]
        .join("\n");
        let whole = entries(&whole);
        let words =
            |prompt: &str, last: Option<&str>| said_to(&whole, prompt, last).map(|said| said.words);
        assert_eq!(
            words("p2", Some("Now try it.")).as_deref(),
            Some("The trick is to swap the order.")
        );
        assert_eq!(
            words("p2", Some("Not written to the file yet.")).as_deref(),
            Some("The trick is to swap the order.\n\nNow try it.")
        );
        assert_eq!(words("p1", None).as_deref(), Some("An older reply."));
        assert_eq!(words("p3", None), None);
        assert_eq!(said_before(Path::new("/no/such/file"), "p2", None), None);
    }

    #[test]
    fn what_was_said_to_a_message_with_a_large_photo_is_found() {
        let photo = json!({"type": "user", "promptId": "p2", "message": {"content": [
            {"type": "text", "text": "here is my working"},
            {"type": "image", "source": {"type": "base64", "data": "A".repeat(2 * LONGEST_LINE)}}]}});
        let whole = [
            line("user", "p1", "hello", false),
            line("assistant", "", "Hello.", false),
            photo.to_string(),
            line("assistant", "", "Use the covariance term.", false),
            line("assistant", "", "Now try it again.", false),
        ]
        .join("\n");
        let whole = entries(&whole);
        let words =
            |prompt: &str, last: Option<&str>| said_to(&whole, prompt, last).map(|said| said.words);
        assert_eq!(
            words("p2", Some("Now try it again.")).as_deref(),
            Some("Use the covariance term.")
        );
        assert_eq!(words("p1", None).as_deref(), Some("Hello."));
    }

    #[test]
    fn what_was_said_before_a_long_run_of_pages_is_found_past_the_first_read() {
        let folder = std::env::temp_dir().join(crate::ids::new_id("asides").unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let page = line("user", "p1", &"x".repeat(3 * LONGEST_LINE), false);
        let whole = [
            line("user", "p1", "hello", false),
            line("assistant", "", "Swap the order first.", false),
            page.clone(),
            page.clone(),
            page,
            line("assistant", "", "Now try it.", false),
        ];
        let file = folder.join("talk.jsonl");
        std::fs::write(&file, whole.join("\n")).unwrap();
        assert_eq!(
            said_before(&file, "p1", Some("Now try it.")).as_deref(),
            Some("Swap the order first.")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_question_box_counts_as_words_and_each_earlier_prompt_keeps_its_own() {
        let asked = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "AskUserQuestion",
            "input": {"questions": [{"question": "Which rule?", "options": [{"label": "Chain", "description": "it is a composite"}]}]}}]}});
        let whole = [
            line("user", "p1", "hello", false),
            asked.to_string(),
            line("assistant", "", "Start with the outer", false),
            line("user", "p2", "a notice", false),
            line("assistant", "", "Noted.", false),
            line("user", "p3", "wait", false),
        ]
        .join("\n");
        let whole = entries(&whole);
        let said = |prompt: &str| said_to(&whole, prompt, None).map(|said| said.words);
        assert_eq!(
            said("p1").as_deref(),
            Some(
                "[A question box]\nWhich rule?\n- Chain: it is a composite\n\nStart with the outer"
            )
        );
        assert_eq!(said("p2").as_deref(), Some("Noted."));
        assert_eq!(said("p3"), None);
    }
}
