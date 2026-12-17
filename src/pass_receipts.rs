use chrono::NaiveDate;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Miss {
    pub(crate) day: NaiveDate,
    pub(crate) label: String,
    pub(crate) mark: String,
    pub(crate) paper: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub(crate) miss: Option<Miss>,
    pub(crate) days: Option<i64>,
}

fn short_day(day: NaiveDate) -> String {
    day.format("%a %-d %b").to_string()
}

fn miss_words(miss: &Miss) -> String {
    let day = short_day(miss.day);
    let label = miss.label.split_whitespace().collect::<Vec<_>>().join(" ");
    let paper = miss
        .paper
        .as_deref()
        .map(str::trim)
        .filter(|paper| !paper.is_empty());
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

impl Receipt {
    pub(crate) fn text(&self) -> String {
        let mut said: Vec<String> = Vec::new();
        if let Some(miss) = &self.miss {
            said.push(miss_words(miss));
        }
        if let Some(days) = self.days {
            said.push(held_words(days));
        }
        said.join(" ")
    }
}

#[cfg(test)]
mod tests;
