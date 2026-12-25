use std::path::Path;

use super::chunking::{ChunkDraft, plain_text};
use super::policy::key_word_in_note_name;

const SHORTEST_KEY: usize = 24;
const SHORTEST_CODE: usize = 16;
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
    let text = String::from_utf8_lossy(bytes);
    let lower = text.to_ascii_lowercase();
    if lower.contains("-----begin ") && lower.contains(" private key-----")
        || TOKEN_MARKS.iter().any(|mark| lower.contains(mark))
    {
        return true;
    }
    ASSIGNED_NAMES.iter().any(|name| {
        let quoted = format!("\"{name}\"");
        lower
            .match_indices(&quoted)
            .any(|(at, _)| is_given_a_secret(name, &text[at + quoted.len()..]))
    }) || text.lines().map(str::trim_start).any(|line| {
        ASSIGNED_NAMES.iter().any(|name| {
            without_prefix(line, name).is_some_and(|rest| is_given_a_secret(name, rest))
        })
    })
}

fn without_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(prefix.len())?;
    start.eq_ignore_ascii_case(prefix).then_some(rest)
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
    let without_scheme = |value| without_prefix(value, "bearer ").unwrap_or(value);
    if let Some(quote) = value.chars().next().filter(|c| quotes.contains(c)) {
        let word = without_scheme(value[1..].split(quote).next().unwrap_or_default());
        let is_placeholder =
            word.starts_with(['<', '{', '[', '(']) && word.ends_with(['>', '}', ']', ')']);
        return !is_placeholder
            && if is_course_word {
                !word.contains(char::is_whitespace) && looks_random(word)
            } else {
                !word.is_empty()
            };
    }
    let value = without_scheme(value);
    if let Some(after) = after_an_expression(value) {
        return is_given_a_secret(name, after);
    }
    let (word, after) = value.split_once(char::is_whitespace).unwrap_or((value, ""));
    let after = after.trim_start();
    let literal = word.trim_end_matches([',', ';', ')']);
    if TYPES_AND_BLANKS.contains(&literal.to_ascii_lowercase().as_str()) {
        return is_given_a_secret(name, after);
    }
    if names_a_variable(name, literal) {
        return false;
    }
    if !is_course_word {
        return !word.is_empty();
    }
    let has_digit = literal.contains(|c: char| c.is_ascii_digit());
    let is_alone = after.is_empty() || after.starts_with(['#', '/', ';']);
    !literal.contains(['(', '[', '{', '<'])
        && (has_digit || is_alone && literal.len() == word.len())
        && looks_random(literal)
}

fn after_an_expression(value: &str) -> Option<&str> {
    let called = value
        .trim_start_matches(['&', '*', '$', '!'])
        .trim_start_matches(|c: char| c.is_alphanumeric() || "_.".contains(c));
    let open = called.chars().next()?;
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        _ => return None,
    };
    if called[1..].trim().is_empty() {
        return Some("");
    }
    let mut depth = 0;
    let end = called.find(|c| {
        depth += i32::from(c == open) - i32::from(c == close);
        depth == 0
    })?;
    let after = &called[end + 1..];
    after
        .chars()
        .next()
        .is_none_or(|c| c.is_whitespace() || ".,;:?()[]{}".contains(c))
        .then_some(after)
}

fn names_a_variable(name: &str, literal: &str) -> bool {
    let is_path = literal
        .chars()
        .all(|c| c.is_alphabetic() || "_.&*$!".contains(c));
    let has_parts = literal.contains(['.', '_', '$'])
        || literal.contains(char::is_lowercase) && literal.chars().skip(1).any(char::is_uppercase);
    literal.eq_ignore_ascii_case(name)
        || is_path && has_parts && literal.to_ascii_lowercase().contains(name)
}

fn looks_random(word: &str) -> bool {
    let has_digit = word.contains(|c: char| c.is_ascii_digit());
    word.len() >= SHORTEST_KEY
        || word.len() >= SHORTEST_TOKEN && has_digit && word.contains(char::is_alphabetic)
        || word.len() >= SHORTEST_CODE
            && word
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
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
            "PASSWORD=Xk9(mP2vQz",
            "password=aB3{kL9pQ2",
            "password=p(a)ss",
            "password=swordfish;",
            "Password=letmein;Persist Security Info=True;User ID=sa",
            "API_KEY=abcdefghijklmnop;",
            "Password: swordfish (lab wifi)",
            "password: correct horse battery",
            "password: str = \"hunter2\"",
            "password: Optional[str] = \"hunter2\"",
            "password=mypassword",
            "secret: hunter2",
            "secret = JBSWYDPEHPKPXPAB",
            "token = 12345678901234567890",
            "token: Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc",
            "\"token\": \"Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc\"",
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
            "password: userPassword,",
            "password: str = None",
            "password: Optional[str] = None",
            "password = hash_it(",
            "password: ${{ secrets.STORE }}",
            "api_key=config.api_key)",
            "token = \"Bearer {token}\"",
            "token = tokenizer_v2.decode(outputs[0],",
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
