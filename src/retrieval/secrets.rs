use std::path::Path;

use super::chunking::{ChunkDraft, plain_text};
use super::policy::key_word_in_note_name;

const SHORTEST_KEY: usize = 24;
const SHORTEST_TOKEN: usize = 6;

const TOKEN_MARKS: &[&str] = &[
    "aws_secret_access_key=",
    "github_token=",
    "github_pat_",
    "ghp_",
    "xoxb-",
    "xoxp-",
    "authorization: bearer ",
];

const ASSIGNED_NAMES: &[&str] = &[
    "password",
    "passwd",
    "api_key",
    "api-key",
    "secret",
    "secret_key",
    "secret-key",
    "access_token",
    "access-token",
    "client_secret",
    "client-secret",
    "token",
];
const COURSE_WORDS: &[&str] = &["secret", "token"];
const TYPES_AND_BLANKS: &[&str] = &[
    "str", "string", "text", "varchar", "char", "bytes", "bool", "boolean", "int", "integer",
    "number", "any", "none", "null", "nil", "true", "false",
];

pub(super) fn has_secret(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    if text.contains("-----begin ") && text.contains(" private key-----")
        || TOKEN_MARKS.iter().any(|mark| text.contains(mark))
    {
        return true;
    }
    ASSIGNED_NAMES.iter().any(|name| {
        let quoted = format!("\"{name}\"");
        text.match_indices(&quoted)
            .any(|(at, _)| is_given_a_secret(name, &text[at + quoted.len()..]))
    }) || text.lines().map(str::trim_start).any(|line| {
        ASSIGNED_NAMES.iter().any(|name| {
            line.strip_prefix(name)
                .is_some_and(|rest| is_given_a_secret(name, rest))
        })
    })
}

fn is_given_a_secret(name: &str, rest: &str) -> bool {
    let rest = rest.trim_start();
    let Some(value) = [":=", "=>", ":", "="]
        .iter()
        .find_map(|mark| rest.strip_prefix(mark))
        .filter(|value| !value.starts_with([':', '=']))
        .and_then(|value| value.trim_start().lines().next())
    else {
        return false;
    };
    let is_course_word = COURSE_WORDS.contains(&name);
    let quotes = ['"', '\'', '`'];
    let value = match value.strip_prefix(|c: char| c.is_ascii_alphabetic()) {
        Some(string) if string.starts_with(quotes) => string,
        _ => value,
    };
    let has_digit = |word: &str| word.contains(|c: char| c.is_ascii_digit());
    let has_letter = |word: &str| word.contains(char::is_alphabetic);
    let word = if let Some(quote) = value.chars().next().filter(|c| quotes.contains(c)) {
        let word = value[1..].split(quote).next().unwrap_or_default();
        let is_placeholder =
            word.starts_with(['<', '{', '[', '(']) && word.ends_with(['>', '}', ']', ')']);
        if is_placeholder || is_course_word && word.contains(char::is_whitespace) {
            return false;
        }
        word
    } else {
        let (word, after) = value.split_once(char::is_whitespace).unwrap_or((value, ""));
        let after = after.trim_start();
        let is_alone = after.is_empty() || after.starts_with(['#', '/', ';']);
        let literal = word.trim_end_matches([',', ';']);
        let is_an_expression = literal
            .trim_start_matches(|c: char| c.is_alphanumeric() || "_.&*$!".contains(c))
            .starts_with(['(', '[', '{', '<']);
        let names_something = !has_digit(literal)
            && (literal.len() < word.len()
                || literal.contains(['.', '_']) && literal.contains(name)
                || literal == name
                || TYPES_AND_BLANKS.contains(&literal));
        if is_an_expression
            || names_something
            || !(is_alone || has_digit(literal) && literal.len() >= SHORTEST_TOKEN)
        {
            return false;
        }
        literal
    };
    if is_course_word {
        word.len() >= SHORTEST_KEY
            || word.len() >= SHORTEST_TOKEN && has_digit(word) && has_letter(word)
    } else {
        !word.is_empty()
    }
}

pub(super) fn has_real_key(path: &Path, text: &str) -> bool {
    key_word_in_note_name(path).is_some() && text.lines().any(looks_like_a_key)
}

fn looks_like_a_key(line: &str) -> bool {
    let line = line.trim().trim_matches(['`', '"', '\'']);
    let signed = line.starts_with("eyJ") && line.split('.').count() == 3;
    line.bytes().all(|byte| {
        byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'+' | b'/' | b'=')
            || (signed && byte == b'.')
    }) && line.bytes().filter(u8::is_ascii_alphanumeric).count() >= SHORTEST_KEY
}

pub(super) fn text_has_secret(path: &Path, text: &str, passages: &[ChunkDraft]) -> bool {
    has_secret(text.as_bytes())
        || has_real_key(path, text)
        || passages_have_secret(passages)
        || plain_text(path, text).is_some_and(|plain| has_secret(plain.as_bytes()))
}

pub(super) fn passages_have_secret(passages: &[ChunkDraft]) -> bool {
    passages.iter().any(|passage| {
        has_secret(passage.body.as_bytes())
            || passage
                .structural_path
                .as_deref()
                .is_some_and(|titles| has_secret(titles.replace(" > ", "\n").as_bytes()))
    })
}

#[cfg(test)]
mod tests {
    use super::has_secret;

    #[test]
    fn a_password_is_told_from_an_ordinary_course_line() {
        for held in [
            "password: hunter2",
            "password = swordfish",
            "password: my_dog_rex",
            "PASSWORD=Tr0ub4dor&3",
            "password: hunter2 for the lab wifi",
            "password=hunter2 # production",
            "password = 'p(a)ss<word>'",
            "passwd: `hunter2`,",
            "password = \"correct horse battery\"",
            "password := \"abcdef\"",
            "password => 'hunter2',",
            "password = b\"hunter2\"",
            "Password=abc123;",
            "{\"password\": \"letmein\", \"user\": \"me\"}",
            "{\"api_key\":\n  \"a1b2c3d4\"}",
            "api_key: 9f8e7d6c5b4a",
            "client_secret = $2a$10$UYRgUSgekzBp6hYe8pAdc.cgB4",
            "secret: hunter2",
            "SECRET_KEY = 9pCviYTWSb",
            "token = hunter2walrus",
            "token: abcdefghijklmnopqrstuvwxyz",
            "token = eyJhbGci0iJI.eyJzdWIi0iIx.c2lnbmF0dXJl",
            "\"access_token\":\"s3cr3t\",\"kind\":1}",
            "export GITHUB_TOKEN=x",
            "-----BEGIN RSA PRIVATE KEY-----",
        ] {
            assert!(has_secret(held.as_bytes()), "{held}");
        }
        for ordinary in [
            "token :: Parser a -> Parser a",
            "password :: String,",
            "token = IDX[\"<BOS>\"]",
            "token = torch.argmax(logits).item()",
            "token := lexer.Next()",
            "token = next_token",
            "token = tokens[i + 1]",
            "token == 50256",
            "token = \"the\"",
            "{\"token\": \"<BOS>\"}",
            "Token: the smallest unit a lexer emits",
            "Token: \" wrong\"",
            "secret = 7",
            "secret = random.randint(1, 100)",
            "Secret: a message only two people can read",
            "password: str",
            "password: string;",
            "password: password,",
            "password = self.password",
            "password = hashed_password",
            "password = input(\"Password: \")",
            "\"password\": {",
            "\"password\": \"{password}\"",
            "password == stored",
            "password =",
            "let token = 'abc123xyz'",
        ] {
            assert!(!has_secret(ordinary.as_bytes()), "{ordinary}");
        }
    }
}
