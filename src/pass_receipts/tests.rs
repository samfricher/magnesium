use super::{Miss, Receipt};

#[test]
fn a_pass_after_a_miss_names_the_miss_and_the_days_it_held() {
    let said = |mark: &str, paper: Option<&str>, days| {
        let miss = Miss {
            day: chrono::NaiveDate::from_ymd_opt(2026, 11, 10).unwrap(),
            label: "sign of  b".into(),
            mark: mark.into(),
            paper: paper.map(str::to_owned),
        };
        let miss = Some(miss);
        Receipt { miss, days }.text()
    };
    assert_eq!(
        said("wrong", None, Some(4)),
        "Not right on Tue 10 Nov: sign of b. It held through the 4 days since you last answered it."
    );
    assert_eq!(
        said("partly", None, Some(1)),
        "Partly right on Tue 10 Nov: sign of b. It held through the day since you last answered it."
    );
    assert_eq!(
        said("wrong", Some(" Midterm 2023 "), None),
        "Lost marks on Midterm 2023, Tue 10 Nov: sign of b."
    );
}
