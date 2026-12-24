use chrono::NaiveDate;

use super::{Miss, Receipt};

#[test]
fn a_pass_after_a_miss_names_the_miss_and_the_days_it_held() {
    for (day, mark, paper, days, text) in [
        (
            10,
            "wrong",
            None,
            Some(4),
            "Not right on Tue 10 Nov: sign of b. It held through the 4 days since you last answered it.",
        ),
        (
            5,
            "partly",
            None,
            Some(1),
            "Partly right on Thu 5 Nov: sign of b. It held through the day since you last answered it.",
        ),
        (
            2,
            "wrong",
            Some(" Midterm 2023 ".to_owned()),
            None,
            "Lost marks on Midterm 2023, Mon 2 Nov: sign of b.",
        ),
    ] {
        let miss = Miss {
            day: NaiveDate::from_ymd_opt(2026, 11, day).unwrap(),
            label: "sign of  b".into(),
            mark: mark.into(),
            paper,
        };
        let receipt = Receipt {
            miss: Some(miss),
            days,
        };
        assert_eq!(receipt.text(), text);
    }
}
