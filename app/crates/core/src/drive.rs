use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde_json::{Value, json};

const DRIVE_ENV: &str = "MAGNESIUM_APP_DRIVE";
const PERF_ENV: &str = "MAGNESIUM_APP_PERF";

static STARTED_MS: OnceLock<i64> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0)
}

pub fn mark_start() {
    let _ = STARTED_MS.set(now_ms());
}

pub fn note(what: &str) {
    if perf_file().is_some() {
        let started = STARTED_MS.get().copied().unwrap_or_else(now_ms);
        eprintln!("[startup] {what}: {} ms", now_ms() - started);
    }
}

fn named(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn dir() -> Option<PathBuf> {
    named(DRIVE_ENV)
}

fn perf_file() -> Option<PathBuf> {
    named(PERF_ENV)
}

fn write_whole(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, text).map_err(|e| e.to_string())?;
    std::fs::rename(&partial, path).map_err(|e| e.to_string())
}

fn last_answered(dir: &Path) -> u64 {
    std::fs::read_dir(dir.join("out"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".json")?.parse::<u64>().ok()
        })
        .max()
        .unwrap_or(0)
}

#[derive(Serialize)]
pub struct Config {
    drive: bool,
    perf: bool,
    started_ms: i64,
}

pub fn config() -> Config {
    Config {
        drive: dir().is_some(),
        perf: perf_file().is_some(),
        started_ms: STARTED_MS.get().copied().unwrap_or(0),
    }
}

pub fn next() -> Option<Value> {
    let dir = dir()?;
    if NEXT.load(Ordering::SeqCst) == 0 {
        let _ = std::fs::create_dir_all(dir.join("in"));
        let _ = std::fs::create_dir_all(dir.join("out"));
        let _ = NEXT.compare_exchange(
            0,
            last_answered(&dir) + 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }
    let n = NEXT.load(Ordering::SeqCst);
    let text = std::fs::read_to_string(dir.join("in").join(format!("{n}.json"))).ok()?;
    let mut value: Value = serde_json::from_str(&text).ok()?;
    if !value.is_object() {
        value = json!({"op": value});
    }
    value["id"] = n.into();
    NEXT.store(n + 1, Ordering::SeqCst);
    Some(value)
}

pub fn done(id: u64, result: &Value) -> Result<(), String> {
    let Some(dir) = dir() else {
        return Ok(());
    };
    std::fs::create_dir_all(dir.join("out")).map_err(|e| e.to_string())?;
    write_whole(&dir.join("out").join(format!("{id}.json")), result)
}

pub fn write(name: &str, value: &Value) -> Result<(), String> {
    if name == "perf" {
        return match perf_file() {
            Some(file) => write_whole(&file, value),
            None => Ok(()),
        };
    }
    let plain = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    match dir() {
        Some(dir) if plain => write_whole(&dir.join(format!("{name}.json")), value),
        Some(_) => Err("not a plain name".into()),
        None => Ok(()),
    }
}
