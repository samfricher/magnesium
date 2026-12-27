use serde_json::Value;

use crate::claude::OWN_TOOL;

#[derive(Default)]
pub(crate) struct Say {
    json: String,
    shown: usize,
}

pub(crate) fn is_say(call: &Value) -> bool {
    let tool = call["name"].as_str().unwrap_or_default();
    tool.strip_prefix(OWN_TOOL) == Some("say")
}

impl Say {
    pub(crate) fn more(&mut self, json: &str) -> String {
        self.json.push_str(json);
        let reply = self.reply();
        let more = reply.get(self.shown..).unwrap_or_default().to_owned();
        self.shown += more.len();
        more
    }

    fn reply(&self) -> String {
        let begun = self.json.split_once(':').map(|(_, rest)| rest.trim_start());
        let Some(words) = begun.and_then(|rest| rest.strip_prefix('"')) else {
            return String::new();
        };
        let mut escaped = false;
        let over = words.find(|c| {
            let ends = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            ends
        });
        let mut words = &words[..over.unwrap_or(words.len())];
        loop {
            if let Ok(reply) = serde_json::from_str(&format!("\"{words}\"")) {
                return reply;
            }
            words = &words[..words.rfind('\\').unwrap_or(0)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reply_is_read_whole_wherever_its_json_is_cut() {
        let reply = "Not \"quite\":\n\n$$\\frac{1}{2}$$ \u{1f600} é\\";
        let json = "{ \"reply\" : \"Not \\\"quite\\\":\\n\\n$$\\\\frac{1}{2}$$ \\ud83d\\ude00 \\u00e9\\\\\"}";
        for size in 1..json.len() {
            let mut say = Say::default();
            let pieces = json.as_bytes().chunks(size);
            let read: String = pieces
                .map(|piece| say.more(std::str::from_utf8(piece).unwrap()))
                .collect();
            assert_eq!(read, reply, "in pieces of {size}");
        }
    }
}
