use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MapAction {
    #[default]
    Inventory,
    AddFiles,
    Write,
    Read,
    Reach,
    Earlier,
    Place,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KnowledgeType {
    Fact,
    Skill,
    Causal,
}

impl KnowledgeType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Fact => "fact",
            Self::Skill => "skill",
            Self::Causal => "causal",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemKind {
    Section,
    Idea,
    Form,
    Bridge,
    Exercise,
    Question,
    Example,
    Reading,
    Foundation,
    Task,
}

impl ItemKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Section => "section",
            Self::Idea => "idea",
            Self::Form => "form",
            Self::Bridge => "bridge",
            Self::Exercise => "exercise",
            Self::Question => "question",
            Self::Example => "example",
            Self::Reading => "reading",
            Self::Foundation => "foundation",
            Self::Task => "task",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CourseMapRequest {
    pub(crate) action: MapAction,
    #[serde(default)]
    #[schemars(description = "Study/<target> slug.")]
    pub(crate) target: Option<String>,
    #[serde(default)]
    #[schemars(description = "write: expected map revision from read.")]
    pub(crate) base_revision: Option<i64>,
    #[serde(default)]
    #[schemars(description = "inventory: list files under this folder.")]
    pub(crate) path_prefix: Option<String>,
    #[serde(default)]
    pub(crate) files: Vec<FileAdd>,
    #[serde(default)]
    #[schemars(description = "write: items to add or update (with id).")]
    pub(crate) items: Vec<ItemWrite>,
    #[serde(default)]
    #[schemars(description = "write: item ids to delete.")]
    pub(crate) remove_items: Vec<String>,
    #[serde(default)]
    #[schemars(
        description = "write: {old id: item id}: the old id's answers then count for the item, even if it was never on the map."
    )]
    pub(crate) move_items: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) links: Vec<LinkWrite>,
    #[serde(default)]
    pub(crate) unlink: Vec<LinkWrite>,
    #[serde(default)]
    pub(crate) facts: Option<TargetFacts>,
    #[serde(default)]
    #[schemars(description = "write: scope rows in instructor order.")]
    pub(crate) scope: Vec<ScopeWrite>,
    #[serde(default)]
    #[schemars(description = "write: ordered schedule (replaces existing).")]
    pub(crate) blocks: Option<Vec<BlockWrite>>,
    #[serde(default)]
    #[schemars(
        description = "write: blocks finished; tasks never answered move to the next open one."
    )]
    pub(crate) blocks_done: Vec<BlockDone>,
    #[serde(default)]
    #[schemars(description = "write: carried ideas (replaces existing).")]
    pub(crate) carried: Option<Vec<CarryWrite>>,
    #[serde(default)]
    pub(crate) traces: Vec<TraceWrite>,
    #[serde(default)]
    #[schemars(description = "write: the paper to expect (replaces existing).")]
    pub(crate) forecast: Option<ForecastWrite>,
    #[serde(default)]
    #[schemars(description = "read: file path or code.")]
    pub(crate) file: Option<String>,
    #[serde(default)]
    #[schemars(description = "read: single item id.")]
    pub(crate) item: Option<String>,
    #[serde(default)]
    #[schemars(description = "reach: item ids (default: sections/tasks in scope).")]
    pub(crate) candidates: Vec<String>,
    #[serde(default)]
    #[schemars(description = "earlier: 1-based page of map items instead of answers.")]
    pub(crate) items_page: Option<u32>,
    #[serde(default)]
    #[schemars(description = "place: map earlier answers to item ids.")]
    pub(crate) placements: Vec<PlacementWrite>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Any action: one line when Magnesium or the folder failed you. The learner does not see it."
    )]
    pub(crate) problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlacementWrite {
    pub(crate) answer: String,
    #[serde(default)]
    #[schemars(description = "Item id, or null if unsorted.")]
    pub(crate) item: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileAdd {
    #[schemars(description = "Path inside study folder.")]
    pub(crate) path: String,
    #[serde(default)]
    #[schemars(description = "Short code (a-z, 0-9, -) prefixing item ids.")]
    pub(crate) code: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemWrite {
    #[serde(default)]
    #[schemars(description = "Item id to update; omit to create.")]
    pub(crate) id: Option<String>,
    #[serde(default)]
    #[schemars(description = "File path or code.")]
    pub(crate) file: Option<String>,
    #[serde(default)]
    pub(crate) parent: Option<String>,
    #[serde(default)]
    #[schemars(
        description = "form: one way an idea is asked (parent: the idea). bridge: ideas joined in one problem. section: a place in a file."
    )]
    pub(crate) kind: Option<ItemKind>,
    #[serde(default)]
    #[schemars(description = "Item title in the material's words.")]
    pub(crate) title: Option<String>,
    #[serde(default)]
    #[schemars(description = "ID suffix (e.g. 6.63, q2); omit to number.")]
    pub(crate) r#ref: Option<String>,
    #[serde(default)]
    #[schemars(description = "fact (recall), skill (method), or causal (mechanism/prediction).")]
    pub(crate) knowledge_type: Option<KnowledgeType>,
    #[serde(default)]
    #[schemars(description = "What it is for, in a learner's search words.")]
    pub(crate) note: Option<String>,
    #[serde(default)]
    #[schemars(description = "Marks of a question (this instructor's tests only).")]
    pub(crate) marks: Option<f64>,
    #[serde(default)]
    pub(crate) anchor_start: Option<u32>,
    #[serde(default)]
    pub(crate) anchor_end: Option<u32>,
    #[serde(default)]
    #[schemars(description = "foundation, outline, or lesson; omit for source/task items.")]
    pub(crate) origin: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LinkWrite {
    pub(crate) item: String,
    #[serde(default)]
    #[schemars(description = "Item ids it needs; for a problem, the forms and bridges it asks.")]
    pub(crate) uses: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Look-alike item ids that need a different method.")]
    pub(crate) confusable_with: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TargetFacts {
    #[serde(default)]
    pub(crate) label: Option<String>,
    #[serde(default)]
    #[schemars(description = "Date/time starting YYYY-MM-DD; omit if undated.")]
    pub(crate) at: Option<String>,
    #[serde(default)]
    pub(crate) length_minutes: Option<u32>,
    #[serde(default)]
    pub(crate) aids: Option<String>,
    #[serde(default)]
    #[schemars(description = "Learner's stated hours (needs hours_said).")]
    pub(crate) hours: Option<f64>,
    #[serde(default)]
    #[schemars(description = "The learner's exact words giving their hours.")]
    pub(crate) hours_said: Option<String>,
    #[serde(default)]
    pub(crate) goal: Option<String>,
    #[serde(default)]
    #[schemars(description = "Instructor coverage quotes with source/date.")]
    pub(crate) words: Option<Vec<Quote>>,
    #[serde(default)]
    #[schemars(
        description = "Practice rules: \"If it is <days> at <HH:MM>, then I ...\" + \"If I miss ...\"."
    )]
    pub(crate) sessions: Option<Vec<String>>,
    #[serde(default)]
    #[schemars(
        description = "One rule the learner set after a test: \"If <situation>, then I <action>\"."
    )]
    pub(crate) study_rule: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quote {
    pub(crate) quote: String,
    #[serde(default)]
    pub(crate) source: Option<String>,
    #[serde(default)]
    pub(crate) date: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScopeState {
    In,
    Cut,
    Confirm,
    Clear,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScopeWrite {
    #[schemars(description = "File path/code, folder ending in /, or item id.")]
    pub(crate) r#ref: String,
    #[schemars(description = "in, cut (with reason), confirm (learner agreed), or clear.")]
    pub(crate) state: ScopeState,
    #[serde(default)]
    #[schemars(description = "For cut: content cut and why.")]
    pub(crate) reason: Option<String>,
    #[serde(default)]
    #[schemars(description = "For cut: true if learner already agreed.")]
    pub(crate) confirmed: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockWrite {
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) sections: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Ordered task item ids.")]
    pub(crate) tasks: Vec<String>,
    #[serde(default)]
    pub(crate) minutes: Option<u32>,
    #[serde(default)]
    #[schemars(
        description = "worked (guided steps), test (a problem first), question, teach, or paper."
    )]
    pub(crate) opens_with: Option<String>,
    #[serde(default)]
    pub(crate) note: Option<String>,
    #[serde(default)]
    #[schemars(description = "Completion date YYYY-MM-DD.")]
    pub(crate) done: Option<String>,
    #[serde(default)]
    pub(crate) spent: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockDone {
    pub(crate) n: u32,
    #[schemars(description = "YYYY-MM-DD.")]
    pub(crate) done: String,
    #[serde(default)]
    pub(crate) spent: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CarryWrite {
    pub(crate) idea: String,
    #[schemars(description = "Larger task id that requires this idea.")]
    pub(crate) by: String,
    #[serde(default)]
    #[schemars(description = "Small reserve task id if it breaks.")]
    pub(crate) reserve: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TraceWrite {
    pub(crate) question: String,
    #[schemars(description = "Source item id.")]
    pub(crate) source: String,
    pub(crate) changed: String,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sure {
    Certain,
    Likely,
    Possible,
}

impl Sure {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Certain => "certain",
            Self::Likely => "likely",
            Self::Possible => "possible",
        }
    }

    pub(crate) fn chance(self) -> f64 {
        match self {
            Self::Certain => 0.9,
            Self::Likely => 0.65,
            Self::Possible => 0.3,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ForecastWrite {
    #[serde(default)]
    #[schemars(description = "How this instructor builds a paper, each finding with its count.")]
    pub(crate) habits: Vec<String>,
    #[serde(default)]
    #[schemars(description = "One per expected question; short ones together.")]
    pub(crate) slots: Vec<SlotWrite>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "The whole paper's, if the slots miss some.")]
    pub(crate) marks: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SlotWrite {
    #[schemars(description = "What it asks, by its content.")]
    pub(crate) title: String,
    pub(crate) marks: f64,
    #[schemars(
        description = "certain (on every earlier paper), likely, or possible (homework or slides alone)."
    )]
    pub(crate) sure: Sure,
    #[schemars(
        description = "Item ids it may ask, likeliest first; a section only for short questions on all of it."
    )]
    pub(crate) items: Vec<String>,
    #[schemars(description = "Evidence: papers, homework, words.")]
    pub(crate) why: String,
}
