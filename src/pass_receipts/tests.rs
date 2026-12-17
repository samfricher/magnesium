use chrono::NaiveDate;

use super::{Miss, Receipt};

fn receipt(miss: Option<(&str, &str, Option<&str>)>, days: Option<i64>) -> String {
    Receipt {
        miss: miss.map(|(day, mark, paper)| Miss {
            day: NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap(),
            label: "sign of  b".into(),
            mark: mark.into(),
            paper: paper.map(str::to_owned),
        }),
        days,
    }
    .text()
}

#[test]
fn a_pass_after_a_miss_names_the_miss_and_the_days_since_the_last_answer() {
    assert_eq!(
        receipt(Some(("2026-11-10", "wrong", None)), Some(4)),
        "Not right on Tue 10 Nov: sign of b. It held through the 4 days since you last answered it."
    );
    assert_eq!(
        receipt(Some(("2026-11-05", "partly", None)), Some(1)),
        "Partly right on Thu 5 Nov: sign of b. It held through the day since you last answered it."
    );
    assert_eq!(
        receipt(Some(("2026-11-02", "wrong", Some(" Midterm 2023 "))), None),
        "Lost marks on Midterm 2023, Mon 2 Nov: sign of b."
    );
}

#[test]
fn no_word_counts_days_away() {
    for days in [1, 2, 9, 40] {
        let text = receipt(None, Some(days));
        for word in ["missed", "away", "streak", "since your last visit", "gap"] {
            assert!(!text.to_lowercase().contains(word), "{text}");
        }
    }
}
