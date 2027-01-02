use chrono::{DateTime, Duration, Local};

pub const AHEAD_ENV: &str = "MAGNESIUM_TEST_AHEAD";

fn ahead() -> i64 {
    std::env::var_os(AHEAD_ENV)
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

pub fn now() -> DateTime<Local> {
    Local::now() + Duration::milliseconds(ahead())
}

pub fn now_ms() -> i64 {
    now().timestamp_millis()
}

pub fn minute(ms: i64) -> String {
    let at = DateTime::from_timestamp_millis(ms).unwrap_or_default();
    let at = at.with_timezone(&Local);
    at.format("%Y-%m-%d %H:%M").to_string()
}
