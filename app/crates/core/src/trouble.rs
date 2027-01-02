use std::path::Path;

use chrono::{DateTime, Local};

use crate::account::key_words;
use crate::agent::{NoticeKind, Payment, Permissions, clip};
use crate::asks::{inside, own_tool};
use crate::models::{self, ModelOption, Running};
use crate::store::Settings;
use crate::stream::{Call, Ended, Init, RateLimit};

pub(crate) type Notice = (NoticeKind, String);

pub(crate) const SIGN_IN: &str =
    "Your provider is signed out. Sign in, then send your message again.";
const BILLING: &str = "Your provider reports a billing problem on your account. Fix it in a terminal or on the web, then send your message again.";

pub(crate) fn plugin_missing(init: &Init) -> bool {
    init.plugins.iter().all(|plugin| plugin.name != "magnesium")
}

pub(crate) fn at_start(init: &Init, settings: &Settings) -> Vec<Notice> {
    let mut notices = Vec::new();
    let source = init
        .key_source
        .as_deref()
        .filter(|source| *source != "none");
    if settings.payment.unwrap_or_default() == Payment::Plan && source.is_some() {
        notices.push((NoticeKind::SignIn, format!("This lesson is paid with {}, not your Claude plan. To use the plan, sign in with your Claude account.", key_words(source))));
    }
    if settings.permissions == Permissions::Auto && init.permission_mode.as_deref() != Some("auto")
    {
        notices.push((NoticeKind::Other, "Claude Code's auto mode is not available for this lesson, so you are asked before the tutor uses a tool.".into()));
    }
    notices
}

pub(crate) fn problems(init: &Init) -> Vec<String> {
    let mut problems = Vec::new();
    if plugin_missing(init) {
        problems.push("The Magnesium plugin did not load, so this would be a plain chat with no teaching rules. In a terminal, in this folder, run: magnesium init".to_owned());
        let errors = init.plugin_errors.iter();
        let ours = errors.filter(|error| error.to_string().contains("magnesium"));
        problems.extend(ours.map(|error| {
            let message = error["message"].as_str().unwrap_or("it failed to load");
            format!("The Magnesium plugin reported: {}", clip(message, 200))
        }));
    }
    let mut servers = init.mcp_servers.iter();
    let server = servers.find(|server| server.name == "plugin:magnesium:magnesium");
    let trouble = match server.map(|server| server.status.as_deref().unwrap_or("silent")) {
        Some("connected" | "pending") => return problems,
        None if plugin_missing(init) => return problems,
        Some(status) => format!("is {status}"),
        None => "did not start".to_owned(),
    };
    problems.push(format!("Magnesium's tool server {trouble}, so the tutor cannot read or save your record. In a terminal, run: magnesium info"));
    problems
}

pub(crate) fn hook_failed(stderr: &str) -> Notice {
    let why = stderr.lines().find(|line| !line.trim().is_empty());
    let why = clip(why.unwrap_or("it gave no reason"), 160);
    (
        NoticeKind::Other,
        format!(
            "A session-start hook failed ({why}). If it is Magnesium's, the tutor has lost its rules. In a terminal, run: magnesium info"
        ),
    )
}

fn about_the_account(code: &str) -> Option<Notice> {
    let text = match code {
        "authentication_failed" | "verification_required" | "oauth_org_not_allowed" => SIGN_IN,
        "billing_error" | "account_on_hold" => BILLING,
        _ => return None,
    };
    Some((NoticeKind::SignIn, text.into()))
}

pub(crate) fn retrying(error: Option<&str>, attempt: u32) -> Notice {
    let code = error.unwrap_or_default();
    about_the_account(code).unwrap_or_else(|| match code {
        "rate_limit" => (
            NoticeKind::UsageLimit,
            "Claude Code is at a usage limit and is waiting to try again.".into(),
        ),
        _ => (
            NoticeKind::Retry,
            format!("The connection dropped. Trying again, attempt {attempt}."),
        ),
    })
}

pub(crate) fn at_a_limit(limit: &RateLimit) -> Option<Notice> {
    let overage = limit.overage_status.as_deref().unwrap_or_default();
    if limit.status.as_deref() != Some("rejected") || overage.starts_with("allowed") {
        return None;
    }
    let resets = limit
        .resets_at
        .and_then(|at| DateTime::from_timestamp(at, 0));
    let resets = resets.map(|at| {
        at.with_timezone(&Local)
            .format(" It resets at %H:%M on %a %-d %b.")
            .to_string()
    });
    let resets = resets.unwrap_or_default();
    Some((
        NoticeKind::UsageLimit,
        format!("You reached your Claude usage limit.{resets}"),
    ))
}

pub(crate) fn unopened(on: &Running, models: &[ModelOption]) -> Notice {
    let unopened =
        "This lesson started without opening your record, so its answers may not be marked.";
    if let Some(effort) = &on.effort {
        let effort = if effort == "xhigh" {
            "extra high"
        } else {
            effort
        };
        return (
            NoticeKind::RecordUnopenedAtEffort,
            format!("{unopened} It ran at {effort} effort."),
        );
    }
    let id = on.model.as_deref().unwrap_or_default();
    let name = models::find(models, id).map_or(id, |row| &row.name);
    (
        NoticeKind::RecordUnopened,
        format!("{unopened} It ran on {name} at its usual effort."),
    )
}

fn mentions(text: &str, signs: &[&str]) -> bool {
    let text = text.to_ascii_lowercase();
    signs.iter().any(|sign| text.contains(sign))
}

pub(crate) fn signed_out(text: &str) -> bool {
    let signs = [
        "/login",
        "invalid api key",
        "not logged in",
        "sign in with chatgpt to use your subscription",
        "authentication_error",
        "oauth token",
        "failed to authenticate",
        "oauth session",
    ];
    mentions(text, &signs)
}

pub(crate) fn of_a_turn(
    ended: &Ended,
    code: &str,
    models: &[ModelOption],
) -> Result<Notice, String> {
    let said = ended.words();
    if ended.api_error_status == Some(401) || signed_out(&said) {
        return Ok((NoticeKind::SignIn, SIGN_IN.into()));
    }
    let limits = [
        "usage limit",
        "rate limit",
        "limit reached",
        "hit your limit",
        "credit balance",
    ];
    Ok(match code {
        _ if code == "rate_limit" || mentions(&said, &limits) => {
            (NoticeKind::UsageLimit, limit_words(&said))
        }
        "model_not_found" => (
            NoticeKind::ModelUnavailable,
            unavailable_words(&said, models),
        ),
        "overloaded" | "server_error" => (
            NoticeKind::Turn,
            "The tutor couldn’t answer just now. Send your message again in a moment.".into(),
        ),
        _ if ended.subtype == "error_max_turns" => {
            return Err(
                "The tutor ran out of steps for one reply. Send your message again.".into(),
            );
        }
        _ if said.is_empty() && about_the_account(code).is_none() => {
            return Err("The reply ended with an error. Send your message again.".into());
        }
        _ => return about_the_account(code).ok_or_else(|| clip(&said, 300)),
    })
}

fn unavailable_words(said: &str, models: &[ModelOption]) -> String {
    let id = said
        .split_once("model (")
        .and_then(|(_, rest)| rest.split_once(')'));
    let row = id.and_then(|(id, _)| models::find(models, id.trim()));
    let name = row.map_or("This session’s model", |row| &row.name);
    format!("{name} isn’t available to you. Pick another model, then send your message again.")
}

fn limit_words(said: &str) -> String {
    let next = if mentions(said, &["credit balance"]) {
        "Fix it in a terminal, then send your message again."
    } else if mentions(said, &["reset"]) {
        "Send your message again once it resets."
    } else {
        "Send your message again later."
    };
    let said = if said.is_empty() {
        "You reached your Claude usage limit."
    } else {
        said
    };
    let said = clip(said, 200);
    let stop = if said.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("{said}{stop} {next}")
}

pub(crate) fn doing(call: &Call, folder: &Path) -> Option<String> {
    let given = |name: &str| call.input[name].as_str().unwrap_or_default();
    let file = file_words(Path::new(given("file_path")), folder);
    let words = match (&*call.name, file) {
        ("Write" | "Edit", Some(name)) => return Some(format!("writing {name}")),
        ("Read", Some(name)) => return Some(format!("reading {name}")),
        ("Write" | "Edit", None) => "writing a file",
        ("Read", None) => "reading",
        ("Grep" | "Glob", _) => "looking through your files",
        ("WebSearch", _) => "searching the web",
        ("WebFetch", _) => "reading a web page",
        ("Bash", _) if given("command").contains("build.sh") => "building the papers",
        (tool, _) => {
            let words = own_tool(tool)?;
            return Some(words[..1].to_ascii_lowercase() + &words[1..]);
        }
    };
    Some(words.to_owned())
}

fn file_words(path: &Path, folder: &Path) -> Option<String> {
    let relative = inside(path, folder)?;
    let hidden = relative
        .iter()
        .any(|part| part.as_encoded_bytes().starts_with(b"."));
    let stem = relative.file_stem()?.to_string_lossy();
    let words = stem.split(|c: char| "-_.".contains(c) || c.is_whitespace());
    let words = words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!hidden && (1..=60).contains(&words.len())).then_some(words)
}
