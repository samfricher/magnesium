use chrono::{Days, Local, LocalResult, NaiveDateTime, TimeDelta, TimeZone};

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

fn at_wall(wall: NaiveDateTime) -> chrono::DateTime<Local> {
    match Local.from_local_datetime(&wall) {
        LocalResult::Single(time) => time,
        LocalResult::Ambiguous(first, _) => first,
        LocalResult::None => {
            let mut later = wall;
            loop {
                later += TimeDelta::minutes(1);
                if let Some(time) = Local.from_local_datetime(&later).earliest() {
                    break time;
                }
                assert!(later - wall <= TimeDelta::hours(2), "no gap is this long");
            }
        }
    }
}
