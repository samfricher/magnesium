use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::evidence::Evidence;
use super::folder::beside_the_scope;
use super::for_record::Course;
use super::map::{Item, Target};
use super::plan::Standing;
use super::scope::{Cut, Scoped};
use super::views::add;
use super::{Open, nearest, without_nulls};
use crate::workspace::Workspace;

pub(crate) fn for_window(workspace: &Workspace, wanted: Option<&str>) -> Result<Value, String> {
    workspace.id().map_err(|error| error.to_string())?;
    let open = Open::existing(workspace)?;
    let targets = open.iter().flat_map(|open| &open.course.map.targets);
    let known = targets.clone().find(|known| Some(&*known.slug) == wanted);
    let Some((open, target)) = open
        .as_ref()
        .zip(known.or_else(|| nearest(targets.clone())))
    else {
        let nothing = Course::default();
        let course = open.as_ref().map_or(&nothing, |open| &open.course);
        let evidence = Evidence::on_file(workspace, course, None)?;
        return Ok(json!({"map": "none", "noticed_beside": noticed_beside(&evidence)}));
    };
    let mut view = page(open, target)?;
    view["targets"] = targets
        .map(|target| json!({"target": target.slug, "label": target.label}))
        .collect();
    Ok(view)
}

fn page(open: &Open<'_>, target: &Target) -> Result<Value, String> {
    let evidence = &open.evidence(Some(&target.slug))?;
    let standing = &Standing::new(evidence, target);
    let (map, scoped) = (standing.map, &standing.scoped);
    let item = |item: &Item| {
        let id = item.id.as_str();
        json!({
            "id": id,
            "title": item.title,
            "kind": item.kind,
            "parent": item.parent,
            "file": map.file_of(item).map(|file| &file.path),
            "anchor_start": item.anchor_start,
            "anchor_end": item.anchor_end,
            "leaf": map.counted(id),
            "evidence": evidence.detail_json(id),
            "uses": map.uses(id).collect::<Vec<_>>(),
            "used_by": map.used_by(id).collect::<Vec<_>>(),
        })
    };
    let cut = |cut: Cut<'_>| {
        let item = map.item(cut.r#ref).map(|item| &item.title);
        let title = item.or_else(|| map.file(cut.r#ref).map(|file| &file.path));
        json!({"ref": cut.r#ref, "title": title, "reason": cut.reason, "agreed": cut.agreed})
    };
    let items = scoped.items.iter().filter_map(|id| map.item(id));
    let files = items.clone().filter_map(|item| map.file_of(item));
    let files: BTreeSet<&str> = files.map(|file| &*file.path).collect();
    let mut view = json!({
        "target": target.slug,
        "label": target.label,
        "items": items.map(item).collect::<Vec<_>>(),
        "cuts": scoped.cuts().map(cut).collect::<Vec<_>>(),
        "files": files.iter().map(|file| json!({"file": file})).collect::<Vec<_>>(),
        "noticed_beside": noticed_beside(evidence),
    });
    let indexed = crate::retrieval::indexed_files(&open.index).unwrap_or_default();
    let beside = beside_the_scope(standing, &indexed, usize::MAX);
    add(
        &mut view,
        without_nulls(json!({"beside_scope": beside["beside_scope"]})),
    );
    let after_answers = open.course.clone().after_answers(&evidence.marks);
    let kept = crate::record::beside_the_map(open.workspace, &after_answers, &target.slug);
    add(&mut view, kept);
    Ok(view)
}

fn noticed_beside(evidence: &Evidence<'_>) -> Value {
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
