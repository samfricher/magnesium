use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const MOST_READ: u64 = 8 * 1024 * 1024;
const MOST_KEPT: usize = 60_000;

pub(crate) fn said_before(transcript: &Path, prompt: &str, last: Option<&str>) -> Option<String> {
    let mut file = File::open(transcript).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(MOST_READ)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MOST_READ).read_to_end(&mut bytes).ok()?;
    earlier_words(&String::from_utf8_lossy(&bytes), prompt, last)
}

fn earlier_words(transcript: &str, prompt: &str, last: Option<&str>) -> Option<String> {
    let entries: Vec<Value> = transcript
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let asked = entries
        .iter()
        .position(|entry| entry["type"] == "user" && entry["promptId"] == prompt)?;
    let mut said: Vec<&str> = entries[asked..]
        .iter()
        .filter(|entry| entry["type"] == "assistant" && entry["isSidechain"] != true)
        .filter_map(|entry| entry["message"]["content"].as_array())
        .flatten()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str().map(str::trim))
        .filter(|text| !text.is_empty())
        .collect();
    if last.is_some() && said.last().copied() == last.map(str::trim) {
        said.pop();
    }
    let mut whole = said.join("\n\n");
    if whole.len() > MOST_KEPT {
        let end = (0..=MOST_KEPT)
            .rev()
            .find(|at| whole.is_char_boundary(*at))
            .unwrap_or(0);
        whole.truncate(end);
    }
    (!whole.is_empty()).then_some(whole)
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
        assert_eq!(
            earlier_words(&whole, "p2", Some("Now try it.")).as_deref(),
            Some("The trick is to swap the order.")
        );
        assert_eq!(
            earlier_words(&whole, "p2", Some("Not written to the file yet.")).as_deref(),
            Some("The trick is to swap the order.\n\nNow try it.")
        );
        assert_eq!(earlier_words(&whole, "p3", None), None);
        assert_eq!(said_before(Path::new("/no/such/file"), "p2", None), None);
    }
}
