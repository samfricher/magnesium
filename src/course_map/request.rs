use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::sql::stored_as_its_name;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MapAction {
    Inventory,
    AddFiles,
    Write,
    Read,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KnowledgeType {
    Fact,
    Skill,
    Causal,
}

#[derive(
    Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemKind {
    #[default]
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
    pub(crate) const fn is_problem(self) -> bool {
        matches!(self, Self::Exercise | Self::Question | Self::Example)
    }

    pub(crate) const fn is_idea(self) -> bool {
        matches!(self, Self::Idea | Self::Foundation)
    }

    pub(crate) const fn is_form(self) -> bool {
        matches!(self, Self::Form | Self::Bridge)
    }

    pub(crate) const fn asks_what_it_uses(self) -> bool {
        self.is_problem() || matches!(self, Self::Task | Self::Bridge)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OpensWith {
    Worked,
    Test,
    Paper,
}

stored_as_its_name!(ItemKind, KnowledgeType, OpensWith);

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CourseMapRequest {
    pub(crate) action: MapAction,
    #[schemars(description = "Study/<target> slug.")]
    pub(crate) target: Option<String>,
    #[schemars(description = "write: expected map revision from read.")]
    pub(crate) base_revision: Option<i64>,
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
        description = "{old id: item id}: the old id's answers then count for the item, on the map or not."
    )]
    pub(crate) move_items: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) links: Vec<LinkWrite>,
    #[serde(default)]
    pub(crate) unlink: Vec<LinkWrite>,
    pub(crate) facts: Option<TargetFacts>,
    #[serde(default)]
    #[schemars(description = "write: scope rows in instructor order.")]
    pub(crate) scope: Vec<ScopeWrite>,
    #[schemars(description = "write: ordered schedule (replaces existing).")]
    pub(crate) blocks: Option<Vec<BlockWrite>>,
    #[serde(default)]
    #[schemars(
        description = "write: blocks finished; tasks never answered move to the next open one."
    )]
    pub(crate) blocks_done: Vec<BlockDone>,
    #[schemars(description = "write: carried ideas (replaces existing).")]
    pub(crate) carried: Option<Vec<CarryWrite>>,
    #[serde(default)]
    pub(crate) traces: Vec<TraceWrite>,
    #[schemars(description = "write: the paper to expect (replaces existing).")]
    pub(crate) forecast: Option<ForecastWrite>,
    #[schemars(description = "write: corrections to a refused batch, as its refusal says.")]
    pub(crate) fix: Option<BTreeMap<String, serde_json::Value>>,
    #[schemars(description = "read: file path or code.")]
    pub(crate) file: Option<String>,
    #[schemars(description = "read: single item id.")]
    pub(crate) item: Option<String>,
    #[schemars(
        description = "One line when Magnesium or the folder failed you. Hidden from the learner."
    )]
    pub(crate) problem: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileAdd {
    #[schemars(description = "Path inside study folder.")]
    pub(crate) path: String,
    #[schemars(description = "Short code (a-z, 0-9, -) prefixing item ids.")]
    pub(crate) code: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemWrite {
    #[schemars(description = "Item id to update; omit to create.")]
    pub(crate) id: Option<String>,
    #[schemars(description = "File path or code.")]
    pub(crate) file: Option<String>,
    pub(crate) parent: Option<String>,
    #[schemars(
        description = "form: one way an idea is asked (parent: the idea). bridge: ideas joined in one problem."
    )]
    pub(crate) kind: Option<ItemKind>,
    #[schemars(description = "Item title in the material's words.")]
    pub(crate) title: Option<String>,
    #[schemars(description = "ID suffix (e.g. 6.63, q2); omit to number.")]
    pub(crate) r#ref: Option<String>,
    #[schemars(description = "fact (recall), skill (method), or causal (mechanism/prediction).")]
    pub(crate) knowledge_type: Option<KnowledgeType>,
    #[schemars(description = "What it is for, in a learner's search words.")]
    pub(crate) note: Option<String>,
    #[schemars(description = "Marks of a question (this instructor's tests only).")]
    pub(crate) marks: Option<f64>,
    pub(crate) anchor_start: Option<u32>,
    pub(crate) anchor_end: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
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

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TargetFacts {
    pub(crate) label: Option<String>,
    #[schemars(description = "Date/time starting YYYY-MM-DD; omit if undated.")]
    pub(crate) at: Option<String>,
    pub(crate) length_minutes: Option<u32>,
    pub(crate) aids: Option<String>,
    #[schemars(description = "Learner's stated hours (needs hours_said).")]
    pub(crate) hours: Option<f64>,
    #[schemars(description = "The learner's exact words giving their hours.")]
    pub(crate) hours_said: Option<String>,
    pub(crate) goal: Option<String>,
    #[schemars(description = "Instructor coverage quotes with source/date.")]
    pub(crate) words: Option<Vec<Quote>>,
    #[schemars(
        description = "Practice rules: \"If it is <days> at <HH:MM>, then I ...\" + \"If I miss ...\"."
    )]
    pub(crate) sessions: Option<Vec<String>>,
    #[schemars(
        description = "One rule the learner set after a test: \"If <situation>, then I <action>\"."
    )]
    pub(crate) study_rule: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quote {
    pub(crate) quote: String,
    pub(crate) source: Option<String>,
    pub(crate) date: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScopeState {
    In,
    Cut,
    Confirm,
    Clear,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScopeWrite {
    #[schemars(description = "File path/code, folder ending in /, or item id.")]
    pub(crate) r#ref: String,
    #[schemars(description = "in, cut (with reason), confirm (learner agreed), or clear.")]
    pub(crate) state: ScopeState,
    #[schemars(description = "For cut: content cut and why.")]
    pub(crate) reason: Option<String>,
    #[schemars(description = "For cut: true if learner already agreed.")]
    pub(crate) confirmed: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockWrite {
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) sections: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Task ids, in order.")]
    pub(crate) tasks: Vec<String>,
    #[serde(default)]
    pub(crate) takes: Vec<u32>,
    pub(crate) minutes: Option<u32>,
    #[schemars(description = "worked (guided steps), test (problem first) or paper.")]
    pub(crate) opens_with: Option<OpensWith>,
    pub(crate) note: Option<String>,
    #[schemars(description = "YYYY-MM-DD.")]
    pub(crate) done: Option<String>,
    pub(crate) spent: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockDone {
    pub(crate) n: u32,
    #[schemars(description = "YYYY-MM-DD.")]
    pub(crate) done: String,
    pub(crate) spent: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CarryWrite {
    pub(crate) idea: String,
    #[schemars(description = "Larger task id that requires this idea.")]
    pub(crate) by: String,
    #[schemars(description = "Small reserve task id if it breaks.")]
    pub(crate) reserve: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TraceWrite {
    pub(crate) question: String,
    #[schemars(description = "Source item id.")]
    pub(crate) source: String,
    pub(crate) changed: String,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Sure {
    Certain,
    Likely,
    Possible,
}

impl Sure {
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
    #[schemars(description = "The whole paper's, if the slots miss some.")]
    pub(crate) marks: Option<f64>,
}

impl ForecastWrite {
    pub(crate) fn whole_paper(&self) -> f64 {
        let slots: f64 = self.slots.iter().map(|slot| slot.marks).sum();
        self.marks.unwrap_or(0.0).max(slots)
    }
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
        description = "Item ids it may ask, likeliest first; a section for short questions on all of it."
    )]
    pub(crate) items: Vec<String>,
    #[schemars(description = "Evidence: papers, homework, words.")]
    pub(crate) why: String,
}
