use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::account::{self, Account};
use crate::agent::Payment;
use crate::claude::{self, LESSON_ENV, SURFACE, SURFACE_ENV, Start};
use crate::models::{self, ModelOption, Running};
use crate::{paths, runtime};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    ChatGPT,
    Claude,
}

pub(crate) struct Agent {
    pub provider: Provider,
    pub program: PathBuf,
}

impl Provider {
    pub(crate) fn find(self, named: Option<PathBuf>) -> Result<Agent, String> {
        const BUNDLED: &str = "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex";
        let program = match self {
            Self::Claude => named.or_else(|| paths::find_program("claude")),
            Self::ChatGPT => paths::find_program("codex").or_else(|| Some(BUNDLED.into())),
        };
        program
            .filter(|path| path.is_file())
            .map(|program| Agent {
                provider: self,
                program,
            })
            .ok_or_else(|| "Install the selected provider on this Mac, then check again.".into())
    }
}

impl Agent {
    pub(crate) fn account(&self, payment: Payment) -> Account {
        match self.provider {
            Provider::Claude => account::account(&self.program, payment),
            Provider::ChatGPT => self
                .query(&json!("status"))
                .and_then(|value| serde_json::from_value(value).map_err(|e| e.to_string()))
                .unwrap_or_else(|why| Account {
                    installed: true,
                    signed_in: false,
                    problem: Some(format!("Could not check ChatGPT. {why}")),
                }),
        }
    }

    pub(crate) fn sign_in(&self, payment: Payment) -> Result<account::Login, String> {
        let mut command = paths::command(&self.program);
        match self.provider {
            Provider::Claude => {
                command = account::paid_by(payment, command);
                let kind = match payment {
                    Payment::Plan => "--claudeai",
                    Payment::ApiKey => "--console",
                };
                command.args(["auth", "login", kind]);
            }
            Provider::ChatGPT => {
                command.arg("login");
            }
        }
        account::sign_in(command)
    }

    pub(crate) fn models(&self, payment: Payment) -> Option<Vec<ModelOption>> {
        match self.provider {
            Provider::Claude => claude::models(&self.program, payment),
            Provider::ChatGPT => models::parse(&self.query(&json!("models")).ok()?),
        }
    }

    pub(crate) fn lesson(&self, start: &Start) -> Result<Command, String> {
        match self.provider {
            Provider::Claude => Ok(claude::lesson(&self.program, start)),
            Provider::ChatGPT => {
                let mut command = self.codex(
                    &runtime::program().ok_or("Missing Magnesium runtime")?,
                    start.folder,
                    start.on,
                    None,
                );
                command
                    .env_remove(LESSON_ENV)
                    .envs(start.lesson.map(|id| (LESSON_ENV, id)));
                Ok(command)
            }
        }
    }

    fn query(&self, options: &Value) -> Result<Value, String> {
        let mut command = paths::command(&runtime::program().ok_or("Missing Magnesium runtime")?);
        command
            .args(["_internal", "codex"])
            .arg(&self.program)
            .arg(options.to_string());
        let said = paths::answer(command, "", Duration::from_secs(20))?;
        serde_json::from_str(&said).map_err(|e| e.to_string())
    }

    pub(crate) fn codex(
        &self,
        runtime: &Path,
        folder: &Path,
        on: &Running,
        planner: Option<&str>,
    ) -> Command {
        let mut command = paths::full_command(runtime);
        let options = json!({"model":on.model,"effort":on.effort,"planner":planner});
        command
            .current_dir(folder)
            .env(SURFACE_ENV, SURFACE)
            .env("MAGNESIUM_GUIDANCE", "system")
            .args(["_internal", "codex"])
            .arg(&self.program)
            .arg(options.to_string());
        command
    }
}
