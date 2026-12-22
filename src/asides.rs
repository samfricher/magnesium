use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

const MOST_READ: u64 = 8 * 1024 * 1024;
const MOST_KEPT: usize = 60_000;

pub(crate) fn said_before(transcript: &Path, prompt: &str, last: Option<&str>) -> Option<String> {
    earlier_words(&entries(&tail(transcript)?), prompt, last)
}

pub(crate) fn left_unkept(transcript: &Path, now: Option<&str>) -> Option<(String, String)> {
    cut_short(&entries(&tail(transcript)?), now)
}

fn cut_short(entries: &[Value], now: Option<&str>) -> Option<(String, String)> {
    let prompt = entries
        .iter()
        .rev()
        .filter(|entry| entry["type"] == "user")
        .filter_map(|entry| entry["promptId"].as_str())
        .find(|prompt| Some(*prompt) != now)?
        .to_owned();
    let said = earlier_words(entries, &prompt, None)?;
    Some((prompt, said))
}

fn tail(transcript: &Path) -> Option<String> {
    let mut file = File::open(transcript).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(MOST_READ)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(MOST_READ).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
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

fn earlier_words(entries: &[Value], prompt: &str, last: Option<&str>) -> Option<String> {
    let asked = entries
        .iter()
        .position(|entry| entry["type"] == "user" && entry["promptId"] == prompt)?;
    let mut said: Vec<String> = entries[asked..]
        .iter()
        .filter(|entry| entry["type"] == "assistant" && entry["isSidechain"] != true)
        .filter_map(|entry| entry["message"]["content"].as_array())
        .flatten()
        .filter_map(|part| match part["type"].as_str() {
            Some("text") => part["text"].as_str().map(|text| text.trim().to_owned()),
            _ => asked_in_a_box(part),
        })
        .filter(|text| !text.is_empty())
        .collect();
    if last.is_some() && said.last().map(String::as_str) == last.map(str::trim) {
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
        let whole = entries(&whole);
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

    #[test]
    fn a_question_box_and_a_reply_they_cut_short_are_found_too() {
        let asked = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "AskUserQuestion",
            "input": {"questions": [{"question": "Which rule?", "options": [{"label": "Chain", "description": "it is a composite"}]}]}}]}});
        let whole = [
            line("user", "p1", "hello", false),
            asked.to_string(),
            line("assistant", "", "Start with the outer", false),
        ]
        .join("\n");
        let said =
            "[A question box]\nWhich rule?\n- Chain: it is a composite\n\nStart with the outer";
        let found = Some(("p1".to_owned(), said.to_owned()));
        assert_eq!(cut_short(&entries(&whole), Some("p2")), found);
        let next = format!("{whole}\n{}", line("user", "p2", "wait", false));
        assert_eq!(cut_short(&entries(&next), Some("p2")), found);
        assert_eq!(cut_short(&entries(&next), None), None);
    }
}
