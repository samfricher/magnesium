use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use crate::claude::OWN_TOOL;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Line {
    System(System),
    StreamEvent {
        event: Stream,
    },
    Assistant {
        message: Message,
        error: Option<String>,
        is_api_error_message: Option<bool>,
    },
    User {
        message: Message,
    },
    Result(Ended),
    RateLimitEvent {
        rate_limit_info: RateLimit,
    },
    ControlRequest {
        request_id: String,
        request: Request,
    },
    ControlResponse {
        response: Answered,
    },
    ControlCancelRequest {
        request_id: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "subtype", rename_all = "snake_case")]
pub(crate) enum System {
    Init(Init),
    ApiRetry {
        error: Option<String>,
        attempt: Option<u32>,
    },
    HookResponse {
        hook_event: Option<String>,
        outcome: Option<String>,
        exit_code: Option<i64>,
        #[serde(default)]
        stderr: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub(crate) struct Init {
    pub session_id: String,
    pub model: Option<String>,
    #[serde(rename = "apiKeySource")]
    pub key_source: Option<String>,
    #[serde(rename = "permissionMode")]
    pub permission_mode: Option<String>,
    #[serde(default)]
    pub plugins: Vec<Part>,
    #[serde(default)]
    pub plugin_errors: Vec<Value>,
    #[serde(default)]
    pub mcp_servers: Vec<Part>,
}

#[derive(Deserialize)]
pub(crate) struct Part {
    pub name: String,
    pub status: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Stream {
    MessageStart,
    ContentBlockStart {
        content_block: Block,
    },
    ContentBlockDelta {
        delta: Delta,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Delta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "input_json_delta")]
    Input { partial_json: String },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub(crate) struct Message {
    content: Content,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    Words(String),
}

impl Message {
    pub(crate) fn blocks(self) -> Vec<Block> {
        match self.content {
            Content::Blocks(blocks) => blocks,
            Content::Words(text) => vec![Block::Text { text }],
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Block {
    Text {
        text: String,
    },
    ToolUse(Call),
    ToolResult {
        tool_use_id: String,
        #[serde(default)]
        content: Value,
    },
    Thinking,
    RedactedThinking,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
pub(crate) struct Call {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

impl Call {
    pub(crate) fn own(&self) -> Option<&str> {
        self.name.strip_prefix(OWN_TOOL)
    }
}

#[derive(Deserialize)]
pub(crate) struct Ended {
    pub subtype: String,
    #[serde(default)]
    pub is_error: bool,
    pub result: Option<String>,
    #[serde(default)]
    errors: Vec<String>,
    pub api_error_status: Option<u16>,
}

impl Ended {
    pub(crate) fn failed(&self) -> bool {
        self.is_error || self.subtype != "success"
    }

    pub(crate) fn words(&self) -> String {
        let said = self.result.as_deref().unwrap_or_default().trim();
        let errors = self.errors.iter().map(String::as_str);
        let errors = errors.filter(|error| !error.starts_with("[ede_diagnostic]"));
        match said {
            "" => errors.collect::<Vec<_>>().join(" "),
            said => said.to_owned(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RateLimit {
    pub status: Option<String>,
    pub overage_status: Option<String>,
    pub resets_at: Option<i64>,
}

#[derive(Deserialize)]
#[serde(tag = "subtype", rename_all = "snake_case")]
pub(crate) enum Request {
    CanUseTool(Asked),
    HookCallback {
        input: Value,
    },
    #[serde(other)]
    Other,
}

#[derive(Default, Deserialize)]
pub(crate) struct Asked {
    #[serde(rename = "tool_name")]
    pub tool: String,
    #[serde(default)]
    pub input: Value,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub suppress_always_allow_rule: Option<bool>,
    pub permission_suggestions: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(tag = "subtype", rename_all = "snake_case")]
pub(crate) enum Answered {
    Success {
        request_id: String,
        #[serde(default)]
        response: Value,
    },
    Error {
        request_id: String,
        error: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct MapWrites(HashSet<String>);

impl MapWrites {
    pub(crate) fn landed(&mut self, block: &Block) -> bool {
        match block {
            Block::ToolUse(call) => {
                let writes = call.name.ends_with("__course_map") && call.input["action"] == "write";
                self.0.extend(writes.then(|| call.id.clone()));
                false
            }
            Block::ToolResult { tool_use_id, .. } => self.0.remove(tool_use_id),
            _ => false,
        }
    }
}
