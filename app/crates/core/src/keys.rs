use std::path::Path;

const KEY_WORDS: &str = "solution solutions answer answers marking markscheme markschemes \
    memo memos rubric rubrics soln solns";

const PAPER_WORDS: &str = "assignment assignments diagnostic drill drills exam exams exercise \
    exercises final finals grading homework hw lab mark marks midterm midterms mock mocks paper \
    papers practice problem problems quiz scheme sheet sol test tutorial";

const AFTER_A_KEY: &str = "annotated clean copy corrected csv doc docx draft fixed for full \
    handwritten htm html image jpeg jpg marked md new of official old only page pages pdf photo \
    png posted revised scan scanned tex to txt typed updated version with";

fn holds(words: &str, word: &str) -> bool {
    words.split(' ').any(|known| known == word)
}

fn name_words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = ' ';
    for c in name.chars() {
        let turns = (before.is_lowercase() && c.is_uppercase())
            || before.is_numeric() != c.is_numeric()
            || !c.is_alphanumeric();
        if turns {
            words.push(String::new());
        }
        if c.is_alphanumeric()
            && let Some(word) = words.last_mut()
        {
            word.extend(c.to_lowercase());
        }
        before = c;
    }
    words.retain(|word| !word.is_empty());
    words
}

fn made_of_key_words(word: &str, marked: bool) -> bool {
    if word.is_empty() {
        return marked;
    }
    let rest_after = |parts: &str, marked: bool| {
        parts
            .split(' ')
            .filter_map(|part| word.strip_prefix(part))
            .any(|rest| made_of_key_words(rest, marked))
    };
    rest_after(KEY_WORDS, true)
        || rest_after("key keys", true)
        || rest_after(PAPER_WORDS, marked)
        || rest_after("copy draft version", marked)
}

fn follows_a_key(next: &str) -> bool {
    next.chars().count() == 1
        || next.starts_with(char::is_numeric)
        || holds(PAPER_WORDS, next)
        || holds(AFTER_A_KEY, next)
}

fn named_as_a_key(name: &str) -> bool {
    let words = name_words(name);
    words.iter().enumerate().any(|(at, word)| {
        let next = words.get(at + 1).map(String::as_str);
        match word.as_str() {
            "key" | "keys" => next.is_none_or(follows_a_key),
            "mark" | "marks" => matches!(next, Some("scheme" | "schemes")),
            word => made_of_key_words(word, false),
        }
    })
}

pub fn looks_like_a_key(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| named_as_a_key(&stem.to_string_lossy()))
        || path.components().any(|part| {
            let part = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            holds("keys solutions answers", &part)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_key_is_known_however_its_name_is_written_and_nothing_else_is() {
        for name in [
            "MockA-KEY (1).pdf",
            "MockA-KEY.pdf.txt",
            "PaperB-keyV2.pdf",
            "answerkey.pdf",
            "midtermkey.pdf",
            "Key to Test 1.pdf",
            "test1_key_draft.pdf",
            "midtermsolutions.pdf",
            "Textbook-Answers-Ch8.pdf",
            "hw3soln.pdf",
            "mark-scheme.pdf",
            "marking guide.pdf",
            "Solutions/ps1.pdf",
            "keys/PaperB.pdf",
        ] {
            assert!(looks_like_a_key(Path::new(name)), "{name} is a key");
        }
        for name in [
            "papers/PaperB.pdf",
            "memoization.hs",
            "monkey.hs",
            "Keynote.pdf",
            "Week 3 key ideas.pdf",
            "public-key-cryptography.pdf",
            "resolution-proofs.pdf",
            "unanswered.md",
            "benchmarking.py",
            "remarks.md",
        ] {
            assert!(!looks_like_a_key(Path::new(name)), "{name} is no key");
        }
    }
}
