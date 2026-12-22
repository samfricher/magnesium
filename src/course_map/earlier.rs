use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};

use super::facts::{Evidence, Map};
use super::request::PlacementWrite;
use super::store::fail;
use crate::workspace::Workspace;

const ANSWERS_A_BATCH: usize = 50;
const ITEMS_PAGE_BYTES: usize = 24_000;
const PLACEMENTS_A_CALL: usize = 400;
const SHOWN: usize = 40;
const ON_ITEM: usize = 20;
const QUESTION_CHARS: usize = 400;
const NOTE_CHARS: usize = 100;
const CHECKS: [&str; 2] = ["test", "paper"];

const TO_PLACE: &str = "Answers recorded before this record, each with the older tutor's own name for its skill. to_place counts those no run has read yet, and any whose item has left the map. Place them once the items are on the map and before you write the schedule: action earlier lists them, action place records the item each one tested. A placed answer shows in its item's history and is never a pass.";
const PLACED: &str = "Answers recorded before this record. A placed one shows in its item's history and is never a pass. An unsorted one was read by a run and fits no item on the map.";
const READ_AGAIN: &str = "Answers recorded before this record. A placed one shows in its item's history and is never a pass. to_read_again counts unsorted answers a run read before the map gained items: action earlier lists them beside the items added since. Most stay unsorted; one is placed only on an added item that covers its question.";
const LISTED_AGAIN: &str = "A run read each of these answers against the map before, and no item then on it covered the question. added_since lists the items put on the map after that reading. Place an answer only on one of those items, and only when its title and source cover what the question asks. Otherwise send it with item null again: it stays unsorted, which is the usual result, and is not listed again until the map gains more items.";
const LISTED: &str = "Each answer has the older tutor's own name for its skill (label) and the question as it was asked. Place each on the one item it tested: the most specific item whose title and source cover what the question asks. Read the question first and the label second; answers that share a label usually share an item, but check each question. Never place by a shared word alone, and never on a task written for the plan. Send {\"action\":\"place\",\"placements\":[{\"answer\":\"...\",\"item\":\"...\"}]}, with item null when nothing on the map covers the question: that answer stays listed as unsorted. If you do not hold the map's item ids, read them first with items_page 1 to items_pages. Call earlier again for the next answers, until to_place is 0.";
const OUTLINE: &str = "Every item on the map, file by file, as id: title. An indented item sits inside the one above it. [kind] is given for anything but a section, then the pages (p.) or lines (l.) it covers, then what an exercise or question asks.";
const WORKED: &str = "Items in scope with an earlier answer that was right, unaided and cold, and not asked yet on this record. None is a pass: those answers were kept under other rules. The plan checks each once from a blank page before it teaches it again: the first block that works it opens with test and sets a task that asks it whole, and teaching follows only for what that check misses. Where its section also holds items the learner has never met, put these checks in a short test block of their own before it. taught_first names each one whose first block opens another way; it must be absent.";
const WAITING: &str = "Answers recorded before this record that no run has read yet. Place them once the items are on the map and before the schedule: action earlier lists them.";
const BEFORE_A_MAP: &str = "Answers recorded before this record, each under the older tutor's own name for its skill. Once the items are on the map, action earlier lists them and action place records the item each one tested.";
const ON_ITEM_NOTE: &str = "Answers recorded before this record and placed on this item. They are evidence of earlier work, kept under other rules, and none is a pass.";

#[derive(Clone, Debug)]
struct Placement {
    item: Option<String>,
    at_ms: i64,
}

fn stored(conn: &Connection) -> Result<BTreeMap<String, Placement>, String> {
    let mut statement = conn
        .prepare("SELECT answer, item, at_ms FROM earlier_placements ORDER BY placement_no")
        .map_err(fail)?;
    let rows = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Placement {
                    item: r.get(1)?,
                    at_ms: r.get(2)?,
                },
            ))
        })
        .map_err(fail)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(fail)?;
    Ok(rows.into_iter().collect())
}

pub(crate) struct Placing {
    items: BTreeMap<String, String>,
    placements: BTreeMap<String, Placement>,
    added: Vec<(String, i64)>,
}

impl Placing {
    pub(crate) fn load(conn: &Connection) -> Result<Self, String> {
        let mut statement = conn.prepare("SELECT id, title FROM items").map_err(fail)?;
        let items = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        let mut statement = conn
            .prepare("SELECT id, added_ms FROM items WHERE kind <> 'task' ORDER BY added_ms, id")
            .map_err(fail)?;
        let added = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        Ok(Self {
            items,
            placements: stored(conn)?,
            added,
        })
    }

    pub(crate) fn of(&self, answer: &str, label: &str) -> (Option<String>, Option<&'static str>) {
        if let Some(Placement { item: Some(id), .. }) = self.placements.get(answer)
            && self.items.contains_key(id)
        {
            return (Some(id.clone()), Some("model"));
        }
        match crate::attempts::placed(label, &self.items) {
            Some(id) => (Some(id), Some("name")),
            None => (None, None),
        }
    }

    pub(crate) fn to_place(&self, answer: &str, label: &str) -> bool {
        if self.of(answer, label).0.is_some() {
            return false;
        }
        self.placements.get(answer).is_none_or(|read| {
            read.item
                .as_ref()
                .is_some_and(|id| !self.items.contains_key(id))
        })
    }

    pub(crate) fn read_again(&self, answer: &str, label: &str) -> Option<i64> {
        if self.of(answer, label).0.is_some() {
            return None;
        }
        let read = self.placements.get(answer)?;
        let newest = self.added.last().map_or(0, |(_, at)| *at);
        (read.item.is_none() && newest > read.at_ms).then_some(read.at_ms)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OnItem {
    answers: usize,
    right_cold: usize,
    by_model: usize,
    last_at: String,
    last: String,
    last_mark: String,
}

fn one_answer(row: &Value) -> String {
    let mark = match row["mark"].as_str().unwrap_or("") {
        "declined" => return "declined to answer".to_owned(),
        "partly" => "partly right",
        mark => mark,
    };
    let help = match row["help"].as_str().unwrap_or("none") {
        "none" if row["cold"] == true => "unaided and cold",
        "none" => "unaided, not cold",
        "hint" => "with a hint",
        "step" => "with a step given",
        _ => "with the solution shown",
    };
    format!("{mark}, {help}")
}

fn right_cold(row: &Value) -> bool {
    row["mark"] == "right" && row["help"] == "none" && row["cold"] == true
}

impl OnItem {
    fn add(&mut self, row: &Value) {
        self.answers += 1;
        if right_cold(row) {
            self.right_cold += 1;
        }
        if row["placed_by"] == "model" {
            self.by_model += 1;
        }
        let at = row["answered_at"].as_str().unwrap_or("");
        if at >= self.last_at.as_str() {
            self.last_at = at.to_owned();
            self.last = one_answer(row);
            self.last_mark = row["mark"].as_str().unwrap_or("").to_owned();
        }
    }

    fn day(&self) -> &str {
        self.last_at.get(..10).unwrap_or(&self.last_at)
    }

    pub(crate) fn worked(&self) -> bool {
        self.right_cold > 0
    }

    pub(crate) fn words(&self) -> String {
        match (self.answers, self.right_cold) {
            (1, _) => format!(
                "before this record: 1 answer on {}, {}; not a pass",
                self.day(),
                self.last
            ),
            (n, 0) => format!(
                "before this record: {n} answers, none right, unaided and cold, the last on {} ({}); none is a pass",
                self.day(),
                self.last
            ),
            (n, k) => format!(
                "before this record: {k} of {n} answers right, unaided and cold, the last on {} ({}); none is a pass",
                self.day(),
                self.last
            ),
        }
    }

    pub(crate) fn to_json(&self, asked_here: bool) -> Value {
        json!({
            "answers": self.answers,
            "right_unaided_cold": self.right_cold,
            "last_day": self.day(),
            "last_mark": self.last_mark,
            "by_model": self.by_model,
            "worked_on_earlier": self.worked() && !asked_here,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MissedBefore {
    pub(crate) at_ms: i64,
    pub(crate) mark: String,
    pub(crate) help: String,
    pub(crate) sure: Option<String>,
    pub(crate) question: String,
}

#[derive(Debug, Default)]
pub(crate) struct Earlier {
    rows: Vec<Value>,
    to_place: BTreeSet<String>,
    again: BTreeMap<String, i64>,
    added: Vec<(String, i64)>,
    on: BTreeMap<String, OnItem>,
}

impl Earlier {
    pub(crate) fn read(workspace: &Workspace, conn: &Connection) -> Self {
        let placing = Placing::load(conn).ok();
        let Ok(rows) = crate::attempts::earlier_with(workspace, placing.as_ref()) else {
            return Self::default();
        };
        let to_place = rows
            .iter()
            .filter_map(|row| {
                let id = row["attempt_id"].as_str()?;
                placing
                    .as_ref()?
                    .to_place(id, row["label"].as_str().unwrap_or(""))
                    .then(|| id.to_owned())
            })
            .collect();
        let again = rows
            .iter()
            .filter_map(|row| {
                let id = row["attempt_id"].as_str()?;
                let read = placing
                    .as_ref()?
                    .read_again(id, row["label"].as_str().unwrap_or(""))?;
                Some((id.to_owned(), read))
            })
            .collect();
        let mut on: BTreeMap<String, OnItem> = BTreeMap::new();
        for row in &rows {
            if let Some(item) = row["item"].as_str() {
                on.entry(item.to_owned()).or_default().add(row);
            }
        }
        Self {
            rows,
            to_place,
            again,
            added: placing.map(|p| p.added).unwrap_or_default(),
            on,
        }
    }

    pub(crate) fn on(&self, id: &str) -> Option<&OnItem> {
        self.on.get(id)
    }

    pub(crate) fn items(&self) -> BTreeSet<String> {
        self.rows
            .iter()
            .filter(|row| row["mark"] != "declined")
            .filter_map(|row| row["item"].as_str().map(str::to_owned))
            .collect()
    }

    pub(crate) fn missed(&self) -> BTreeMap<String, MissedBefore> {
        let mut last: BTreeMap<String, MissedBefore> = BTreeMap::new();
        for row in &self.rows {
            let help = row["help"].as_str().unwrap_or("none");
            let mark = match row["mark"].as_str().unwrap_or("") {
                "declined" if help == "none" => continue,
                "declined" => "blank",
                mark => mark,
            };
            let (Some(item), Some(at_ms)) = (row["item"].as_str(), row["answered_ms"].as_i64())
            else {
                continue;
            };
            if last.get(item).is_some_and(|kept| kept.at_ms > at_ms) {
                continue;
            }
            last.insert(
                item.to_owned(),
                MissedBefore {
                    at_ms,
                    mark: mark.to_owned(),
                    help: help.to_owned(),
                    sure: row["confidence"].as_str().map(str::to_owned),
                    question: row["question"].as_str().unwrap_or("").to_owned(),
                },
            );
        }
        last.retain(|_, answer| answer.mark != "right" || answer.help != "none");
        last
    }

    pub(crate) fn counts(&self) -> Value {
        let by = |who: &str| self.rows.iter().filter(|r| r["placed_by"] == who).count();
        let placed = self.rows.iter().filter(|r| r["item"].is_string()).count();
        let mut value = json!({
            "total": self.rows.len(),
            "placed": placed,
            "by_model": by("model"),
            "by_name": by("name"),
            "unsorted": self.rows.len() - placed,
            "to_place": self.to_place.len(),
        });
        if !self.again.is_empty() {
            value["to_read_again"] = json!(self.again.len());
        }
        value
    }

    pub(crate) fn full(&self) -> Value {
        if self.rows.is_empty() {
            return Value::Null;
        }
        let mut value = self.counts();
        value["unsorted"] = json!(
            self.rows
                .iter()
                .filter(|r| r["item"].is_null())
                .map(|r| {
                    json!({"question": r["question"], "label": r["label"], "mark": r["mark"],
                           "at": r["answered_at"], "paper": r["paper"], "paper_question": r["paper_question"]})
                })
                .collect::<Vec<_>>()
        );
        value
    }

    pub(crate) fn waiting(&self) -> Option<Value> {
        (!self.to_place.is_empty())
            .then(|| json!({"to_place": self.to_place.len(), "note": WAITING}))
    }

    pub(crate) fn fact(&self) -> Option<Value> {
        if self.rows.is_empty() {
            return None;
        }
        let mut value = self.counts();
        value["note"] = json!(if !self.to_place.is_empty() {
            TO_PLACE
        } else if !self.again.is_empty() {
            READ_AGAIN
        } else {
            PLACED
        });
        Some(value)
    }

    pub(crate) fn on_item(&self, id: &str) -> Option<Value> {
        let rows = self
            .rows
            .iter()
            .filter(|r| r["item"] == id)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return None;
        }
        Some(json!({
            "answers": rows.iter().rev().take(ON_ITEM).map(|r| json!({
                "at": r["answered_at"],
                "question": clip(r["question"].as_str().unwrap_or(""), QUESTION_CHARS),
                "mark": r["mark"],
                "help": r["help"],
                "cold": r["cold"],
                "placed_by": r["placed_by"],
            })).collect::<Vec<_>>(),
            "of": rows.len(),
            "note": ON_ITEM_NOTE,
        }))
    }
}

pub(crate) fn before_a_map(workspace: &Workspace) -> Option<Value> {
    let rows = crate::attempts::earlier_with(workspace, None).ok()?;
    (!rows.is_empty()).then(|| json!({"total": rows.len(), "note": BEFORE_A_MAP}))
}

fn clip(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        return text;
    }
    format!("{}…", text.chars().take(chars).collect::<String>())
}

fn depth(map: &Map, id: &str) -> usize {
    let mut depth = 0;
    let mut seen = BTreeSet::new();
    let mut at = map.item(id).and_then(|i| i.parent.clone());
    while let Some(parent) = at {
        if !seen.insert(parent.clone()) || depth == 6 {
            break;
        }
        depth += 1;
        at = map.item(&parent).and_then(|i| i.parent.clone());
    }
    depth
}

fn outline(map: &Map) -> Vec<Vec<Value>> {
    let mut pages: Vec<Vec<Value>> = Vec::new();
    let mut page: Vec<Value> = Vec::new();
    let mut group: Option<(String, Vec<String>)> = None;
    let mut bytes = 0;
    let close = |group: &mut Option<(String, Vec<String>)>, page: &mut Vec<Value>| {
        if let Some((file, items)) = group.take()
            && !items.is_empty()
        {
            page.push(json!({"file": file, "items": items}));
        }
    };
    for item in map.items.iter().filter(|i| i.kind != "task") {
        let file = item.file.as_deref().and_then(|code| map.file(code));
        let name = file
            .map(|f| f.path.clone())
            .unwrap_or_else(|| "no file".to_owned());
        if group.as_ref().is_none_or(|(open, _)| *open != name) {
            close(&mut group, &mut page);
            group = Some((name.clone(), Vec::new()));
            bytes += name.len() + 24;
        }
        let mut line = format!(
            "{}{}: {}",
            "  ".repeat(depth(map, &item.id)),
            item.id,
            map.title(&item.id)
        );
        if item.kind != "section" {
            line.push_str(&format!(" [{}]", item.kind));
        }
        if let Some(start) = item.start {
            let unit = if file.is_some_and(|f| f.path.to_lowercase().ends_with(".pdf")) {
                "p."
            } else {
                "l."
            };
            match item.end.filter(|end| *end != start) {
                Some(end) => line.push_str(&format!(" {unit} {start}-{end}")),
                None => line.push_str(&format!(" {unit} {start}")),
            }
        }
        if item.kind != "section"
            && let Some(note) = item.note.as_deref().filter(|n| !n.trim().is_empty())
        {
            line.push_str(&format!(". {}", clip(note, NOTE_CHARS)));
        }
        bytes += line.len() + 4;
        if let Some((_, items)) = group.as_mut() {
            items.push(line);
        }
        if bytes >= ITEMS_PAGE_BYTES {
            close(&mut group, &mut page);
            pages.push(std::mem::take(&mut page));
            group = Some((name, Vec::new()));
            bytes = 0;
        }
    }
    close(&mut group, &mut page);
    if !page.is_empty() {
        pages.push(page);
    }
    pages
}

pub(crate) fn list(map: &Map, earlier: &Earlier, items_page: Option<u32>) -> Result<Value, String> {
    let pages = outline(map);
    if let Some(wanted) = items_page {
        let at = usize::try_from(wanted).unwrap_or(0);
        let Some(page) = at.checked_sub(1).and_then(|at| pages.get(at)) else {
            return Err(format!(
                "items_page {wanted} is not one of 1 to {}",
                pages.len()
            ));
        };
        return Ok(json!({
            "items_page": wanted,
            "of": pages.len(),
            "files": page,
            "note": OUTLINE,
        }));
    }
    let again = earlier.to_place.is_empty() && !earlier.again.is_empty();
    let mut waiting = earlier
        .rows
        .iter()
        .filter(|r| {
            r["attempt_id"].as_str().is_some_and(|id| {
                if again {
                    earlier.again.contains_key(id)
                } else {
                    earlier.to_place.contains(id)
                }
            })
        })
        .collect::<Vec<_>>();
    waiting.sort_by_key(|r| {
        (
            r["label"].as_str().unwrap_or("").trim().to_lowercase(),
            r["answered_at"].as_str().unwrap_or("").to_owned(),
        )
    });
    let answers = waiting
        .iter()
        .take(ANSWERS_A_BATCH)
        .map(|r| {
            let mut row = json!({
                "answer": r["attempt_id"],
                "label": r["label"],
                "question": clip(r["question"].as_str().unwrap_or(""), QUESTION_CHARS),
                "day": r["answered_at"].as_str().and_then(|at| at.get(..10)),
            });
            if let Some(paper) = r["paper"].as_str() {
                row["paper"] = json!(
                    match r["paper_question"].as_str().filter(|q| !q.is_empty()) {
                        Some(question) => format!("{paper} Q{question}"),
                        None => paper.to_owned(),
                    }
                );
            }
            if again {
                row["read_before"] = json!(true);
            }
            row
        })
        .collect::<Vec<_>>();
    let mut value = json!({
        "earlier_answers": earlier.counts(),
        "more_after_these": waiting.len().saturating_sub(answers.len()),
        "answers": answers,
        "items_pages": pages.len(),
        "note": if again { LISTED_AGAIN } else { LISTED },
    });
    if again {
        let since = waiting
            .iter()
            .take(ANSWERS_A_BATCH)
            .filter_map(|r| earlier.again.get(r["attempt_id"].as_str()?))
            .min()
            .copied()
            .unwrap_or(0);
        let added = earlier
            .added
            .iter()
            .filter(|(_, at)| *at > since)
            .map(|(id, _)| format!("{id}: {}", map.title(id)))
            .collect::<Vec<_>>();
        value["added_since"] = json!({
            "count": added.len(),
            "items": added.iter().take(SHOWN).collect::<Vec<_>>(),
        });
    }
    Ok(value)
}

pub(crate) fn place(
    tx: &Transaction<'_>,
    map: &Map,
    earlier: &Earlier,
    placements: &[PlacementWrite],
    now_ms: i64,
) -> Result<Value, String> {
    if placements.is_empty() {
        return Err(
            "place needs placements: [{\"answer\": \"...\", \"item\": \"...\"}]; earlier lists the answers".into(),
        );
    }
    if placements.len() > PLACEMENTS_A_CALL {
        return Err(format!(
            "at most {PLACEMENTS_A_CALL} placements in one call"
        ));
    }
    let known: BTreeSet<&str> = earlier
        .rows
        .iter()
        .filter_map(|r| r["attempt_id"].as_str())
        .collect();
    let mut latest = stored(tx)?;
    let (mut placed, mut nowhere, mut already) = (0, 0, 0);
    let mut refused = Vec::new();
    for row in placements {
        let answer = row.answer.trim();
        if !known.contains(answer) {
            refused.push(json!({"answer": row.answer, "why": "not an earlier answer in this folder; use the ids earlier lists"}));
            continue;
        }
        let item = row
            .item
            .as_deref()
            .map(|id| id.trim().to_lowercase())
            .filter(|id| !id.is_empty());
        if let Some(id) = &item {
            match map.item(id) {
                None => {
                    refused
                        .push(json!({"answer": answer, "why": format!("no item {id} on the map")}));
                    continue;
                }
                Some(found) if found.kind == "task" => {
                    refused.push(json!({"answer": answer, "why": format!("{id} is a task written for the plan; place the answer on the idea or exercise it tested")}));
                    continue;
                }
                Some(_) => {}
            }
        }
        let read_again = item.is_none() && earlier.again.contains_key(answer);
        if latest
            .get(answer)
            .is_some_and(|now| now.item == item && !(read_again && now.at_ms < now_ms))
        {
            already += 1;
            continue;
        }
        tx.execute(
            "INSERT INTO earlier_placements(answer, item, made_by, at_ms) VALUES (?1, ?2, 'model', ?3)",
            params![answer, item, now_ms],
        )
        .map_err(fail)?;
        match item {
            Some(_) => placed += 1,
            None => nowhere += 1,
        }
        latest.insert(
            answer.to_owned(),
            Placement {
                item,
                at_ms: now_ms,
            },
        );
    }
    let mut value = json!({"placed": placed, "fits_no_item": nowhere});
    if already > 0 {
        value["already_there"] = json!(already);
    }
    if !refused.is_empty() {
        value["refused"] = json!(refused);
    }
    Ok(value)
}

pub(crate) fn worked(map: &Map, evidence: &Evidence, slug: &str) -> Option<Value> {
    let scoped = map.in_scope(slug);
    let items = scoped
        .items
        .iter()
        .filter(|id| evidence.worked_on_earlier(id))
        .collect::<Vec<_>>();
    if items.is_empty() {
        return None;
    }
    let blocks = map.blocks.get(slug).map(Vec::as_slice).unwrap_or_default();
    let carried = map.carried.get(slug).map(Vec::as_slice).unwrap_or_default();
    let taught = items
        .iter()
        .filter_map(|id| {
            let first = blocks.iter().filter(|b| b.done.is_none()).find(|block| {
                block.sections.iter().any(|section| {
                    let mut inside = vec![section.clone()];
                    map.descendants(section, &mut inside);
                    inside.contains(id)
                }) || block.tasks.iter().any(|task| {
                    map.reaches(task).contains(id)
                        || carried.iter().any(|c| c.idea == **id && c.by == *task)
                })
            })?;
            let opens = first.opens_with.as_deref();
            (!opens.is_some_and(|o| CHECKS.contains(&o))).then(
                || json!({"id": id, "title": map.title(id), "block": first.n, "opens_with": opens}),
            )
        })
        .collect::<Vec<_>>();
    let mut value = json!({
        "count": items.len(),
        "items": items
            .iter()
            .take(SHOWN)
            .map(|id| super::item_line(map, evidence, id))
            .collect::<Vec<_>>(),
        "note": WORKED,
    });
    if !taught.is_empty() {
        value["taught_first"] = json!(taught);
    }
    Some(value)
}
