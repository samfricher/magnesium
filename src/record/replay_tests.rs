use fsrs::{FSRS, FSRS6_DEFAULT_PARAMETERS, FSRSItem};
use rusqlite::Connection;
use serde_json::json;

use super::fit;
use super::schedule::{compute_in, space_by_fixed_gaps};
use super::store;
use super::tests::{DAY, MINUTE, noon, right, say, set, target};
use crate::course_map::RecordView;

const ITEMS: usize = 12;
const DAYS_TO_TEST: i64 = 21;
const CHECKS_A_DAY: usize = 3;
const BUDGETS: [usize; 4] = [1, 2, 3, 4];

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

#[derive(Clone, Copy)]
struct Kind {
    first_days: f64,
    growth: f64,
    lapse: f64,
}

const KINDS: [Kind; 4] = [
    Kind {
        first_days: 40.0,
        growth: 2.6,
        lapse: 0.0,
    },
    Kind {
        first_days: 20.0,
        growth: 2.2,
        lapse: 0.0,
    },
    Kind {
        first_days: 8.0,
        growth: 1.8,
        lapse: 0.0,
    },
    Kind {
        first_days: 20.0,
        growth: 2.2,
        lapse: 0.15,
    },
];

#[derive(Clone, Copy)]
struct Trace {
    kind: Kind,
    strength: f64,
    last_day: i64,
}

impl Trace {
    fn recall(&self, day: i64) -> f64 {
        (-((day - self.last_day) as f64) / self.strength).exp() * (1.0 - self.kind.lapse)
    }

    fn answered(&mut self, day: i64, right: bool) {
        let held = (-((day - self.last_day) as f64) / self.strength).exp();
        self.strength = if right {
            self.strength * (1.0 + (self.kind.growth - 1.0) * (1.5 - held))
        } else {
            (self.strength * 0.4).max(self.kind.first_days * 0.5)
        };
        self.last_day = day;
    }
}

struct Run {
    exam_recall: f64,
    checks: usize,
    settled: usize,
    log: Vec<FSRSItem>,
}

fn name(item: usize) -> String {
    format!("i{item:02}")
}

fn learner(seed: u64, fixed: bool, checks_a_day: usize) -> Run {
    space_by_fixed_gaps(fixed);
    let mut dice = Dice(seed);
    let mut conn: Connection = store::in_memory().unwrap();
    let mut n = 0_u32;
    let mut traces: Vec<Trace> = (0..ITEMS)
        .map(|item| {
            let kind = KINDS[(seed as usize + item) % KINDS.len()];
            Trace {
                kind,
                strength: kind.first_days * (0.7 + 0.6 * dice.roll()),
                last_day: 0,
            }
        })
        .collect();
    for item in 0..ITEMS {
        n += 1;
        say(
            &mut conn,
            n,
            set(&name(item), &format!("d{n}")),
            noon() + item as i64 * 2 * MINUTE,
        );
        n += 1;
        say(
            &mut conn,
            n,
            right(&name(item)),
            noon() + item as i64 * 2 * MINUTE + MINUTE,
        );
    }
    let goal = target(DAYS_TO_TEST, None, vec![]);
    let view = RecordView {
        targets: vec![target(DAYS_TO_TEST, None, vec![])],
        ..RecordView::default()
    };
    let mut checks = 0;
    for day in 1..DAYS_TO_TEST {
        let now = noon() + day * DAY;
        let schedule = compute_in(&conn, Some(&view), Some(&goal), now, now);
        let due: Vec<(String, bool)> = schedule
            .due()
            .into_iter()
            .take(checks_a_day)
            .map(|plan| (plan.item.clone(), plan.new_setting_needed))
            .collect();
        for (at, (item, new_setting)) in due.into_iter().enumerate() {
            let index: usize = item[1..].parse().unwrap();
            let right = dice.roll() < traces[index].recall(day);
            traces[index].answered(day, right);
            let when = now + at as i64 * 10 * MINUTE;
            n += 1;
            say(
                &mut conn,
                n,
                json!({"message": "talk", "reply": {"explained": [], "task": {"ref": format!("k{n}"), "items": [item], "posed": if new_setting { "new_setting" } else { "as_source" }}}}),
                when,
            );
            n += 1;
            say(
                &mut conn,
                n,
                json!({"message": "answer", "answers": [{"items": [{"item": item, "mark": if right { "right" } else { "wrong" }}], "help": "none", "source": "closed"}]}),
                when + MINUTE,
            );
            checks += 1;
        }
    }
    let test = noon() + DAYS_TO_TEST * DAY;
    let last = compute_in(&conn, Some(&view), Some(&goal), test, test);
    for plan in last.items.values() {
        assert_eq!(
            plan.settled,
            plan.passes.len() >= plan.needed && plan.passes.iter().any(|(_, new)| *new)
        );
    }
    let run = Run {
        exam_recall: traces
            .iter()
            .map(|trace| trace.recall(DAYS_TO_TEST))
            .sum::<f64>()
            / ITEMS as f64,
        checks,
        settled: last.items.values().filter(|plan| plan.settled).count(),
        log: fit::checks(&conn, i64::MAX),
    };
    space_by_fixed_gaps(false);
    run
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0_usize), |(sum, count), value| {
        (sum + value, count + 1)
    });
    sum / count.max(1) as f64
}

fn scores(predict: impl Fn(&FSRSItem) -> f64, held: &[FSRSItem]) -> (f64, f64) {
    let rows: Vec<(f64, f64)> = held
        .iter()
        .map(|item| {
            let said = predict(item).clamp(0.0001, 0.9999);
            let was = f64::from(u8::from(item.reviews.last().unwrap().rating > 1));
            (said, was)
        })
        .collect();
    (
        mean(
            rows.iter()
                .map(|(said, was)| -(was * said.ln() + (1.0 - was) * (1.0 - said).ln())),
        ),
        mean(rows.iter().map(|(said, was)| (said - was).powi(2))),
    )
}

fn forecast_by(weights: &[f32]) -> impl Fn(&FSRSItem) -> f64 {
    let model = FSRS::new(weights).unwrap();
    move |item: &FSRSItem| {
        let (now, before) = item.reviews.split_last().unwrap();
        let state = model
            .memory_state(
                FSRSItem {
                    reviews: before.to_vec(),
                },
                None,
            )
            .unwrap();
        f64::from(model.current_retrievability(state, now.delta_t))
    }
}

fn learners() -> u64 {
    std::env::var("MAGNESIUM_REPLAY_LEARNERS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(40)
}

#[test]
fn the_schedule_is_replayed_on_simulated_learners_against_fixed_gaps() {
    let count = learners();
    let recall = |runs: &[Run]| mean(runs.iter().map(|run| run.exam_recall));
    let checks = |runs: &[Run]| mean(runs.iter().map(|run| run.checks as f64));
    let settled = |runs: &[Run]| mean(runs.iter().map(|run| run.settled as f64));
    for budget in BUDGETS {
        let forecast: Vec<Run> = (0..count)
            .map(|seed| learner(seed + 1, false, budget))
            .collect();
        let fixed: Vec<Run> = (0..count)
            .map(|seed| learner(seed + 1, true, budget))
            .collect();
        println!(
            "at most {budget} a day: forecast {:.2} checks, recall {:.4}, settled {:.2}; fixed {:.2} checks, recall {:.4}, settled {:.2}",
            checks(&forecast),
            recall(&forecast),
            settled(&forecast),
            checks(&fixed),
            recall(&fixed),
            settled(&fixed),
        );
        assert!(checks(&forecast) <= checks(&fixed) + 0.5);
        assert!(
            recall(&forecast) + 0.06 >= recall(&fixed),
            "at most {budget} a day the forecast schedule fell {:.3} behind fixed gaps on the test day",
            recall(&fixed) - recall(&forecast)
        );
    }
    let forecast: Vec<Run> = (0..count)
        .map(|seed| learner(seed + 1, false, CHECKS_A_DAY))
        .collect();
    let fixed: Vec<Run> = (0..count)
        .map(|seed| learner(seed + 1, true, CHECKS_A_DAY))
        .collect();
    let log: Vec<FSRSItem> = forecast.iter().flat_map(|run| run.log.clone()).collect();
    let (train, held) = log.split_at(log.len() - log.len() / 5);
    let rate = mean(
        train
            .iter()
            .map(|item| f64::from(u8::from(item.reviews.last().unwrap().rating > 1))),
    );
    let (standard_loss, standard_brier) = scores(forecast_by(&FSRS6_DEFAULT_PARAMETERS), held);
    let (flat_loss, flat_brier) = scores(|_| rate, held);
    let (found, weights) = fit::weigh(&log, 0);
    let fitted = weights
        .as_deref()
        .map(|weights| scores(forecast_by(weights), held));
    println!(
        "replay learners={count} items={ITEMS} days={DAYS_TO_TEST} checks_a_day={CHECKS_A_DAY}\n\
         exam_recall forecast={:.4} fixed={:.4}\n\
         checks forecast={:.2} fixed={:.2}\n\
         settled forecast={:.2} fixed={:.2}\n\
         held_out_checks={} log_loss standard={standard_loss:.4} constant={flat_loss:.4} fitted={:?}\n\
         brier standard={standard_brier:.4} constant={flat_brier:.4}\n\
         fit={found:?}",
        recall(&forecast),
        recall(&fixed),
        checks(&forecast),
        checks(&fixed),
        settled(&forecast),
        settled(&fixed),
        held.len(),
        fitted,
    );
    if let Some((fitted_loss, _)) = fitted {
        assert!(fitted_loss < standard_loss);
    }
}
