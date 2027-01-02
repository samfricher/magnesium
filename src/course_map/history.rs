use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::day;
use super::map::{Earlier, Map, Placed, Target};

const EARLIER_SHOWN: usize = 6;

fn facts(target: &Target) -> BTreeMap<String, String> {
    let own = [
        ("label", Some(target.label.clone())),
        ("at", target.at.clone()),
        ("hours", target.hours.map(|hours| hours.to_string())),
        (
            "length_minutes",
            target.length_minutes.map(|m| m.to_string()),
        ),
        ("goal", target.goal.clone()),
        ("aids", target.aids.clone()),
    ];
    let own = own.into_iter();
    let own = own.filter_map(|(fact, value)| Some((fact.to_owned(), value?)));
    let scope = target.scope.iter().map(|row| {
        let state = match &row.placed {
            Placed::In => "in".to_owned(),
            Placed::Cut { reason, .. } => format!("cut: {reason}"),
        };
        (format!("scope:{}", row.r#ref), state)
    });
    own.chain(scope).collect()
}

pub(crate) type Facts = BTreeMap<String, BTreeMap<String, String>>;

pub(crate) fn all_facts(map: &Map) -> Facts {
    let targets = map.targets.iter();
    targets.map(|t| (t.slug.clone(), facts(t))).collect()
}

pub(crate) fn keep(before: &Facts, map: &mut Map, until_ms: i64) {
    for target in &mut map.targets {
        let now = facts(target);
        let was = before.get(&target.slug).into_iter().flatten();
        let changed = was.filter(|(fact, was)| now.get(*fact) != Some(was));
        target.earlier.extend(changed.map(|(fact, was)| Earlier {
            fact: fact.clone(),
            was: was.clone(),
            until_ms,
        }));
    }
}

pub(crate) fn earlier_values(target: &Target) -> impl Iterator<Item = Value> {
    let latest = target.earlier.iter().rev().take(EARLIER_SHOWN);
    latest.map(|one| json!({"fact": one.fact, "was": one.was, "until": day(one.until_ms)}))
}

pub(crate) fn changed_since(map: &Map, since_ms: i64) -> Vec<Value> {
    let mut told = Vec::new();
    for target in &map.targets {
        let now = facts(target);
        let mut heard: BTreeMap<&str, (&Earlier, i64)> = BTreeMap::new();
        for one in target.earlier.iter().filter(|one| one.until_ms > since_ms) {
            heard.entry(&one.fact).or_insert((one, 0)).1 = one.until_ms;
        }
        for (fact, (first, changed)) in heard {
            let now = now.get(fact);
            if now != Some(&first.was) {
                told.push(json!({"target": target.slug, "fact": fact, "was": first.was, "changed": day(changed), "now": now}));
            }
        }
    }
    told
}
