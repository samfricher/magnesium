use chrono::NaiveDate;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Miss {
    pub(crate) day: NaiveDate,
    pub(crate) label: String,
    pub(crate) mark: String,
    pub(crate) paper: Option<String>,
}

fn short_day(day: NaiveDate) -> String {
    day.format("%a %-d %b").to_string()
}

fn miss_words(miss: &Miss) -> String {
    let day = short_day(miss.day);
    let label = miss.label.split_whitespace().collect::<Vec<_>>().join(" ");
    let paper = miss.paper.as_deref().map(str::trim);
    match (paper, miss.mark.as_str()) {
        (Some(paper), _) => format!("Lost marks on {paper}, {day}: {label}."),
        (None, "partly") => format!("Partly right on {day}: {label}."),
        _ => format!("Not right on {day}: {label}."),
    }
}

fn held_words(days: i64) -> String {
    if days == 1 {
        "It held through the day since you last answered it.".to_owned()
    } else {
        format!("It held through the {days} days since you last answered it.")
    }
}

pub(crate) fn receipt(miss: Option<&Miss>, days: Option<i64>) -> String {
    let said = [miss.map(miss_words), days.map(held_words)];
    said.into_iter().flatten().collect::<Vec<_>>().join(" ")
}
