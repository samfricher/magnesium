use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent::{Payment, clip, lock};
use crate::paths;

const SIGN_IN_LIMIT: Duration = Duration::from_secs(15 * 60);

#[derive(Default, Serialize, Deserialize)]
pub struct Account {
    pub installed: bool,
    pub signed_in: bool,
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    logged_in: bool,
    auth_method: Option<String>,
    api_provider: Option<String>,
    api_key_source: Option<String>,
    subscription_type: Option<String>,
}

pub(crate) fn paid_by(payment: Payment, mut command: Command) -> Command {
    if payment == Payment::Plan {
        command.env_remove("ANTHROPIC_API_KEY");
        command.env_remove("ANTHROPIC_AUTH_TOKEN");
    }
    command
}

pub(crate) fn key_words(source: Option<&str>) -> String {
    match source {
        Some("apiKeyHelper") => "the API key helper in Claude Code's settings, per use".into(),
        Some("/login managed key") => "your Anthropic Console sign-in, per use".into(),
        Some(other) => format!("an API key ({other}), per use"),
        None => "an API key, per use".into(),
    }
}

impl Status {
    fn problem(&self, payment: Payment) -> Option<String> {
        let provider = self.api_provider.as_deref().unwrap_or("firstParty");
        let on_a_plan = matches!(
            self.auth_method.as_deref(),
            Some("claude.ai" | "oauth_token")
        );
        let key = if provider != "firstParty" {
            Some(format!("your {provider} account, per use"))
        } else if on_a_plan {
            None
        } else {
            Some(key_words(self.api_key_source.as_deref()))
        };
        match (payment, key) {
            _ if !self.logged_in => None,
            (_, None) if self.subscription_type.as_deref() == Some("free") => Some("Your Claude account has no paid plan, and Claude Code needs one: Pro or Max, or an Anthropic Console account that pays per use.".into()),
            (Payment::Plan, Some(key)) => Some(format!("Claude Code would pay with {key}, not your Claude plan. Sign in with your Claude account to use the plan.")),
            (Payment::ApiKey, None) => Some("Claude Code found no API key, so it would use your Claude plan. Sign in with an Anthropic Console account to pay per use.".into()),
            (Payment::Plan, None) | (Payment::ApiKey, Some(_)) => None,
        }
    }
}

pub(crate) fn account(claude: &Path, payment: Payment) -> Account {
    let mut command = paid_by(payment, paths::command(claude));
    command.args(["auth", "status", "--json"]);
    let status = paths::run(command, "", Duration::from_secs(20)).and_then(|told| {
        let why = paths::last_words(&told.err).unwrap_or("it gave no answer");
        serde_json::from_str::<Status>(&told.out).map_err(|_| clip(why, 200))
    });
    Account {
        installed: true,
        signed_in: status.as_ref().is_ok_and(|status| status.logged_in),
        problem: match status {
            Ok(status) => status.problem(payment),
            Err(why) => Some(format!(
                "Claude Code could not say whether you are signed in ({why}). It may be too old: update it, then check again."
            )),
        },
    }
}

pub(crate) struct Login(Arc<Mutex<Child>>);

impl Drop for Login {
    fn drop(&mut self) {
        let mut child = lock(&self.0);
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub(crate) fn sign_in(mut command: Command) -> Result<Login, String> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("The window could not start sign-in: {e}."))?;
    let login = Login(Arc::new(Mutex::new(child)));
    let child = Arc::clone(&login.0);
    thread::spawn(move || {
        if paths::within(SIGN_IN_LIMIT, || lock(&child).try_wait().ok().flatten()).is_none() {
            drop(Login(child));
        }
    });
    Ok(login)
}
