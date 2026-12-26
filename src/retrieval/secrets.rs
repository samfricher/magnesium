use std::path::Path;

use super::chunking::{ChunkDraft, plain_text};
use super::policy::key_word_in_note_name;

const SHORTEST_KEY: usize = 24;
const SHORTEST_CODE: usize = 16;
const SHORTEST_TOKEN: usize = 6;
const LONGEST_VALUE: usize = 4096;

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
    let rest = rest[..rest.floor_char_boundary(LONGEST_VALUE)].trim_start();
    let Some(value) = [":=", "=>", ":", "="]
        .iter()
        .find_map(|mark| rest.strip_prefix(mark))
        .filter(|value| !value.starts_with([':', '=']))
        .and_then(|value| value.trim_start().lines().next())
    else {
        return false;
    };
    let value = value.split_once(" = ").map_or(value, |(_, given)| given);
    let value = without_prefix(value, "bearer ").unwrap_or(value).trim();
    let quoted = value.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    if let Some(quote) = quoted.chars().next().filter(|c| "\"'`".contains(*c)) {
        let word = quoted[1..].split(quote).next().unwrap_or_default();
        return is_secret_word(name, word);
    }
    let word = value.split_whitespace().next().unwrap_or_default();
    let word = word.trim_end_matches([',', ';', ')']);
    let lower = word.to_ascii_lowercase();
    let is_code = word.contains(['(', '[', '{', '<'])
        && (COURSE_WORDS.contains(&name) || !looks_random(word))
        || TYPES_AND_BLANKS.contains(&lower.as_str())
        || lower.contains(name);
    !is_code && is_secret_word(name, word)
}

fn is_secret_word(name: &str, word: &str) -> bool {
    let is_placeholder = word.starts_with(['<', '{', '[', '(']);
    !word.is_empty() && !is_placeholder && (!COURSE_WORDS.contains(&name) || looks_random(word))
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
            "password=swordfish;",
            "Password=letmein;Persist Security Info=True;User ID=sa",
            "API_KEY=abcdefghijklmnop;",
            "Password: swordfish (lab wifi)",
            "password: correct horse battery",
            "password: str = \"hunter2\"",
            "password: Optional[str] = \"hunter2\"",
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
            "password: str | None = \"hunter2\"",
            "secret = JBSWYDPEHPKPXPAB;",
            "secret: JBSWYDPEHPKPXPAB (2FA)",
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
            "password = (String) request.getAttribute(\"password\");",
            "token: [CLS] the first token of every sequence",
            "password: string | undefined;",
            "password=$DB_PASSWORD",
        ] {
            assert!(!has_secret(ordinary.as_bytes()), "{ordinary}");
        }
    }

    #[test]
    fn a_very_long_line_is_judged_quickly() {
        let line = "{\"token\":\"the\"},".repeat(100_000);
        let started = std::time::Instant::now();
        assert!(!has_secret(line.as_bytes()));
        assert!(started.elapsed().as_secs() < 5);
    }
}
