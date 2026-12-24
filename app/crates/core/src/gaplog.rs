use chrono::NaiveDate;

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn column(&self, names: &[&str]) -> Option<usize> {
        let plain = |text: &str| {
            text.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase()
        };
        names.iter().find_map(|name| {
            let wanted = plain(name);
            self.header.iter().position(|cell| plain(cell) == wanted)
        })
    }

    pub fn cell<'a>(&self, row: &'a [String], names: &[&str]) -> &'a str {
        self.column(names)
            .and_then(|index| row.get(index))
            .map(|cell| cell.trim())
            .filter(|cell| !is_placeholder(cell))
            .unwrap_or("")
    }
}

pub fn is_placeholder(cell: &str) -> bool {
    let cell = cell.trim();
    cell.is_empty() || (cell.starts_with('<') && cell.ends_with('>'))
}

pub fn section<'a>(text: &'a str, name: &str) -> &'a str {
    let mut start = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            if let Some(from) = start {
                return &text[from..offset];
            }
            let heading = heading
                .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ')
                .trim();
            if heading.eq_ignore_ascii_case(name) {
                start = Some(offset + line.len());
            }
        }
        offset += line.len();
    }
    start.map_or("", |from| &text[from..])
}

fn split_cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                current.push('|');
                chars.next();
            }
            '|' => cells.push(std::mem::take(&mut current).trim().to_owned()),
            other => current.push(other),
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

fn is_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':' | ' ')))
}

pub fn table(text: &str) -> Table {
    let mut header: Option<Vec<String>> = None;
    let mut rows = Vec::new();
    let mut in_comment = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if in_comment {
            in_comment = !trimmed.contains("-->");
            continue;
        }
        if trimmed.starts_with("<!--") {
            in_comment = !trimmed.contains("-->");
            continue;
        }
        if !trimmed.starts_with('|') {
            if header.is_some() && !rows.is_empty() {
                break;
            }
            continue;
        }
        let cells = split_cells(trimmed);
        if is_separator(&cells) {
            continue;
        }
        match &header {
            None => header = Some(cells),
            Some(_) => rows.push(cells),
        }
    }
    Table {
        header: header.unwrap_or_default(),
        rows,
    }
}

pub fn first_date(text: &str) -> Option<NaiveDate> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(9)).find_map(|start| {
        let slice = text.get(start..start + 10)?;
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_digit();
        let after_ok = bytes.get(start + 10).is_none_or(|b| !b.is_ascii_digit());
        (before_ok && after_ok)
            .then(|| NaiveDate::parse_from_str(slice, "%Y-%m-%d").ok())
            .flatten()
    })
}

fn first_number(text: &str) -> Option<u32> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

#[derive(Clone, Debug, Default)]
pub struct PlanFacts {
    pub minutes: Option<u32>,
    pub paper_minutes: Vec<(String, u32)>,
}

pub fn read_plan(text: &str) -> PlanFacts {
    let facts = table(section(text, "Facts"));
    let minutes = facts
        .rows
        .iter()
        .find(|row| facts.cell(row, &["Item"]).eq_ignore_ascii_case("Length"))
        .and_then(|row| first_number(facts.cell(row, &["Value"])));
    let bank = section(text, "Paper bank");
    let provenance = bank
        .find("### Provenance")
        .map(|at| table(&bank[at..]))
        .unwrap_or_default();
    let paper_minutes = provenance
        .rows
        .iter()
        .filter_map(|row| {
            let name = provenance.cell(row, &["Paper"]);
            let time = first_number(provenance.cell(row, &["Time"]))?;
            (!name.is_empty()).then(|| (name.to_owned(), time))
        })
        .collect();
    PlanFacts {
        minutes,
        paper_minutes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_facts_give_the_length() {
        let plan = "# X\n\n## 1. Facts\n\n| Item | Value |\n|---|---|\n| Target | Midterm 1 |\n| Length | 50 minutes |\n\n## 4. Paper bank\n\n### Provenance\n\n| Paper | Level | Time | Marks |\n|---|---|---|---|\n| Paper B | hard | 45 | 30 |\n\n## 5. Method\n";
        let facts = read_plan(plan);
        assert_eq!(facts.minutes, Some(50));
        assert_eq!(facts.paper_minutes, vec![("Paper B".to_owned(), 45)]);
    }
}
