use std::collections::HashSet;
use std::path::Path;

use super::{ChunkDraft, ChunkKind, LineRange, bounded_lines, line_ranges};
use crate::retrieval::facts::page_code_folder;

const MAX_DEFINITIONS: usize = 2_000;
const MAX_NAME_BYTES: usize = 120;
const LONGEST_LINE: usize = 1_000;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Syntax {
    Haskell,
    Lisp,
    Keyword,
    Braces,
}

fn syntax(path: &Path) -> Option<Syntax> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "hs" | "hsc" | "elm" | "purs" => Syntax::Haskell,
        "rkt" | "scm" | "ss" | "sld" | "lisp" | "lsp" | "cl" | "el" | "clj" | "cljs" | "cljc" => {
            Syntax::Lisp
        }
        "py" | "pyi" | "rb" | "go" | "rs" | "swift" | "kt" | "kts" | "scala" | "sc" | "ml"
        | "mli" | "fs" | "fsx" | "sml" | "lean" | "v" | "r" | "jl" | "lua" | "ex" | "exs"
        | "zig" | "sh" | "bash" | "zsh" | "fish" => Syntax::Keyword,
        "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" | "java" | "cs" | "js" | "jsx"
        | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "php" | "dart" => Syntax::Braces,
        _ => return None,
    })
}

pub(super) fn is_code(path: &Path) -> bool {
    syntax(path).is_some()
}

pub(super) fn chunks(path: &Path, text: &str) -> Vec<ChunkDraft> {
    let lines = line_ranges(text);
    let found = if page_code_folder(&path.to_string_lossy()).is_some()
        || lines
            .iter()
            .any(|line| line.end - line.start > LONGEST_LINE)
    {
        Vec::new()
    } else {
        definitions(syntax(path).unwrap_or(Syntax::Keyword), text)
    };
    let blocks = blocks(text, &lines, &found);
    let mut chunks = bounded_lines(text, &lines, ChunkKind::Fallback, None, &blocks);
    for chunk in &mut chunks {
        chunk.defines = found
            .iter()
            .filter(|found| (chunk.line_start..=chunk.line_end).contains(&found.line))
            .map(|found| found.name.clone())
            .collect();
    }
    chunks
}

struct Found {
    name: String,
    line: u32,
    outermost: bool,
}

fn blocks(text: &str, lines: &[LineRange], found: &[Found]) -> Vec<(usize, usize)> {
    let blank = |index: usize| text[lines[index].start..lines[index].end].trim().is_empty();
    let mut starts = found
        .iter()
        .filter(|found| found.outermost)
        .map(|found| {
            let mut start = found.line as usize - 1;
            while start > 0 && !blank(start - 1) {
                start -= 1;
            }
            start
        })
        .collect::<Vec<_>>();
    starts.push(lines.len());
    starts.sort_unstable();
    starts.dedup();
    starts.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

struct Names {
    found: Vec<Found>,
    seen: HashSet<String>,
}

impl Names {
    fn add(&mut self, name: &str, line: usize, outermost: bool) {
        let plain = name.chars().any(char::is_alphanumeric) && name.len() <= MAX_NAME_BYTES;
        if plain && self.found.len() < MAX_DEFINITIONS && self.seen.insert(name.to_owned()) {
            self.found.push(Found {
                name: name.to_owned(),
                line: u32::try_from(line + 1).unwrap_or(u32::MAX),
                outermost,
            });
        }
    }
}

fn definitions(syntax: Syntax, text: &str) -> Vec<Found> {
    let mut names = Names {
        found: Vec::new(),
        seen: HashSet::new(),
    };
    match syntax {
        Syntax::Haskell => haskell(text, &mut names),
        Syntax::Lisp => {
            for (index, line) in text.lines().enumerate() {
                if let Some(name) = lisp_definition(line) {
                    names.add(name, index, true);
                }
            }
        }
        Syntax::Keyword | Syntax::Braces => {
            for (index, line) in text.lines().enumerate() {
                let outermost = !line.starts_with(char::is_whitespace);
                let name = (syntax == Syntax::Braces)
                    .then(|| named_before_parentheses(line.trim(), outermost))
                    .flatten()
                    .or_else(|| named_by_keyword(line.trim_start(), outermost));
                if let Some(name) = name {
                    names.add(name, index, outermost);
                }
            }
        }
    }
    names.found
}

const HASKELL_WORDS: &[&str] = &[
    "module", "import", "where", "let", "in", "if", "then", "else", "case", "of", "do", "infix",
    "infixl", "infixr", "instance", "deriving", "default", "foreign", "port",
];

fn haskell(text: &str, names: &mut Names) {
    let mut within = "";
    let mut continues = false;
    let mut depth = 0_usize;
    for (index, line) in text.lines().enumerate() {
        let opened = line.matches("{-").count();
        let closed = line.matches("-}").count();
        let commented = depth > 0 || line.trim_start().starts_with("{-");
        depth = (depth + opened).saturating_sub(closed);
        if commented {
            continue;
        }
        let code = line.split("--").next().unwrap_or_default().trim_end();
        if code.trim().is_empty() {
            continue;
        }
        let indented = code.starts_with(char::is_whitespace);
        let code = code.trim_start();
        let (first, rest) = haskell_name(code);
        if !indented {
            within = match first {
                "data" | "newtype" | "type" | "class" => first,
                _ => "",
            };
        }
        match within {
            "data" | "newtype" | "type" | "class" => {
                let body = if indented {
                    code
                } else {
                    let head = rest
                        .split_once("=>")
                        .filter(|_| within == "class")
                        .map_or(rest, |(_, after)| after)
                        .trim_start();
                    let head = ["family ", "alias "]
                        .iter()
                        .find_map(|word| head.strip_prefix(word))
                        .unwrap_or(head);
                    let (name, after) = haskell_name(head);
                    names.add(name, index, true);
                    after
                };
                if matches!(within, "data" | "newtype") {
                    constructors(body, continues, index, names);
                }
                signatures(body, index, names);
                continues = body.trim_end().ends_with(['=', '|']);
            }
            _ if indented || HASKELL_WORDS.contains(&first) || first.is_empty() => {}
            _ if first.starts_with(|c: char| c.is_lowercase() || c == '_')
                && !rest.trim_start().starts_with('`')
                && rest.contains(['=', ':', '|']) =>
            {
                names.add(first, index, true);
            }
            _ => {}
        }
    }
}

fn haskell_name(code: &str) -> (&str, &str) {
    let end = code
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '\'')))
        .unwrap_or(code.len());
    code.split_at(end)
}

fn constructors(body: &str, continues: bool, line: usize, names: &mut Names) {
    for (at, piece) in body.split(['=', '|']).enumerate() {
        let (name, rest) = haskell_name(piece.trim_start());
        let built = at > 0 || continues || rest.trim_start().starts_with("::");
        if built && name.starts_with(char::is_uppercase) {
            names.add(name, line, false);
        }
    }
}

fn signatures(body: &str, line: usize, names: &mut Names) {
    for (at, _) in body.match_indices("::") {
        let before = body[..at].rsplit(['{', ';']).next().unwrap_or_default();
        for name in before.rsplit(',').map(str::trim) {
            let (word, rest) = haskell_name(name);
            if !rest.is_empty() || !word.starts_with(|c: char| c.is_lowercase() || c == '_') {
                break;
            }
            names.add(word, line, false);
        }
    }
}

fn lisp_definition(line: &str) -> Option<&str> {
    let (first, rest) = line.strip_prefix('(')?.split_once(char::is_whitespace)?;
    if first != "struct" && !first.starts_with("def") {
        return None;
    }
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '(' | '['));
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '"'))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

const LEADING_WORDS: &[&str] = &[
    "pub",
    "export",
    "default",
    "async",
    "static",
    "public",
    "private",
    "protected",
    "internal",
    "final",
    "abstract",
    "override",
    "open",
    "inline",
    "sealed",
    "partial",
    "noncomputable",
    "unsafe",
    "extern",
    "rec",
    "mutating",
    "virtual",
    "case",
    "implicit",
    "lazy",
    "suspend",
    "local",
    "typedef",
    "declare",
    "companion",
];

const FUNCTION_WORDS: &[&str] = &[
    "def",
    "fn",
    "func",
    "function",
    "fun",
    "defp",
    "defmacro",
    "macro",
    "macro_rules",
    "Definition",
    "Fixpoint",
];

const TYPE_WORDS: &[&str] = &[
    "class",
    "struct",
    "enum",
    "union",
    "trait",
    "interface",
    "record",
    "object",
    "protocol",
    "namespace",
    "defmodule",
    "inductive",
    "structure",
    "Inductive",
    "theorem",
    "lemma",
    "Theorem",
    "Lemma",
];

const OUTERMOST_WORDS: &[&str] = &[
    "type",
    "data",
    "module",
    "signature",
    "functor",
    "exception",
    "abbrev",
    "let",
    "val",
    "var",
    "const",
];

const PROSE: &[&str] = &[
    "a", "an", "and", "are", "as", "for", "from", "has", "in", "is", "it", "of", "on", "or",
    "that", "the", "this", "to", "which", "will", "with", "you",
];

fn word(text: &str) -> (&str, &str) {
    let end = text
        .char_indices()
        .find(|(at, c)| !(c.is_alphanumeric() || matches!(c, '_' | '$') || (*c == '\'' && *at > 0)))
        .map_or(text.len(), |(at, _)| at);
    text.split_at(end)
}

fn named_by_keyword(line: &str, outermost: bool) -> Option<&str> {
    let mut rest = line;
    let mut defines = false;
    let mut function = false;
    loop {
        let (next, after) = word(rest);
        if next.is_empty() {
            if function && rest.starts_with('(') {
                rest = rest.split_once(')')?.1.trim_start();
                function = false;
                continue;
            }
            return None;
        }
        let starts_function = FUNCTION_WORDS.contains(&next);
        let starts_other =
            TYPE_WORDS.contains(&next) || (outermost && OUTERMOST_WORDS.contains(&next));
        if starts_function || starts_other || LEADING_WORDS.contains(&next) {
            if starts_function || starts_other {
                defines = true;
                function = starts_function;
            }
            rest = after.trim_start_matches('!').trim_start();
            if function {
                rest = rest.strip_prefix("self.").unwrap_or(rest);
            }
            if next == "pub" && rest.starts_with('(') {
                rest = rest.split_once(')')?.1.trim_start();
            }
            continue;
        }
        if defines {
            return (!PROSE.contains(&next)).then_some(next);
        }
        let (name, value) = line.split_once("<-").or_else(|| line.split_once('='))?;
        let name = name.trim_end();
        let plain = name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'));
        return (outermost && plain && word(value.trim_start()).0 == "function").then_some(name);
    }
}

const STATEMENTS: &[&str] = &[
    "if", "else", "for", "while", "switch", "catch", "return", "new", "throw", "await", "yield",
    "do", "try", "using", "lock", "delete", "typeof", "goto", "case", "define", "foreach",
    "elseif",
];

fn named_before_parentheses(line: &str, outermost: bool) -> Option<&str> {
    if line.ends_with(';') || !(outermost || line.ends_with('{')) {
        return None;
    }
    let (before, _) = line.split_once('(')?;
    let (first, _) = word(before);
    let clean = before
        .chars()
        .all(|c| c.is_alphanumeric() || " _*&:<>,[]~?".contains(c));
    if first.is_empty() || STATEMENTS.contains(&first) || !clean {
        return None;
    }
    let before = before.trim_end();
    let start = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map(|at| at + 1)
        .or_else(|| (line.ends_with(") {") && line.matches('(').count() == 1).then_some(0))?;
    let name = &before[start..];
    name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        .then_some(name)
}

pub(crate) fn words_in_name(name: &str) -> Vec<&str> {
    let letters = name.char_indices().collect::<Vec<_>>();
    let mut words = Vec::new();
    let mut start = 0;
    for (at, (offset, letter)) in letters.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| letters[at].1);
        let ends_capitals = before.is_some_and(char::is_uppercase)
            && letters
                .get(at + 1)
                .is_some_and(|(_, next)| next.is_lowercase());
        let turns = letter.is_uppercase()
            && (ends_capitals || before.is_some_and(|c| c.is_lowercase() || c.is_numeric()));
        if turns || !letter.is_alphanumeric() {
            words.push(&name[start..*offset]);
            start = if letter.is_alphanumeric() {
                *offset
            } else {
                offset + letter.len_utf8()
            };
        }
    }
    words.push(&name[start..]);
    words.retain(|word| word.chars().count() > 1);
    if words == [name] { Vec::new() } else { words }
}
