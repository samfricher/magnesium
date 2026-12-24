use super::*;

const LONG: &str = "when to use the t distribution rather than the normal, for a small sample whose standard deviation is not known";

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn closing(earned: &[&str], proved: &[&str], next: &[(u32, &[&str])]) -> Closing {
    let day = |day| NaiveDate::from_ymd_opt(2026, 11, day).unwrap();
    Closing {
        today: day(16),
        earned: named(earned),
        proved: named(proved),
        next: next
            .iter()
            .map(|(on, names)| (day(*on), named(names)))
            .collect(),
        first_tried: FirstTried::default(),
    }
}

#[test]
fn the_lines_name_what_was_earned_today_and_what_can_count_next() {
    for (closing, lines) in [
        (
            closing(
                &["slope and Km"],
                &[],
                &[(17, &["rate equation"]), (19, &["slope and Km"])],
            ),
            &[
                "Earned today: a pass on slope and Km.",
                "Can count from tomorrow: rate equation.",
            ][..],
        ),
        (
            closing(&[], &[], &[(19, &["units of a rate"])]),
            &["Can count from Thu 19 Nov: units of a rate."],
        ),
        (
            closing(
                &["slope and Km"],
                &["rate equation"],
                &[(17, &["slope and Km"])],
            ),
            &[
                "Settled today: rate equation, and a pass on 1 more.",
                "Can count from tomorrow: slope and Km.",
            ],
        ),
        (
            closing(&["pooled variance", "margin of error", LONG], &[], &[]),
            &["Earned today: a pass on pooled variance and 2 more."],
        ),
        (
            closing(&[LONG, "margin of error"], &[], &[(19, &[LONG])]),
            &[
                "Earned today: a pass on when to use the t… and 1 more.",
                "Can count from Thu 19 Nov: when to use the t distribution…",
            ],
        ),
        (
            closing(&["slope and Km"], &[LONG], &[]),
            &["Settled today: when to use the t…, and a pass on 1 more."],
        ),
        (closing(&[], &[], &[]), &[]),
    ] {
        assert_eq!(closing.lines(), lines);
    }
}

#[test]
fn every_line_fits_whatever_the_names_and_their_number() {
    for count in 1..=4 {
        let names = &[LONG; 4][..count];
        let mut closing = closing(names, names, &[(17, names)]);
        closing.first_tried = FirstTried {
            problems: named(names),
            left: 140,
            up_next: Some(LONG.to_owned()),
        };
        for line in closing.lines() {
            assert!(line.chars().count() <= LINE_CHARS, "{line}");
        }
    }
}
