use chrono::Datelike;
use sha2::{Digest, Sha256};

use super::map::{Map, Target};
use super::plan::{Forms, Standing, TaskState};
use super::request::word;
use super::scope::{Scoped, share_basis};
use super::store::fail;
use super::views::{coverage_by_top, group_title};
use super::write::date_in;
use super::{Open, days_left, today};
use crate::sql::Sql;
use crate::workspace::{CONTROL_DIR, reject_symlink_components};

pub(crate) fn ticked<T: AsRef<str>>(ids: impl IntoIterator<Item = T>) -> String {
    let ids = ids.into_iter().map(|id| format!("`{}`", id.as_ref()));
    ids.collect::<Vec<_>>().join(", ")
}

fn cell(text: impl AsRef<str>) -> String {
    text.as_ref().replace('|', "\\|").replace('\n', " ")
}

pub(crate) fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn listed(lines: impl IntoIterator<Item = String>) -> String {
    let lines = lines.into_iter().map(|line| format!("- {line}\n"));
    lines.collect()
}

fn table(columns: &str, rows: impl IntoIterator<Item = String>) -> String {
    let under = "---|".repeat(columns.split(" | ").count());
    let rows = rows.into_iter().map(|row| format!("| {row} |\n"));
    format!("| {columns} |\n|{under}\n{}", rows.collect::<String>())
}

fn section(title: &str, body: String) -> String {
    if body.is_empty() {
        return body;
    }
    format!("\n## {title}\n\n{body}")
}

pub(crate) fn when(target: &Target) -> String {
    let at = target.at.as_deref().unwrap_or("no date");
    let Some(date) = date_in(at) else {
        return at.to_owned();
    };
    let day = format!("{date} ({}) {}", date.weekday(), at[10..].trim());
    day.trim_end().to_owned()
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
        let titles = map.takes_out(id).join("; ");
        let agreed = match (row.confirmed, titles.is_empty()) {
            (true, _) => "Agreed with you.".to_owned(),
            (false, true) => "Not yet agreed with you.".to_owned(),
            (false, false) => format!("It takes out: {titles}. Not yet agreed with you."),
        };
        format!("{what}: {reason}. {agreed}")
    });
    section("Cut from this test", listed(cuts))
}

fn item_line(standing: &Standing<'_>, forms: &Forms<'_>, id: &str) -> Option<String> {
    let (map, evidence) = (standing.map, standing.evidence);
    let item = map.item(id)?;
    let mut line = format!(
        "{}- `{id}` {}",
        "  ".repeat(map.above(id).len()),
        map.title(id)
    );
    let kind = Some(item.kind.as_str()).filter(|kind| *kind != "section");
    let about = kind.into_iter().chain(item.knowledge_type.as_deref());
    let about = about.collect::<Vec<_>>().join(", ");
    if !about.is_empty() {
        line += &format!(" ({about})");
    }
    if let (Some(start), Some(end)) = (item.anchor_start, item.anchor_end) {
        let pages = map.file_of(item).is_some_and(|file| file.pdf());
        let unit = if pages { "page" } else { "line" };
        line += &match start == end {
            true => format!(", {unit} {start}"),
            false => format!(", {unit}s {start} to {end}"),
        };
    }
    if map.counted(id) || evidence.on_record(id) {
        line += &format!(". {}", evidence.words(&item.id));
    }
    if forms.all.get(id).is_some_and(|form| form.missing()) {
        line += ", no task";
    }
    let links = [
        ("Uses", &map.uses),
        ("Used by", &map.used_by),
        ("Looks like", &map.confusable),
    ];
    for (said, links) in links {
        if let Some(linked) = links.get(id) {
            line += &format!(". {said} {}", ticked(linked));
        }
    }
    if let Some(note) = &item.note {
        line += &format!(". {note}");
    }
    Some(line + "\n")
}

fn map_page(standing: &Standing<'_>) -> String {
    let Standing { map, target, .. } = standing;
    let total = standing.evidence.count(standing.counted());
    let forms = standing.forms();
    let mut text = format!(
        "# Course map: {}\n\nMagnesium writes this page from the course map (revision {}). The planning run changes the map; an edit made here is saved under `.magnesium/backups/map/` and replaced.\n\nIn scope: {} items. Never asked: {}. No blank-page pass: {}. Due: {}. Cut: {}. Asked by no planned task: {}.\n\n{}",
        target.label,
        map.revision,
        total.items,
        total.never_asked,
        total.no_pass,
        total.due,
        standing.cut_count(),
        standing.with_no_task().len(),
        forms_line(map, &forms),
    );
    let today = today();
    if let Some(days) = days_left(target.at.as_deref(), today) {
        let (label, when) = (&target.label, when(target));
        text += &format!("{label} on {when}: {days} days from {today}.\n\n");
    }
    let mut current = None;
    let mut shown = Vec::new();
    for id in &standing.scoped.items {
        let code = map.item(id).and_then(|item| item.file.as_deref());
        if current != Some(code) {
            current = Some(code);
            shown.extend(code);
            let file = code.and_then(|code| map.file(code));
            text += &match file {
                Some(file) => format!("\n## {} (`{}`)\n\n", file.path, file.code),
                None => "\n## Not from a file\n\n".to_owned(),
            };
            if file.is_some_and(|file| !file.readable) {
                text += "Not readable as text: its items were read by eye.\n\n";
            }
        }
        text.extend(item_line(standing, &forms, id));
    }
    let rows = target.scope.iter().filter(|row| row.state == "in");
    shown.extend(rows.map(|row| row.r#ref.as_str()));
    let other = map
        .files
        .iter()
        .filter(|file| !shown.contains(&&*file.code));
    let other = other.map(|file| format!("`{}` ({})", file.path, file.code));
    text + &cuts(&standing.scoped) + &section("On the map, not in this scope", listed(other))
}

fn facts(standing: &Standing<'_>) -> String {
    let target = standing.target;
    let total = standing.evidence.count(standing.counted());
    let coverage = format!(
        "{} items in scope; {} never asked; {} with no blank-page pass; {} cut",
        total.items,
        total.never_asked,
        total.no_pass,
        standing.cut_count()
    );
    let today = today();
    let days = days_left(target.at.as_deref(), today);
    let length = target.length_minutes;
    let facts = [
        ("Target", Some(target.label.clone())),
        ("When", Some(when(target))),
        ("Days left", days.map(|days| format!("{days} from {today}"))),
        ("Length", length.map(|minutes| format!("{minutes} minutes"))),
        ("Aids", target.aids.clone()),
        ("Hours available", target.hours.map(|h| h.to_string())),
        ("Goal", target.goal.clone()),
        ("Coverage", Some(coverage)),
    ];
    let rows = facts.into_iter();
    let rows = rows.filter_map(|(name, value)| Some(format!("{name} | {}", cell(value?))));
    table("Item | Value", rows)
}

fn test_to_expect(target: &Target) -> String {
    let forecast = &target.forecast;
    if forecast.slots.is_empty() && forecast.habits.is_empty() {
        return String::new();
    }
    let mut text = "A prediction from how this instructor has tested before, not a promise. It decides what comes first; everything else in scope is still asked.\n\n".to_owned();
    if !forecast.slots.is_empty() {
        let rows = forecast.slots.iter().map(|slot| {
            let (title, sure, why) = (cell(&slot.title), word(slot.sure), cell(&slot.why));
            format!("{title} | {} | {sure} | {why}", slot.marks)
        });
        text += &table("What it asks | Marks | How sure | Why", rows);
        let whole = forecast.whole_paper();
        let covered: f64 = forecast.slots.iter().map(|slot| slot.marks).sum();
        if whole > covered {
            text += &format!(
                "\nThat covers {covered} of the paper's {whole} marks. Nothing in the folder says what the rest will ask.\n"
            );
        }
    }
    if !forecast.habits.is_empty() {
        text += "\nHow this instructor builds a paper:\n\n";
        text += &listed(forecast.habits.iter().cloned());
    }
    text
}

fn blocks(standing: &Standing<'_>) -> String {
    let named = |ids: &[String]| {
        let ids = ids.iter();
        let ids = ids.map(|id| format!("`{id}` {}", standing.map.title(id)));
        cell(ids.collect::<Vec<_>>().join("; "))
    };
    let mut running = 0;
    let rows = standing.target.blocks.iter().map(|block| {
        if block.done.is_none() {
            running += block.minutes.unwrap_or(0);
        }
        let status = match (&block.done, block.spent) {
            (Some(done), Some(spent)) => format!("done {done}, {spent} min"),
            (Some(done), None) => format!("done {done}"),
            (None, _) => "to do".to_owned(),
        };
        format!(
            "{} | {} | {} | {} | {} | {} | {status} | {:.1} h",
            block.n,
            cell(block.label()),
            block.opens_with.as_deref().unwrap_or_default(),
            named(&block.sections),
            named(&block.tasks),
            block.minutes.map(|m| m.to_string()).unwrap_or_default(),
            running as f64 / 60.0
        )
    });
    let columns = "# | Block | Opens with | Sections | Tasks | Minutes | Status | Running total";
    "Blocks group the work and its minutes. Inside a lesson the next question goes to a topic or an expected question not yet opened, then to the most marks at stake, so it can come from a later block.\n\n".to_owned()
        + &table(columns, rows)
}

fn task_line(standing: &Standing<'_>, task: &str) -> Option<String> {
    let map = standing.map;
    let item = map.item(task)?;
    let mut line = format!("`{task}` {}", map.title(task));
    if let Some(file) = map.file_of(item) {
        let at = item.anchor_start.map(|start| format!(" at {start}"));
        line += &format!(" (`{}`{})", file.path, at.unwrap_or_default());
    }
    if let Some(uses) = map.uses.get(task) {
        line += &format!(". Uses {}", ticked(uses));
    }
    if standing.task_state(task) == TaskState::Skipped {
        line += ". Skipped on evidence: every item it asks has a pass since it was planned";
    }
    if let Some(rolled) = standing.target.rolled.iter().find(|row| row.task == task) {
        let (from, closed) = (&rolled.from_block, &rolled.closed);
        line += &format!(". Moved here from \"{from}\", which closed on {closed} without it");
    }
    Some(line)
}

fn left_out(standing: &Standing<'_>) -> String {
    let left_out = standing.left_out(&standing.owed(0));
    if left_out.is_empty() {
        return String::new();
    }
    let rows = left_out.iter().map(|row| {
        let title = standing.map.title(&row.item);
        format!(
            "`{}` {title} ({}, from \"{}\")",
            row.item, row.what, row.from_block
        )
    });
    "An earlier version of the plan owed these. They were never answered, nobody cut them, and no open block holds them.\n\n".to_owned()
        + &listed(rows)
}

fn asked<'a>(standing: &Standing<'a>, forms: &Forms<'a>, id: &'a str) -> String {
    let map = standing.map;
    if map.has_forms(id) {
        let ways = forms.ideas.iter().find(|(idea, _)| *idea == id);
        let ways = ways.map_or(0, |(_, ways)| ways.len());
        return format!("in {} below", many(ways, "way"));
    }
    if let Some(carry) = standing.carried(id) {
        let reserve = carry.reserve.as_ref();
        let reserve = reserve.map(|id| format!("; `{id}` if it breaks"));
        let (by, reserve) = (&carry.by_item, reserve.unwrap_or_default());
        return format!("carried by `{by}` {}{reserve}", map.title(by));
    }
    if let Some(tasks) = standing.asked_by.get(id) {
        return tasks.join(", ");
    }
    if standing.scoped.is_spare(id) {
        return "in reserve: a spare problem for what it uses".to_owned();
    }
    if map.is_form(id) && standing.evidence.tried(id) {
        return "tried".to_owned();
    }
    let block = standing.in_block.get(id);
    block.map_or_else(
        || "no task yet".to_owned(),
        |n| format!("in block {n}, by no task"),
    )
}

fn every_item(standing: &Standing<'_>, forms: &Forms<'_>) -> String {
    let map = standing.map;
    let items = standing.scoped.items.iter();
    let items = items.filter(|id| map.counted(id) || map.has_forms(id));
    let rows = items.filter_map(|id| {
        let kind = match map.kind(id) {
            "form" => "Form: ",
            "bridge" => "Bridge: ",
            _ => "",
        };
        let place = match map.above(id).last() {
            Some(top) => format!("`{top}` {}", map.title(top)),
            None => map.item(id)?.file.clone().unwrap_or_default(),
        };
        let title = cell(map.title(id));
        let (place, asked) = (cell(place), cell(asked(standing, forms, id)));
        let record = standing.evidence.words(id);
        Some(format!(
            "`{id}` | {kind}{title} | {place} | {asked} | {record}"
        ))
    });
    let columns = "Item | What it is | Section | Asked by | Record";
    forms_line(map, forms) + &table(columns, rows)
}

fn weight_of_each(standing: &Standing<'_>) -> String {
    let weights = standing.scoped.weights();
    if weights.is_empty() {
        return String::new();
    }
    let rows = weights.iter().map(|weight| {
        let title = cell(standing.map.title(weight.id));
        format!(
            "`{}` {title} | {} {} | {} | {} | {}%",
            weight.id,
            weight.material,
            weight.unit,
            weight.listed,
            weight.paper_marks,
            weight.share
        )
    });
    let columns =
        "Section | Slides or pages | Listed exercises | Past-paper marks | Share of the test";
    format!(
        "A third of the time is shared equally by every section, so none falls to zero. The rest follows the instructor's emphasis, here from {}.\n\n{}",
        share_basis(&weights),
        table(columns, rows)
    )
}

fn coverage(standing: &Standing<'_>) -> String {
    let map = standing.map;
    let groups = coverage_by_top(standing).into_iter();
    let rows = groups.filter(|(_, n)| n.items > 0).map(|(group, n)| {
        let title = group_title(map, group);
        let name = match map.file(group) {
            Some(file) => format!("`{}` ({})", file.path, file.code),
            None if map.item(group).is_none() => title,
            None => format!("`{group}` {title}"),
        };
        let (name, no_pass) = (cell(name), n.no_pass);
        format!(
            "{name} | {} | {} | {no_pass} | {}",
            n.items, n.never_asked, n.due
        )
    });
    let columns = "Section | Items | Never asked | No blank-page pass | Due";
    table(columns, rows)
}

fn earlier_tests(standing: &Standing<'_>) -> String {
    let (map, scoped) = (standing.map, &standing.scoped);
    let titled = |id: &str| format!("`{id}` {}", cell(map.title(id)));
    let traces = map.traces.iter();
    let traces = traces.filter(|t| scoped.holds(&t.source) || scoped.holds(&t.question));
    let rows = traces.map(|trace| {
        let (question, source) = (titled(&trace.question), titled(&trace.source));
        format!("{question} | {source} | {}", cell(&trace.changed))
    });
    let rows = rows.collect::<Vec<_>>();
    if rows.is_empty() {
        return String::new();
    }
    table("Question | Comes from | What changed", rows)
}

fn plan_page(standing: &Standing<'_>) -> String {
    let Standing { map, target, .. } = standing;
    let words = target.words.iter().map(|said| {
        let source = said.source.iter().chain(&said.date).cloned();
        let source = source.collect::<Vec<_>>().join(", ");
        let source = Some(source).filter(|source| !source.is_empty());
        let source = source.map(|source| format!(" ({source})"));
        format!("\"{}\"{}", said.quote, source.unwrap_or_default())
    });
    let or = |lines: String, none: &str| {
        if lines.is_empty() {
            format!("- {none}\n")
        } else {
            lines
        }
    };
    let sessions = listed(target.sessions.iter().cloned());
    let tasks = target.blocks.iter().flat_map(|block| block.tasks.iter());
    let tasks = tasks.filter_map(|task| task_line(standing, task));
    let traced = "Earlier tests, traced to the material";
    let sections = [
        section("Facts", facts(standing)),
        section("The instructor's words", or(listed(words), "none found")),
        section("Sessions", or(sessions, "none planned")),
        section("The test to expect", test_to_expect(target)),
        section("Blocks", blocks(standing)),
        section("Tasks", listed(tasks)),
        section("Left out of this plan", left_out(standing)),
        section(
            "Every item in scope",
            every_item(standing, &standing.forms()),
        ),
        cuts(&standing.scoped),
        section("Weight of each section", weight_of_each(standing)),
        section("Coverage", coverage(standing)),
        section(traced, earlier_tests(standing)),
    ];
    format!(
        "# {}: study plan\n\nMagnesium writes this page from the course map (revision {}): `map.md` beside it lists every item. The planning run changes the plan; an edit made here is saved under `.magnesium/backups/map/` and replaced.\n{}",
        target.label,
        map.revision,
        sections.concat()
    )
}

fn sha(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn write_page(open: &Open<'_>, page: &str, text: &str) -> Result<Option<String>, String> {
    let (root, control) = (open.workspace.root(), open.workspace.control());
    let io = |error: std::io::Error| error.to_string();
    let path = root.join(page);
    reject_symlink_components(&path, root).map_err(io)?;
    std::fs::create_dir_all(path.parent().unwrap_or(root)).map_err(io)?;
    let there = path.try_exists().map_err(io)?;
    if there && !path.is_file() {
        return Err(format!(
            "{page} is not a regular file, so Magnesium did not write it"
        ));
    }
    let current = there.then(|| std::fs::read(&path)).transpose();
    let current = current.map_err(io)?;
    let by_hand = current.filter(|current| current != text.as_bytes());
    let known = "SELECT sha256 FROM pages WHERE path = ?1";
    let known = open.conn.row::<(String,)>(known, [page]).map_err(fail)?;
    let mut warning = None;
    if let Some(by_hand) = by_hand.filter(|found| known != Some((sha(found),))) {
        let stamp = crate::study_day::now().format("%Y%m%dT%H%M%S%3f");
        let name = page.trim_start_matches("Study/").trim_end_matches(".md");
        let kept = format!("backups/map/{}-{stamp}.md", name.replace('/', "-"));
        let backup = control.join(&kept);
        reject_symlink_components(&backup, control).map_err(io)?;
        std::fs::create_dir_all(control.join("backups/map")).map_err(io)?;
        crate::workspace::write_private_atomic(&backup, &by_hand).map_err(io)?;
        warning = Some(format!(
            "{page} was edited outside Magnesium or written by hand, so it was saved to {CONTROL_DIR}/{kept} before Magnesium wrote it from the map"
        ));
    }
    crate::workspace::write_user_owned_atomic(&path, text.as_bytes()).map_err(io)?;
    let remember = "INSERT OR REPLACE INTO pages(path, sha256) VALUES (?1, ?2)";
    let remember = open.conn.execute(remember, [page, &sha(text.as_bytes())]);
    remember.map_err(fail)?;
    Ok(warning)
}

pub(crate) fn write_pages(open: &Open<'_>) -> (Vec<String>, Vec<String>) {
    let mut pages = Vec::new();
    let mut problems = Vec::new();
    for target in &open.map.targets {
        let evidence = match open.evidence(Some(&target.slug)) {
            Ok(evidence) => evidence,
            Err(error) => {
                problems.push(error);
                continue;
            }
        };
        let standing = Standing::new(&evidence, target);
        for (name, text) in [("map", map_page(&standing)), ("plan", plan_page(&standing))] {
            let page = format!("Study/{}/{name}.md", target.slug);
            match write_page(open, &page, &text) {
                Ok(warning) => {
                    problems.extend(warning);
                    pages.push(page);
                }
                Err(error) => problems.push(format!("{page} was not written: {error}")),
            }
        }
    }
    (pages, problems)
}
