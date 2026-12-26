use super::host;
use crate::message::{Dispute, HostContext, MESSAGE, Metadata, NewMessage, Speaker, WindowSaid};
use crate::workspace::{Workspace, os_random_hex};
use serde::{Deserialize, Serialize};

const NOT_THIS_TICKET: &str = "invalid_native_capture: use the current native ticket and exact learner text, or explicit model-reported fallback. Copy the whole ticket character for character from this conversation's latest Magnesium prompt notice; it is long hexadecimal, so do not retype or shorten it";

#[derive(Serialize, Deserialize)]
struct Issued {
    message_key: String,
    proof: String,
}

pub(crate) fn event_key(stored_turn_id: &str) -> String {
    format!("native:{}", super::sha256_hex(stored_turn_id.as_bytes()))
}

pub(crate) fn learner_message(key: String, text: &str) -> NewMessage {
    let block = window_block(text);
    NewMessage {
        key,
        speaker: Speaker::Learner,
        kind: MESSAGE.into(),
        text: learner_text(text),
        metadata: Metadata {
            intent: block.as_ref().and_then(|block| block.intent.clone()),
            said: block.map(|block| block.said),
        },
    }
}

fn proof(ticket: &str, message: &NewMessage) -> Result<String, String> {
    serde_json::to_vec(&(ticket, &message.text, &message.metadata.said))
        .map(|bytes| super::sha256_hex(&bytes))
        .map_err(|error| error.to_string())
}

pub(crate) fn issue(
    workspace: &Workspace,
    host: &HostContext,
    message: &NewMessage,
) -> Result<String, String> {
    let ticket = os_random_hex(16).map_err(|error| error.to_string())?;
    let issued = Issued {
        message_key: message.key.clone(),
        proof: proof(&ticket, message)?,
    };
    let issued = serde_json::to_string(&issued).map_err(|error| error.to_string())?;
    host::mark(workspace, &host.host_thread_id, host::TICKET, &issued)?;
    Ok(ticket)
}

pub(crate) fn verify(
    workspace: &Workspace,
    host: &HostContext,
    ticket: &str,
    text: &str,
) -> Result<NewMessage, String> {
    let path = host::session_file(workspace, &host.host_thread_id, host::TICKET)?;
    let issued: Issued = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(NOT_THIS_TICKET)?;
    let message = learner_message(issued.message_key, text);
    if proof(ticket, &message)? != issued.proof {
        return Err(NOT_THIS_TICKET.into());
    }
    Ok(message)
}

pub(crate) fn learner_text(text: &str) -> String {
    let words = window_block(text).map_or(text, |block| block.words);
    without_magnesium_command(&without_paste_tags(words)).to_owned()
}

const WINDOW_SAYS: &str = "(Study window)";

struct WindowBlock<'a> {
    words: &'a str,
    said: WindowSaid,
    intent: Option<String>,
    cut_off: Option<String>,
}

pub(crate) fn said(text: &str) -> Option<WindowSaid> {
    window_block(text).map(|block| block.said)
}

pub(crate) fn reply_cut_off(text: &str) -> Option<String> {
    window_block(text)?.cut_off
}

fn window_block(text: &str) -> Option<WindowBlock<'_>> {
    let text = text.trim_end();
    let mut begins = text.len();
    let last = text.split_inclusive('\n').rev().find(|line| {
        begins -= line.len();
        line.trim() == WINDOW_SAYS
    })?;
    let (words, block) = text.split_at(begins);
    let mut said = WindowSaid::default();
    let mut intent = None;
    let mut cut_off = None;
    for line in block[last.len()..].lines().map(str::trim) {
        let (name, value) = line.split_once(": ").unwrap_or((line, ""));
        match (name, value.trim()) {
            ("", _) | ("Picture", _) | ("Sent from", "the line") => {}
            ("Source", word) => said.source = Some(serde_json::from_value(word.into()).ok()?),
            ("Reply cut off", words) => cut_off = Some(serde_json::from_str(words).ok()?),
            ("Sent as", "answer") => intent = Some("answer".to_owned()),
            ("Mark disputed", mark) => {
                let (answer, item) = mark.split_once(':')?;
                let (answer, item) = (answer.trim().to_owned(), item.trim().to_owned());
                if answer.is_empty() || item.is_empty() {
                    return None;
                }
                let answer = Some(answer);
                said.disputes.push(Dispute { item, answer });
            }
            _ => return None,
        }
    }
    Some(WindowBlock {
        words: words.trim_end(),
        said,
        intent,
        cut_off,
    })
}

pub(crate) fn from_claude_code(text: &str) -> bool {
    let text = text.trim();
    let name = text
        .strip_prefix('<')
        .and_then(|rest| rest.split(|c: char| c == '>' || c.is_whitespace()).next())
        .unwrap_or_default();
    name.contains('-')
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && text.ends_with(&format!("</{name}>"))
}

fn without_magnesium_command(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("/magnesium:") else {
        return text;
    };
    let words = rest.trim_start_matches(|c: char| c.is_ascii_lowercase() || c == '-');
    let is_command = words.len() < rest.len() && words.starts_with(char::is_whitespace);
    if is_command && !words.trim().is_empty() {
        without_blank_ends(words.trim_start_matches([' ', '\t']))
    } else {
        text
    }
}

fn without_paste_tags(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let id = |line: &str, tag: &str| {
        let id = line.trim().strip_prefix(tag)?.strip_suffix("\">")?;
        (!id.is_empty()).then(|| id.to_owned())
    };
    let opens = |line: &str| id(line, "<pasted_content id=\"");
    let closes = |line: &str| id(line, "</pasted_content id=\"");
    let is_tag = |at: usize, line: &str| {
        let (before, after) = (&lines[..at], &lines[at..]);
        opens(line).is_some_and(|id| after.iter().any(|line| closes(line).as_ref() == Some(&id)))
            || closes(line)
                .is_some_and(|id| before.iter().any(|line| opens(line).as_ref() == Some(&id)))
    };
    let kept: String = lines
        .iter()
        .enumerate()
        .filter(|(at, line)| !is_tag(*at, line))
        .map(|(_, line)| *line)
        .collect();
    without_blank_ends(&kept).to_owned()
}

fn without_blank_ends(text: &str) -> &str {
    let text = text.trim_end();
    let blank = text.len() - text.trim_start().len();
    text[..blank]
        .rfind('\n')
        .map_or(text, |newline| &text[newline + 1..])
}
