use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::models::ModelOption;
use crate::plan::PlanPart;
use crate::runtime::Mark;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    Ready {
        session_id: String,
        problems: Vec<String>,
        plugin_missing: bool,
        model: Option<String>,
    },
    TurnStarted,
    TextDelta {
        text: String,
    },
    TextDone {
        text: String,
    },
    Working {
        doing: Option<String>,
    },
    Permission {
        id: String,
        title: String,
        detail: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        exact: Option<String>,
        can_always: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        always: Option<String>,
    },
    Question {
        id: String,
        questions: Vec<Question>,
    },
    Withdrawn {
        id: String,
    },
    TurnEnded {
        ok: bool,
        interrupted: bool,
        error: Option<String>,
    },
    Notice {
        kind: NoticeKind,
        text: String,
    },
    Exited {
        expected: bool,
        detail: Option<String>,
    },
    PlanChanged {
        what: Vec<PlanPart>,
    },
    Marked {
        mark: Mark,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
    },
    OpenTask {
        task: Option<String>,
        posed: bool,
        fallback: bool,
        check: bool,
    },
    AnswersOnly {
        on: bool,
    },
    Closing {
        lines: Vec<String>,
    },
    StepBegun {
        n: usize,
        of: usize,
        name: String,
    },
    SittingEnded,
    Settled,
    Models {
        models: Option<Vec<ModelOption>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sureness {
    Sure,
    Unsure,
    Guess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceSeen {
    Closed,
    Open,
    Peeked,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signals {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub answer: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub line: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub help: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<Sureness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceSeen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispute: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

pub const WINDOW_SAYS: &str = "(Study window)";

fn is_one_line(text: Option<&String>, limit: usize) -> bool {
    text.is_none_or(|text| {
        !text.trim().is_empty() && text.len() <= limit && !text.contains(char::is_control)
    })
}

impl Signals {
    pub fn check(&self) -> AgentResult<()> {
        let refuse = |why: &str| Err(AgentError(why.into()));
        if !is_one_line(self.expr.as_ref(), 400) {
            return refuse("That expression cannot go with the answer: it is not one short line.");
        }
        if !is_one_line(self.picture.as_ref(), 4000) {
            return refuse(
                "What the picture showed cannot go with the message: it is not one short line.",
            );
        }
        let names_a_mark = |mark: &String| {
            !mark.contains(char::is_control)
                && mark.split_once(':').is_some_and(|(answer, item)| {
                    !answer.trim().is_empty() && !item.trim().is_empty()
                })
        };
        if !self.dispute.as_ref().is_none_or(names_a_mark) {
            return refuse("That mark cannot be disputed: it has no id.");
        }
        Ok(())
    }

    pub fn after(&self, words: &str) -> String {
        let confidence = self.confidence.map(|sure| match sure {
            Sureness::Sure => "sure",
            Sureness::Unsure => "unsure",
            Sureness::Guess => "guess",
        });
        let source = self.source.map(|seen| match seen {
            SourceSeen::Closed => "closed",
            SourceSeen::Open => "open",
            SourceSeen::Peeked => "peeked",
        });
        let mut sent = format!("{}\n\n{WINDOW_SAYS}", words.trim_end());
        for (name, value) in [
            ("Sent as", self.answer.then_some("answer")),
            ("Sent from", self.line.then_some("the line")),
            ("Confidence", confidence),
            ("Source", source),
            ("Mark disputed", self.dispute.as_deref()),
            ("Expression", self.expr.as_deref()),
            ("Picture", self.picture.as_deref()),
        ] {
            if let Some(value) = value {
                sent.push_str(&format!("\n{name}: {}", value.trim()));
            }
        }
        sent
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    UsageLimit,
    SignIn,
    Retry,
    Turn,
    Other,
    RecordUnopened,
    RecordUnopenedAtEffort,
    ModelUnavailable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<Choice>,
    #[serde(default, rename(deserialize = "multiSelect"))]
    pub multi: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    AllowOnce,
    AllowAlways,
    Refuse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub question: String,
    pub chosen: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Payment {
    #[default]
    Plan,
    ApiKey,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permissions {
    #[default]
    Auto,
    Ask,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Account {
    pub name: String,
    pub installed: bool,
    pub signed_in: bool,
    pub paid_with: Option<Payment>,
    pub detail: Option<String>,
    pub problem: Option<String>,
    pub install_page: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StartOptions {
    pub folder: PathBuf,
    pub lesson: Option<String>,
    pub resume: Option<String>,
    pub allowed: HashSet<String>,
    pub payment: Payment,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permissions: Permissions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub model: String,
    pub effort: Option<String>,
}

pub type EventSink = Arc<dyn Fn(AgentEvent) + Send + Sync>;

#[derive(Debug)]
pub struct AgentError(pub String);

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub type AgentResult<T> = Result<T, AgentError>;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn clip(text: &str, chars: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(chars - 1).collect();
    format!("{kept}…")
}
