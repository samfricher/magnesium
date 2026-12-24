use std::path::Path;

use toml_edit::{DocumentMut, Item};

use super::{os_random_hex, reject_symlink_components, write_private_atomic};
use crate::study_day::{LATEST_ROLLOVER_HOUR, Rollover, now_ms};

const MAX_WORKSPACE_ID_BYTES: usize = 128;

pub(super) struct Config {
    pub(super) workspace_id: String,
    pub(super) rollover: Rollover,
}

pub(super) fn load(path: &Path) -> Result<Config, String> {
    reject_symlink_components(path, path.parent().unwrap_or(path))
        .and_then(|()| std::fs::read_to_string(path))
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
        .and_then(|text| {
            parse(&text).map_err(|problem| {
                format!("invalid Magnesium config {}: {problem}", path.display())
            })
        })
}

fn parse(text: &str) -> Result<Config, String> {
    let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
        let place = error
            .span()
            .map(|at| format!(" at byte {}..{}", at.start, at.end));
        format!(
            "invalid TOML{}: {}",
            place.unwrap_or_default(),
            error.message()
        )
    })?;
    let workspace_id = document
        .get("workspace_id")
        .and_then(Item::as_str)
        .ok_or("required string `workspace_id` is missing")?;
    if workspace_id.is_empty()
        || workspace_id.len() > MAX_WORKSPACE_ID_BYTES
        || !workspace_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("workspace ID must contain 1-128 ASCII letters, digits, '-' or '_'".into());
    }
    let rollover = match document.get("rollover_hour") {
        None => Rollover::default(),
        Some(hour) => hour.as_integer().and_then(Rollover::new).ok_or_else(|| {
            format!(
                "`rollover_hour` is the hour a study day begins, from 0 to {LATEST_ROLLOVER_HOUR}"
            )
        })?,
    };
    Ok(Config {
        workspace_id: workspace_id.to_owned(),
        rollover,
    })
}

pub(super) fn create(path: &Path) -> std::io::Result<()> {
    let id = format!("ws_{:016x}{}", now_ms(), os_random_hex(16)?);
    write_private_atomic(path, format!("workspace_id = \"{id}\"\n").as_bytes())
}
