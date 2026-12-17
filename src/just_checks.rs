#[cfg(test)]
const WINDOW_WORDS: &str = "Just the quick checks.";

const COMMAND: &str = "/magnesium:checks";

const ASKS: [&str; 8] = [
    "just the checks",
    "just the quick checks",
    "only the checks",
    "only the quick checks",
    "just checks",
    "just quick checks",
    "checks only",
    "quick checks only",
];

pub(crate) fn asked_in_words(text: &str) -> bool {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix(COMMAND) {
        return rest.is_empty() || rest.starts_with(char::is_whitespace);
    }
    let words = text
        .strip_prefix("/magnesium:learn")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .unwrap_or(text);
    let words = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let words = words.trim_end_matches(['.', '!', ' ']);
    let words = words
        .strip_suffix(" please")
        .or_else(|| words.strip_suffix(", please"))
        .unwrap_or(words)
        .trim_end_matches([',', ' ']);
    ASKS.contains(&words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_that_ask_for_the_checks_alone_are_told_for_certain() {
        for text in [
            "/magnesium:checks",
            "/magnesium:checks please",
            "just the checks",
            "Just the checks.",
            "  JUST THE QUICK CHECKS!  ",
            "Just the checks, please.",
            "only the quick checks",
            "/magnesium:learn Just the quick checks.",
            WINDOW_WORDS,
        ] {
            assert!(asked_in_words(text), "{text}");
        }
        for text in [
            "/magnesium:checksum",
            "/magnesium:learn",
            "not just the checks, teach me Km",
            "just the checks and then Km",
            "quick check 1: x = 2",
            "teach me the checks",
        ] {
            assert!(!asked_in_words(text), "{text}");
        }
    }
}
