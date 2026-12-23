use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::request::{ForecastWrite, SlotWrite};
use super::store::fail;

#[derive(Clone, Debug)]
pub(crate) struct File {
    pub(crate) code: String,
    pub(crate) path: String,
    pub(crate) sha: Option<String>,
    pub(crate) readable: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) file: Option<String>,
    pub(crate) parent: Option<String>,
    pub(crate) kind: String,
    pub(crate) origin: String,
    pub(crate) title: String,
    pub(crate) reference: Option<String>,
    pub(crate) knowledge_type: Option<String>,
    pub(crate) note: Option<String>,
    pub(crate) start: Option<u32>,
    pub(crate) end: Option<u32>,
    pub(crate) sha: Option<String>,
    pub(crate) marks: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) at: Option<String>,
    pub(crate) hours: Option<f64>,
    pub(crate) length_minutes: Option<i64>,
    pub(crate) goal: Option<String>,
    pub(crate) aids: Option<String>,
    pub(crate) words: Value,
    pub(crate) sessions: Vec<String>,
    pub(crate) forecast: ForecastWrite,
}

#[derive(Clone, Debug)]
pub(crate) struct StudyRule {
    pub(crate) target: String,
    pub(crate) rule: String,
    pub(crate) at_ms: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct ScopeRow {
    pub(crate) reference: String,
    pub(crate) state: String,
    pub(crate) reason: Option<String>,
    pub(crate) confirmed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub(crate) n: i64,
    pub(crate) title: String,
    pub(crate) sections: Vec<String>,
    pub(crate) tasks: Vec<String>,
    pub(crate) minutes: Option<i64>,
    pub(crate) opens_with: Option<String>,
    pub(crate) note: Option<String>,
    pub(crate) done: Option<String>,
    pub(crate) spent: Option<i64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Carry {
    pub(crate) idea: String,
    pub(crate) by: String,
    pub(crate) reserve: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Trace {
    pub(crate) question: String,
    pub(crate) source: String,
    pub(crate) changed: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Rolled {
    pub(crate) task: String,
    pub(crate) from: String,
    pub(crate) closed: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeftOut {
    pub(crate) item: String,
    pub(crate) what: String,
    pub(crate) from: String,
    pub(crate) at_ms: i64,
}

#[derive(Default, Debug)]
pub(crate) struct Map {
    pub(crate) revision: i64,
    pub(crate) files: Vec<File>,
    pub(crate) items: Vec<Item>,
    pub(crate) index: BTreeMap<String, usize>,
    pub(crate) children: BTreeMap<String, Vec<String>>,
    pub(crate) uses: BTreeMap<String, Vec<String>>,
    pub(crate) used_by: BTreeMap<String, Vec<String>>,
    pub(crate) confusable: BTreeMap<String, Vec<String>>,
    pub(crate) rules: Vec<StudyRule>,
    pub(crate) targets: Vec<Target>,
    pub(crate) scope: BTreeMap<String, Vec<ScopeRow>>,
    pub(crate) blocks: BTreeMap<String, Vec<Block>>,
    pub(crate) takes: BTreeMap<String, i64>,
    pub(crate) carried: BTreeMap<String, Vec<Carry>>,
    pub(crate) traces: Vec<Trace>,
    pub(crate) planned: BTreeMap<String, BTreeMap<String, i64>>,
    pub(crate) written: BTreeMap<String, Written>,
    pub(crate) rolled: BTreeMap<String, Vec<Rolled>>,
    pub(crate) left_out: BTreeMap<String, Vec<LeftOut>>,
    pub(crate) earlier_values: BTreeMap<String, Vec<serde_json::Value>>,
    pub(crate) retired: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Written {
    pub(crate) at_ms: i64,
    pub(crate) replan_asked_ms: Option<i64>,
}

pub(crate) const TAKES_OUT: usize = 6;

fn strings(text: String) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(&text).unwrap_or_default()
}

impl Map {
    pub(crate) fn load(conn: &Connection) -> Result<Self, String> {
        let mut map = Map {
            revision: conn
                .query_row("SELECT revision FROM meta", [], |r| r.get(0))
                .map_err(fail)?,
            ..Map::default()
        };
        let mut statement = conn
            .prepare("SELECT code, path, content_sha256, readable FROM files ORDER BY path")
            .map_err(fail)?;
        map.files = statement
            .query_map([], |r| {
                Ok(File {
                    code: r.get(0)?,
                    path: r.get(1)?,
                    sha: r.get(2)?,
                    readable: r.get::<_, i64>(3)? == 1,
                })
            })
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn
            .prepare(
                "SELECT items.id, items.file, items.parent, items.kind, items.origin, items.title, items.note,
                        items.anchor_start, items.anchor_end, items.content_sha256, items.ref, items.knowledge_type,
                        items.marks
                 FROM items LEFT JOIN files ON files.code = items.file
                 ORDER BY files.path IS NULL, files.path, items.position, items.id",
            )
            .map_err(fail)?;
        map.items = statement
            .query_map([], |r| {
                Ok(Item {
                    id: r.get(0)?,
                    file: r.get(1)?,
                    parent: r.get(2)?,
                    kind: r.get(3)?,
                    origin: r.get(4)?,
                    title: r.get(5)?,
                    note: r.get(6)?,
                    start: r.get(7)?,
                    end: r.get(8)?,
                    sha: r.get(9)?,
                    reference: r.get(10)?,
                    knowledge_type: r.get(11)?,
                    marks: r.get(12)?,
                })
            })
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn.prepare("SELECT id FROM retired").map_err(fail)?;
        map.retired = statement
            .query_map([], |r| r.get(0))
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        for (at, item) in map.items.iter().enumerate() {
            map.index.insert(item.id.clone(), at);
            if let Some(parent) = &item.parent {
                map.children
                    .entry(parent.clone())
                    .or_default()
                    .push(item.id.clone());
            }
        }
        let mut statement = conn
            .prepare("SELECT item, uses FROM uses ORDER BY item, uses")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(fail)?
        {
            let (item, used) = row.map_err(fail)?;
            map.used_by
                .entry(used.clone())
                .or_default()
                .push(item.clone());
            map.uses.entry(item).or_default().push(used);
        }
        let mut statement = conn
            .prepare("SELECT a, b FROM confusable_with ORDER BY a, b")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(fail)?
        {
            let (a, b) = row.map_err(fail)?;
            map.confusable.entry(a.clone()).or_default().push(b.clone());
            map.confusable.entry(b).or_default().push(a);
        }
        map.confusable.values_mut().for_each(|list| list.sort());
        let mut statement = conn
            .prepare("SELECT target, rule, at_ms FROM study_rules ORDER BY rule_no DESC")
            .map_err(fail)?;
        map.rules = statement
            .query_map([], |r| {
                Ok(StudyRule {
                    target: r.get(0)?,
                    rule: r.get(1)?,
                    at_ms: r.get(2)?,
                })
            })
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn
            .prepare("SELECT slug, label, at, hours, length_minutes, goal, aids, words, sessions, forecast FROM targets ORDER BY slug")
            .map_err(fail)?;
        map.targets = statement
            .query_map([], |r| {
                Ok(Target {
                    slug: r.get(0)?,
                    label: r.get(1)?,
                    at: r.get(2)?,
                    hours: r.get(3)?,
                    length_minutes: r.get(4)?,
                    goal: r.get(5)?,
                    aids: r.get(6)?,
                    words: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or(json!([])),
                    sessions: strings(r.get(8)?),
                    forecast: r
                        .get::<_, Option<String>>(9)?
                        .and_then(|text| serde_json::from_str(&text).ok())
                        .unwrap_or_default(),
                })
            })
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        for target in &map.targets {
            let earlier = super::history::earlier_values(conn, &target.slug);
            if !earlier.is_empty() {
                map.earlier_values.insert(target.slug.clone(), earlier);
            }
        }
        let mut statement = conn
            .prepare("SELECT target, ref, state, reason, confirmed FROM scope ORDER BY target, position, ref")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ScopeRow {
                        reference: r.get(1)?,
                        state: r.get(2)?,
                        reason: r.get(3)?,
                        confirmed: r.get::<_, i64>(4)? == 1,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, row) = row.map_err(fail)?;
            map.scope.entry(target).or_default().push(row);
        }
        let mut statement = conn
            .prepare("SELECT target, n, title, sections, tasks, minutes, opens_with, note, done, spent FROM blocks ORDER BY target, n")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Block {
                        n: r.get(1)?,
                        title: r.get(2)?,
                        sections: strings(r.get(3)?),
                        tasks: strings(r.get(4)?),
                        minutes: r.get(5)?,
                        opens_with: r.get(6)?,
                        note: r.get(7)?,
                        done: r.get(8)?,
                        spent: r.get(9)?,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, block) = row.map_err(fail)?;
            map.blocks.entry(target).or_default().push(block);
        }
        let mut statement = conn
            .prepare("SELECT task, minutes FROM takes")
            .map_err(fail)?;
        map.takes = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn
            .prepare("SELECT target, idea, by_item, reserve FROM carried ORDER BY target, idea")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Carry {
                        idea: r.get(1)?,
                        by: r.get(2)?,
                        reserve: r.get(3)?,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, carry) = row.map_err(fail)?;
            map.carried.entry(target).or_default().push(carry);
        }
        let mut statement = conn
            .prepare("SELECT question, source, changed FROM traces ORDER BY question, source")
            .map_err(fail)?;
        map.traces = statement
            .query_map([], |r| {
                Ok(Trace {
                    question: r.get(0)?,
                    source: r.get(1)?,
                    changed: r.get(2)?,
                })
            })
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn
            .prepare("SELECT target, task, planned_ms FROM planned")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(fail)?
        {
            let (target, task, at) = row.map_err(fail)?;
            map.planned.entry(target).or_default().insert(task, at);
        }
        let mut statement = conn
            .prepare("SELECT target, written_ms, replan_asked_ms FROM schedules")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Written {
                        at_ms: r.get(1)?,
                        replan_asked_ms: r.get(2)?,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, written) = row.map_err(fail)?;
            map.written.insert(target, written);
        }
        let mut statement = conn
            .prepare(
                "SELECT target, task, from_block, closed FROM rolled ORDER BY target, at_ms, task",
            )
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Rolled {
                        task: r.get(1)?,
                        from: r.get(2)?,
                        closed: r.get(3)?,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, rolled) = row.map_err(fail)?;
            map.rolled.entry(target).or_default().push(rolled);
        }
        let mut statement = conn
            .prepare("SELECT target, item, what, from_block, at_ms FROM left_out ORDER BY target, at_ms, rowid")
            .map_err(fail)?;
        for row in statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    LeftOut {
                        item: r.get(1)?,
                        what: r.get(2)?,
                        from: r.get(3)?,
                        at_ms: r.get(4)?,
                    },
                ))
            })
            .map_err(fail)?
        {
            let (target, left) = row.map_err(fail)?;
            map.left_out.entry(target).or_default().push(left);
        }
        Ok(map)
    }

    pub(crate) fn item(&self, id: &str) -> Option<&Item> {
        self.index.get(id).map(|&at| &self.items[at])
    }

    pub(crate) fn target(&self, slug: &str) -> Option<&Target> {
        self.targets.iter().find(|t| t.slug == slug)
    }

    pub(crate) fn file(&self, code: &str) -> Option<&File> {
        self.files.iter().find(|f| f.code == code)
    }

    pub(crate) fn file_by_ref(&self, reference: &str) -> Option<&File> {
        let reference = reference.trim().trim_start_matches("./");
        self.files
            .iter()
            .find(|f| f.code == reference.to_lowercase() || f.path == reference)
    }

    pub(crate) fn title(&self, id: &str) -> String {
        let Some(item) = self.item(id) else {
            return id.to_owned();
        };
        let word = match item.kind.as_str() {
            "exercise" => "Exercise",
            "question" => "Question",
            "example" => "Example",
            _ => return item.title.clone(),
        };
        let reference = item.reference.as_deref().unwrap_or("");
        let number = reference.strip_prefix(['q', 'Q']).unwrap_or(reference);
        if !number.starts_with(|c: char| c.is_ascii_digit())
            || item
                .title
                .to_lowercase()
                .contains(&reference.to_lowercase())
        {
            return item.title.clone();
        }
        format!("{word} {number}: {}", item.title)
    }

    pub(crate) fn takes_out(&self, reference: &str) -> Vec<String> {
        let mut titles: Vec<String> = Vec::new();
        let candidates: Vec<&str> = match self.file(reference) {
            Some(file) => {
                let mut level: Vec<&Item> = self
                    .items
                    .iter()
                    .filter(|i| i.file.as_deref() == Some(file.code.as_str()) && i.parent.is_none())
                    .collect();
                while let [only] = level.as_slice() {
                    let below: Vec<&Item> = self
                        .children
                        .get(&only.id)
                        .into_iter()
                        .flatten()
                        .filter_map(|c| self.item(c))
                        .collect();
                    if below.is_empty() {
                        break;
                    }
                    level = below;
                }
                level.into_iter().map(|i| i.title.as_str()).collect()
            }
            None => self
                .item(reference)
                .map(|item| {
                    std::iter::once(item.title.as_str())
                        .chain(
                            self.children
                                .get(reference)
                                .into_iter()
                                .flatten()
                                .filter_map(|c| self.item(c))
                                .map(|c| c.title.as_str()),
                        )
                        .collect()
                })
                .unwrap_or_default(),
        };
        for title in candidates {
            let title = title.trim();
            if !title.is_empty() && !titles.iter().any(|t| t.eq_ignore_ascii_case(title)) {
                titles.push(title.to_owned());
            }
            if titles.len() == TAKES_OUT {
                break;
            }
        }
        titles
    }

    pub(crate) fn kind(&self, id: &str) -> &str {
        self.item(id).map_or("", |i| i.kind.as_str())
    }

    pub(crate) fn is_form(&self, id: &str) -> bool {
        matches!(self.kind(id), "form" | "bridge")
    }

    pub(crate) fn counted(&self, id: &str) -> bool {
        let split: &[&str] = match self.kind(id) {
            "idea" | "foundation" | "form" | "bridge" => &["idea", "form", "foundation"],
            "exercise" | "question" | "example" => &["exercise", "question", "example"],
            _ => return false,
        };
        self.children
            .get(id)
            .is_none_or(|children| children.iter().all(|c| !split.contains(&self.kind(c))))
    }

    pub(crate) fn has_forms(&self, id: &str) -> bool {
        self.children
            .get(id)
            .is_some_and(|children| children.iter().any(|c| self.kind(c) == "form"))
    }

    pub(crate) fn idea_of(&self, id: &str) -> Option<String> {
        self.ancestors(id)
            .into_iter()
            .find(|parent| !self.is_form(parent))
    }

    pub(crate) fn joined(&self, bridge: &str) -> Vec<String> {
        let mut ideas = Vec::new();
        let parent = self
            .item(bridge)
            .and_then(|i| i.parent.as_ref())
            .filter(|parent| matches!(self.kind(parent), "idea" | "form" | "foundation"));
        for used in self.uses.get(bridge).into_iter().flatten().chain(parent) {
            let idea = if self.kind(used) == "form" {
                self.idea_of(used).unwrap_or_else(|| used.clone())
            } else {
                used.clone()
            };
            if self.kind(&idea) != "task" && !ideas.contains(&idea) {
                ideas.push(idea);
            }
        }
        ideas
    }

    fn ancestors(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = self.item(id).and_then(|i| i.parent.clone());
        while let Some(parent) = at {
            if out.contains(&parent) {
                break;
            }
            at = self.item(&parent).and_then(|i| i.parent.clone());
            out.push(parent);
        }
        out
    }

    pub(crate) fn top(&self, id: &str) -> String {
        self.ancestors(id)
            .last()
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    }

    pub(crate) fn descendants(&self, id: &str, out: &mut Vec<String>) {
        for child in self.children.get(id).into_iter().flatten() {
            out.push(child.clone());
            self.descendants(child, out);
        }
    }

    fn state_for(&self, rows: &BTreeMap<&str, &ScopeRow>, item: &Item) -> Option<String> {
        if let Some(row) = rows.get(item.id.as_str()) {
            return Some(row.state.clone());
        }
        for parent in self.ancestors(&item.id) {
            if let Some(row) = rows.get(parent.as_str()) {
                return Some(row.state.clone());
            }
        }
        item.file
            .as_deref()
            .and_then(|file| rows.get(file))
            .map(|row| row.state.clone())
    }

    pub(crate) fn in_scope(&self, slug: &str) -> Scoped {
        let rows = self.scope.get(slug).cloned().unwrap_or_default();
        let by_ref: BTreeMap<&str, &ScopeRow> =
            rows.iter().map(|r| (r.reference.as_str(), r)).collect();
        let mut order: Vec<String> = Vec::new();
        let mut seen = BTreeSet::new();
        for row in rows.iter().filter(|r| r.state == "in") {
            let mut ids = Vec::new();
            if self.file(&row.reference).is_some() {
                ids.extend(
                    self.items
                        .iter()
                        .filter(|i| i.file.as_deref() == Some(row.reference.as_str()))
                        .map(|i| i.id.clone()),
                );
            } else if self.item(&row.reference).is_some() {
                ids.push(row.reference.clone());
                self.descendants(&row.reference, &mut ids);
            }
            for id in ids {
                if seen.insert(id.clone()) {
                    order.push(id);
                }
            }
        }
        let mut cut = Vec::new();
        let items = order
            .into_iter()
            .filter(|id| {
                let item = &self.items[self.index[id]];
                if item.kind == "task" {
                    return false;
                }
                match self.state_for(&by_ref, item).as_deref() {
                    Some("cut") => {
                        cut.push(id.clone());
                        false
                    }
                    _ => true,
                }
            })
            .collect::<Vec<_>>();
        let mut cut_seen: BTreeSet<String> = cut.iter().cloned().collect();
        for item in &self.items {
            if item.kind != "task"
                && !cut_seen.contains(&item.id)
                && self.state_for(&by_ref, item).as_deref() == Some("cut")
            {
                cut_seen.insert(item.id.clone());
                cut.push(item.id.clone());
            }
        }
        let mut items = items;
        let placed: BTreeSet<String> = items.iter().cloned().collect();
        items.extend(
            self.items
                .iter()
                .filter(|i| {
                    i.kind == "bridge" && !placed.contains(&i.id) && !cut_seen.contains(&i.id)
                })
                .filter(|i| {
                    self.uses
                        .get(&i.id)
                        .is_some_and(|used| used.iter().all(|u| placed.contains(u)))
                })
                .map(|i| i.id.clone()),
        );
        let cuts = rows.iter().filter(|r| r.state == "cut").cloned().collect();
        Scoped { items, cut, cuts }
    }

    pub(crate) fn is_cut(&self, slug: &str, id: &str) -> bool {
        let rows = self.scope.get(slug).map(Vec::as_slice).unwrap_or(&[]);
        let by_ref: BTreeMap<&str, &ScopeRow> =
            rows.iter().map(|r| (r.reference.as_str(), r)).collect();
        let cut = |id: &str| {
            self.item(id)
                .is_some_and(|item| self.state_for(&by_ref, item).as_deref() == Some("cut"))
        };
        cut(id)
            || self
                .uses
                .get(id)
                .is_some_and(|used| !used.is_empty() && used.iter().all(|u| cut(u)))
    }
}

pub(crate) struct Scoped {
    pub(crate) items: Vec<String>,
    pub(crate) cut: Vec<String>,
    pub(crate) cuts: Vec<ScopeRow>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Record {
    pub(crate) asked: usize,
    pub(crate) passes: usize,
}

#[derive(Default)]
pub(crate) struct Evidence {
    pub(crate) by_label: BTreeMap<String, Record>,
    pub(crate) due: BTreeSet<String>,
    pub(crate) read: bool,
    pub(crate) answered_at: Vec<i64>,
    pub(crate) detail: BTreeMap<String, crate::record::ItemEvidence>,
    pub(crate) marks: crate::record::PlanEvidence,
    pub(crate) earlier: super::earlier::Earlier,
}

impl Evidence {
    pub(crate) fn from_record(found: Option<crate::record::RecordEvidence>) -> Self {
        let mut evidence = Evidence::default();
        let Some(found) = found else {
            return evidence;
        };
        evidence.read = true;
        evidence.answered_at = found.practice_at;
        for (item, detail) in found.items {
            if detail.due {
                evidence.due.insert(item.clone());
            }
            let asked = detail.answers + detail.tests.len();
            if asked > 0 {
                evidence.by_label.insert(
                    item.clone(),
                    Record {
                        asked,
                        passes: detail.passes,
                    },
                );
            }
            evidence.detail.insert(item, detail);
        }
        evidence
    }

    pub(crate) fn detail_json(&self, id: &str) -> Value {
        let mut value = self.record_json(id);
        if let Some(on) = self.earlier.on(id) {
            value["earlier"] = on.to_json(self.of(id).asked > 0);
        }
        value
    }

    pub(crate) fn worked_on_earlier(&self, id: &str) -> bool {
        self.of(id).asked == 0 && self.earlier.on(id).is_some_and(|on| on.worked())
    }

    fn record_json(&self, id: &str) -> Value {
        let Some(d) = self.detail.get(id) else {
            return json!({"answers": 0, "passes": 0, "shown": 0, "due": false});
        };
        let day = |ms: Option<i64>| ms.map(|ms| crate::sittings::local_day(ms).to_string());
        json!({
            "answers": d.answers,
            "passes": d.passes,
            "steps": d.steps,
            "practised": d.practised,
            "helped": d.helped,
            "missed": d.missed,
            "shown": d.shown,
            "tests": d.tests.iter().map(|(test, mark, at)| json!({"test": test, "mark": mark, "day": day(Some(*at))})).collect::<Vec<_>>(),
            "first_day": day(d.first_ms),
            "last_day": day(d.last_ms),
            "last_shown_day": day(d.last_shown_ms),
            "choice": d.choice,
            "note": d.note,
            "noticed": d.noticed,
            "due": d.due,
        })
    }

    pub(crate) fn pace(&self) -> Option<(f64, usize)> {
        let mut times = self.answered_at.clone();
        times.sort_unstable();
        let mut gaps = times
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) as f64 / 60_000.0)
            .filter(|minutes| *minutes > 0.5 && *minutes <= 90.0)
            .collect::<Vec<_>>();
        if gaps.len() < 5 {
            return None;
        }
        gaps.sort_by(|a, b| a.total_cmp(b));
        let middle = gaps.len() / 2;
        let median = if gaps.len() % 2 == 0 {
            (gaps[middle - 1] + gaps[middle]) / 2.0
        } else {
            gaps[middle]
        };
        Some(((median * 10.0).round() / 10.0, gaps.len()))
    }

    pub(crate) fn of(&self, id: &str) -> Record {
        self.by_label.get(id).cloned().unwrap_or_default()
    }

    pub(crate) fn due(&self, id: &str) -> bool {
        self.due.contains(id)
    }

    pub(crate) fn on_record(&self, id: &str) -> bool {
        self.earlier.on(id).is_some()
            || self.detail.get(id).is_some_and(|detail| {
                self.of(id).asked > 0 || detail.shown > 0 || detail.choice.is_some()
            })
    }

    pub(crate) fn tried(&self, map: &Map, id: &str) -> bool {
        self.of(id).asked > 0 || (map.is_form(id) && !tried_by(map, &self.marks, id).is_empty())
    }

    pub(crate) fn words(&self, map: &Map, id: &str) -> String {
        if self.on_record(id) || !map.is_form(id) {
            return self.phrase(id);
        }
        let through = tried_by(map, &self.marks, id);
        if through.is_empty() {
            return self.phrase(id);
        }
        format!(
            "tried through {}",
            through
                .iter()
                .map(|id| format!("`{id}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    pub(crate) fn phrase(&self, id: &str) -> String {
        let earlier = self.earlier.on(id);
        let mut text = match self.detail.get(id) {
            Some(detail)
                if self.of(id).asked > 0 || detail.shown > 0 || detail.choice.is_some() =>
            {
                detail.facts.clone()
            }
            _ if earlier.is_some() => "not asked on this record yet".to_owned(),
            _ => "never asked".to_owned(),
        };
        if let Some(on) = earlier {
            if self.worked_on_earlier(id) {
                text = format!("worked on earlier, {text}");
            }
            text.push_str("; ");
            text.push_str(&on.words());
        }
        if self.due(id) {
            text.push_str("; due");
        }
        text
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) items: usize,
    pub(crate) never_asked: usize,
    pub(crate) no_pass: usize,
    pub(crate) due: usize,
}

impl Counts {
    pub(crate) fn add(&mut self, map: &Map, evidence: &Evidence, id: &str) {
        let record = evidence.of(id);
        self.items += 1;
        if !evidence.tried(map, id) {
            self.never_asked += 1;
        }
        if record.passes == 0 {
            self.no_pass += 1;
        }
        if evidence.due(id) {
            self.due += 1;
        }
    }

    pub(crate) fn to_json(self) -> Value {
        json!({
            "items": self.items,
            "never_asked": self.never_asked,
            "no_blank_page_pass": self.no_pass,
            "due": self.due,
        })
    }
}

pub(crate) struct Planned {
    pub(crate) asked_by: BTreeMap<String, Vec<String>>,
    pub(crate) carried_by: BTreeMap<String, (String, Option<String>)>,
    pub(crate) in_block: BTreeMap<String, i64>,
}

pub(crate) fn planned(map: &Map, slug: &str, marks: &crate::record::PlanEvidence) -> Planned {
    let mut asked_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut in_block = BTreeMap::new();
    for block in map.blocks.get(slug).into_iter().flatten() {
        for section in &block.sections {
            in_block.entry(section.clone()).or_insert(block.n);
            let mut under = Vec::new();
            map.descendants(section, &mut under);
            for id in under {
                in_block.entry(id).or_insert(block.n);
            }
        }
        for task in &block.tasks {
            if block.done.is_some() && task_state(map, slug, task, marks) == TaskState::Left {
                continue;
            }
            let tag = format!("{} (block {})", task, block.n);
            asked_by.entry(task.clone()).or_default().push(tag.clone());
            for used in map.reaches(task).into_iter().skip(1) {
                asked_by.entry(used).or_default().push(tag.clone());
            }
        }
    }
    let scheduled: BTreeSet<&String> = map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .flat_map(|b| b.tasks.iter())
        .collect();
    let carried_by = map
        .carried
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|c| scheduled.contains(&c.by))
        .map(|c| (c.idea.clone(), (c.by.clone(), c.reserve.clone())))
        .collect();
    Planned {
        asked_by,
        carried_by,
        in_block,
    }
}

impl Planned {
    pub(crate) fn asked(&self, id: &str) -> bool {
        self.asked_by.contains_key(id) || self.carried_by.contains_key(id)
    }

    pub(crate) fn needs_a_task(
        &self,
        map: &Map,
        evidence: &Evidence,
        in_scope: &BTreeSet<&String>,
        id: &str,
    ) -> bool {
        if map.is_form(id) {
            return !self.asked_by.contains_key(id) && !evidence.tried(map, id);
        }
        !self.asked(id) && !map.is_spare(in_scope, id)
    }
}

pub(crate) fn reach_of(map: &Map, evidence: &Evidence, id: &str) -> Value {
    let mut inside = vec![id.to_owned()];
    map.descendants(id, &mut inside);
    let inside_set: BTreeSet<&String> = inside.iter().collect();
    let mut used: Vec<String> = Vec::new();
    for from in &inside {
        for target in map.uses.get(from).into_iter().flatten() {
            if !inside_set.contains(target) && !used.contains(target) {
                used.push(target.clone());
            }
        }
    }
    let mut counts = Counts::default();
    for used in &used {
        counts.add(map, evidence, used);
    }
    let item = map.item(id);
    json!({
        "id": id,
        "title": item.map(|i| i.title.clone()),
        "kind": item.map(|i| i.kind.clone()),
        "inside": inside.len() - 1,
        "uses": counts.items,
        "never_asked": counts.never_asked,
        "no_blank_page_pass": counts.no_pass,
        "due": counts.due,
        "itself": evidence.phrase(id),
    })
}

pub(crate) fn days_left(at: Option<&str>, today: NaiveDate) -> Option<i64> {
    let date = NaiveDate::parse_from_str(at?.get(..10)?, "%Y-%m-%d").ok()?;
    Some((date - today).num_days())
}

#[derive(Clone, Debug)]
pub(crate) struct Weight {
    pub(crate) id: String,
    pub(crate) material: u32,
    pub(crate) unit: &'static str,
    pub(crate) listed: usize,
    pub(crate) paper_marks: f64,
    pub(crate) expected: f64,
    pub(crate) share: f64,
    pub(crate) beyond: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub(crate) title: String,
    pub(crate) share: f64,
    pub(crate) asks: BTreeMap<String, f64>,
}

fn asked_with(map: &Map, id: &str) -> Vec<String> {
    let mut inside = vec![id.to_owned()];
    map.descendants(id, &mut inside);
    if crate::record::asks_what_it_uses(map.kind(id)) {
        inside.extend(map.uses.get(id).into_iter().flatten().cloned());
    }
    inside
}

struct LiveSlot<'a> {
    slot: &'a SlotWrite,
    asks: Vec<(&'a str, Vec<String>)>,
}

fn live_slots<'a>(map: &'a Map, slug: &str) -> Vec<LiveSlot<'a>> {
    let scoped = map.in_scope(slug);
    let cut: BTreeSet<&String> = scoped.cut.iter().collect();
    let placed: BTreeSet<&String> = scoped.items.iter().collect();
    let can_ask = |inside: &[String]| {
        placed.is_empty()
            || inside
                .iter()
                .any(|id| placed.contains(id) && !cut.contains(id))
    };
    map.target(slug)
        .into_iter()
        .flat_map(|target| &target.forecast.slots)
        .filter_map(|slot| {
            let asks = slot
                .items
                .iter()
                .filter(|id| map.item(id).is_some() && !cut.contains(*id))
                .map(|id| (id.as_str(), asked_with(map, id)))
                .filter(|(_, inside)| can_ask(inside))
                .collect::<Vec<_>>();
            (!asks.is_empty()).then_some(LiveSlot { slot, asks })
        })
        .collect()
}

pub(crate) fn whole_paper(forecast: &ForecastWrite) -> f64 {
    let slots: f64 = forecast.slots.iter().map(|slot| slot.marks).sum();
    forecast.marks.unwrap_or(0.0).max(slots)
}

pub(crate) fn slots(map: &Map, slug: &str) -> Vec<Slot> {
    let whole = map
        .target(slug)
        .map_or(0.0, |target| whole_paper(&target.forecast));
    live_slots(map, slug)
        .into_iter()
        .map(|LiveSlot { slot, asks: live }| {
            let mut asks: BTreeMap<String, f64> = BTreeMap::new();
            let listed = live.len() as f64;
            for (at, (_, inside)) in live.into_iter().enumerate() {
                let likely = 2.0 * (listed - at as f64) / (listed + 1.0);
                for one in inside {
                    let kept = asks.entry(one).or_insert(0.0);
                    *kept = kept.max(likely);
                }
            }
            Slot {
                title: slot.title.clone(),
                share: 100.0 * slot.marks * slot.sure.chance() / whole,
                asks,
            }
        })
        .collect()
}

pub(crate) const SHARE_FLOOR: f64 = 1.0 / 3.0;

pub(crate) fn weights(map: &Map, slug: &str) -> Vec<Weight> {
    let scoped = map.in_scope(slug);
    let in_scope: BTreeSet<&String> = scoped.items.iter().collect();
    let tops = scoped
        .items
        .iter()
        .filter(|id| {
            let item = &map.items[map.index[*id]];
            matches!(item.kind.as_str(), "section" | "reading" | "idea")
                && item.parent.as_ref().is_none_or(|p| !in_scope.contains(p))
        })
        .cloned()
        .collect::<Vec<_>>();
    let cut: BTreeSet<&String> = scoped.cut.iter().collect();
    let elsewhere: BTreeSet<String> = map
        .targets
        .iter()
        .filter(|target| target.slug != slug)
        .flat_map(|target| map.in_scope(&target.slug).items)
        .filter(|id| !in_scope.contains(id) && !cut.contains(id))
        .collect();
    let exercises = map
        .items
        .iter()
        .filter(|item| item.kind == "exercise" && !cut.contains(&item.id))
        .filter(|item| {
            in_scope.contains(&item.id)
                || !map
                    .uses
                    .get(&item.id)
                    .into_iter()
                    .flatten()
                    .any(|used| elsewhere.contains(used))
        })
        .map(|item| &item.id)
        .collect::<Vec<_>>();
    let inside_of = tops
        .iter()
        .map(|id| {
            let mut inside = vec![id.clone()];
            map.descendants(id, &mut inside);
            inside.into_iter().collect::<BTreeSet<String>>()
        })
        .collect::<Vec<_>>();
    let touches = |id: &String, inside: &BTreeSet<String>| {
        inside.contains(id)
            || map.uses.get(id).is_some_and(|used| {
                used.iter().any(|u| {
                    inside.contains(u)
                        || (map.kind(u) == "bridge"
                            && map.joined(u).iter().any(|idea| inside.contains(idea)))
                })
            })
    };
    let mut paper = vec![0.0; tops.len()];
    for question in map
        .items
        .iter()
        .filter(|i| i.kind == "question" && i.marks.is_some_and(|m| m > 0.0))
    {
        let mut from = vec![question.id.clone()];
        from.extend(
            map.traces
                .iter()
                .filter(|t| t.question == question.id)
                .map(|t| t.source.clone()),
        );
        let hit = inside_of
            .iter()
            .enumerate()
            .filter(|(_, inside)| from.iter().any(|id| touches(id, inside)))
            .map(|(at, _)| at)
            .collect::<Vec<_>>();
        for at in &hit {
            paper[*at] += question.marks.unwrap_or(0.0) / hit.len() as f64;
        }
    }
    let mut expected = vec![0.0; tops.len()];
    let foretold = map
        .target(slug)
        .map_or(0.0, |target| whole_paper(&target.forecast));
    for LiveSlot { slot, asks } in live_slots(map, slug) {
        let hits = asks
            .iter()
            .map(|(id, _)| {
                let id = (*id).to_owned();
                (0..tops.len())
                    .filter(|at| touches(&id, &inside_of[*at]))
                    .collect::<Vec<_>>()
            })
            .filter(|hit| !hit.is_empty())
            .collect::<Vec<_>>();
        for hit in &hits {
            for at in hit {
                expected[*at] += slot.marks * slot.sure.chance() / (hits.len() * hit.len()) as f64;
            }
        }
    }
    let placed: f64 = expected.iter().sum();
    let sure = if foretold > 0.0 {
        placed / foretold
    } else {
        0.0
    };
    let mut rows = tops
        .iter()
        .enumerate()
        .map(|(at, id)| {
            let item = &map.items[map.index[id]];
            let inside = &inside_of[at];
            let pages = item
                .file
                .as_deref()
                .and_then(|f| map.file(f))
                .is_some_and(|f| f.path.to_lowercase().ends_with(".pdf"));
            let (material, unit) = if pages {
                (
                    item.end
                        .zip(item.start)
                        .map_or(1, |(end, start)| end.saturating_sub(start) + 1),
                    "pages",
                )
            } else {
                (
                    inside
                        .iter()
                        .filter(|i| map.items[map.index[*i]].origin == "extracted")
                        .count()
                        .max(1) as u32,
                    "headings",
                )
            };
            let listed = exercises
                .iter()
                .filter(|exercise| touches(exercise, inside))
                .count();
            Weight {
                id: id.clone(),
                material,
                unit,
                listed,
                paper_marks: (paper[at] * 10.0).round() / 10.0,
                expected: (expected[at] * 10.0).round() / 10.0,
                share: 0.0,
                beyond: 0.0,
            }
        })
        .collect::<Vec<_>>();
    let has_ideas = |inside: &BTreeSet<String>| {
        inside
            .iter()
            .any(|id| matches!(map.kind(id), "idea" | "foundation" | "form"))
    };
    let taught = inside_of.iter().any(has_ideas);
    let asks = rows
        .iter()
        .enumerate()
        .map(|(at, row)| {
            !taught
                || row.listed > 0
                || paper[at] > 0.0
                || expected[at] > 0.0
                || has_ideas(&inside_of[at])
                || inside_of[at]
                    .iter()
                    .any(|id| matches!(map.kind(id), "bridge" | "exercise" | "question"))
        })
        .collect::<Vec<_>>();
    let asking = asks.iter().filter(|asks| **asks).count().max(1);
    let sections = rows.len() as f64;
    let material_total: f64 = rows
        .iter()
        .zip(&asks)
        .filter(|(_, asks)| **asks)
        .map(|(r, _)| f64::from(r.material))
        .sum();
    let listed_total: f64 = rows.iter().map(|r| r.listed as f64).sum();
    let paper_total: f64 = paper.iter().sum();
    for (at, row) in rows.iter_mut().enumerate() {
        let mut emphasis = Vec::new();
        if listed_total > 0.0 {
            emphasis.push(row.listed as f64 / listed_total);
        }
        if paper_total > 0.0 {
            emphasis.push(paper[at] / paper_total);
        }
        if emphasis.is_empty() && material_total > 0.0 {
            emphasis.push(if asks[at] {
                f64::from(row.material) / material_total
            } else {
                0.0
            });
        }
        let emphasis = if emphasis.is_empty() {
            1.0 / sections
        } else {
            emphasis.iter().sum::<f64>() / emphasis.len() as f64
        };
        let beyond = (1.0 - sure) * emphasis;
        let foreseen = if placed > 0.0 {
            sure * expected[at] / placed
        } else {
            0.0
        };
        let floor = if asks[at] {
            SHARE_FLOOR / asking as f64
        } else {
            0.0
        };
        let percent =
            |emphasis: f64| ((floor + (1.0 - SHARE_FLOOR) * emphasis) * 1000.0).round() / 10.0;
        row.share = percent(foreseen + beyond);
        row.beyond = percent(beyond);
    }
    rows
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Topic {
    pub(crate) id: String,
    pub(crate) share: f64,
    pub(crate) beyond: f64,
}

pub(crate) fn topics(map: &Map, slug: &str) -> BTreeMap<String, Topic> {
    let mut topics: BTreeMap<String, Topic> = BTreeMap::new();
    for weight in weights(map, slug) {
        let mut inside = vec![weight.id.clone()];
        map.descendants(&weight.id, &mut inside);
        for id in inside {
            topics.insert(
                id,
                Topic {
                    id: weight.id.clone(),
                    share: weight.share,
                    beyond: weight.beyond,
                },
            );
        }
    }
    let mut left = map.in_scope(slug).items;
    left.sort_by_key(|id| !map.is_form(id));
    for id in left {
        if topics.contains_key(&id) {
            continue;
        }
        let joined = if map.kind(&id) == "bridge" {
            map.joined(&id)
        } else {
            Default::default()
        };
        let most = map
            .uses
            .get(&id)
            .into_iter()
            .flatten()
            .chain(joined.iter())
            .filter_map(|used| topics.get(used).cloned())
            .max_by(|a, b| a.share.total_cmp(&b.share));
        if let Some(most) = most {
            topics.insert(id, most);
        }
    }
    topics
}

pub(crate) fn share_basis(weights: &[Weight]) -> &'static str {
    if weights.iter().any(|w| w.expected > 0.0) {
        return "the paper this plan expects, as far as it is sure of it, and past that the listed exercises and past papers";
    }
    let listed = weights.iter().any(|w| w.listed > 0);
    let papers = weights.iter().any(|w| w.paper_marks > 0.0);
    match (listed, papers) {
        (true, true) => {
            "the instructor's listed exercises and the marks the instructor's past papers gave"
        }
        (true, false) => "the instructor's listed exercises",
        (false, true) => "the marks the instructor's past papers gave",
        (false, false) => {
            "its slides or pages, as the map has no listed exercise and no past paper with marks"
        }
    }
}

fn spare_kind(kind: &str) -> bool {
    matches!(kind, "exercise" | "example")
}

impl Map {
    pub(crate) fn is_spare(&self, in_scope: &BTreeSet<&String>, id: &str) -> bool {
        let kind = self.kind(id);
        (spare_kind(kind) || kind == "question")
            && self.uses.get(id).is_some_and(|used| {
                used.iter().any(|u| {
                    in_scope.contains(u)
                        && (self.is_form(u)
                            || (spare_kind(kind)
                                && !spare_kind(self.kind(u))
                                && !matches!(self.kind(u), "question" | "task")))
                })
            })
    }

    pub(crate) fn knowledge_type(&self, id: &str) -> Option<&str> {
        let own = |id: &str| self.item(id)?.knowledge_type.as_deref();
        own(id).or_else(|| own(&self.idea_of(id).filter(|_| self.kind(id) == "form")?))
    }

    pub(crate) fn reaches(&self, task: &str) -> Vec<String> {
        let mut reached = vec![task.to_owned()];
        let mut at = 0;
        while at < reached.len() {
            let id = reached[at].clone();
            let through = at == 0 || self.is_form(&id);
            let used = self.uses.get(&id).into_iter().flatten().filter(|_| through);
            let idea = self.idea_of(&id).filter(|_| self.kind(&id) == "form");
            for next in used.cloned().chain(idea) {
                if !reached.contains(&next) {
                    reached.push(next);
                }
            }
            at += 1;
        }
        reached
    }

    pub(crate) fn asks(&self, task: &str) -> Vec<String> {
        match self.uses.get(task) {
            Some(used) if !used.is_empty() => used.clone(),
            _ => vec![task.to_owned()],
        }
    }
}

pub(crate) struct Listed {
    pub(crate) in_scope: usize,
    pub(crate) set: usize,
    pub(crate) carried: usize,
    pub(crate) in_reserve: Vec<String>,
    pub(crate) no_use_links: Vec<String>,
}

pub(crate) fn listed(map: &Map, slug: &str, marks: &crate::record::PlanEvidence) -> Listed {
    let scoped = map.in_scope(slug);
    let in_scope: BTreeSet<&String> = scoped.items.iter().collect();
    let plan = planned(map, slug, marks);
    let set: BTreeSet<&String> = map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .flat_map(|b| b.tasks.iter())
        .collect();
    let mut out = Listed {
        in_scope: 0,
        set: 0,
        carried: 0,
        in_reserve: Vec::new(),
        no_use_links: Vec::new(),
    };
    for id in scoped
        .items
        .iter()
        .filter(|id| map.item(id).is_some_and(|i| i.kind == "exercise"))
    {
        out.in_scope += 1;
        if set.contains(id) {
            out.set += 1;
        } else if plan.carried_by.contains_key(id) {
            out.carried += 1;
        } else if map.is_spare(&in_scope, id) {
            out.in_reserve.push(id.clone());
        } else {
            out.no_use_links.push(id.clone());
        }
    }
    out
}

fn is_a_part(reference: &str, whole: &str) -> bool {
    let Some(rest) = reference.strip_prefix(whole) else {
        return false;
    };
    let part = rest.trim_start_matches(['.', '-', '_', ' ', '(']);
    let apart = part.len() < rest.len();
    let part = part.trim_end_matches(')');
    let letters = part.chars().all(|c| c.is_ascii_alphabetic());
    let digits = part.chars().all(|c| c.is_ascii_digit());
    let roman = part.len() <= 4 && part.chars().all(|c| matches!(c, 'i' | 'v' | 'x'));
    !part.is_empty() && (roman || part.len() <= 2) && (letters || (apart && digits))
}

pub(crate) fn answered_at(map: &Map, marks: &crate::record::PlanEvidence, id: &str) -> Option<i64> {
    let own_ref = map
        .item(id)
        .filter(|i| i.kind == "task")
        .and_then(|i| i.reference.as_deref());
    let parts = marks
        .answered
        .range::<str, _>((Bound::Excluded(id), Bound::Unbounded))
        .take_while(|(reference, _)| reference.starts_with(id))
        .filter(|(reference, _)| map.item(reference).is_none() && is_a_part(reference, id))
        .map(|(_, at)| at);
    [
        marks.marked.get(id),
        marks.answered.get(id),
        own_ref.and_then(|r| marks.answered.get(r)),
    ]
    .into_iter()
    .flatten()
    .chain(parts)
    .max()
    .copied()
}

pub(crate) fn tried_by(map: &Map, marks: &crate::record::PlanEvidence, id: &str) -> Vec<String> {
    let mut asking = vec![id.to_owned()];
    let mut at = 0;
    while at < asking.len() {
        for user in map.used_by.get(&asking[at]).into_iter().flatten() {
            if crate::record::asks_what_it_uses(map.kind(user)) && !asking.contains(user) {
                asking.push(user.clone());
            }
        }
        at += 1;
    }
    asking.retain(|id| answered_at(map, marks, id).is_some());
    asking
}

pub(crate) struct Form {
    pub(crate) id: String,
    pub(crate) tried: bool,
    pub(crate) tasks: Vec<String>,
    pub(crate) cut: bool,
}

impl Form {
    pub(crate) fn state(&self) -> String {
        match (self.cut, self.tried, self.tasks.is_empty()) {
            (true, ..) => "cut".to_owned(),
            (_, true, true) => "tried".to_owned(),
            (_, true, false) => format!("tried; again in {}", self.tasks.join(", ")),
            (_, false, true) => "no task".to_owned(),
            (_, false, false) => format!("in {}", self.tasks.join(", ")),
        }
    }

    pub(crate) fn missing(&self) -> bool {
        !self.cut && !self.tried && self.tasks.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Forms {
    pub(crate) all: BTreeMap<String, Form>,
    pub(crate) ideas: Vec<(String, Vec<String>)>,
    pub(crate) without: Vec<String>,
    pub(crate) no_form_link: Vec<String>,
}

impl Forms {
    pub(crate) fn missing(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for id in self.ideas.iter().flat_map(|(_, forms)| forms) {
            if self.all[id].missing() && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
    }
}

pub(crate) fn forms(map: &Map, slug: &str, marks: &crate::record::PlanEvidence) -> Forms {
    let scoped = map.in_scope(slug);
    let plan = planned(map, slug, marks);
    let mut out = Forms::default();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    let mut under = |idea: String, form: &str, ideas: &mut Vec<(String, Vec<String>)>| {
        let place = *at.entry(idea.clone()).or_insert_with(|| {
            ideas.push((idea, Vec::new()));
            ideas.len() - 1
        });
        if !ideas[place].1.iter().any(|id| id == form) {
            ideas[place].1.push(form.to_owned());
        }
    };
    let cut: BTreeSet<&String> = scoped.cut.iter().collect();
    for id in scoped.items.iter().chain(&scoped.cut) {
        match map.kind(id) {
            "idea" | "foundation" if !cut.contains(id) => {
                if !map.has_forms(id) && map.counted(id) {
                    out.without.push(id.clone());
                }
                for child in map.children.get(id).into_iter().flatten() {
                    if map.kind(child) == "form" {
                        under(id.clone(), child, &mut out.ideas);
                    }
                }
            }
            "form" => {
                if let Some(idea) = map.idea_of(id) {
                    under(idea, id, &mut out.ideas);
                }
            }
            "bridge" => {
                for idea in map.joined(id) {
                    under(idea, id, &mut out.ideas);
                }
            }
            "exercise" | "question" | "example" if !cut.contains(id) && map.counted(id) => {
                let used = map.uses.get(id).map(Vec::as_slice).unwrap_or(&[]);
                if !used.iter().any(|u| map.is_form(u)) && used.iter().any(|u| map.has_forms(u)) {
                    out.no_form_link.push(id.clone());
                }
            }
            _ => {}
        }
    }
    out.ideas.retain(|(idea, _)| !cut.contains(idea));
    for id in out.ideas.iter().flat_map(|(_, forms)| forms) {
        out.all.entry(id.clone()).or_insert_with(|| Form {
            id: id.clone(),
            tried: !tried_by(map, marks, id).is_empty(),
            tasks: plan.asked_by.get(id).cloned().unwrap_or_default(),
            cut: cut.contains(id),
        });
    }
    out.without
        .retain(|idea| !out.ideas.iter().any(|(id, _)| id == idea));
    out
}

pub(crate) fn still_owed(
    map: &Map,
    slug: &str,
    block: &Block,
    marks: &crate::record::PlanEvidence,
) -> Vec<String> {
    block
        .tasks
        .iter()
        .filter(|task| {
            task_state(map, slug, task, marks) == TaskState::Left && !map.is_cut(slug, task)
        })
        .cloned()
        .collect()
}

pub(crate) fn owed(
    map: &Map,
    slug: &str,
    marks: &crate::record::PlanEvidence,
    now_ms: i64,
) -> Vec<LeftOut> {
    let mut out: Vec<LeftOut> = map.left_out.get(slug).cloned().unwrap_or_default();
    let mut add = |item: &str, what: &str, from: &str| {
        if !out.iter().any(|row| row.item == item) {
            out.push(LeftOut {
                item: item.to_owned(),
                what: what.to_owned(),
                from: from.to_owned(),
                at_ms: now_ms,
            });
        }
    };
    for block in map.blocks.get(slug).into_iter().flatten() {
        let tasks = still_owed(map, slug, block, marks)
            .into_iter()
            .filter(|task| answered_at(map, marks, task).is_none())
            .collect::<Vec<_>>();
        for task in &tasks {
            add(task, "task", &block.title);
            for asked in map.asks(task) {
                if map.is_form(&asked) && tried_by(map, marks, &asked).is_empty() {
                    add(&asked, "form", &block.title);
                }
            }
        }
        if block.done.is_none() && (block.tasks.is_empty() || !tasks.is_empty()) {
            for section in &block.sections {
                add(section, "section", &block.title);
            }
        }
    }
    out
}

fn ideas_behind(map: &Map, form: &str) -> Vec<String> {
    match map.kind(form) {
        "bridge" => map.joined(form),
        "form" => map.idea_of(form).into_iter().collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn asked_by_others(
    map: &Map,
    slug: &str,
    marks: &crate::record::PlanEvidence,
    task: &str,
) -> bool {
    let asks = map.asks(task);
    if !asks.iter().any(|asked| map.is_form(asked)) {
        return false;
    }
    let mut others: BTreeSet<String> = map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|b| b.done.is_none())
        .flat_map(|b| &b.tasks)
        .filter(|other| *other != task)
        .flat_map(|other| map.asks(other))
        .collect();
    for asked in others.clone().iter().chain(&asks) {
        others.extend(ideas_behind(map, asked));
    }
    asks.iter()
        .filter(|asked| map.is_form(asked) || map.counted(asked) || map.has_forms(asked))
        .all(|asked| others.contains(asked) || !tried_by(map, marks, asked).is_empty())
}

pub(crate) fn left_out(
    map: &Map,
    slug: &str,
    marks: &crate::record::PlanEvidence,
    rows: &[LeftOut],
) -> Vec<LeftOut> {
    let open = map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|b| b.done.is_none())
        .collect::<Vec<_>>();
    let tasks: BTreeSet<&String> = open.iter().flat_map(|b| &b.tasks).collect();
    let asks: BTreeSet<String> = tasks.iter().flat_map(|task| map.asks(task)).collect();
    let mut places: BTreeSet<String> = BTreeSet::new();
    for id in open
        .iter()
        .flat_map(|b| &b.sections)
        .chain(tasks.iter().copied())
        .chain(&asks)
    {
        places.insert(id.clone());
        places.extend(map.ancestors(id));
    }
    rows.iter()
        .filter(|row| map.item(&row.item).is_some() && !map.is_cut(slug, &row.item))
        .filter(|row| match row.what.as_str() {
            "task" => {
                !tasks.contains(&row.item)
                    && answered_at(map, marks, &row.item).is_none()
                    && !asked_by_others(map, slug, marks, &row.item)
            }
            "form" => !asks.contains(&row.item) && tried_by(map, marks, &row.item).is_empty(),
            _ => {
                !places.contains(&row.item)
                    && !map
                        .ancestors(&row.item)
                        .iter()
                        .any(|up| open.iter().any(|b| b.sections.contains(up)))
            }
        })
        .cloned()
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskState {
    Left,
    Done,
    Skipped,
}

pub(crate) fn task_state(
    map: &Map,
    slug: &str,
    task: &str,
    marks: &crate::record::PlanEvidence,
) -> TaskState {
    let Some(planned) = map.planned.get(slug).and_then(|p| p.get(task)).copied() else {
        return TaskState::Left;
    };
    if answered_at(map, marks, task).is_some_and(|at| at > planned) {
        return TaskState::Done;
    }
    let passed = map.asks(task).iter().all(|a| {
        marks
            .latest
            .get(a)
            .is_some_and(|(pass, at)| *pass && *at > planned)
    });
    if passed {
        TaskState::Skipped
    } else {
        TaskState::Left
    }
}

pub(crate) struct Ahead {
    pub(crate) next: Option<i64>,
    pub(crate) left: Vec<String>,
    pub(crate) skipped: Vec<(i64, String)>,
    pub(crate) broke: Vec<String>,
}

pub(crate) fn ahead(map: &Map, slug: &str, marks: &crate::record::PlanEvidence) -> Ahead {
    let mut out = Ahead {
        next: None,
        left: Vec::new(),
        skipped: Vec::new(),
        broke: Vec::new(),
    };
    for block in map
        .blocks
        .get(slug)
        .into_iter()
        .flatten()
        .filter(|b| b.done.is_none())
    {
        let mut left = Vec::new();
        for task in &block.tasks {
            match task_state(map, slug, task, marks) {
                TaskState::Left => left.push(task.clone()),
                TaskState::Skipped => out.skipped.push((block.n, task.clone())),
                TaskState::Done => {}
            }
            let planned = map.planned.get(slug).and_then(|p| p.get(task)).copied();
            for asked in map.asks(task) {
                let broke = marks
                    .latest
                    .get(&asked)
                    .is_some_and(|(pass, at)| !*pass && planned.is_some_and(|p| *at > p));
                if broke && !out.broke.contains(&asked) {
                    out.broke.push(asked);
                }
            }
        }
        if out.next.is_none() && (block.tasks.is_empty() || !left.is_empty()) {
            out.next = Some(block.n);
            out.left = left;
        }
    }
    out
}

pub(crate) fn block_items(map: &Map, block: &Block) -> BTreeSet<String> {
    let mut items = BTreeSet::new();
    for task in &block.tasks {
        items.insert(task.clone());
        if let Some(reference) = map
            .item(task)
            .filter(|i| i.kind == "task")
            .and_then(|i| i.reference.clone())
        {
            items.insert(reference);
        }
        items.extend(map.asks(task));
    }
    for section in &block.sections {
        items.insert(section.clone());
        let mut under = Vec::new();
        map.descendants(section, &mut under);
        items.extend(under);
    }
    items
}
