use std::borrow::Cow;

use super::host;
use crate::message::{
    HostContext, MESSAGE, MessageIntent, Metadata, NewMessage, Speaker, TEXT_BYTES, WindowDispute,
    WindowSaid,
};
use crate::workspace::{Workspace, os_random_hex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const TTL_MS: i64 = 30 * 60 * 1000;
const NOT_THIS_TICKET: &str = "invalid_native_capture: use the current unexpired native ticket and exact learner text, or explicit model-reported fallback. Copy the whole ticket character for character from this conversation's latest Magnesium prompt notice; it is long hexadecimal, so do not retype or shorten it";

#[derive(Serialize, Deserialize)]
struct Issued {
    message_key: String,
    expires_ms: i64,
    proof: String,
}

pub(crate) fn event_key(stored_turn_id: &str) -> String {
    format!("native:{}", super::sha256_hex(stored_turn_id.as_bytes()))
}

pub(crate) fn learner_message(host: &HostContext, key: String, text: &str) -> NewMessage {
    let block = block_of(host, text);
    NewMessage {
        key,
        speaker: Speaker::Learner,
        kind: MESSAGE.into(),
        text: learner_text(host, text).into_owned(),
        metadata: Metadata {
            intent: block.as_ref().and_then(|block| block.intent),
            said: block.map(|block| block.said),
            ..Default::default()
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
    now_ms: i64,
) -> Result<String, String> {
    if message.text.len() > TEXT_BYTES {
        return Err(NOT_THIS_TICKET.into());
    }
    let ticket = os_random_hex(16).map_err(|error| error.to_string())?;
    let issued = Issued {
        message_key: message.key.clone(),
        expires_ms: now_ms + TTL_MS,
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
    now_ms: i64,
) -> Result<NewMessage, String> {
    let path = host::session_file(workspace, &host.host_thread_id, host::TICKET)?;
    let issued: Issued = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(NOT_THIS_TICKET)?;
    let message = learner_message(host, issued.message_key, text);
    if now_ms > issued.expires_ms || proof(ticket, &message)? != issued.proof {
        return Err(NOT_THIS_TICKET.into());
    }
    Ok(message)
}

pub(crate) fn learner_text<'a>(host: &HostContext, text: &'a str) -> Cow<'a, str> {
    if host.host_kind != "claude" {
        return Cow::Borrowed(text);
    }
    let words = window_block(text).map_or(text, |block| block.words);
    let words = without_paste_tags(words);
    Cow::Owned(without_magnesium_command(&words).to_owned())
}

pub(crate) const WINDOW_SAYS: &str = "(Study window)";

struct WindowBlock<'a> {
    words: &'a str,
    said: WindowSaid,
    intent: Option<MessageIntent>,
}

fn block_of<'a>(host: &HostContext, text: &'a str) -> Option<WindowBlock<'a>> {
    (host.host_kind == "claude")
        .then(|| window_block(text))
        .flatten()
}

pub(crate) fn said(host: &HostContext, text: &str) -> Option<WindowSaid> {
    block_of(host, text).map(|block| block.said)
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
    for line in block[last.len()..].lines().map(str::trim) {
        let (name, value) = line.split_once(": ").unwrap_or((line, ""));
        match (name, value.trim()) {
            ("", _) | ("Picture", _) | ("Sent from", "the line") => {}
            ("Confidence", word) => said.confidence = Some(choice(word)?),
            ("Source", word) => said.source = Some(choice(word)?),
            ("Sent as", "answer") => intent = Some(MessageIntent::Answer),
            ("Expression", typed) if !typed.is_empty() => said.expression = Some(typed.to_owned()),
            ("Mark disputed", mark) => {
                let (answer, item) = mark.split_once(':')?;
                let (answer, item) = (answer.trim().to_owned(), item.trim().to_owned());
                if answer.is_empty() || item.is_empty() {
                    return None;
                }
                said.disputes.push(WindowDispute { answer, item });
            }
            _ => return None,
        }
    }
    Some(WindowBlock {
        words: words.trim_end(),
        said,
        intent,
    })
}

fn choice<T: DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(word.into()).ok()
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
