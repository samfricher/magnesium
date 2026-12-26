#[derive(Default)]
pub(crate) struct Say {
    depth: usize,
    naming: bool,
    name: String,
    in_string: bool,
    escaped: bool,
    waiting: String,
    pub(crate) begun: bool,
    pub(crate) over: bool,
}

impl Say {
    pub(crate) fn read(&mut self, json: &str) -> String {
        let mut words = String::new();
        for c in json.chars() {
            if self.over {
                break;
            }
            if self.in_string {
                self.within(c, &mut words);
            } else {
                self.between(c);
            }
        }
        if self.speaks() {
            words.push_str(&self.readable());
        }
        words
    }

    fn speaks(&self) -> bool {
        self.in_string && !self.naming && self.depth == 1 && self.name == "say"
    }

    fn within(&mut self, c: char, words: &mut String) {
        if c != '"' || self.escaped {
            self.escaped = c == '\\' && !self.escaped;
            if self.naming || self.speaks() {
                self.waiting.push(c);
            }
            return;
        }
        if self.speaks() {
            words.push_str(&self.readable());
            self.over = true;
        } else if self.naming {
            self.name = std::mem::take(&mut self.waiting);
        }
        self.in_string = false;
    }

    fn between(&mut self, c: char) {
        match c {
            '"' => self.in_string = true,
            '{' | '[' => self.depth += 1,
            '}' | ']' => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
        match c {
            '{' | ',' => self.naming = self.depth == 1,
            ':' => self.naming = false,
            _ => {}
        }
    }

    fn readable(&mut self) -> String {
        let mut end = self.waiting.len();
        loop {
            let read = serde_json::from_str(&format!("\"{}\"", &self.waiting[..end]));
            if let Ok(words) = read {
                self.waiting.drain(..end);
                return words;
            }
            end = self.waiting[..end].rfind('\\').unwrap_or(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reply_is_read_whole_wherever_its_json_is_cut() {
        let reply = "Not \"quite\":\n\n$$\\frac{1}{2}$$ \u{1f600} é\\";
        let escaped = "Not \\\"quite\\\":\\n\\n$$\\\\frac{1}{2}$$ \\ud83d\\ude00 \\u00e9\\\\";
        let json = format!(
            "{{\"answers\": [{{\"say\": \"no\"}}, \"say\"], \"say\": \"{escaped}\", \"reply\": {{\"say\": \"no\"}}}}"
        );
        for size in 1..json.len() {
            let mut say = Say::default();
            let pieces = json.as_bytes().chunks(size);
            let read: String = pieces
                .map(|piece| say.read(std::str::from_utf8(piece).unwrap()))
                .collect();
            assert_eq!(read, reply, "in pieces of {size}");
        }
    }
}
