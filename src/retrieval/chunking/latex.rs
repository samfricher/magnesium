use super::{LineRange, MAX_CHUNK_BYTES, Outline, kept_lines, line_at};

const SECTIONING: &[(&str, usize)] = &[
    ("chapter", 1),
    ("section", 2),
    ("subsection", 3),
    ("subsubsection", 4),
    ("frametitle", FRAME_LEVEL),
];
const FRAME_LEVEL: usize = 5;
const CONTAINERS: &[&str] = &[
    "document",
    "frame",
    "itemize",
    "enumerate",
    "description",
    "center",
    "flushleft",
    "flushright",
    "multicols",
    "columns",
    "column",
    "minipage",
    "landscape",
    "appendices",
    "titlepage",
    "thebibliography",
    "tiny",
    "scriptsize",
    "footnotesize",
    "small",
    "normalsize",
    "large",
    "Large",
    "spacing",
    "onehalfspace",
    "doublespace",
];
const VERBATIM: &[&str] = &[
    "verbatim",
    "Verbatim",
    "lstlisting",
    "minted",
    "comment",
    "alltt",
];
const MAX_OPEN: usize = 64;
const MAX_NAME_BYTES: usize = 40;
const MAX_TITLE_BYTES: usize = 2_048;
const MAX_OPTION_BYTES: usize = 512;

pub(super) fn outline(text: &str, lines: &[LineRange]) -> Outline {
    let mut scan = Scan {
        text,
        lines,
        outline: Outline {
            headings: vec![None; lines.len()],
            keep: Vec::new(),
        },
        open: Vec::new(),
        unclosed: Vec::new(),
        brackets_close: true,
        dollars_close: true,
    };
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        at = match bytes[at] {
            b'%' => line_end(bytes, at),
            b'$' if bytes.get(at + 1) == Some(&b'$') => scan.display(at, true),
            b'\\' => scan.command(at),
            _ => at + 1,
        };
    }
    scan.outline
}

struct Scan<'a> {
    text: &'a str,
    lines: &'a [LineRange],
    outline: Outline,
    open: Vec<(&'a str, usize)>,
    unclosed: Vec<&'a str>,
    brackets_close: bool,
    dollars_close: bool,
}

impl<'a> Scan<'a> {
    fn command(&mut self, at: usize) -> usize {
        let bytes = self.text.as_bytes();
        let end = at
            + 1
            + bytes[at + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphabetic())
                .count();
        if end == at + 1 {
            return if bytes.get(end) == Some(&b'[') {
                self.display(at, false)
            } else {
                at + 2
            };
        }
        match &self.text[at + 1..end] {
            "begin" => self.begin(at, end),
            "end" => self.end(end),
            "verb" => verb_end(bytes, end),
            name => match SECTIONING.iter().find(|(command, _)| *command == name) {
                Some((_, level)) => self.sectioning(at, end, *level),
                None => end,
            },
        }
    }

    fn display(&mut self, at: usize, dollars: bool) -> usize {
        let closes = if dollars {
            &mut self.dollars_close
        } else {
            &mut self.brackets_close
        };
        if !*closes {
            return at + 2;
        }
        match display_end(self.text.as_bytes(), at + 2, dollars) {
            DisplayEnd::Closed(end) => {
                self.keep(at, end);
                end
            }
            DisplayEnd::Paragraph => at + 2,
            DisplayEnd::Never => {
                *closes = false;
                at + 2
            }
        }
    }

    fn begin(&mut self, at: usize, end: usize) -> usize {
        let Some((name, after)) = environment(self.text, end) else {
            return end;
        };
        let family = name.trim_end_matches('*');
        if VERBATIM.contains(&family) {
            if self.unclosed.contains(&name) {
                return after;
            }
            let closer = format!("\\end{{{name}}}");
            return match self.text[after..].find(&closer) {
                Some(found) => {
                    let close = after + found + closer.len();
                    self.keep(at, close);
                    close
                }
                None => {
                    self.unclosed.push(name);
                    after
                }
            };
        }
        if family == "frame" {
            let bytes = self.text.as_bytes();
            let title = options(bytes, after);
            if let Some(close) = braced(bytes, title) {
                self.head(at, FRAME_LEVEL, &self.text[title + 1..close - 1]);
            }
        }
        if !CONTAINERS.contains(&family) && self.open.len() < MAX_OPEN {
            self.open.push((name, at));
        }
        after
    }

    fn end(&mut self, end: usize) -> usize {
        let Some((name, after)) = environment(self.text, end) else {
            return end;
        };
        if let Some(index) = self.open.iter().rposition(|(open, _)| *open == name) {
            let start = self.open[index].1;
            self.open.truncate(index);
            if after - start <= MAX_CHUNK_BYTES {
                self.keep(start, after);
            }
        }
        after
    }

    fn sectioning(&mut self, at: usize, end: usize, level: usize) -> usize {
        let bytes = self.text.as_bytes();
        let starred = end + usize::from(bytes.get(end) == Some(&b'*'));
        let title = options(bytes, starred);
        match braced(bytes, title) {
            Some(close) => {
                self.head(at, level, &self.text[title + 1..close - 1]);
                close
            }
            None => end,
        }
    }

    fn head(&mut self, at: usize, level: usize, raw: &str) {
        let line = line_at(self.lines, at);
        if self.outline.headings[line].is_some() || is_macro_parameter(raw) {
            return;
        }
        let title = latex_text(raw);
        if !title.is_empty() {
            self.outline.headings[line] = Some((level, title));
        }
    }

    fn keep(&mut self, start: usize, end: usize) {
        self.outline.keep.push(kept_lines(self.lines, start, end));
    }
}

enum DisplayEnd {
    Closed(usize),
    Paragraph,
    Never,
}

fn display_end(bytes: &[u8], mut at: usize, dollars: bool) -> DisplayEnd {
    while at < bytes.len() {
        match bytes[at] {
            b'%' => at = line_end(bytes, at),
            b'\\' if !dollars && bytes.get(at + 1) == Some(&b']') => {
                return DisplayEnd::Closed(at + 2);
            }
            b'\\' => at += 2,
            b'$' if dollars && bytes.get(at + 1) == Some(&b'$') => {
                return DisplayEnd::Closed(at + 2);
            }
            b'\n' if ends_paragraph(bytes, at) => return DisplayEnd::Paragraph,
            _ => at += 1,
        }
    }
    DisplayEnd::Never
}

fn ends_paragraph(bytes: &[u8], newline: usize) -> bool {
    let mut at = newline + 1;
    while matches!(bytes.get(at), Some(b' ' | b'\t' | b'\r')) {
        at += 1;
    }
    bytes.get(at) == Some(&b'\n')
}

fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |found| at + found)
}

fn blanks(bytes: &[u8], mut at: usize) -> usize {
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    at
}

fn environment(text: &str, at: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let open = blanks(bytes, at);
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let length = bytes[open + 1..]
        .iter()
        .take(MAX_NAME_BYTES + 1)
        .position(|byte| *byte == b'}')?;
    let name = &text[open + 1..open + 1 + length];
    (!name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'*'))
    .then_some((name, open + 2 + length))
}

fn options(bytes: &[u8], mut at: usize) -> usize {
    loop {
        let start = blanks(bytes, at);
        let close = match bytes.get(start) {
            Some(b'[') => b']',
            Some(b'<') => b'>',
            _ => return start,
        };
        let mut depth = 0_usize;
        let mut end = None;
        for (index, byte) in bytes[start + 1..].iter().enumerate().take(MAX_OPTION_BYTES) {
            match *byte {
                b'\n' => break,
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                byte if byte == close && depth == 0 => {
                    end = Some(start + 2 + index);
                    break;
                }
                _ => {}
            }
        }
        match end {
            Some(end) => at = end,
            None => return start,
        }
    }
}

fn braced(bytes: &[u8], open: usize) -> Option<usize> {
    if bytes.get(open) != Some(&b'{') {
        return None;
    }
    let limit = bytes.len().min(open + MAX_TITLE_BYTES);
    let mut depth = 0_usize;
    let mut at = open;
    while at < limit {
        match bytes[at] {
            b'\\' => at += 1,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            b'\n' if ends_paragraph(bytes, at) => return None,
            _ => {}
        }
        at += 1;
    }
    None
}

fn verb_end(bytes: &[u8], at: usize) -> usize {
    let start = at + usize::from(bytes.get(at) == Some(&b'*'));
    let Some(delimiter) = bytes.get(start).copied().filter(u8::is_ascii_punctuation) else {
        return at;
    };
    for (index, byte) in bytes[start + 1..].iter().enumerate() {
        if *byte == b'\n' {
            break;
        }
        if *byte == delimiter {
            return start + 2 + index;
        }
    }
    at
}

fn is_macro_parameter(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.iter().enumerate().any(|(index, byte)| {
        *byte == b'#'
            && bytes.get(index + 1).is_some_and(u8::is_ascii_digit)
            && (index == 0 || bytes[index - 1] != b'\\')
    })
}

const ACCENTS: &[&str] = &[
    "'", "`", "^", "\"", "~", "=", ".", "c", "d", "H", "k", "r", "u", "v",
];

fn latex_text(source: &str) -> String {
    let mut text = String::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        if let Some(end) = math_end(rest) {
            text.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        rest = &rest[first.len_utf8()..];
        match first {
            '\\' => {
                let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
                let length = letters.max(rest.chars().next().map_or(0, char::len_utf8));
                let (name, after) = rest.split_at(length);
                rest = after;
                match name {
                    "label" => {
                        let open = blanks(rest.as_bytes(), 0);
                        rest = &rest[braced(rest.as_bytes(), open).unwrap_or(0)..];
                    }
                    "&" | "%" | "#" | "$" | "_" | "{" | "}" => text.push_str(name),
                    "i" | "j" => {
                        text.push_str(name);
                        rest = rest.trim_start();
                    }
                    "-" | "/" | "!" => {}
                    _ if ACCENTS.contains(&name) => rest = rest.trim_start(),
                    _ => text.push(' '),
                }
            }
            '{' | '}' => {}
            '~' => text.push(' '),
            _ => text.push(first),
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn math_end(text: &str) -> Option<usize> {
    let (open, close) = [("$$", "$$"), ("$", "$"), ("\\(", "\\)")]
        .into_iter()
        .find(|(open, _)| text.starts_with(open))?;
    let bytes = text.as_bytes();
    let mut at = open.len();
    while at < bytes.len() {
        if bytes[at..].starts_with(close.as_bytes()) {
            return Some(at + close.len());
        }
        at += if bytes[at] == b'\\' { 2 } else { 1 };
    }
    None
}
