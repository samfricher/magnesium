use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const LESSON: &str = include_str!("learning/lesson.md");
const WINDOW: &str = include_str!("learning/window.md");
const PLANNING: &str = include_str!("learning/planning.md");

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InstructionStage {
    Lesson,
    Window,
    Planning,
}

pub(crate) fn text(stage: InstructionStage) -> String {
    match stage {
        InstructionStage::Lesson => LESSON.to_owned(),
        InstructionStage::Window => format!("{LESSON}\n\n{WINDOW}"),
        InstructionStage::Planning => PLANNING.to_owned(),
    }
}

pub(crate) fn load(stage: InstructionStage) -> Value {
    json!({"status": "served", "stage": stage, "text": text(stage)})
}
