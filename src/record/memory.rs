use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

const W: [f32; 21] = [
    0.212, 1.2931, 2.3065, 8.2956, 6.4133, 0.8334, 3.0194, 0.001, 1.8722, 0.1666, 0.796, 1.4835,
    0.0614, 0.2629, 1.6483, 0.6014, 1.8729, 0.5425, 0.0912, 0.0658, 0.1542,
];
const STABILITY: (f32, f32) = (0.0001, 36_500.0);
const DIFFICULTY: (f32, f32) = (1.0, 10.0);
const EASY: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rating {
    Again = 1,
    Hard = 2,
    Good = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Memory {
    pub(crate) stability: f32,
    pub(crate) difficulty: f32,
    pub(crate) day: NaiveDate,
    pub(crate) at: i64,
    pub(crate) reviews: u32,
    pub(crate) lapses: u32,
}

fn factor() -> f32 {
    0.9_f32.powf(1.0 / -W[20]) - 1.0
}

fn starting_difficulty(rating: f32) -> f32 {
    W[4] - (W[5] * (rating - 1.0)).exp() + 1.0
}

pub(crate) fn recall_after(stability: f32, days: i64) -> f64 {
    let elapsed = days.max(0) as f32 / stability.max(STABILITY.0);
    f64::from(elapsed.mul_add(factor(), 1.0).powf(-W[20]))
}

pub(crate) fn stability_after(memory: Option<&Memory>, days: i64, rating: Rating) -> f32 {
    let grade = rating as u8 as f32;
    let Some(memory) = memory else {
        return W[rating as usize - 1];
    };
    let days = days.max(0);
    let s = memory.stability.clamp(STABILITY.0, STABILITY.1);
    let d = memory.difficulty.clamp(DIFFICULTY.0, DIFFICULTY.1);
    let forgot = 1.0 - recall_after(s, days) as f32;
    let next = if days == 0 {
        let grown = (W[17] * (grade - 3.0 + W[18])).exp() * s.powf(-W[19]);
        s * if rating == Rating::Again {
            grown
        } else {
            grown.max(1.0)
        }
    } else if rating == Rating::Again {
        let relearned =
            W[11] * d.powf(-W[12]) * ((s + 1.0).powf(W[13]) - 1.0) * (forgot * W[14]).exp();
        relearned.min(s / (W[17] * W[18]).exp())
    } else {
        let hard = if rating == Rating::Hard { W[15] } else { 1.0 };
        s * (W[8].exp() * (11.0 - d) * s.powf(-W[9]) * ((forgot * W[10]).exp() - 1.0) * hard + 1.0)
    };
    next.clamp(STABILITY.0, STABILITY.1)
}

fn difficulty_after(difficulty: f32, rating: Rating) -> f32 {
    let d = difficulty.clamp(DIFFICULTY.0, DIFFICULTY.1);
    let moved = d + ((10.0 - d) / 9.0) * (-W[6] * (rating as u8 as f32 - 3.0));
    (W[7] * starting_difficulty(EASY) + (1.0 - W[7]) * moved).clamp(DIFFICULTY.0, DIFFICULTY.1)
}

impl Memory {
    pub(crate) fn after(reviews: impl Iterator<Item = (Rating, NaiveDate, i64)>) -> Option<Self> {
        reviews.fold(None, |memory: Option<Self>, (rating, day, at)| {
            let Some(memory) = memory else {
                return Some(Self {
                    stability: stability_after(None, 0, rating),
                    difficulty: starting_difficulty(rating as u8 as f32)
                        .clamp(DIFFICULTY.0, DIFFICULTY.1),
                    day,
                    at,
                    reviews: 1,
                    lapses: 0,
                });
            };
            let day = memory.day.max(day);
            Some(Self {
                stability: stability_after(Some(&memory), (day - memory.day).num_days(), rating),
                difficulty: difficulty_after(memory.difficulty, rating),
                day,
                at,
                reviews: memory.reviews + 1,
                lapses: memory.lapses + u32::from(rating == Rating::Again),
            })
        })
    }

    pub(crate) fn recall(&self, on: NaiveDate) -> f64 {
        recall_after(self.stability, (on - self.day).num_days())
    }

    pub(crate) fn days_until(&self, retention: f64) -> i64 {
        let target = (retention as f32).clamp(0.0001, 0.9999);
        let days = self.stability.max(STABILITY.0) / factor() * (target.powf(1.0 / -W[20]) - 1.0);
        (days.floor() as i64).clamp(1, 36_500)
    }
}
