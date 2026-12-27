use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use super::in_group;
use super::write::Fault;
use crate::adapter::sha256_hex;

const WORTH_KEEPING: usize = 1500;
const ALONE: [&str; 5] = ["action", "target", "base_revision", "problem", "fix"];
const IDS: [&str; 13] = [
    "id",
    "parent",
    "item",
    "uses",
    "confusable_with",
    "sections",
    "tasks",
    "items",
    "idea",
    "by",
    "reserve",
    "question",
    "source",
];

struct Kept {
    batch: Value,
    faults: Vec<Fault>,
}

static KEPT: Mutex<BTreeMap<String, Kept>> = Mutex::new(BTreeMap::new());

pub(crate) fn refused(asked: &Value, revision: i64, faults: Vec<Fault>) -> String {
    let mut batch = asked.clone();
    let long = asked.to_string().len() >= WORTH_KEEPING;
    let mut groups: Vec<(_, Vec<String>)> = Vec::new();
    for fault in &faults {
        let by_name = fault.wrong.is_some();
        let entry = place(&mut batch, &fault.at);
        let title = entry.as_ref().and_then(|entry| entry["title"].as_str());
        let at = match title.filter(|_| long && !by_name) {
            Some(title) => format!("{} {title:?}", fault.at),
            None => fault.at.clone(),
        };
        in_group(&mut groups, (&*fault.why, fault.meant.as_deref(), by_name)).push(at);
    }
    let told = groups.iter().map(|((why, meant, by_name), at)| {
        let at = match at.as_slice() {
            [first, more @ ..] if *by_name && !more.is_empty() => {
                format!("{first} and {} more", more.len())
            }
            at => at.join(", "),
        };
        let meant = meant.map_or_else(String::new, |id| format!("; is it {id:?}?"));
        format!("{at}: {why}{meant}")
    });
    let told = told.collect::<Vec<_>>().join("\n");
    if !long {
        return told;
    }
    batch["base_revision"] = json!(revision);
    if let Some(batch) = batch.as_object_mut() {
        batch.remove("problem");
    }
    let id = sha256_hex(batch.to_string().as_bytes())[..6].to_owned();
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|_, kept| kept.batch["base_revision"] == revision);
    kept.insert(id.clone(), Kept { batch, faults });
    format!(
        "{told}\nNothing is saved, but the batch is kept. Do not send it again: send only {{\"action\":\"write\",\"fix\":{{\"batch\":\"{id}\"}}}}, adding to fix what to change: \"wrong id\":\"right id\", or \"items[3]\":{{only its changed fields}}; null drops one. An id asked about above is put right as suggested unless fix says otherwise."
    )
}

pub(crate) fn corrected(asked: &Value, mut fix: BTreeMap<String, Value>) -> Result<Value, String> {
    let mut sent = asked.as_object().into_iter().flatten();
    if let Some((more, _)) = sent.find(|(key, _)| !ALONE.contains(&key.as_str())) {
        return Err(format!("fix goes alone: leave out {more}"));
    }
    let id = fix.remove("batch").unwrap_or_default();
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(Kept { batch, faults }) = id.as_str().and_then(|id| kept.get(id)) else {
        return Err(format!("fix: no batch {id} is kept; send the whole write"));
    };
    let mut batch = batch.clone();
    for (key, change) in &fix {
        if faults.iter().any(|fault| fault.at == *key) {
            if let Some(entry) = place(&mut batch, key) {
                merge(entry, change);
            }
        } else if !faults.iter().any(|f| f.wrong.as_ref() == Some(key)) {
            return Err(format!("fix: {key:?} was not wrong in batch {id}"));
        }
    }
    for fault in faults {
        let Some(wrong) = &fault.wrong else {
            continue;
        };
        let right = fix.get(wrong).cloned();
        let right = right.or_else(|| fault.meant.clone().map(Value::from));
        if let Some((right, entry)) = right.zip(place(&mut batch, &fault.at)) {
            rename(entry, wrong, &right);
        }
    }
    without_nulls(&mut batch);
    Ok(batch)
}

fn place<'a>(batch: &'a mut Value, at: &str) -> Option<&'a mut Value> {
    let (list, key) = at.split_once('[').unwrap_or((at, ""));
    let mut parts = list.split('.');
    let found = parts.try_fold(batch, |found, part| found.get_mut(part))?;
    match (key.strip_suffix(']'), found) {
        (None, found) => Some(found),
        (Some(n), Value::Array(list)) => list.get_mut(n.parse::<usize>().ok()?),
        (Some(key), found) => found.get_mut(key),
    }
}

fn merge(entry: &mut Value, change: &Value) {
    match (entry, change) {
        (Value::Object(entry), Value::Object(change)) => entry.extend(change.clone()),
        (entry, change) => *entry = change.clone(),
    }
}

fn rename(value: &mut Value, wrong: &str, right: &Value) {
    match value {
        Value::String(id) if id.trim().to_lowercase() == wrong => *value = right.clone(),
        Value::Array(list) => list.iter_mut().for_each(|one| rename(one, wrong, right)),
        Value::Object(fields) => {
            let scope = fields.contains_key("state");
            let ids = fields
                .iter_mut()
                .filter(|(field, _)| IDS.contains(&field.as_str()) || scope && *field == "ref");
            ids.for_each(|(_, one)| rename(one, wrong, right));
        }
        _ => {}
    }
}

fn without_nulls(value: &mut Value) {
    match value {
        Value::Array(list) => {
            list.retain(|one| !one.is_null());
            list.iter_mut().for_each(without_nulls);
        }
        Value::Object(fields) => {
            fields.retain(|_, one| !one.is_null());
            fields.values_mut().for_each(without_nulls);
        }
        _ => {}
    }
}
