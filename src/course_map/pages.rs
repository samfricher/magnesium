use chrono::Datelike;
use sha2::{Digest, Sha256};

use super::evidence::Counts;
use super::map::{Map, Target};
use super::plan::{Forms, Standing, TaskState};
use super::request::word;
use super::scope::{Scoped, share_basis};
use super::store::fail;
use super::views::{coverage_by_top, group_title};
use super::write::date_in;
use super::{Open, days_left, today};
use crate::sql::Sql;
use crate::workspace::reject_symlink_components;

pub(crate) fn ticked<T: AsRef<str>>(ids: impl IntoIterator<Item = T>) -> String {
    let ids = ids.into_iter().map(|id| format!("`{}`", id.as_ref()));
    ids.collect::<Vec<_>>().join(", ")
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn listed(lines: impl IntoIterator<Item = String>) -> String {
    lines
        .into_iter()
        .map(|line| format!("- {line}\n"))
        .collect()
}

fn table(columns: &[&str], rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let mut text = format!(
        "| {} |\n|{}\n",
        columns.join(" | "),
        "---|".repeat(columns.len())
    );
    for row in rows {
        text.push_str(&format!("| {} |\n", row.join(" | ")));
    }
    text
}

fn when(target: &Target) -> String {
    let Some(at) = target.at.as_deref() else {
        return "no date".to_owned();
    };
    let Some(date) = date_in(at) else {
        return at.to_owned();
    };
    let day = format!("{date} ({})", date.weekday());
    let rest = at[10..].trim();
    if rest.is_empty() {
        day
    } else {
        format!("{day} {rest}")
    }
}

fn forms_line(map: &Map, forms: &Forms<'_>) -> String {
    if forms.all.is_empty() {
        return String::new();
    }
    let bridges = forms.all.keys().filter(|id| map.kind(id) == "bridge");
    let bridges = bridges.count();
    format!(
        "Ways the ideas are asked: {} and {}. Tried: {}. Cut: {}. Never tried and in no open block: {}.\n\n",
        many(forms.all.len() - bridges, "form"),
        many(bridges, "bridge"),
        forms.all.values().filter(|form| form.tried).count(),
        forms.all.values().filter(|form| form.cut).count(),
        forms.missing().len(),
    )
}

fn cuts(scoped: &Scoped<'_>) -> String {
    let map = scoped.map;
    let cuts = scoped.cuts().map(|row| {
        let id = &row.r#ref;
        let what = match (map.item(id), map.file(id)) {
            (Some(item), _) => format!("`{id}` {}", item.title),
            (None, Some(file)) => format!("`{}`", file.path),
            (None, None) => id.clone(),
        };
        let reason = row.reason.as_deref().unwrap_or("");
        if row.confirmed {
            return format!("{what}: {reason}. Agreed with you.");
        }
        let titles = map.takes_out(id).join("; ");
        let topics = if titles.is_empty() {
            titles
        } else {
            format!(" It takes out: {titles}.")
        };
        format!("{what}: {reason}.{topics} Not yet agreed with you.")
    });
    section("Cut from this test", listed(cuts))
}

fn section(title: &str, body: String) -> String {
    if body.is_empty() {
        return body;
    }
    format!("\n## {title}\n\n{body}")
}

fn item_line(standing: &Standing<'_>, forms: &Forms<'_>, id: &str) -> Option<String> {
    let (map, evidence) = (standing.map, standing.evidence);
    let item = map.item(id)?;
    let indent = "  ".repeat(map.above(id).len());
    let mut line = format!("{indent}- `{id}` {}", map.title(id));
    let kind = Some(item.kind.as_str()).filter(|kind| *kind != "section");
    let about = kind.into_iter().chain(item.knowledge_type.as_deref());
    let about = about.collect::<Vec<_>>().join(", ");
    if !about.is_empty() {
        line.push_str(&format!(" ({about})"));
    }
    if let (Some(start), Some(end)) = (item.anchor_start, item.anchor_end) {
        let pages = map.file_of(item).is_some_and(|file| file.pdf());
        let unit = if pages { "page" } else { "line" };
        line.push_str(&if start == end {
            format!(", {unit} {start}")
        } else {
            format!(", {unit}s {start} to {end}")
        });
    }
    if map.counted(id) || evidence.on_record(id) {
        line.push_str(&format!(". {}", evidence.words(&item.id)));
    }
    if forms.all.get(id).is_some_and(|form| form.missing()) {
        line.push_str(", no task");
    }
    for (said, linked) in [
        ("Uses", map.uses.get(id)),
        ("Used by", map.used_by.get(id)),
        ("Looks like", map.confusable.get(id)),
    ] {
        if let Some(linked) = linked {
            line.push_str(&format!(". {said} {}", ticked(linked)));
        }
    }
    if let Some(note) = &item.note {
        line.push_str(&format!(". {note}"));
    }
    Some(line + "\n")
}

fn map_page(standing: &Standing<'_>) -> String {
    let Standing { map, target, .. } = standing;
    let total = standing.evidence.count(standing.counted());
    let forms = standing.forms();
    let mut text = format!(
        "# Course map: {label}\n\nMagnesium writes this page from the course map (revision {}). The planning run changes the map; an edit made here is saved under `.magnesium/backups/map/` and replaced.\n\nIn scope: {} items. Never asked: {}. No blank-page pass: {}. Due: {}. Cut: {}. Asked by no planned task: {}.\n\n{}",
        map.revision,
        total.items,
        total.never_asked,
        total.no_pass,
        total.due,
        standing.cut_count(),
        standing.with_no_task().len(),
        forms_line(map, &forms),
        label = target.label,
    );
    let today = today();
    if let Some(days) = days_left(target.at.as_deref(), today) {
        let when = when(target);
        text.push_str(&format!(
            "{} on {when}: {days} days from {today}.\n\n",
            target.label
        ));
    }
    let mut current = None;
    let mut shown = Vec::new();
    for id in &standing.scoped.items {
        let file = map.item(id).and_then(|item| item.file.as_deref());
        if current != Some(file) {
            current = Some(file);
            shown.extend(file);
            text.push_str(&match file.and_then(|code| map.file(code)) {
                Some(file) => format!("\n## {} (`{}`)\n\n", file.path, file.code),
                None => "\n## Not from a file\n\n".to_owned(),
            });
            if file
                .and_then(|code| map.file(code))
                .is_some_and(|f| !f.readable)
            {
                text.push_str("Not readable as text: its items were read by eye.\n\n");
            }
        }
        text.extend(item_line(standing, &forms, id));
    }
    text.push_str(&cuts(&standing.scoped));
    let rows = target.scope.iter().filter(|row| row.state == "in");
    shown.extend(rows.map(|row| row.r#ref.as_str()));
    let other = map
        .files
        .iter()
        .filter(|file| !shown.contains(&&*file.code));
    let other = other.map(|file| format!("`{}` ({})", file.path, file.code));
    text + &section("On the map, not in this scope", listed(other))
}

fn facts(standing: &Standing<'_>, total: Counts) -> String {
    let target = standing.target;
    let today = today();
    let facts = [
        ("Target", Some(cell(&target.label))),
        ("When", Some(cell(&when(target)))),
        (
            "Days left",
            days_left(target.at.as_deref(), today).map(|days| format!("{days} from {today}")),
        ),
        (
            "Length",
            target
                .length_minutes
                .map(|minutes| format!("{minutes} minutes")),
        ),
        ("Aids", target.aids.as_deref().map(cell)),
        (
            "Hours available",
            target.hours.map(|hours| hours.to_string()),
        ),
        ("Goal", target.goal.as_deref().map(cell)),
        (
            "Coverage",
            Some(format!(
                "{} items in scope; {} never asked; {} with no blank-page pass; {} cut",
                total.items,
                total.never_asked,
                total.no_pass,
                standing.cut_count()
            )),
        ),
    ];
    let rows = facts
        .into_iter()
        .filter_map(|(name, value)| Some(vec![name.to_owned(), value?]));
    table(&["Item", "Value"], rows)
}

fn test_to_expect(target: &Target) -> String {
    let forecast = &target.forecast;
    if forecast.slots.is_empty() && forecast.habits.is_empty() {
        return String::new();
    }
    let mut text = "A prediction from how this instructor has tested before, not a promise. It decides what comes first; everything else in scope is still asked.\n\n".to_owned();
    if !forecast.slots.is_empty() {
        let rows = forecast.slots.iter().map(|slot| {
            vec![
                cell(&slot.title),
                slot.marks.to_string(),
                word(slot.sure),
                cell(&slot.why),
            ]
        });
        text.push_str(&table(&["What it asks", "Marks", "How sure", "Why"], rows));
        let whole = forecast.whole_paper();
        let covered: f64 = forecast.slots.iter().map(|slot| slot.marks).sum();
        if whole > covered {
            text.push_str(&format!(
                "\nThat covers {covered} of the paper's {whole} marks. Nothing in the folder says what the rest will ask.\n"
            ));
        }
    }
    if !forecast.habits.is_empty() {
        text.push_str("\nHow this instructor builds a paper:\n\n");
        text.push_str(&listed(forecast.habits.iter().cloned()));
    }
    text
}

fn blocks(standing: &Standing<'_>) -> String {
    let named = |ids: &[String]| {
        let ids = ids
            .iter()
            .map(|id| format!("`{id}` {}", standing.map.title(id)));
        cell(&ids.collect::<Vec<_>>().join("; "))
    };
    let mut running = 0;
    let rows = standing.target.blocks.iter().map(|block| {
        if block.done.is_none() {
            running += block.minutes.unwrap_or(0);
        }
        vec![
            block.n.to_string(),
            cell(&block.label()),
            block.opens_with.clone().unwrap_or_default(),
            named(&block.sections),
            named(&block.tasks),
            block
                .minutes
                .map(|minutes| minutes.to_string())
                .unwrap_or_default(),
            match (&block.done, block.spent) {
                (Some(done), Some(spent)) => format!("done {done}, {spent} min"),
                (Some(done), None) => format!("done {done}"),
                (None, _) => "to do".to_owned(),
            },
            format!("{:.1} h", running as f64 / 60.0),
        ]
    });
    let columns = [
        "#",
        "Block",
        "Opens with",
        "Sections",
        "Tasks",
        "Minutes",
        "Status",
        "Running total",
    ];
    format!(
        "Blocks group the work and its minutes. Inside a lesson the next question goes to a topic or an expected question not yet opened, then to the most marks at stake, so it can come from a later block.\n\n{}",
        table(&columns, rows)
    )
}

fn task_line(standing: &Standing<'_>, task: &str) -> Option<String> {
    let map = standing.map;
    let item = map.item(task)?;
    let mut line = format!("`{task}` {}", map.title(task));
    if let Some(file) = map.file_of(item) {
        let at = item.anchor_start.map(|start| format!(" at {start}"));
        line.push_str(&format!(" (`{}`{})", file.path, at.unwrap_or_default()));
    }
    if let Some(uses) = map.uses.get(task) {
        line.push_str(&format!(". Uses {}", ticked(uses)));
    }
    if standing.task_state(task) == TaskState::Skipped {
        line.push_str(". Skipped on evidence: every item it asks has a pass since it was planned");
    }
    if let Some(rolled) = standing.target.rolled.iter().find(|row| row.task == task) {
        line.push_str(&format!(
            ". Moved here from \"{}\", which closed on {} without it",
            rolled.from_block, rolled.closed
        ));
    }
    Some(line)
}

fn every_item<'a>(standing: &Standing<'a>, forms: &Forms<'_>) -> String {
    let (map, evidence) = (standing.map, standing.evidence);
    let asked = |id: &'a str| {
        if map.has_forms(id) {
            let ways = forms.ideas.iter().find(|(idea, _)| *idea == id);
            let ways = ways.map_or(0, |(_, ways)| ways.len());
            return format!("in {} below", many(ways, "way"));
        }
        if let Some(carry) = standing.carried(id) {
            let by = &carry.by_item;
            let reserve = carry.reserve.iter();
            let reserve = reserve.map(|id| format!("; `{id}` if it breaks"));
            return format!(
                "carried by `{by}` {}{}",
                map.title(by),
                reserve.collect::<String>()
            );
        }
        if let Some(tasks) = standing.asked_by.get(id) {
            return tasks.join(", ");
        }
        if standing.scoped.is_spare(id) {
            return "in reserve: a spare problem for what it uses".to_owned();
        }
        if map.is_form(id) && evidence.tried(id) {
            return "tried".to_owned();
        }
        match standing.in_block.get(id) {
            Some(n) => format!("in block {n}, by no task"),
            None => "no task yet".to_owned(),
        }
    };
    let rows = standing
        .scoped
        .items
        .iter()
        .filter(|id| map.counted(id) || map.has_forms(id));
    let rows = rows.filter_map(|id| {
        let title = map.title(id);
        let what = match map.kind(id) {
            "form" => format!("Form: {title}"),
            "bridge" => format!("Bridge: {title}"),
            _ => title,
        };
        let place = match map.above(id).last() {
            Some(top) => format!("`{top}` {}", map.title(top)),
            None => map.item(id)?.file.clone().unwrap_or_default(),
        };
        Some(vec![
            format!("`{id}`"),
            cell(&what),
            cell(&place),
            cell(&asked(id)),
            evidence.words(id),
        ])
    });
    let columns = ["Item", "What it is", "Section", "Asked by", "Record"];
    forms_line(map, forms) + &table(&columns, rows)
}

fn weight_of_each(standing: &Standing<'_>) -> String {
    let weights = standing.scoped.weights();
    if weights.is_empty() {
        return String::new();
    }
    let rows = weights.iter().map(|weight| {
        vec![
            format!("`{}` {}", weight.id, cell(&standing.map.title(weight.id))),
            format!("{} {}", weight.material, weight.unit),
            weight.listed.to_string(),
            weight.paper_marks.to_string(),
            format!("{}%", weight.share),
        ]
    });
    let columns = [
        "Section",
        "Slides or pages",
        "Listed exercises",
        "Past-paper marks",
        "Share of the test",
    ];
    format!(
        "A third of the time is shared equally by every section, so none falls to zero. The rest follows the instructor's emphasis, here from {}.\n\n{}",
        share_basis(&weights),
        table(&columns, rows)
    )
}

fn coverage(standing: &Standing<'_>) -> String {
    let map = standing.map;
    let groups = coverage_by_top(standing).into_iter();
    let rows = groups
        .filter(|(_, counts)| counts.items > 0)
        .map(|(group, counts)| {
            let title = group_title(map, group);
            let name = match map.file(group) {
                Some(file) => format!("`{}` ({})", file.path, file.code),
                None if map.item(group).is_none() => title,
                None => format!("`{group}` {title}"),
            };
            let counts = [counts.items, counts.never_asked, counts.no_pass, counts.due];
            std::iter::once(cell(&name))
                .chain(counts.map(|n| n.to_string()))
                .collect()
        });
    table(
        &[
            "Section",
            "Items",
            "Never asked",
            "No blank-page pass",
            "Due",
        ],
        rows,
    )
}

fn earlier_tests(standing: &Standing<'_>) -> String {
    let (map, scoped) = (standing.map, &standing.scoped);
    let traces = map.traces.iter();
    let traces =
        traces.filter(|trace| scoped.holds(&trace.source) || scoped.holds(&trace.question));
    let mut rows = traces
        .map(|trace| {
            let titled = |id: &str| format!("`{id}` {}", cell(&map.title(id)));
            vec![
                titled(&trace.question),
                titled(&trace.source),
                cell(&trace.changed),
            ]
        })
        .peekable();
    if rows.peek().is_none() {
        return String::new();
    }
    table(&["Question", "Comes from", "What changed"], rows)
}

fn plan_page(standing: &Standing<'_>) -> String {
    let Standing { map, target, .. } = standing;
    let forms = standing.forms();
    let words = target.words.iter().map(|said| {
        let source = [said.source.as_deref(), said.date.as_deref()];
        let source = source.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let source = if source.is_empty() {
            source
        } else {
            format!(" ({source})")
        };
        format!("\"{}\"{source}", said.quote)
    });
    let or = |lines: String, none: &str| {
        if lines.is_empty() {
            format!("- {none}\n")
        } else {
            lines
        }
    };
    let tasks = target.blocks.iter().flat_map(|block| block.tasks.iter());
    let tasks = tasks.filter_map(|task| task_line(standing, task));
    let left_out = standing.left_out(&standing.owed(0));
    let left_out = listed(left_out.iter().map(|row| {
        format!(
            "`{}` {} ({}, from \"{}\")",
            row.item,
            map.title(&row.item),
            row.what,
            row.from_block
        )
    }));
    let left_out = if left_out.is_empty() {
        left_out
    } else {
        format!(
            "An earlier version of the plan owed these. They were never answered, nobody cut them, and no open block holds them.\n\n{left_out}"
        )
    };
    let total = standing.evidence.count(standing.counted());
    let mut text = format!(
        "# {}: study plan\n\nMagnesium writes this page from the course map (revision {}): `map.md` beside it lists every item. The planning run changes the plan; an edit made here is saved under `.magnesium/backups/map/` and replaced.\n\n## Facts\n\n{}",
        target.label,
        map.revision,
        facts(standing, total)
    );
    for (title, body) in [
        ("The instructor's words", or(listed(words), "none found")),
        (
            "Sessions",
            or(listed(target.sessions.iter().cloned()), "none planned"),
        ),
        ("The test to expect", test_to_expect(target)),
        ("Blocks", blocks(standing)),
        ("Tasks", listed(tasks)),
        ("Left out of this plan", left_out),
        ("Every item in scope", every_item(standing, &forms)),
    ] {
        text.push_str(&section(title, body));
    }
    text.push_str(&cuts(&standing.scoped));
    for (title, body) in [
        ("Weight of each section", weight_of_each(standing)),
        ("Coverage", coverage(standing)),
        (
            "Earlier tests, traced to the material",
            earlier_tests(standing),
        ),
    ] {
        text.push_str(&section(title, body));
    }
    text
}

struct Written {
    page: String,
    backup: Option<String>,
}

fn sha(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write_page(open: &Open<'_>, slug: &str, name: &str, text: &str) -> Result<Written, String> {
    let (root, control) = (open.workspace.root(), open.workspace.control());
    let io = |error: std::io::Error| error.to_string();
    let page = format!("Study/{slug}/{name}.md");
    let path = root.join(&page);
    reject_symlink_components(&path, root).map_err(io)?;
    std::fs::create_dir_all(root.join("Study").join(slug)).map_err(io)?;
    let current = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Some(std::fs::read(&path).map_err(io)?),
        Ok(_) => {
            return Err(format!(
                "{page} is not a regular file, so Magnesium did not write it"
            ));
        }
        Err(_) => None,
    };
    let conn = &open.store.conn;
    let known = "SELECT sha256 FROM pages WHERE path = ?1";
    let known = conn.row::<(String,)>(known, [&page]).map_err(fail)?;
    let current = current.filter(|current| current != text.as_bytes());
    let by_hand = current.filter(|current| known != Some((sha(current),)));
    let mut backup = None;
    if let Some(by_hand) = by_hand {
        let stamp = crate::study_day::now().format("%Y%m%dT%H%M%S%3f");
        let kept = format!("backups/map/{slug}-{name}-{stamp}.md");
        let path = control.join(&kept);
        reject_symlink_components(&path, control).map_err(io)?;
        std::fs::create_dir_all(control.join("backups/map")).map_err(io)?;
        crate::workspace::write_private_atomic(&path, &by_hand).map_err(io)?;
        backup = Some(format!("{}/{kept}", crate::workspace::CONTROL_DIR));
    }
    crate::workspace::write_user_owned_atomic(&path, text.as_bytes()).map_err(io)?;
    let remember = "INSERT OR REPLACE INTO pages(path, sha256) VALUES (?1, ?2)";
    conn.execute(remember, [&page, &sha(text.as_bytes())])
        .map_err(fail)?;
    Ok(Written { page, backup })
}

pub(crate) fn write_pages(open: &Open<'_>) -> (Vec<String>, Vec<String>) {
    let mut pages = Vec::new();
    let mut problems = Vec::new();
    for target in &open.map.targets {
        let slug = &target.slug;
        let evidence = open.evidence(Some(slug));
        let standing = Standing::new(&evidence, target);
        for (name, text) in [("map", map_page(&standing)), ("plan", plan_page(&standing))] {
            match write_page(open, slug, name, &text) {
                Ok(Written { page, backup }) => {
                    problems.extend(backup.map(|backup| format!(
                        "{page} was edited outside Magnesium or written by hand, so it was saved to {backup} before Magnesium wrote it from the map"
                    )));
                    pages.push(page);
                }
                Err(error) => {
                    problems.push(format!("Study/{slug}/{name}.md was not written: {error}"))
                }
            }
        }
    }
    (pages, problems)
}
