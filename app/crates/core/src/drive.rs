use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde_json::{Value, json};

const DRIVE_ENV: &str = "MAGNESIUM_APP_DRIVE";
const PERF_ENV: &str = "MAGNESIUM_APP_PERF";
pub const SELFTEST_ENV: &str = "MAGNESIUM_APP_SELFTEST";
pub const CLOCK_ENV: &str = "MAGNESIUM_TEST_CLOCK";
const CLOCK_FLOOR_MS: u64 = 300;

static STARTED_MS: OnceLock<i64> = OnceLock::new();
static CLOCK: OnceLock<f64> = OnceLock::new();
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

fn clock_from(env: impl Fn(&str) -> Option<OsString>) -> f64 {
    let set = |var: &str| env(var).is_some_and(|value| !value.is_empty());
    if !set(DRIVE_ENV) && !set(SELFTEST_ENV) {
        return 1.0;
    }
    env(CLOCK_ENV)
        .and_then(|value| value.to_str()?.trim().parse::<f64>().ok())
        .filter(|factor| factor.is_finite() && *factor > 0.0 && *factor < 1.0)
        .unwrap_or(1.0)
}

pub fn clock() -> f64 {
    *CLOCK.get_or_init(|| clock_from(|var| std::env::var_os(var)))
}

fn scale_by(factor: f64, ms: u64) -> u64 {
    if factor >= 1.0 {
        return ms;
    }
    ms.min(((ms as f64 * factor).round() as u64).max(CLOCK_FLOOR_MS))
}

pub fn scaled_ms(ms: u64) -> u64 {
    scale_by(clock(), ms)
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
    clock: f64,
}

pub fn config() -> Config {
    Config {
        drive: dir().is_some(),
        perf: perf_file().is_some(),
        started_ms: STARTED_MS.get().copied().unwrap_or(0),
        clock: clock(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(var, value)| (var.to_string(), OsString::from(value)))
            .collect();
        move |var| {
            pairs
                .iter()
                .find(|(name, _)| name == var)
                .map(|(_, value)| value.clone())
        }
    }

    #[test]
    fn a_normal_launch_ignores_the_test_clock() {
        assert_eq!(clock_from(env(&[(CLOCK_ENV, "0.2")])), 1.0);
        assert_eq!(
            clock_from(env(&[
                (CLOCK_ENV, "0.2"),
                (DRIVE_ENV, ""),
                (SELFTEST_ENV, "")
            ])),
            1.0
        );
        assert_eq!(
            clock_from(env(&[(CLOCK_ENV, "0.2"), (PERF_ENV, "/tmp/perf.json")])),
            1.0
        );
        assert_eq!(
            scale_by(clock_from(env(&[(CLOCK_ENV, "0.2")])), 20_000),
            20_000
        );
    }

    #[test]
    fn the_harness_honours_the_test_clock() {
        assert_eq!(
            clock_from(env(&[(CLOCK_ENV, "0.2"), (DRIVE_ENV, "/tmp/drive")])),
            0.2
        );
        assert_eq!(
            clock_from(env(&[
                (CLOCK_ENV, "0.2"),
                (SELFTEST_ENV, "/tmp/report.json")
            ])),
            0.2
        );
        assert_eq!(clock_from(env(&[(DRIVE_ENV, "/tmp/drive")])), 1.0);
        for odd in ["", "0", "-1", "2", "fast", "NaN", "inf"] {
            assert_eq!(
                clock_from(env(&[(CLOCK_ENV, odd), (DRIVE_ENV, "/tmp/drive")])),
                1.0,
                "{odd}"
            );
        }
    }

    #[test]
    fn a_scaled_timer_keeps_its_floor() {
        assert_eq!(scale_by(0.2, 20_000), 4_000);
        assert_eq!(scale_by(0.2, 1_000), 300);
        assert_eq!(scale_by(0.2, 200), 200);
        assert_eq!(scale_by(0.2, 0), 0);
        assert_eq!(scale_by(1.0, 2_000), 2_000);
    }
}
