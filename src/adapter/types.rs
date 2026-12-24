use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchRequest {
    pub(crate) schema_version: Option<u64>,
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
    Status,
    Sections,
}

impl SourceAction {
    pub(crate) fn includes_content(self) -> bool {
        matches!(self, Self::Inspect)
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourcesRequest {
    pub(crate) action: SourceAction,
    pub(crate) schema_version: Option<u64>,
    #[schemars(length(min = 1, max = 256))]
    pub(crate) path: Option<String>,
    #[schemars(length(min = 64, max = 64))]
    pub(crate) content_sha256: Option<String>,
    #[schemars(length(min = 1, max = 16))]
    pub(crate) anchor_kind: Option<String>,
    pub(crate) anchor_start: Option<u32>,
    pub(crate) anchor_end: Option<u32>,
}
