use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchRequest {
    pub(crate) query: String,
    pub(crate) limit: Option<usize>,
    #[schemars(
        description = "Optional relative path prefix below the workspace (for example `src`);\nomit to search the workspace root."
    )]
    pub(crate) path_prefix: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceAction {
    Inspect,
    Sections,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourcesRequest {
    pub(crate) action: SourceAction,
    #[schemars(length(min = 1))]
    pub(crate) path: String,
    #[schemars(length(min = 64, max = 64))]
    pub(crate) content_sha256: Option<String>,
    #[schemars(length(min = 1, max = 16))]
    pub(crate) anchor_kind: Option<String>,
    pub(crate) anchor_start: Option<u32>,
    pub(crate) anchor_end: Option<u32>,
}
