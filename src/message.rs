use serde::{Deserialize, Serialize};

pub(crate) const TEXT_BYTES: usize = 256 * 1024;
pub(crate) const KEY_BYTES: usize = 512;
pub(crate) const KIND_BYTES: usize = 128;
pub(crate) const METADATA_BYTES: usize = 16 * 1024;

pub(crate) const MESSAGE: &str = "message";
pub(crate) const DELIVERY: &str = "delivery";
pub(crate) const ASIDE: &str = "aside";

#[derive(Clone, Debug)]
pub(crate) struct HostContext {
    pub(crate) host_kind: String,
    pub(crate) host_thread_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Speaker {
    Learner,
    Tutor,
}

impl Speaker {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Learner => "learner",
            Self::Tutor => "tutor",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Origin {
    HostObserved,
    ModelReported,
}

impl Origin {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::HostObserved => "host_observed",
            Self::ModelReported => "model_reported",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MessageIntent {
    Talk,
    Answer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Confidence {
    Sure,
    Unsure,
    Guess,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceSeen {
    Closed,
    Open,
    Peeked,
}

#[derive(Clone, Debug)]
pub(crate) struct NewMessage {
    pub(crate) key: String,
    pub(crate) speaker: Speaker,
    pub(crate) kind: String,
    pub(crate) text: String,
    pub(crate) metadata: Metadata,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Metadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) delivery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) intent: Option<MessageIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) said: Option<WindowSaid>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowSaid {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) confidence: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<SourceSeen>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) disputes: Vec<WindowDispute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) expression: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowDispute {
    pub(crate) answer: String,
    pub(crate) item: String,
}
