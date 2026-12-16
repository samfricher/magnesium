use chrono::NaiveDate;
use fsrs::{
    ComputeParametersInput, ComputeParametersVersion, FSRS, FSRS6_DEFAULT_PARAMETERS, FSRSItem,
    FSRSReview, compute_parameters,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::state::{Event, Rating, events, rebuild_in, save_weights};
use super::store::fail;

pub(crate) const CHECKS_TO_FIT: usize = 500;
const CHECKS_BETWEEN_FITS: usize = 100;
const HELD_OUT_IN: usize = 5;
const FIT_KEY: &str = "fsrs_fit";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Fit {
    pub(crate) at_ms: i64,
    pub(crate) checks: usize,
    pub(crate) held_out: usize,
    pub(crate) standard_loss: Option<f32>,
    pub(crate) fitted_loss: Option<f32>,
    pub(crate) personal: bool,
    pub(crate) why: String,
}

impl Fit {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "at_ms": self.at_ms,
            "checks": self.checks,
            "checks_needed": CHECKS_TO_FIT,
            "held_out": self.held_out,
            "log_loss_standard": self.standard_loss,
            "log_loss_fitted": self.fitted_loss,
            "weights": if self.personal { "fitted to this record" } else { "standard" },
            "why": self.why,
        })
    }
}

pub(crate) fn reviews(list: &[Event]) -> Vec<(FSRSReview, NaiveDate, i64)> {
    let mut out = Vec::new();
    let mut previous: Option<NaiveDate> = None;
    for event in list {
        let Some(rating) = event.rating() else {
            continue;
        };
        let day = previous.map_or(event.day, |before| before.max(event.day));
        out.push((
            FSRSReview {
                rating: rating as u32,
                delta_t: previous.map_or(0.0, |before| (day - before).num_days() as f32),
            },
            day,
            event.at,
        ));
        previous = Some(day);
    }
    out
}

pub(crate) fn lapses(reviews: &[(FSRSReview, NaiveDate, i64)]) -> u32 {
    let again = Rating::Again as u32;
    u32::try_from(
        reviews
            .iter()
            .skip(1)
            .filter(|(review, _, _)| review.rating == again)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

pub(crate) fn checks(conn: &Connection, now_ms: i64) -> Vec<FSRSItem> {
    let mut out: Vec<(i64, FSRSItem)> = Vec::new();
    for mut list in events(conn, now_ms).into_values() {
        list.retain(|event| !event.step);
        let reviews = reviews(&list);
        for end in 1..reviews.len() {
            if reviews[end].0.delta_t >= 1.0 {
                out.push((
                    reviews[end].2,
                    FSRSItem {
                        reviews: reviews[..=end]
                            .iter()
                            .map(|(review, _, _)| *review)
                            .collect(),
                    },
                ));
            }
        }
    }
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, item)| item).collect()
}

pub(crate) fn last(conn: &Connection) -> Option<Fit> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [FIT_KEY], |r| {
        r.get::<_, String>(0)
    })
    .optional()
    .ok()
    .flatten()
    .and_then(|text| serde_json::from_str(&text).ok())
}

pub(crate) fn due(conn: &Connection, now_ms: i64) -> bool {
    let answers: i64 = conn
        .query_row("SELECT count(*) FROM answers", [], |r| r.get(0))
        .unwrap_or(0);
    if usize::try_from(answers).unwrap_or(0) < CHECKS_TO_FIT {
        return false;
    }
    let found = checks(conn, now_ms).len();
    found >= CHECKS_TO_FIT && last(conn).is_none_or(|fit| found >= fit.checks + CHECKS_BETWEEN_FITS)
}

fn loss(weights: &[f32], held: &[FSRSItem]) -> Option<f32> {
    FSRS::new(weights)
        .ok()?
        .evaluate(held.to_vec(), |_| true)
        .ok()
        .map(|found| found.log_loss)
        .filter(|loss| loss.is_finite())
}

pub(crate) fn standard_loss(found: &[FSRSItem]) -> Option<f32> {
    loss(&FSRS6_DEFAULT_PARAMETERS, found)
}

fn fitted(train: Vec<FSRSItem>) -> Option<Vec<f32>> {
    std::panic::catch_unwind(|| {
        compute_parameters(ComputeParametersInput {
            train_set: train,
            model_version: ComputeParametersVersion::Fsrs6,
            enable_short_term: false,
            ..ComputeParametersInput::default()
        })
        .ok()
    })
    .ok()
    .flatten()
    .filter(|weights| {
        weights.len() == FSRS6_DEFAULT_PARAMETERS.len()
            && weights.iter().all(|weight| weight.is_finite())
    })
}

pub(crate) fn weigh(found: &[FSRSItem], now_ms: i64) -> (Fit, Option<Vec<f32>>) {
    let mut fit = Fit {
        at_ms: now_ms,
        checks: found.len(),
        held_out: 0,
        standard_loss: None,
        fitted_loss: None,
        personal: false,
        why: String::new(),
    };
    if found.len() < CHECKS_TO_FIT {
        fit.why = format!(
            "{} of the {CHECKS_TO_FIT} checks a fit needs: a check is an unaided answer on a later day than the item's one before",
            found.len()
        );
        return (fit, None);
    }
    let keep = found.len() - found.len() / HELD_OUT_IN;
    let (train, held) = found.split_at(keep);
    fit.held_out = held.len();
    fit.standard_loss = loss(&FSRS6_DEFAULT_PARAMETERS, held);
    let Some(weights) = fitted(train.to_vec()) else {
        fit.why = "the fit did not finish, so the standard weights stay".to_owned();
        return (fit, None);
    };
    fit.fitted_loss = loss(&weights, held);
    match (fit.standard_loss, fit.fitted_loss) {
        (Some(standard), Some(own)) if own < standard => {
            fit.personal = true;
            fit.why = format!(
                "fitted on the first {} checks, the weights predicted the latest {} better than the standard ones",
                train.len(),
                held.len()
            );
            (fit, Some(weights))
        }
        _ => {
            fit.why = format!(
                "fitted on the first {} checks, the weights predicted the latest {} no better than the standard ones, which stay",
                train.len(),
                held.len()
            );
            (fit, None)
        }
    }
}

pub(crate) fn run(conn: &mut Connection, now_ms: i64) -> Result<Fit, String> {
    let (fit, weights) = weigh(&checks(conn, now_ms), now_ms);
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(fail)?;
    save_weights(&tx, weights.as_deref())?;
    tx.execute(
        "INSERT INTO meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![FIT_KEY, serde_json::to_string(&fit).map_err(fail)?],
    )
    .map_err(fail)?;
    rebuild_in(&tx)?;
    tx.commit().map_err(fail)?;
    Ok(fit)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 11) as f64) / ((1_u64 << 53) as f64)
        }
    }

    fn learner(dice: &mut Dice, items: usize, first_days: f64, growth: f64) -> Vec<FSRSItem> {
        let gaps = [
            1.0_f32, 1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 13.0, 8.0, 34.0,
        ];
        let mut rounds: Vec<Vec<FSRSItem>> = vec![Vec::new(); gaps.len()];
        for _ in 0..items {
            let mut strength = first_days;
            let mut reviews = vec![FSRSReview {
                rating: 3,
                delta_t: 0.0,
            }];
            for (round, gap) in gaps.iter().enumerate() {
                let recalled = dice.roll() < (-f64::from(*gap) / strength).exp();
                reviews.push(FSRSReview {
                    rating: if recalled { 3 } else { 1 },
                    delta_t: *gap,
                });
                strength = if recalled {
                    strength * growth
                } else {
                    first_days
                };
                rounds[round].push(FSRSItem {
                    reviews: reviews.clone(),
                });
            }
        }
        rounds.into_iter().flatten().collect()
    }

    #[test]
    fn under_five_hundred_checks_the_standard_weights_stay() {
        let found = learner(&mut Dice(7), 40, 2.0, 1.6);
        assert_eq!(found.len(), 440);
        let (fit, weights) = weigh(&found, 1);
        assert!(weights.is_none());
        assert!(!fit.personal);
        assert_eq!(fit.held_out, 0);
        assert!(fit.why.starts_with("440 of the 500 checks"), "{}", fit.why);
    }

    #[test]
    fn weights_fitted_to_a_learner_who_forgets_faster_predict_their_latest_checks_better() {
        let found = learner(&mut Dice(11), 80, 1.5, 1.5);
        let began = std::time::Instant::now();
        let (fit, weights) = weigh(&found, 1);
        let took = began.elapsed();
        assert!(fit.personal, "{fit:?}");
        assert_eq!(fit.checks, 880);
        assert_eq!(fit.held_out, 176);
        assert!(fit.fitted_loss < fit.standard_loss, "{fit:?}");
        let weights = weights.expect("fitted weights");
        assert_ne!(weights.as_slice(), FSRS6_DEFAULT_PARAMETERS.as_slice());
        assert!(crate::record::state::Model::with(&weights).is_some());
        assert!(took.as_secs() < 20, "the fit took {took:?}");
    }

    #[test]
    fn weights_that_predict_the_latest_checks_no_better_are_not_kept() {
        let mut found = learner(&mut Dice(13), 60, 0.8, 1.1);
        found.extend((0..180).map(|_| FSRSItem {
            reviews: vec![
                FSRSReview {
                    rating: 3,
                    delta_t: 0.0,
                },
                FSRSReview {
                    rating: 3,
                    delta_t: 30.0,
                },
                FSRSReview {
                    rating: 3,
                    delta_t: 90.0,
                },
            ],
        }));
        let (fit, weights) = weigh(&found, 1);
        assert!(weights.is_none(), "{fit:?}");
        assert!(!fit.personal);
        assert!(fit.fitted_loss >= fit.standard_loss, "{fit:?}");
        assert!(fit.why.ends_with("which stay"), "{}", fit.why);
    }
}
