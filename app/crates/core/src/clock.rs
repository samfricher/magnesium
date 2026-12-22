use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Duration, Local};

pub const AHEAD_ENV: &str = "MAGNESIUM_TEST_AHEAD";

fn file() -> Option<&'static Path> {
    static FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
    FILE.get_or_init(|| {
        crate::drive::dir()?;
        std::env::var_os(AHEAD_ENV)
            .filter(|named| !named.is_empty())
            .map(PathBuf::from)
    })
    .as_deref()
}

fn ahead_in(file: Option<&Path>) -> i64 {
    file.and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

pub fn now() -> DateTime<Local> {
    Local::now() + Duration::milliseconds(ahead_in(file()))
}

pub fn now_ms() -> i64 {
    now().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_unreadable_file_leaves_the_time_alone() {
        let dir = tempfile::tempdir().expect("a folder");
        let file = dir.path().join("ahead");
        assert_eq!(ahead_in(None), 0);
        assert_eq!(ahead_in(Some(&file)), 0);
        std::fs::write(&file, "soon").expect("a file");
        assert_eq!(ahead_in(Some(&file)), 0);
        std::fs::write(&file, "86400000\n").expect("a file");
        assert_eq!(ahead_in(Some(&file)), 86_400_000);
    }

    #[test]
    fn a_normal_launch_reads_no_file() {
        assert!(file().is_none());
    }
}
