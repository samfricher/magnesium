use chrono::{Datelike, NaiveDate, NaiveTime, Weekday, WeekdaySet};

const DAY_NAMES: [(&str, Weekday); 7] = [
    ("monday", Weekday::Mon),
    ("tuesday", Weekday::Tue),
    ("wednesday", Weekday::Wed),
    ("thursday", Weekday::Thu),
    ("friday", Weekday::Fri),
    ("saturday", Weekday::Sat),
    ("sunday", Weekday::Sun),
];

const NOT_A_SESSION: &str = "the line is not a session (\"If it is <days> at HH:MM, then I ...\"), a backup (\"If I miss ...\") or \"none planned\"";
const NO_THEN: &str = "the line has no \", then I ...\" after the days and start time";
const BAD_DAYS: &str =
    "the days are not day names, a range such as Monday to Friday, a list, weekdays or the weekend";
const BAD_TIME: &str = "the start time is not a 24-hour HH:MM such as 08:00";

#[derive(Default)]
pub(super) struct PlannedSessions<'a> {
    pub(super) today: Vec<String>,
    pub(super) unreadable: Vec<(&'a str, &'static str)>,
}

pub(super) fn read(lines: &[String], today: NaiveDate) -> PlannedSessions<'_> {
    let mut found = PlannedSessions::default();
    for text in lines {
        let line = text
            .replace(['*', '_'], "")
            .replace(['–', '—'], "-")
            .to_lowercase();
        let line = line.trim().trim_start_matches('-').trim_start();
        if line.trim_end_matches('.') == "none planned" || line.starts_with("if i miss") {
            continue;
        }
        match planned_session(line) {
            Ok((days, start)) if days.contains(today.weekday()) => {
                found.today.push(start.format("%H:%M").to_string());
            }
            Ok(_) => {}
            Err(reason) => found.unreadable.push((text, reason)),
        }
    }
    found.today.sort();
    found.today.dedup();
    found
}

fn planned_session(line: &str) -> Result<(WeekdaySet, NaiveTime), &'static str> {
    let cue = ["if it is ", "if it's ", "if it\u{2019}s "]
        .iter()
        .find_map(|start| line.strip_prefix(start))
        .ok_or(NOT_A_SESSION)?;
    let (cue, _) = cue.split_once(" then ").ok_or(NO_THEN)?;
    let cue = cue.trim_end_matches(',');
    let (days, time) = match cue.rsplit_once(" at ") {
        Some((days, time)) => (day_set(days).ok_or(BAD_DAYS)?, time),
        None => (WeekdaySet::ALL, cue),
    };
    Ok((days, start_time(time.trim()).ok_or(BAD_TIME)?))
}

fn start_time(text: &str) -> Option<NaiveTime> {
    match text.split_once(" to ").or_else(|| text.split_once('-')) {
        Some((start, end)) => clock(end.trim()).and(clock(start.trim())),
        None => clock(text),
    }
}

fn clock(text: &str) -> Option<NaiveTime> {
    let (hour, minute) = text.split_once(':')?;
    let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if hour.len() > 2 || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
}

fn day_set(phrase: &str) -> Option<WeekdaySet> {
    let phrase = phrase.replace(" and ", ",").replace(" or ", ",");
    let mut days = WeekdaySet::EMPTY;
    for item in phrase.split([',', '/', '&']).map(str::trim) {
        let item = item
            .strip_prefix("every ")
            .or_else(|| item.strip_prefix("each "))
            .unwrap_or(item);
        days = days.union(match item {
            "" => WeekdaySet::EMPTY,
            "day" | "any day" | "daily" | "everyday" => WeekdaySet::ALL,
            "weekday" | "weekdays" | "a weekday" => day_range(Weekday::Mon, Weekday::Fri),
            "weekend" | "weekends" | "the weekend" => day_range(Weekday::Sat, Weekday::Sun),
            _ => match [" to ", " through ", "-"]
                .iter()
                .find_map(|between| item.split_once(between))
            {
                Some((first, last)) => day_range(weekday(first.trim())?, weekday(last.trim())?),
                None => WeekdaySet::single(weekday(item)?),
            },
        });
    }
    (!days.is_empty()).then_some(days)
}

fn weekday(word: &str) -> Option<Weekday> {
    let named = |word: &str| {
        DAY_NAMES
            .iter()
            .find(|(name, _)| word.len() >= 3 && name.starts_with(word))
            .map(|(_, day)| *day)
    };
    named(word).or_else(|| named(word.strip_suffix('s')?))
}

fn day_range(first: Weekday, last: Weekday) -> WeekdaySet {
    std::iter::successors(Some(first), |day| (*day != last).then(|| day.succ())).collect()
}
