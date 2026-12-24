use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};

use super::evidence::{Counts, Evidence};
use super::folder::beside_the_scope;
use super::for_record::RecordView;
use super::map::{Item, LeftOut, Map, ScopeRow, Target};
use super::plan::Standing;
use super::scope::{Scoped, share_basis};
use super::write::valid_slug;
use super::{
    A_GUESS_WITH_REPAIR, Open, cuts_not_agreed, days_left, now_ms, tenth, today, unconfirmed,
    without_nulls,
};
use crate::retrieval::IndexedFile;

const LISTED: usize = 40;
const SECTIONS_LISTED: usize = 60;
const TASK_MINUTES_WITH_NO_PACE: f64 = 8.0;
const HOURS_AT_MOST: i64 = 12;
const WITH_REPAIR: f64 = 4.0 / 3.0;
const BRIDGES: &str = "bridges";

pub(crate) fn overview(evidence: &Evidence<'_>) -> Value {
    let map = evidence.map;
    let target = |target: &Target| {
        json!({
            "target": target.slug,
            "label": target.label,
            "at": target.at,
            "days_left": days_left(target.at.as_deref(), today()),
            "coverage": target_counts(&Standing::new(evidence, target)),
        })
    };
    json!({
        "revision": map.revision,
        "files_on_map": map.files.len(),
        "items": map.items.iter().filter(|item| map.counted(&item.id)).count(),
        "links": map.uses.values().map(BTreeSet::len).sum::<usize>(),
        "targets": map.targets.iter().map(target).collect::<Vec<_>>(),
    })
}

pub(crate) fn target_counts(standing: &Standing<'_>) -> Value {
    let map = standing.map;
    let untyped = standing
        .counted()
        .filter(|id| map.knowledge_type(id).is_none());
    let mut value = standing.evidence.count(standing.counted()).to_json();
    value["asked_by_no_planned_task"] = json!(standing.with_no_task().len());
    value["no_knowledge_type"] = json!(untyped.count());
    value["cut"] = json!(standing.cut_count());
    value["unconfirmed_cuts"] = json!(unconfirmed(&standing.scoped).count());
    value["blocks_short_of_time"] = json!(short_blocks(standing).len());
    value
}

fn minutes_a_task(evidence: &Evidence<'_>) -> f64 {
    let pace = evidence.pace();
    pace.map_or(TASK_MINUTES_WITH_NO_PACE, |(minutes, _)| minutes) * WITH_REPAIR
}

fn needed(standing: &Standing<'_>, tasks: &[String], usual: f64) -> i64 {
    let takes = tasks.iter().map(|task| {
        let guess = standing.map.takes.get(task);
        guess.map_or(usual, |minutes| *minutes as f64 * A_GUESS_WITH_REPAIR)
    });
    takes.sum::<f64>().round() as i64
}

fn short_blocks(standing: &Standing<'_>) -> Vec<Value> {
    let blocks = standing
        .open_blocks()
        .filter(|block| !block.tasks.is_empty());
    let usual = minutes_a_task(standing.evidence);
    blocks
        .filter_map(|block| {
            let needs = needed(standing, &block.tasks, usual);
            let minutes = block.minutes.unwrap_or(0);
            ((minutes as f64) < needs as f64 * 0.8).then(|| {
                json!({"n": block.n, "title": block.title, "tasks": block.tasks.len(), "minutes": minutes, "needs_about": needs})
            })
        })
        .collect()
}

pub(crate) fn coverage_by_top<'a>(standing: &Standing<'a>) -> Vec<(&'a str, Counts)> {
    let map = standing.map;
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for id in &standing.scoped.items {
        let Some(item) = map.item(id) else { continue };
        let counted = map.counted(id);
        let group = match &item.file {
            Some(file) => file.as_str(),
            None if !counted => continue,
            None if item.kind == "bridge" && item.parent.is_none() => BRIDGES,
            None => map.above(id).last().copied().unwrap_or(id),
        };
        let at = groups.iter().position(|(known, _)| *known == group);
        let at = at.unwrap_or_else(|| {
            groups.push((group, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.extend(counted.then_some(*id));
    }
    let count = |(group, ids)| (group, standing.evidence.count(ids));
    groups.into_iter().map(count).collect()
}

pub(crate) fn group_title(map: &Map, group: &str) -> String {
    if group == BRIDGES {
        return "Problems that join two ideas".to_owned();
    }
    map.title(group)
}

pub(crate) fn left_out(standing: &Standing<'_>, removed: &[(String, LeftOut)]) -> Option<Value> {
    let row = |row: &LeftOut, title: &str| json!({"id": row.item, "what": row.what, "title": title, "from": row.from_block});
    let still_out = standing.left_out(&standing.owed(now_ms()));
    let mut rows = still_out
        .iter()
        .map(|out| row(out, &standing.map.title(&out.item)))
        .collect::<Vec<_>>();
    rows.extend(removed.iter().map(|(title, out)| {
        let mut value = row(out, title);
        value["removed"] = json!(true);
        value
    }));
    (!rows.is_empty()).then(|| {
        json!({
            "items": rows,
            "note": "An earlier version of this plan owed these and nothing in the open blocks does now: they were never answered and nobody cut them. Put each in a block, or cut it by name with its reason. They stay in this list until then.",
        })
    })
}

fn forecast_value(standing: &Standing<'_>) -> Value {
    let Standing {
        target, evidence, ..
    } = standing;
    let forecast = &target.forecast;
    if forecast.slots.is_empty() {
        return match target.at {
            Some(_) => json!({
                "slots": [],
                "habits": forecast.habits,
                "note": "No predicted paper yet, so sections share the marks by the lists and past papers alone. Write forecast: one slot per question you expect, from how this instructor has tested before.",
            }),
            None => Value::Null,
        };
    }
    let live = standing.scoped.slots();
    let is_set = |id: &String| {
        standing.asked(id)
            || standing.in_block.contains_key(id.as_str())
            || standing
                .map
                .item(id)
                .is_some_and(|item| evidence.tried(&item.id))
    };
    let unset = live.iter().filter(|slot| !slot.asks.keys().any(is_set));
    let is_live = |title: &str| live.iter().any(|slot| slot.title == title);
    let gone = forecast.slots.iter().filter(|slot| !is_live(&slot.title));
    without_nulls(json!({
        "habits": forecast.habits,
        "slots": forecast.slots,
        "marks": forecast.whole_paper(),
        "note": "The paper this test is likely to be. Each slot is opened before anything is repeated, in proportion to its marks and how sure it is. Write it again when a new paper, homework or the instructor's words change it.",
        "slots_with_no_task": some(unset.map(|slot| &slot.title)),
        "slots_with_nothing_in_scope": some(gone.map(|slot| &slot.title)),
    }))
}

pub(crate) fn some<T: serde::Serialize>(list: impl Iterator<Item = T>) -> Option<Vec<T>> {
    let list = list.collect::<Vec<_>>();
    (!list.is_empty()).then_some(list)
}

fn forms_value(standing: &Standing<'_>, full: bool) -> Value {
    let map = standing.map;
    let forms = standing.forms();
    if forms.all.is_empty() && forms.without.is_empty() {
        return Value::Null;
    }
    let of_kind = |kind: &str| forms.all.keys().filter(|id| map.kind(id) == kind).count();
    let missing = forms.missing();
    let way = |id: &&str| {
        let title = (full || missing.contains(id)).then(|| map.title(id));
        without_nulls(json!({"id": id, "state": forms.all[id].state(), "title": title}))
    };
    let idea = |(idea, ids): &(&str, Vec<&str>)| {
        json!({
            "id": idea,
            "title": map.title(idea),
            "asked_as": ids.iter().map(way).collect::<Vec<_>>(),
        })
    };
    let mut value = json!({
        "forms": of_kind("form"),
        "bridges": of_kind("bridge"),
        "tried": forms.all.values().filter(|form| form.tried).count(),
        "cut": forms.all.values().filter(|form| form.cut).count(),
        "no_task": missing,
        "ideas": forms.ideas.iter().map(idea).collect::<Vec<_>>(),
        "ideas_with_one_form": forms.without,
        "note": "Each idea with the forms it is asked in and the bridges that join it to another idea. A form is tried once it, or anything that uses it, has an answer on the record. no_task lists the forms and bridges that were never tried, are in no open block's task and are not cut: each is something the learner will meet for the first time on the test. ideas_with_one_form names the ideas with no forms written: each counts as asked one way only.",
    });
    if !forms.no_form_link.is_empty() {
        value["no_form_link"] = json!({
            "items": forms.no_form_link,
            "note": "These ask an idea that has forms and name none of them. Link each to the form or bridge it asks, or the record cannot tell that the form was tried.",
        });
    }
    value
}

fn cut_values(scoped: &Scoped<'_>, full: bool) -> Vec<Value> {
    let map = scoped.map;
    if full {
        let title = |cut: &ScopeRow| {
            let item = map.item(&cut.r#ref).map(|item| &item.title);
            item.or_else(|| map.file(&cut.r#ref).map(|file| &file.path))
        };
        let cut = |cut: &ScopeRow| json!({"ref": cut.r#ref, "title": title(cut), "reason": cut.reason, "agreed": cut.confirmed});
        return scoped.cuts().map(cut).collect();
    }
    let mut groups: Vec<(&str, bool, Vec<&str>)> = Vec::new();
    for cut in scoped.cuts() {
        let reason = cut.reason.as_deref().unwrap_or_default();
        let alike = groups
            .iter_mut()
            .find(|(known, agreed, _)| *known == reason && *agreed == cut.confirmed);
        match alike {
            Some((_, _, refs)) => refs.push(&cut.r#ref),
            None => groups.push((reason, cut.confirmed, vec![&cut.r#ref])),
        }
    }
    let group = |(reason, agreed, refs): (&str, bool, Vec<&str>)| {
        json!({
            "reason": reason,
            "agreed": agreed,
            "cuts": refs.len(),
            "refs": refs.iter().take(LISTED).collect::<Vec<_>>(),
        })
    };
    groups.into_iter().map(group).collect()
}

fn item_line(evidence: &Evidence<'_>, id: &str) -> Value {
    let map = evidence.map;
    let Some(item) = map.item(id) else {
        return Value::Null;
    };
    let mut value = json!({
        "id": id,
        "title": item.title,
        "kind": item.kind,
        "record": evidence.words(&item.id),
    });
    if let Some(known) = map.knowledge_type(id) {
        value["knowledge_type"] = json!(known);
    }
    value
}

fn section_values(standing: &Standing<'_>, full: bool) -> (Vec<Value>, String) {
    let map = standing.map;
    let weights = standing.scoped.weights();
    let shown = if full { usize::MAX } else { SECTIONS_LISTED };
    let rows = weights.iter().take(shown).map(|weight| {
        let asked = |id: &&str| map.counted(id) || map.used_by(id).any(|by| map.counted(by));
        let linked = |id: &&str| map.uses.contains_key(*id);
        let flag = |on: bool| on.then_some(true);
        without_nulls(json!({
            "id": weight.id,
            "title": map.item(weight.id).map(|item| &item.title),
            weight.unit: weight.material,
            "listed_exercises": weight.listed,
            "paper_marks": weight.paper_marks,
            "share_percent": weight.share,
            "expected_marks": Some(weight.expected).filter(|marks| *marks > 0.0),
            "nothing_asked": flag(!weight.inside.iter().any(asked)),
            "no_use_links": flag(!weight.inside.iter().any(linked)),
        }))
    });
    let note = format!(
        "A section's share of the test: a third of the time is a floor that every section in scope shares equally, so no section falls to zero. The rest follows the instructor's emphasis, here from {}. Emphasis comes from the listed exercises that sit in a section or use it, and from paper_marks: the marks that questions of the instructor's past papers gave it, each question's marks split over the sections it uses or was traced to. Slides or pages count only when the map has neither. Where there is a forecast, expected_marks gives each section its part of the slots' marks, and the share follows that as far as the forecast is sure. no_use_links marks a section that neither it nor anything inside it links to what it uses. A section is a place in a file and is never counted as an item; nothing_asked marks one with no idea, form or problem in it or using it, so whatever it teaches is in no count.",
        share_basis(&weights)
    );
    (rows.collect(), note)
}

fn time_check(standing: &Standing<'_>, assumed: Option<i64>) -> Value {
    let evidence = standing.evidence;
    let usual = tenth(minutes_a_task(evidence));
    let open = || standing.open_blocks();
    let tasks = open().flat_map(|block| block.tasks.iter().cloned());
    let tasks = tasks.collect::<Vec<_>>();
    let timed = tasks
        .iter()
        .any(|task| standing.map.takes.contains_key(task));
    let planned: i64 = if timed {
        needed(standing, &tasks, usual)
    } else {
        open().filter_map(|block| block.minutes).sum()
    };
    let given = standing.target.hours;
    let told = given.map(|hours| (hours * 60.0).round() as i64);
    let hours_minutes = told.or(assumed.map(|hours| hours * 60));
    let past = |minutes: i64| Some(minutes).filter(|minutes| *minutes > 0);
    json!({
        "minutes_a_task": usual,
        "from": if evidence.pace().is_some() { "the learner's pace, plus a third for marking and repair" } else { "eight minutes, plus a third for marking and repair, as the record has no pace yet" },
        "planned_minutes": planned,
        "hours_minutes": hours_minutes,
        "hours_from": if given.is_some() { "the learner" } else if assumed.is_some() { "hours_default, until the learner gives theirs" } else { "nothing: no hours and no date" },
        "planned_from": if timed { "takes of every open task, plus half for marking and repair" } else { "the minutes of the open blocks, as no task has takes" },
        "over_by_minutes": hours_minutes.and_then(|hours| past(planned - hours)),
        "spare_minutes": hours_minutes.and_then(|hours| past(hours - planned)),
        "blocks_short": short_blocks(standing),
        "note": "A block in blocks_short sets more tasks than its minutes allow at minutes_a_task. Give it the minutes, or take out a repeat: a task whose every form another task in an open block asks, or that was already tried. Never take out the only task of a form that was not tried. If the plan is still over, cut a topic by name, with its reason. planned_minutes must fit hours_minutes: over_by_minutes must be absent, and spare_minutes should be small: spend them on forms and slots with no task, then on a second question for the slots worth most.",
    })
}

fn listed_exercises<'a>(standing: &Standing<'a>, shown: usize) -> Value {
    let (map, scoped) = (standing.map, &standing.scoped);
    let exercises = scoped.items.iter().copied();
    let exercises = exercises.filter(|id| map.kind(id) == "exercise");
    let exercises = exercises.collect::<Vec<_>>();
    if exercises.is_empty() {
        return Value::Null;
    }
    let is_set = |id: &str| {
        let mut tasks = standing.target.blocks.iter().flat_map(|b| b.tasks.iter());
        tasks.any(|task| task == id)
    };
    let apart = |ids: Vec<&'a str>, test: &dyn Fn(&str) -> bool| -> (Vec<&str>, Vec<&str>) {
        ids.into_iter().partition(|id| test(id))
    };
    let in_scope = exercises.len();
    let (set, left) = apart(exercises, &is_set);
    let (carried, left) = apart(left, &|id| standing.carried(id).is_some());
    let (in_reserve, unlinked) = apart(left, &|id| scoped.is_spare(id));
    json!({
        "in_scope": in_scope,
        "set": set.len(),
        "carried": carried.len(),
        "in_reserve": in_reserve.len(),
        "no_use_links": unlinked.iter().take(shown).collect::<Vec<_>>(),
        "note": "A listed exercise is the first place to take a task from: itself when it takes ten minutes or less, and otherwise its deciding part, in the instructor's wording, as a drill linked to it. in_reserve counts the ones no block sets that are linked to what they ask: spare problems for a form that breaks, once every form has a task of its own. no_use_links lists exercises linked to no idea, form or section in scope: link each to what it asks, or it stays in asked_by_no_planned_task until a block sets it or it is cut.",
    })
}

pub(crate) fn target_view(
    open: &Open<'_>,
    evidence: &Evidence<'_>,
    slug: &str,
    full: bool,
) -> Value {
    let map = &open.map;
    let Some(target) = map.target(slug) else {
        return json!({"target": slug, "map": "none", "note": format!("No target {slug} on the map yet. Write its facts and scope first.")});
    };
    let standing = &Standing::new(evidence, target);
    let scoped = &standing.scoped;
    let shown = if full { usize::MAX } else { LISTED };
    let days = days_left(target.at.as_deref(), today());

    let (asking, silent): (Vec<_>, Vec<_>) = coverage_by_top(standing)
        .into_iter()
        .partition(|(_, counts)| full || counts.items > 0);
    let silent = silent.iter().filter_map(|(group, _)| map.file(group));
    let silent = silent.map(|file| &file.path).collect::<Vec<_>>();
    let files = asking.into_iter().map(|(group, counts)| {
        let mut value = counts.to_json();
        if let Some(file) = map.file(group) {
            value["file"] = json!(file.path);
            value["code"] = json!(file.code);
            if !file.readable {
                value["read_by_eye"] = json!(true);
            }
        } else {
            value["group"] = json!(group);
            value["title"] = json!(group_title(map, group));
        }
        value
    });
    let schedule = target.blocks.iter().map(|block| {
        let mut row = json!({
            "n": block.n,
            "title": block.title,
            "opens_with": block.opens_with,
            "sections": *block.sections,
            "tasks": *block.tasks,
            "takes": block.tasks.iter().map(|task| map.takes.get(task)).collect::<Vec<_>>(),
            "minutes": block.minutes,
            "done": block.done,
            "spent": block.spent,
        });
        let rolled = target.rolled.iter();
        let rolled = rolled.filter(|r| block.done.is_none() && block.tasks.contains(&r.task));
        let rolled =
            rolled.map(|r| json!({"task": r.task, "from": r.from_block, "closed": r.closed}));
        if let Some(rolled) = some(rolled) {
            row["rolled_in"] = json!(rolled);
        }
        row
    });
    let rules = map.rules.iter().take(8);
    let rules = some(rules.map(|rule| json!({"rule": rule.rule, "after": rule.target})));
    let to_agree = cuts_not_agreed(scoped).into_iter();
    let to_agree = some(to_agree.map(
        |(reason, cuts, takes_out)| json!({"reason": reason, "cuts": cuts, "takes_out": takes_out}),
    ));
    let assumed = days.filter(|days| *days > 0 && target.hours.is_none());
    let assumed = assumed.map(|days| days.min(HOURS_AT_MOST));
    let (sections, sections_note) = section_values(standing, full);
    let lines = |ids: &[&str]| {
        let ids = ids.iter().take(shown);
        ids.map(|id| item_line(evidence, id)).collect::<Vec<_>>()
    };
    let never = standing.counted().filter(|id| !evidence.tried(id));
    let never = never.collect::<Vec<_>>();
    let no_task = standing.with_no_task();
    let cut_short = !full && (never.len() > LISTED || no_task.len() > LISTED);
    let indexed = crate::retrieval::indexed_files(&open.index).ok();
    let beside = beside_the_scope(standing, indexed.as_deref().unwrap_or_default(), shown);
    let mut optional = without_nulls(beside);
    let mut also = |key: &str, value: Option<Value>| {
        if let Some(value) = value.filter(|value| !value.is_null()) {
            optional[key] = value;
        }
    };
    also(
        "files_with_only_headings",
        (!silent.is_empty()).then(|| {
            json!({
                "count": silent.len(),
                "files": silent.iter().take(LISTED).collect::<Vec<_>>(),
            })
        }),
    );
    also("forms", Some(forms_value(standing, full)));
    also("left_out", left_out(standing, &[]));
    also(
        "earlier_values",
        some(open.earlier_values(slug).into_iter()).map(Value::from),
    );
    also("study_rules", rules.map(|rules| json!({
        "rules": rules,
        "note": "Rules the learner set for themselves after a test, newest first. Build each into this plan: say in the block's note which task practises it.",
    })));
    also("forecast", Some(forecast_value(standing)));
    also("cuts_to_agree", to_agree.map(|groups| json!({
        "groups": groups,
        "note": "Each cut the learner has not agreed, grouped by its reason, with the headings of what it takes out. Ask about a cut by these topics, not by a count of files: a topic that no in-scope item teaches is lost with it.",
    })));
    also("hours_default", assumed.map(|hours| json!({
        "hours": hours,
        "note": "No hours from the learner, so plan for these: one hour a day from today to the day before the test, at most twelve. Leave hours unwritten and ask the learner for theirs; time_check holds the plan to these until they answer.",
    })));
    if !target.blocks.is_empty() {
        also("time_check", Some(time_check(standing, assumed)));
        let tasks = standing.open_blocks().flat_map(|block| block.tasks.iter());
        let tasks = tasks.filter_map(|task| map.item(task));
        let no_words = tasks.filter(|item| item.file.is_none() && item.kind != "task");
        let no_words = some(no_words.map(|item| json!({"task": item.id, "title": item.title})));
        also("tasks_with_no_words", no_words.map(|tasks| json!({
            "tasks": tasks,
            "note": "Planned questions that stand in no file: the learner would see a title and nothing to answer. Write each one out in full in drills.md, as a task with its own item and its link in the note, and set that task instead.",
        })));
        let skipped = standing.ahead().skipped.into_iter();
        let skipped = some(
            skipped.map(|(n, task)| json!({"task": task, "title": map.title(task), "block": n})),
        );
        also("skipped_on_evidence", skipped.map(|tasks| json!({
            "tasks": tasks,
            "note": "Planned tasks the lesson no longer sets: every item each one asks has a blank-page pass since it was planned. A later miss on one of its items brings the task back. On a re-plan, leave them out and give their minutes to forms never tried, then to what broke.",
        })));
    }
    also("listed_exercises", Some(listed_exercises(standing, shown)));
    also(
        "note",
        cut_short.then(|| {
            json!(format!(
                "Lists show the first {LISTED} in the instructor's order; map.md has every item."
            ))
        }),
    );
    let mut value = json!({
        "target": slug,
        "label": target.label,
        "at": target.at,
        "days_left": days,
        "hours": target.hours,
        "goal": target.goal,
        "revision": map.revision,
        "coverage": target_counts(standing),
        "files": files.collect::<Vec<_>>(),
        "schedule": schedule.collect::<Vec<_>>(),
        "cuts": cut_values(scoped, full),
        "pages": [format!("Study/{slug}/map.md"), format!("Study/{slug}/plan.md")],
        "sections": sections,
        "sections_note": sections_note,
        "pace": match evidence.pace() {
            Some((minutes, answers)) => json!({"minutes_per_answer": minutes, "from_gaps": answers, "note": "the median time between this learner's marked answers, from the record"}),
            None => json!({"minutes_per_answer": null, "note": "too few marked answers in the record to know this learner's pace yet"}),
        },
        "never_asked": lines(&never),
        "asked_by_no_planned_task": lines(&no_task),
    });
    if full {
        add(&mut value, everything(open, standing, indexed));
    }
    add(&mut value, optional);
    value
}

pub(crate) fn add(value: &mut Value, more: Value) {
    if let (Some(value), Value::Object(more)) = (value.as_object_mut(), more) {
        value.extend(more);
    }
}

fn everything(
    open: &Open<'_>,
    standing: &Standing<'_>,
    indexed: Option<Vec<IndexedFile>>,
) -> Value {
    let Standing { map, evidence, .. } = standing;
    let slug = &standing.target.slug;
    let workspace = open.workspace;
    let item = |item: &Item| {
        let id = item.id.as_str();
        json!({
            "id": id,
            "title": item.title,
            "kind": item.kind,
            "origin": item.origin,
            "knowledge_type": item.knowledge_type,
            "parent": item.parent,
            "file": map.file_of(item).map(|file| &file.path),
            "anchor_start": item.anchor_start,
            "anchor_end": item.anchor_end,
            "leaf": map.counted(id),
            "record": evidence.words(&item.id),
            "evidence": evidence.detail_json(id),
            "asked_by_plan": standing.asked(id),
            "uses": map.uses(id).collect::<Vec<_>>(),
            "used_by": map.used_by(id).collect::<Vec<_>>(),
            "confusable_with": map.confusable.get(id).into_iter().flatten().collect::<Vec<_>>(),
            "reach": reach_of(evidence, id),
        })
    };
    let items = standing.scoped.items.iter().filter_map(|id| map.item(id));
    let carried = standing.target.carried.iter();
    let carrying = crate::record::carrying(workspace, slug, now_ms()).into_iter();
    let carrying = carrying.filter_map(|(task, items)| {
        let carries = items.iter().filter(|item| **item != task);
        let carries = some(carries.map(|item| json!({"item": item, "title": map.title(item)})))?;
        Some(json!({"task": task, "title": map.title(&task), "carries": carries}))
    });
    let sureness = crate::record::sureness(workspace);
    let after_answers = RecordView::of(map).after_answers(map, evidence.marks);
    let mut value = json!({
        "items": items.map(item).collect::<Vec<_>>(),
        "noticed_beside": noticed_beside(evidence),
        "carried": carried.map(|c| json!({"idea": c.idea, "by": c.by_item, "reserve": c.reserve})).collect::<Vec<_>>(),
        "traces": traces(map, |_| true),
        "not_tried": crate::record::not_tried(workspace, &after_answers, slug, now_ms()),
        "sure_later": crate::record::sure_later(&sureness),
        "sureness": sureness,
        "carrying": carrying.collect::<Vec<_>>(),
        "errors": crate::record::errors(workspace, Some(&open.view)),
    });
    if let Some(indexed) = indexed {
        let on_map: BTreeSet<&str> = map.files.iter().map(|file| &*file.path).collect();
        let on_map = indexed.iter().filter(|file| on_map.contains(&*file.path));
        value["folder"] = json!({"files": indexed.len(), "on_map": on_map.count()});
    }
    value
}

pub(crate) fn noticed_beside(evidence: &Evidence<'_>) -> Value {
    let map = evidence.map;
    let scoped = map.targets.iter();
    let scoped = scoped.flat_map(|target| Scoped::new(map, target).items);
    let shown: BTreeSet<&str> = scoped.filter(|id| map.counted(id)).collect();
    let noticed = evidence.record.items.iter();
    noticed
        .filter(|(id, detail)| detail.noticed.is_some() && !shown.contains(id.as_str()))
        .map(|(id, detail)| {
            let title = map.item(id).map(|_| map.title(id));
            json!({"id": id, "title": title, "noticed": detail.noticed})
        })
        .collect()
}

fn traces(map: &Map, which: impl Fn(&super::map::Trace) -> bool) -> Vec<Value> {
    let traces = map.traces.iter().filter(|trace| which(trace));
    traces
        .map(|t| json!({"question": t.question, "source": t.source, "changed": t.changed}))
        .collect()
}

pub(crate) fn file_view(
    evidence: &Evidence<'_>,
    index: &Path,
    reference: &str,
) -> Result<Value, String> {
    let map = evidence.map;
    let file = map
        .file_by_ref(reference)
        .ok_or_else(|| format!("{reference:?} is not on the map; add_files puts it there"))?;
    let now = crate::retrieval::sections_at(index, Path::new(&file.path));
    let now = now.ok().flatten().and_then(|(row, _)| row.content_sha256);
    let changed = |taken: &Option<String>| {
        let both = taken.as_ref().zip(now.as_ref());
        both.is_some_and(|(taken, now)| taken != now)
    };
    let items = map.in_file(&file.code).map(|item| {
        let id = item.id.as_str();
        let told = map.counted(id) || evidence.on_record(id);
        without_nulls(json!({
            "id": id,
            "title": item.title,
            "kind": item.kind,
            "knowledge_type": item.knowledge_type,
            "changed_since_taken": changed(&item.content_sha256).then_some(true),
            "parent": item.parent,
            "anchor_start": item.anchor_start,
            "anchor_end": item.anchor_end,
            "record": told.then(|| evidence.words(&item.id)),
            "uses": map.uses.get(id),
            "used_by": map.used_by.get(id),
            "confusable_with": map.confusable.get(id),
        }))
    });
    Ok(json!({
        "file": file.path,
        "code": file.code,
        "readable": file.readable,
        "anchor": if file.pdf() { "page" } else { "line" },
        "items": items.collect::<Vec<_>>(),
        "changed_since_mapped": changed(&file.content_sha256),
    }))
}

pub(crate) fn item_view(
    evidence: &Evidence<'_>,
    id: &str,
    slug: Option<&str>,
) -> Result<Value, String> {
    let map = evidence.map;
    let id = id.trim().to_lowercase();
    let item = map
        .item(&id)
        .ok_or_else(|| format!("no item {id:?} on the map"))?;
    let lines = |ids: Option<&BTreeSet<String>>| {
        let ids = ids.into_iter().flatten();
        ids.map(|id| item_line(evidence, id)).collect::<Vec<_>>()
    };
    let mut value = json!({
        "id": item.id,
        "title": item.title,
        "kind": item.kind,
        "origin": item.origin,
        "knowledge_type": item.knowledge_type,
        "file": map.file_of(item).map(|file| &file.path),
        "anchor_start": item.anchor_start,
        "anchor_end": item.anchor_end,
        "parent": item.parent,
        "children": map.children(&id).collect::<Vec<_>>(),
        "note": item.note,
        "uses": lines(map.uses.get(&id)),
        "used_by": lines(map.used_by.get(&id)),
        "confusable_with": lines(map.confusable.get(&id)),
        "record": evidence.words(&item.id),
        "reach": reach_of(evidence, &item.id),
    });
    if let Some(target) = slug.and_then(|slug| map.target(slug)) {
        let standing = Standing::new(evidence, target);
        if let Some(tasks) = standing.asked_by.get(id.as_str()) {
            value["asked_by"] = json!(tasks);
        }
        if let Some(carry) = standing.carried(&id) {
            value["carried_by"] = json!({"by": carry.by_item, "reserve": carry.reserve});
        }
    }
    let traced = traces(map, |trace| trace.question == id || trace.source == id);
    if !traced.is_empty() {
        value["traces"] = json!(traced);
    }
    Ok(value)
}

fn reach_of(evidence: &Evidence<'_>, id: &str) -> Value {
    let map = evidence.map;
    let Some(item) = map.item(id) else {
        return Value::Null;
    };
    let inside: BTreeSet<&str> = map.under(&item.id).into_iter().collect();
    let used = inside.iter().flat_map(|from| map.uses(from));
    let used: BTreeSet<&str> = used.filter(|used| !inside.contains(used)).collect();
    let counts = evidence.count(used);
    json!({
        "id": id,
        "title": item.title,
        "kind": item.kind,
        "inside": inside.len() - 1,
        "uses": counts.items,
        "never_asked": counts.never_asked,
        "no_blank_page_pass": counts.no_pass,
        "due": counts.due,
        "itself": evidence.phrase(id),
    })
}

pub(crate) fn reach(
    evidence: &Evidence<'_>,
    slug: Option<&str>,
    candidates: &[String],
) -> Result<Value, String> {
    let map = evidence.map;
    let mut ids: Vec<String> = candidates.iter().map(|c| c.trim().to_lowercase()).collect();
    if ids.is_empty() {
        let slug = valid_slug(slug.ok_or("reach needs candidates or target")?)?;
        if let Some(target) = map.target(&slug) {
            let holds = |id: &&str| {
                let top = map.item(id).is_some_and(|item| item.parent.is_none());
                top || map.children(id).next().is_some()
            };
            let scoped = Scoped::new(map, target).items.into_iter().filter(holds);
            ids.extend(scoped.map(str::to_owned));
            for task in target.blocks.iter().flat_map(|block| block.tasks.iter()) {
                if !ids.contains(task) {
                    ids.push(task.clone());
                }
            }
        }
    }
    if let Some(id) = ids.iter().find(|id| map.item(id).is_none()) {
        return Err(format!("no item {id:?} on the map"));
    }
    let mut rows = ids
        .iter()
        .map(|id| reach_of(evidence, id))
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| {
        let count = |key: &str| row[key].as_u64().unwrap_or(0);
        let open = count("never_asked") + count("no_blank_page_pass") + count("due");
        std::cmp::Reverse((open, count("uses")))
    });
    Ok(json!({
        "reach": rows,
        "note": "For each candidate: inside is how many items it holds; uses is how many items outside it are linked as used by it or by the items inside it, and of those, how many were never asked, have no blank-page pass, or are due. Counts only, sorted by their sum; nothing is weighted and nothing passes along a link.",
    }))
}
