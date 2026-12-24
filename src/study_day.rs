use std::ffi::OsString;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, TimeZone};

pub(crate) const DEFAULT_ROLLOVER_HOUR: u8 = 4;
pub(crate) const LATEST_ROLLOVER_HOUR: u8 = 12;
pub(crate) const PASS_GAP_MS: i64 = 6 * 60 * 60 * 1000;
pub(crate) const SITTING_GAP_MS: i64 = 3 * 60 * 60 * 1000;

const AHEAD_ENV: &str = "MAGNESIUM_TEST_AHEAD";

fn ahead_ms() -> i64 {
    static FILE: OnceLock<Option<OsString>> = OnceLock::new();
    FILE.get_or_init(|| std::env::var_os(AHEAD_ENV))
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

pub(crate) fn now() -> DateTime<Local> {
    Local::now() + Duration::milliseconds(ahead_ms())
}

pub(crate) fn now_ms() -> i64 {
    now().timestamp_millis()
}

pub(crate) fn local_day(ms: i64) -> NaiveDate {
    StudyDay::at(ms).date()
}

static CURRENT: AtomicU8 = AtomicU8::new(DEFAULT_ROLLOVER_HOUR);

#[cfg(test)]
thread_local! {
    static HERE: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rollover(u8);

impl Default for Rollover {
    fn default() -> Self {
        Self(DEFAULT_ROLLOVER_HOUR)
    }
}

impl Rollover {
    pub(crate) fn new(hour: i64) -> Option<Self> {
        u8::try_from(hour)
            .ok()
            .filter(|hour| *hour <= LATEST_ROLLOVER_HOUR)
            .map(Self)
    }

    pub(crate) const fn hour(self) -> u8 {
        self.0
    }

    pub(crate) fn current() -> Self {
        #[cfg(test)]
        if let Some(hour) = HERE.with(std::cell::Cell::get) {
            return Self(hour);
        }
        Self(CURRENT.load(Ordering::Relaxed))
    }

    pub(crate) fn make_current(self) {
        #[cfg(test)]
        HERE.with(|here| here.set(Some(self.0)));
        #[cfg(not(test))]
        CURRENT.store(self.0, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StudyDay(NaiveDate);

impl StudyDay {
    pub(crate) fn of(ms: i64, rollover: Rollover) -> Self {
        Self(
            Local
                .timestamp_millis_opt(ms)
                .single()
                .map_or(NaiveDate::MIN, |time| {
                    (time.naive_local() - Duration::hours(i64::from(rollover.0))).date()
                }),
        )
    }

    pub(crate) fn at(ms: i64) -> Self {
        Self::of(ms, Rollover::current())
    }

    pub(crate) const fn date(self) -> NaiveDate {
        self.0
    }

    pub(crate) fn next(self) -> Self {
        Self(self.0.succ_opt().unwrap_or(self.0))
    }

    pub(crate) fn begins_ms(self, rollover: Rollover) -> Option<i64> {
        let time = NaiveTime::from_hms_opt(u32::from(rollover.0), 0, 0)?;
        Local
            .from_local_datetime(&self.0.and_time(time))
            .earliest()
            .map(|at| at.timestamp_millis())
    }
}

impl std::fmt::Display for StudyDay {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassWait {
    Open,
    SameDay { shown_ms: i64 },
    TooSoon { shown_ms: i64 },
}

impl PassWait {
    pub(crate) const fn is_open(self) -> bool {
        matches!(self, Self::Open)
    }
}

pub(crate) fn earliest_pass_ms(last_exposure_ms: i64, rollover: Rollover) -> i64 {
    let rested = last_exposure_ms.saturating_add(PASS_GAP_MS);
    StudyDay::of(last_exposure_ms, rollover)
        .next()
        .begins_ms(rollover)
        .map_or(rested, |begins| begins.max(rested))
}

pub(crate) fn pass_wait(
    last_exposure_ms: Option<i64>,
    answer_ms: i64,
    rollover: Rollover,
) -> PassWait {
    let Some(shown_ms) = last_exposure_ms else {
        return PassWait::Open;
    };
    if StudyDay::of(answer_ms, rollover) <= StudyDay::of(shown_ms, rollover) {
        PassWait::SameDay { shown_ms }
    } else if answer_ms.saturating_sub(shown_ms) < PASS_GAP_MS {
        PassWait::TooSoon { shown_ms }
    } else {
        PassWait::Open
    }
}

pub(crate) fn pass_eligible(
    last_exposure_ms: Option<i64>,
    answer_ms: i64,
    rollover: Rollover,
) -> bool {
    pass_wait(last_exposure_ms, answer_ms, rollover).is_open()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> i64 {
        Local
            .with_ymd_and_hms(2026, 3, day, hour, minute, 0)
            .single()
            .expect("an unambiguous local time")
            .timestamp_millis()
    }

    #[test]
    fn a_study_day_begins_at_the_rollover_hour() {
        let date = |ms, hour| {
            let day = StudyDay::of(ms, Rollover::new(hour).unwrap()).date();
            chrono::Datelike::day(&day)
        };
        assert_eq!((date(at(11, 3, 59), 4), date(at(11, 4, 0), 4)), (10, 11));
        assert_eq!((date(at(10, 23, 59), 0), date(at(11, 0, 5), 0)), (10, 11));
        assert!(Rollover::new(12).is_some());
        assert!(Rollover::new(-1).is_none() && Rollover::new(13).is_none());
    }

    #[test]
    fn a_pass_needs_a_new_study_day_and_six_hours_since_the_answer_was_shown() {
        let four = Rollover::default();
        for (shown_ms, answer_ms, wait) in [
            (at(10, 23, 55), at(11, 0, 5), "same day"),
            (at(11, 9, 0), at(11, 22, 0), "same day"),
            (at(11, 1, 30), at(11, 4, 30), "too soon"),
            (at(11, 1, 30), at(11, 7, 30), "open"),
            (at(10, 23, 55), at(11, 8, 0), "open"),
        ] {
            let expected = match wait {
                "same day" => PassWait::SameDay { shown_ms },
                "too soon" => PassWait::TooSoon { shown_ms },
                _ => PassWait::Open,
            };
            assert_eq!(pass_wait(Some(shown_ms), answer_ms, four), expected);
            let earliest = earliest_pass_ms(shown_ms, four);
            assert_eq!(answer_ms >= earliest, expected.is_open());
        }
        assert!(pass_eligible(None, at(11, 0, 5), four));
    }
}
