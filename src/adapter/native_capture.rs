use crate::{
    learner::{HostContext, RawEvent},
    workspace::Workspace,
};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
const DOMAIN: &[u8] = b"magnesium/native-initial-capture/v2\0";
pub(crate) const TTL_MS: i64 = 30 * 60 * 1000;
const TAG_BYTES: usize = 16;
const MAX_MARKERS: usize = 128;
const DIRECTORY: &str = "cache/native-capture";
type Signature = Hmac<Sha256>;
fn failure() -> String {
    "invalid_native_capture: use the current unexpired native ticket and exact learner text, or explicit model-reported fallback. Copy the whole ticket character for character from this conversation's latest Magnesium prompt notice; it is long hexadecimal, so do not retype or shorten it".into()
}
fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn workspace_digest(workspace: &Workspace) -> Result<[u8; 32], String> {
    let root = fs::canonicalize(workspace.root()).map_err(|e| e.to_string())?;
    Ok(digest(
        &serde_json::to_vec(&(
            workspace.id().map_err(|e| e.to_string())?,
            crate::workspace::native_path_key(&root),
        ))
        .map_err(|e| e.to_string())?,
    ))
}
fn host_digest(host: &HostContext) -> [u8; 32] {
    digest(
        &serde_json::to_vec(&[&host.host_kind, &host.host_thread_id])
            .expect("serialize native identity"),
    )
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if text.len() != TAG_BYTES * 2
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(failure());
    }
    text.as_bytes()
        .chunks_exact(2)
        .map(|p| {
            u8::from_str_radix(std::str::from_utf8(p).map_err(|_| failure())?, 16)
                .map_err(|_| failure())
        })
        .collect()
}
fn directory(workspace: &Workspace) -> Result<PathBuf, String> {
    workspace
        .private_dir(Path::new(DIRECTORY))
        .map_err(|e| e.to_string())
}
fn read_exact_file(path: &Path, workspace: &Workspace, size: usize) -> Result<Vec<u8>, String> {
    crate::workspace::reject_symlink_components(path, workspace.control())
        .map_err(|e| e.to_string())?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.file_type().is_file() || meta.len() != size as u64 {
        return Err("invalid native capture metadata".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.file_name().is_some_and(|name| name == "signing-key")
            && meta.permissions().mode() & 0o077 != 0
        {
            return Err("native capture key must be owner-private".into());
        }
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(size as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() != size {
        return Err("invalid native capture metadata".into());
    }
    Ok(bytes)
}
fn lock(workspace: &Workspace, dir: &Path) -> Result<fs::File, String> {
    let path = dir.join("metadata.lock");
    crate::workspace::reject_symlink_components(&path, workspace.control())
        .map_err(|e| e.to_string())?;
    let file = crate::workspace::open_private_lock(&path).map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(error) => {
                let e: std::io::Error = error.into();
                if e.kind() != std::io::ErrorKind::WouldBlock
                    || std::time::Instant::now() >= deadline
                {
                    return Err("native capture metadata busy".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}
pub(crate) fn initialize(workspace: &Workspace) -> Result<(), String> {
    let dir = directory(workspace)?;
    let _guard = lock(workspace, &dir)?;
    let path = dir.join("signing-key");
    crate::workspace::reject_symlink_components(&path, workspace.control())
        .map_err(|e| e.to_string())?;
    if path.try_exists().map_err(|e| e.to_string())? {
        read_exact_file(&path, workspace, 32)?;
        return Ok(());
    }
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).map_err(|e| e.to_string())?;
    crate::workspace::write_private_atomic(&path, &key).map_err(|e| e.to_string())
}
fn key(workspace: &Workspace) -> Result<Vec<u8>, String> {
    read_exact_file(
        &workspace.control().join(DIRECTORY).join("signing-key"),
        workspace,
        32,
    )
}
fn marker_path(dir: &Path, host: &HostContext) -> PathBuf {
    dir.join(format!("{}.turn", hex(&host_digest(host))))
}
fn time(bytes: &[u8]) -> i64 {
    i64::from_be_bytes(bytes.try_into().expect("fixed ticket timestamp"))
}
fn prune(workspace: &Workspace, dir: &Path, now: i64) -> Result<usize, String> {
    let mut live = 0;
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.len() != 69
            || !name.ends_with(".turn")
            || !name.as_bytes()[..64]
                .iter()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        {
            continue;
        }
        let path = entry.path();
        let metadata = read_exact_file(&path, workspace, 48)?;
        if time(&metadata[40..48]) < now {
            fs::remove_file(path).map_err(|e| e.to_string())?
        } else {
            live += 1
        }
    }
    Ok(live)
}
pub(crate) fn event_key(native_turn: &str) -> String {
    format!("native:{}", hex(&digest(native_turn.as_bytes())))
}
pub(crate) fn invalidate(workspace: &Workspace, host: &HostContext) -> Result<(), String> {
    let dir = directory(workspace)?;
    let _guard = lock(workspace, &dir)?;
    let path = marker_path(&dir, host);
    crate::workspace::reject_symlink_components(&path, workspace.control())
        .map_err(|e| e.to_string())?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
pub(crate) fn learner_text<'a>(host: &HostContext, text: &'a str) -> Cow<'a, str> {
    if host.host_kind != "claude" {
        return Cow::Borrowed(text);
    }
    let text = window_block(text).map_or(text, |(words, _)| words);
    let text = without_talk_lead(text).unwrap_or(text);
    match without_paste_tags(text) {
        Cow::Borrowed(text) => Cow::Borrowed(without_magnesium_command(text)),
        Cow::Owned(text) => Cow::Owned(without_magnesium_command(&text).to_owned()),
    }
}
pub(crate) const WINDOW_SAYS: &str = "(Study window)";

pub(crate) fn said(host: &HostContext, text: &str) -> Option<crate::learner::WindowSaid> {
    (host.host_kind == "claude")
        .then(|| window_block(text))
        .flatten()
        .map(|(_, said)| said)
}

fn window_block(text: &str) -> Option<(&str, crate::learner::WindowSaid)> {
    let body = text.trim_end();
    let at = body.rfind(WINDOW_SAYS)?;
    let begins = body[..at].rfind('\n').map_or(0, |newline| newline + 1);
    if !body[begins..at].trim().is_empty() {
        return None;
    }
    let mut lines = body[at + WINDOW_SAYS.len()..].lines();
    if !lines.next().unwrap_or_default().trim().is_empty() {
        return None;
    }
    let mut said = crate::learner::WindowSaid::default();
    for line in lines.map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(word) = line.strip_prefix("Confidence: ") {
            said.confidence = Some(match word {
                "sure" => crate::learner::Confidence::Sure,
                "unsure" => crate::learner::Confidence::Unsure,
                "guess" => crate::learner::Confidence::Guess,
                _ => return None,
            });
        } else if let Some(word) = line.strip_prefix("Source: ") {
            said.source = Some(match word {
                "closed" => crate::learner::SourceSeen::Closed,
                "open" => crate::learner::SourceSeen::Open,
                "peeked" => crate::learner::SourceSeen::Peeked,
                _ => return None,
            });
        } else if let Some((answer, item)) = line
            .strip_prefix("Mark disputed: ")
            .and_then(|mark| mark.split_once(':'))
            .filter(|(answer, item)| !answer.trim().is_empty() && !item.trim().is_empty())
        {
            said.disputes.push(crate::learner::WindowDispute {
                answer: answer.trim().to_owned(),
                item: item.trim().to_owned(),
            });
        } else if let Some(expression) = line
            .strip_prefix("Expression: ")
            .map(str::trim)
            .filter(|expression| !expression.is_empty())
        {
            said.expression = Some(expression.to_owned());
        } else if !line.starts_with("Picture: ") {
            return None;
        }
    }
    Some((body[..begins].trim_end(), said))
}
pub(crate) const TALK_LEAD: &str = "(This is not an answer to the task, so please don't mark it.)";

pub(crate) fn from_claude_code(text: &str) -> bool {
    let text = text.trim();
    let Some(rest) = text.strip_prefix('<') else {
        return false;
    };
    let end = rest
        .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    let envelope = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.contains('-')
        && name.split('-').all(|part| !part.is_empty());
    envelope
        && after.starts_with(|c: char| c == '>' || c.is_whitespace())
        && text.len() > name.len() + 2
        && text.ends_with(&format!("</{name}>"))
}

fn without_talk_lead(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix(TALK_LEAD)?;
    let words = rest.trim_start_matches([' ', '\t']);
    let words = words
        .strip_prefix("\r\n")
        .or_else(|| words.strip_prefix('\n'))
        .or_else(|| words.is_empty().then_some(words))?;
    Some(trim_blank_lines(words))
}

pub(crate) fn intent(host: &HostContext, text: &str) -> Option<crate::learner::MessageIntent> {
    (host.host_kind == "claude" && without_talk_lead(text).is_some())
        .then_some(crate::learner::MessageIntent::Talk)
}
fn without_magnesium_command(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("/magnesium:") else {
        return text;
    };
    let name_end = rest
        .find(|c: char| !(c.is_ascii_lowercase() || c == '-'))
        .unwrap_or(rest.len());
    let (name, after) = rest.split_at(name_end);
    if name.is_empty() || !(after.is_empty() || after.starts_with(char::is_whitespace)) {
        return text;
    }
    let words = trim_blank_lines(after.trim_start_matches([' ', '\t']));
    if words.trim().is_empty() { text } else { words }
}
fn without_paste_tags(text: &str) -> Cow<'_, str> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut open: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut removed = vec![false; lines.len()];
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim();
        if let Some(id) = paste_tag_id(line, "<pasted_content id=\"") {
            open.entry(id).or_default().push(index);
        } else if let Some(id) = paste_tag_id(line, "</pasted_content id=\"")
            && let Some(start) = open.get_mut(id).and_then(Vec::pop)
        {
            removed[start] = true;
            removed[index] = true;
        }
    }
    if !removed.contains(&true) {
        return Cow::Borrowed(trim_blank_lines(text));
    }
    let kept: String = lines
        .iter()
        .zip(&removed)
        .filter(|(_, removed)| !**removed)
        .map(|(line, _)| *line)
        .collect();
    Cow::Owned(trim_blank_lines(&kept).to_owned())
}
fn trim_blank_lines(text: &str) -> &str {
    let text = text.trim_end();
    let blank = text.len() - text.trim_start().len();
    match text[..blank].rfind('\n') {
        Some(newline) => &text[newline + 1..],
        None => text,
    }
}
fn paste_tag_id<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let id = line.strip_prefix(prefix)?.strip_suffix("\">")?;
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then_some(id)
}
pub(crate) fn issue(
    workspace: &Workspace,
    host: &HostContext,
    native_turn: &str,
    text: &str,
    now: i64,
) -> Result<String, String> {
    let chosen = said(host, text);
    let text = learner_text(host, text);
    if host.host_kind == "tool_only" || now < 0 || text.len() > crate::learner::limits::EVENT_BYTES
    {
        return Err(failure());
    }
    initialize(workspace)?;
    let dir = directory(workspace)?;
    let _guard = lock(workspace, &dir)?;
    let path = marker_path(&dir, host);
    let count = prune(workspace, &dir, now)?;
    let turn = digest(native_turn.as_bytes());
    let expiry = now.checked_add(TTL_MS).ok_or_else(failure)?;
    let (issued, expires) = if path.try_exists().map_err(|e| e.to_string())? {
        let current = read_exact_file(&path, workspace, 48)?;
        if current[..32] == turn {
            (time(&current[32..40]), time(&current[40..48]))
        } else {
            (now, expiry)
        }
    } else {
        if count >= MAX_MARKERS {
            return Err("native capture cache full; use labeled model-reported fallback".into());
        }
        (now, expiry)
    };
    let mut marker = turn.to_vec();
    marker.extend(issued.to_be_bytes());
    marker.extend(expires.to_be_bytes());
    crate::workspace::write_private_atomic(&path, &marker).map_err(|e| e.to_string())?;
    let mac = signature(workspace, host, &marker, &text, chosen.as_ref())?;
    Ok(hex(&mac.finalize().into_bytes()[..TAG_BYTES]))
}
fn signature(
    workspace: &Workspace,
    host: &HostContext,
    marker: &[u8],
    text: &str,
    chosen: Option<&crate::learner::WindowSaid>,
) -> Result<Signature, String> {
    let mut mac = Signature::new_from_slice(&key(workspace)?).map_err(|_| failure())?;
    mac.update(DOMAIN);
    mac.update(&workspace_digest(workspace)?);
    mac.update(&host_digest(host));
    mac.update(marker);
    mac.update(&digest(text.as_bytes()));
    if let Some(chosen) = chosen {
        let chosen = serde_json::to_vec(chosen).map_err(|_| failure())?;
        mac.update(&digest(&chosen));
    }
    Ok(mac)
}
pub(crate) fn verify(
    workspace: &Workspace,
    host: &HostContext,
    ticket: &str,
    text: &str,
    now: i64,
) -> Result<RawEvent, String> {
    let raw = text;
    let chosen = said(host, raw);
    let text = learner_text(host, text);
    if host.host_kind == "tool_only" || text.len() > crate::learner::limits::EVENT_BYTES {
        return Err(failure());
    }
    let tag = unhex(ticket)?;
    let marker = read_exact_file(
        &marker_path(&workspace.control().join(DIRECTORY), host),
        workspace,
        48,
    )
    .map_err(|_| failure())?;
    let (issued, expires) = (time(&marker[32..40]), time(&marker[40..48]));
    if issued > now || expires < now || expires.checked_sub(issued) != Some(TTL_MS) {
        return Err(failure());
    }
    signature(workspace, host, &marker, &text, chosen.as_ref())?
        .verify_truncated_left(&tag)
        .map_err(|_| failure())?;
    Ok(RawEvent {
        external_event_key: format!("native:{}", hex(&marker[..32])),
        speaker: crate::learner::Speaker::Learner,
        kind: "message".into(),
        text: text.into_owned(),
        metadata: Some(crate::learner::EventMetadata {
            intent: intent(host, raw),
            said: chosen,
            ..Default::default()
        }),
        occurred_at_ms: None,
    })
}
#[cfg(test)]
mod tests;
