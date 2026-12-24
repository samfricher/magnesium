use chrono::{DateTime, Days, Local, NaiveDateTime, TimeDelta, TimeZone};

pub fn study_day_of(ms: i64) -> chrono::NaiveDate {
    let local = Local
        .timestamp_millis_opt(ms)
        .single()
        .expect("a stored time is one instant");
    (local.naive_local() - TimeDelta::hours(4)).date()
}

pub fn study_days_ago(days: u64) -> i64 {
    days_earlier(Local::now().timestamp_millis(), days)
}

pub fn days_earlier(ms: i64, days: u64) -> i64 {
    let local = Local
        .timestamp_millis_opt(ms)
        .single()
        .expect("a stored time is one instant");
    let wall = local
        .naive_local()
        .checked_sub_days(Days::new(days))
        .expect("a date in range");
    at_wall(wall).timestamp_millis()
}

fn at_wall(wall: NaiveDateTime) -> DateTime<Local> {
    (0..=120)
        .find_map(|minutes| {
            let later = wall + TimeDelta::minutes(minutes);
            Local.from_local_datetime(&later).earliest()
        })
        .expect("no gap is longer than two hours")
}
