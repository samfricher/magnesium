use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::policy::is_a_note_on_keys;
use super::text::Passage;

const SHORTEST_KEY: usize = 24;
const LONGEST_VALUE: usize = 4096;

static MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)-----begin [^\n]{0,40}private key-----|aws_secret_access_key=|github_token=",
        r"|github_pat_|ghp_|xox[bp]-|authorization: bearer ",
    ))
    .expect("the pattern is valid")
});
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?im)(?:^([ \t>*+-]*)|")(password|passwd|api[_-]key|secret|(?:secret|client)[_-](?:key|secret)"#,
        r#"|token|access[_-]token)["*]*\s*(?::=|=>|[:=])"#,
    ))
    .expect("the pattern is valid")
});
static TYPE_OR_BLANK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(str|string|text|(var)?char|bytes|bool(ean)?|int(eger)?|number|any|none|null|nil|true|false)$",
    )
    .expect("the pattern is valid")
});

pub(super) fn has_secret(path: &Path, text: &str, passages: &[Passage]) -> bool {
    let titled = |passage: &Passage| {
        let title = passage.title.as_deref().unwrap_or_default();
        title.split(" > ").any(in_text)
    };
    in_text(text)
        || passages
            .iter()
            .any(|passage| titled(passage) || in_text(&passage.body))
        || is_a_note_on_keys(path) && text.lines().any(is_a_key)
}

fn in_text(text: &str) -> bool {
    MARK.is_match(text)
        || NAMED.captures_iter(text).any(|found| {
            let given = &text[found.get_match().end()..];
            let given = &given[..given.floor_char_boundary(LONGEST_VALUE)];
            let is_listed = found
                .get(1)
                .is_some_and(|lead| !lead.as_str().trim().is_empty());
            is_secret(&found[2].to_lowercase(), is_listed, given)
        })
}

fn is_secret(name: &str, is_listed: bool, given: &str) -> bool {
    if given.starts_with([':', '=']) {
        return false;
    }
    let value = given.trim_start_matches(|c: char| c == '*' || c.is_whitespace());
    let value = value.lines().next().unwrap_or_default();
    let value = value.split_once(" = ").map_or(value, |(_, given)| given);
    let bearer = |start: &str| start.eq_ignore_ascii_case("bearer ");
    let value = match value.split_at_checked(7) {
        Some((start, rest)) if bearer(start) => rest,
        _ => value,
    };
    let literal = value.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let quote = literal.chars().next().filter(|c| "\"'`".contains(*c));
    let word = match quote {
        Some(quote) => literal[1..].split(quote).next().unwrap_or_default(),
        None => value.split_whitespace().next().unwrap_or_default(),
    };
    let word = word.trim_end_matches([',', ';', ')']);
    let is_a_course_word = is_listed || matches!(name, "secret" | "token");
    let random = looks_random(word);
    let is_code = quote.is_none()
        && (TYPE_OR_BLANK.is_match(word)
            || word.to_lowercase().contains(name)
            || word.contains(['(', '[', '{', '<']) && (is_a_course_word || !random));
    !word.is_empty()
        && !word.starts_with(['<', '{', '[', '('])
        && !is_code
        && (random || !is_a_course_word)
}

fn looks_random(word: &str) -> bool {
    let has_digit = word.contains(|c: char| c.is_ascii_digit());
    let all_capitals = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase();
    word.len() >= SHORTEST_KEY
        || word.len() >= 6 && has_digit && word.contains(char::is_alphabetic)
        || word.len() >= 16 && word.chars().all(all_capitals)
}

fn is_a_key(line: &str) -> bool {
    let line = line.trim().trim_matches(['`', '"', '\'']);
    let signed = line.starts_with("eyJ") && line.split('.').count() == 3;
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-_+/=".contains(c) || signed && c == '.';
    line.chars().all(allowed)
        && line.chars().filter(char::is_ascii_alphanumeric).count() >= SHORTEST_KEY
}

#[cfg(test)]
mod tests {
    use super::in_text;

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
            "secret:\n  password: swordfish9",
            "{\"secret\":{\"password\":\"hunter2\"}}",
            "token: bearer eyJhbGciOiJIUzI1NiJ9.e30.abc",
            "token = 'a,b1c2d3e4f5'",
            "-----BEGIN X25519 PRIVATE KEY-----",
            "- password: hunter2",
            "* **Password:** hunter2",
            "> **API_KEY**: 9f8e7d6c5b4a",
        ] {
            assert!(in_text(held), "{held}");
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
            "- password: The password for the account",
            "- **Password**: something you know",
        ] {
            assert!(!in_text(ordinary), "{ordinary}");
        }
    }

    #[test]
    fn a_very_long_line_is_judged_quickly() {
        let line = "{\"token\":\"the\"},".repeat(100_000);
        let started = std::time::Instant::now();
        assert!(!in_text(&line));
        assert!(started.elapsed().as_secs() < 5);
    }
}
