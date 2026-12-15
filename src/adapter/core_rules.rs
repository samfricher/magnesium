const LESSON: &str = include_str!("../workspace/learning/lesson.md");
const HEADING: &str = "## How to teach, and why\n\n";

pub(crate) fn text() -> &'static str {
    let start = LESSON
        .find(HEADING)
        .expect("lesson.md has a teaching rules section");
    let section = &LESSON[start..];
    let end = section[HEADING.len()..]
        .find("\n## ")
        .map_or(section.len(), |offset| offset + HEADING.len());
    section[..end].trim_end()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_core_is_one_section_of_the_served_lesson() {
        let core = super::text();
        assert!(core.starts_with("## How to teach, and why\n\n"), "{core}");
        assert!(
            !core["## How to teach, and why".len()..].contains("\n## "),
            "{core}"
        );
        assert!(
            core.lines()
                .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
                .count()
                >= 5,
            "{core}"
        );
        for invariant in [
            "one small worked case",
            "One idea and one question a reply",
            "Repair the picture",
            "Move up, not sideways",
            "unaided retrieval",
            "knowledge_type",
            "empty praise",
        ] {
            assert!(core.contains(invariant), "{invariant}");
        }
        assert!(core.len() < 2304, "{} bytes", core.len());
    }
}
