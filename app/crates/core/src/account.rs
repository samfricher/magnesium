use std::process::Stdio;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::agent::{Account, AgentError, AgentResult, Payment, clip};
use crate::claude::{ClaudeCode, apply_payment, wait_or_kill};
use crate::paths;

const SIGN_IN_LIMIT: Duration = Duration::from_secs(15 * 60);

fn key_words(source: Option<&str>) -> String {
    match source {
        Some("apiKeyHelper") => "the API key helper in Claude Code's settings, per use".to_owned(),
        Some("/login managed key") => "your Anthropic Console sign-in, per use".to_owned(),
        Some(other) => format!("an API key ({other}), per use"),
        None => "an API key, per use".to_owned(),
    }
}

pub(crate) fn payment_notice(payment: Payment, init: &Value) -> Option<String> {
    let source = init["apiKeySource"].as_str()?;
    (payment == Payment::Plan && source != "none").then(|| {
        format!(
            "This lesson is paid with {}, not your Claude plan. To use the plan, sign in with your Claude account.",
            key_words(Some(source))
        )
    })
}

fn read_account(status: &Value, payment: Payment) -> Account {
    let mut account = Account {
        installed: true,
        signed_in: status["loggedIn"] == true,
        ..Account::default()
    };
    if !account.signed_in {
        let how = match payment {
            Payment::Plan => "Sign in with your Claude account.",
            Payment::ApiKey => "Sign in with an Anthropic Console account, which pays per use.",
        };
        account.problem = Some(format!("Claude Code is not signed in. {how}"));
        return account;
    }
    let text = |key: &str| status[key].as_str().filter(|text| !text.is_empty());
    let provider = text("apiProvider").unwrap_or("firstParty");
    let on_a_plan = matches!(text("authMethod"), Some("claude.ai" | "oauth_token"));
    let (paid_with, detail) = if provider != "firstParty" {
        (Payment::ApiKey, format!("your {provider} account, per use"))
    } else if !on_a_plan {
        (Payment::ApiKey, key_words(text("apiKeySource")))
    } else {
        (Payment::Plan, "your Claude plan".to_owned())
    };
    account.problem = match (payment, paid_with) {
        (_, Payment::Plan) if text("subscriptionType") == Some("free") => Some(
            "Your Claude account has no paid plan, and Claude Code needs one: Pro or Max, or an Anthropic Console account that pays per use."
                .into(),
        ),
        (Payment::Plan, Payment::ApiKey) => Some(format!(
            "Claude Code would pay with {detail}, not your Claude plan. Sign in with your Claude account to use the plan."
        )),
        (Payment::ApiKey, Payment::Plan) => Some(format!(
            "Claude Code found no API key, so it would use {detail}. Sign in with an Anthropic Console account to pay per use."
        )),
        _ => None,
    };
    account
}

impl ClaudeCode {
    pub fn account(&self, payment: Payment) -> Account {
        let Ok(program) = self.locate() else {
            return Account {
                problem: Some("Claude Code is not on this Mac, or the window cannot find it. Install it, then check again.".into()),
                ..Account::default()
            };
        };
        let mut command = paths::light_command(&program);
        apply_payment(&mut command, payment);
        command.args(["auth", "status", "--json"]);
        let answer =
            paths::run_to_end(command, "", Duration::from_secs(20)).and_then(|(_, out, err)| {
                serde_json::from_str(out.trim()).map_err(|_| {
                    let said = err.lines().rfind(|line| !line.trim().is_empty());
                    clip(said.unwrap_or("it gave no answer"), 200)
                })
            });
        match answer {
            Ok(status) => read_account(&status, payment),
            Err(why) => Account {
                installed: true,
                problem: Some(format!(
                    "Claude Code could not say whether you are signed in ({why}). It may be too old: update it, then check again."
                )),
                ..Account::default()
            },
        }
    }

    pub fn sign_in(&self, payment: Payment) -> AgentResult<()> {
        let program = self.locate()?;
        let mut command = paths::light_command(&program);
        apply_payment(&mut command, payment);
        let kind = match payment {
            Payment::Plan => "--claudeai",
            Payment::ApiKey => "--console",
        };
        let mut child = command
            .args(["auth", "login", kind])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                AgentError(format!(
                    "The window could not start Claude Code's sign-in: {e}."
                ))
            })?;
        thread::spawn(move || wait_or_kill(&mut child, SIGN_IN_LIMIT));
        Ok(())
    }
}
