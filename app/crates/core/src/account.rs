use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent::{Payment, clip};
use crate::paths;

const SIGN_IN_LIMIT: Duration = Duration::from_secs(15 * 60);

#[derive(Default, Serialize)]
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
            _ if !self.logged_in => Some(match payment {
                Payment::Plan => "Claude Code is not signed in. Sign in with your Claude account.".into(),
                Payment::ApiKey => "Claude Code is not signed in. Sign in with an Anthropic Console account, which pays per use.".into(),
            }),
            (_, None) if self.subscription_type.as_deref() == Some("free") => Some("Your Claude account has no paid plan, and Claude Code needs one: Pro or Max, or an Anthropic Console account that pays per use.".into()),
            (Payment::Plan, Some(key)) => Some(format!("Claude Code would pay with {key}, not your Claude plan. Sign in with your Claude account to use the plan.")),
            (Payment::ApiKey, None) => Some("Claude Code found no API key, so it would use your Claude plan. Sign in with an Anthropic Console account to pay per use.".into()),
            (Payment::Plan, None) | (Payment::ApiKey, Some(_)) => None,
        }
    }
}

pub(crate) fn account(claude: Result<PathBuf, String>, payment: Payment) -> Account {
    let Ok(claude) = claude else {
        return Account {
            problem: Some("Claude Code is not on this Mac, or the window cannot find it. Install it, then check again.".into()),
            ..Account::default()
        };
    };
    let mut command = paid_by(payment, paths::command(&claude));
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

pub(crate) fn sign_in(claude: &Path, payment: Payment) -> Result<(), String> {
    let kind = match payment {
        Payment::Plan => "--claudeai",
        Payment::ApiKey => "--console",
    };
    let mut child = paid_by(payment, paths::command(claude))
        .args(["auth", "login", kind])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("The window could not start Claude Code's sign-in: {e}."))?;
    thread::spawn(move || paths::wait_or_kill(&mut child, SIGN_IN_LIMIT));
    Ok(())
}
