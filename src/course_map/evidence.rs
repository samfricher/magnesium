use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Bound;

use serde_json::{Value, json};

use super::for_record::Course;
use super::map::Map;
use super::request::ItemKind;
use super::{day, now_ms, tenth};
use crate::record::{ItemEvidence, PlanEvidence, RecordEvidence};
use crate::workspace::Workspace;

pub(crate) const NEVER_ASKED: &str = "never asked";

pub(crate) struct Evidence<'a> {
    pub(crate) map: &'a Map,
    pub(crate) marks: Cow<'a, PlanEvidence>,
    pub(crate) record: RecordEvidence,
}

fn asked(detail: &ItemEvidence) -> bool {
    detail.answers + detail.tests.len() > 0
}

fn known(detail: &ItemEvidence) -> bool {
    asked(detail) || detail.shown > 0 || detail.choice.is_some()
}

impl<'a> Evidence<'a> {
    pub(crate) fn of_marks(map: &'a Map, marks: &'a PlanEvidence) -> Self {
        Self {
            map,
            marks: Cow::Borrowed(marks),
            record: RecordEvidence::default(),
        }
    }

    pub(crate) fn on_file(
        workspace: &Workspace,
        course: &'a Course,
        target: Option<&str>,
    ) -> Result<Self, String> {
        let record = crate::record::evidence(workspace, course, target, now_ms())?;
        let mut record = record.unwrap_or_default();
        Ok(Self {
            map: &course.map,
            marks: Cow::Owned(std::mem::take(&mut record.marks)),
            record,
        })
    }

    fn of(&self, id: &str) -> Option<&ItemEvidence> {
        self.record.items.get(id)
    }

    fn by_own_ref<'m>(&self, found: &'m BTreeMap<String, i64>, id: &str) -> Option<&'m i64> {
        let task = self.map.item(id).filter(|item| item.kind == ItemKind::Task);
        task.and_then(|item| found.get(item.r#ref.as_deref()?))
    }

    pub(crate) fn solved_at(&self, id: &str) -> Option<i64> {
        let solved = &self.marks.solved;
        let asks = self.map.is_problem(id) || self.map.is(id, ItemKind::Task);
        let found = solved.get(id).max(self.by_own_ref(solved, id));
        found.copied().filter(|_| asks)
    }

    pub(crate) fn answered_at(&self, id: &str) -> Option<i64> {
        let answered = &self.marks.answered;
        let own_ref = self.by_own_ref(answered, id);
        let parts = answered
            .range::<str, _>((Bound::Excluded(id), Bound::Unbounded))
            .take_while(|(part, _)| part.starts_with(id))
            .filter(|(part, _)| self.map.item(part).is_none() && is_a_part(&part[id.len()..]))
            .map(|(_, at)| at);
        [self.marks.marked.get(id), answered.get(id), own_ref]
            .into_iter()
            .flatten()
            .chain(parts)
            .max()
            .copied()
    }

    pub(crate) fn tried_by(&self, id: &'a str) -> Vec<&'a str> {
        let mut asking = vec![id];
        let mut at = 0;
        while let Some(used) = asking.get(at) {
            for by in self.map.used_by(used) {
                if self.map.asks_what_it_uses(by) && !asking.contains(&by) {
                    asking.push(by);
                }
            }
            at += 1;
        }
        asking.retain(|id| self.answered_at(id).is_some());
        asking
    }

    pub(crate) fn on_record(&self, id: &str) -> bool {
        self.of(id).is_some_and(known)
    }

    pub(crate) fn tried(&self, id: &'a str) -> bool {
        self.of(id).is_some_and(asked) || (self.map.is_form(id) && !self.tried_by(id).is_empty())
    }

    pub(crate) fn words(&self, id: &'a str) -> String {
        if !self.on_record(id) && self.map.is_form(id) {
            let through = self.tried_by(id);
            if !through.is_empty() {
                return format!("tried through {}", super::pages::ticked(through));
            }
        }
        self.phrase(id)
    }

    pub(crate) fn phrase(&self, id: &str) -> String {
        let detail = self.of(id);
        let facts = detail.filter(|detail| known(detail)).map(|d| &*d.facts);
        let due = match detail {
            Some(detail) if detail.due => "; due",
            _ => "",
        };
        format!("{}{due}", facts.unwrap_or(NEVER_ASKED))
    }

    pub(crate) fn detail_json(&self, id: &str) -> Value {
        let Some(d) = self.of(id) else {
            return json!({"answers": 0, "passes": 0, "shown": 0, "due": false});
        };
        json!({
            "answers": d.answers,
            "passes": d.passes,
            "steps": d.steps,
            "practised": d.practised,
            "helped": d.helped,
            "missed": d.missed,
            "shown": d.shown,
            "tests": d.tests.iter().map(|(test, mark, at)| json!({"test": test, "mark": mark, "day": day(*at)})).collect::<Vec<_>>(),
            "last_day": d.last_ms.map(day),
            "last_shown_day": d.last_shown_ms.map(day),
            "choice": d.choice,
            "note": d.note,
            "noticed": d.noticed,
            "due": d.due,
        })
    }

    pub(crate) fn pace(&self) -> Option<(f64, usize)> {
        let times = &self.record.practice_at;
        let mut gaps = times
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) as f64 / 60_000.0)
            .filter(|minutes| *minutes > 0.5 && *minutes <= 90.0)
            .collect::<Vec<_>>();
        if gaps.len() < 5 {
            return None;
        }
        gaps.sort_by(f64::total_cmp);
        let (low, high) = (gaps[(gaps.len() - 1) / 2], gaps[gaps.len() / 2]);
        Some((tenth((low + high) / 2.0), gaps.len()))
    }

    pub(crate) fn count(&self, ids: impl IntoIterator<Item = &'a str>) -> Counts {
        let mut counts = Counts::default();
        for id in ids {
            let detail = self.of(id);
            counts.items += 1;
            counts.never_asked += usize::from(!self.tried(id));
            counts.no_pass += usize::from(detail.is_none_or(|d| !asked(d) || d.passes == 0));
            counts.due += usize::from(detail.is_some_and(|d| d.due));
        }
        counts
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Counts {
    pub(crate) items: usize,
    pub(crate) never_asked: usize,
    pub(crate) no_pass: usize,
    pub(crate) due: usize,
}

impl Counts {
    pub(crate) fn to_json(self) -> Value {
        json!({
            "items": self.items,
            "never_asked": self.never_asked,
            "no_blank_page_pass": self.no_pass,
            "due": self.due,
        })
    }
}

fn is_a_part(rest: &str) -> bool {
    let part = rest.trim_start_matches(['.', '-', '_', ' ', '(']);
    let apart = part.len() < rest.len();
    let part = part.trim_end_matches(')');
    let letters = part.chars().all(|c| c.is_ascii_alphabetic());
    let digits = part.chars().all(|c| c.is_ascii_digit());
    let roman = part.len() <= 4 && part.chars().all(|c| matches!(c, 'i' | 'v' | 'x'));
    !part.is_empty() && (roman || part.len() <= 2) && (letters || (apart && digits))
}
