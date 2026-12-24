use rusqlite::Connection;

use super::log;
use super::turn::{Dispute, SourceState, Sureness, TurnRequest};
use crate::adapter::native_capture;
use crate::message::{HostContext, MessageIntent, WindowSaid};

const ASSENT: &str = "ok okay k kk yes yep yeah ya y sure right alright cool nice great good perfect thanks thank you thx ty got it i see gotcha understood makes sense that next continue go on ahead keep going done";

pub(crate) struct Captured {
    pub(super) event: Option<String>,
    pub(super) others: Vec<String>,
    pub(super) reported: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Said {
    pub(crate) confidence: Option<Sureness>,
    pub(crate) source: Option<SourceState>,
    pub(crate) disputes: Vec<Dispute>,
    pub(crate) assent: bool,
    pub(crate) message: Option<String>,
    pub(crate) sent_ms: Option<i64>,
    pub(crate) looked_again: Vec<Dispute>,
    pub(crate) only_looked_again: bool,
}

impl Said {
    pub(super) fn of(
        conn: &Connection,
        host: &HostContext,
        captured: &Captured,
        request: &TurnRequest,
    ) -> Self {
        let newest = captured.event.as_deref();
        let events = || {
            newest
                .into_iter()
                .chain(captured.others.iter().map(String::as_str))
        };
        let own: Vec<&str> = events().filter(|_| !captured.reported).collect();
        let pasted = request
            .learner_text
            .as_deref()
            .filter(|_| captured.reported);
        let in_window = |event: &str| log::metadata(conn, event)?.said;
        let earlier = answering_event(conn, &own).filter(|_| !request.answers.is_empty());
        let event = earlier.or(newest);
        let chosen = match pasted {
            Some(text) => native_capture::said(host, text),
            None => event.and_then(in_window),
        };
        let mut said = chosen.map(Self::chosen).unwrap_or_else(|| {
            let text = event.and_then(|event| log::text(conn, event));
            let text = text.or_else(|| request.learner_text.clone());
            text.map(|text| Self::written(&text)).unwrap_or_default()
        });
        if earlier.is_some() {
            said.disputes
                .extend(newest.and_then(in_window).into_iter().flat_map(disputes));
        }
        let messages: Vec<String> = match pasted {
            Some(text) => vec![text.to_owned()],
            None => own
                .iter()
                .filter_map(|event| log::text(conn, event))
                .collect(),
        };
        said.message = (!messages.is_empty()).then(|| messages.join("\n"));
        said.assent = said.message.as_deref().is_some_and(only_assent);
        said.sent_ms = earlier.and_then(|event| Some(log::kept(conn, event)?.at));
        if crate::mcp::catalog::window_surface() {
            let disputed = |event: &&str| in_window(event).into_iter().flat_map(disputes).collect();
            let disputed: Vec<Vec<Dispute>> = own.iter().map(disputed).collect();
            said.only_looked_again = !own.is_empty() && disputed.iter().all(|one| !one.is_empty());
            said.looked_again = disputed.concat();
        }
        said
    }

    fn chosen(chosen: WindowSaid) -> Self {
        Self {
            confidence: chosen.confidence,
            source: chosen.source,
            disputes: disputes(chosen).collect(),
            ..Self::default()
        }
    }

    pub(super) fn written(text: &str) -> Self {
        let mut said = Self::default();
        for line in text.lines().map(str::trim) {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let word = value.to_ascii_lowercase();
            if name == "Confidence" {
                said.confidence = read(&word).or(said.confidence);
            } else if name.eq_ignore_ascii_case("source") {
                if said.source != Some(SourceState::Peeked) {
                    said.source = read(&word).or(said.source);
                }
            } else if name == "Mark disputed"
                && let Some((answer, item)) = value.split_once(':')
                && !answer.trim().is_empty()
                && !item.trim().is_empty()
            {
                said.disputes.push(Dispute {
                    item: item.trim().to_owned(),
                    answer: Some(answer.trim().to_owned()),
                });
            }
        }
        said
    }
}

fn read<T: serde::de::DeserializeOwned>(word: &str) -> Option<T> {
    serde_json::from_value(word.into()).ok()
}

fn disputes(chosen: WindowSaid) -> impl Iterator<Item = Dispute> {
    chosen.disputes.into_iter().map(|dispute| Dispute {
        item: dispute.item,
        answer: Some(dispute.answer),
    })
}

fn answering_event<'a>(conn: &Connection, newest_first: &[&'a str]) -> Option<&'a str> {
    let sent_as = |event: &str| log::metadata(conn, event)?.intent;
    let first = |wanted: fn(Option<MessageIntent>) -> bool| {
        newest_first
            .iter()
            .copied()
            .find(|event| wanted(sent_as(event)))
    };
    first(|intent| intent == Some(MessageIntent::Answer))
        .or_else(|| first(|intent| intent != Some(MessageIntent::Talk)))
        .filter(|event| *event != newest_first[0])
}

pub(super) fn own_words(text: &str) -> &str {
    text.strip_prefix("> ")
        .and_then(|quoted| quoted.split_once("\n\n"))
        .filter(|(quote, _)| !quote.contains('\n'))
        .map_or(text, |(_, own)| own)
}

fn pictograph(c: char) -> bool {
    matches!(c, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}' | '\u{fe0f}' | '\u{200d}')
}

fn between_words(c: char) -> bool {
    c.is_whitespace()
        || pictograph(c)
        || ",.!;:()\"~-\u{2013}\u{2014}\u{2026}\u{201c}\u{201d}".contains(c)
}

pub(crate) fn only_assent(text: &str) -> bool {
    let text = own_words(text).to_lowercase();
    let words = text.split(between_words).filter(|word| !word.is_empty());
    let words: Vec<&str> = words.collect();
    if words.is_empty() {
        return text.contains(pictograph);
    }
    let spelled = words.len() == 1 || words.iter().any(|word| word.chars().count() > 1);
    words.iter().enumerate().all(|(at, word)| match *word {
        "i" => matches!(words.get(at + 1), Some(&("see" | "got"))),
        "y" | "k" => spelled,
        word => ASSENT.split(' ').any(|assent| assent == word),
    })
}
