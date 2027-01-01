use chrono::{Local, TimeDelta, TimeZone};

pub(crate) fn study_day_of(ms: i64) -> chrono::NaiveDate {
    let local = Local
        .timestamp_millis_opt(ms)
        .single()
        .expect("a stored time is one instant");
    (local.naive_local() - TimeDelta::hours(4)).date()
}
