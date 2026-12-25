use std::fs;
use std::io::{self, Read};
use std::path::Path;

const HEAD_BYTES: u64 = 8 * 1024;
const PRINTABLE_PER_CONTROL: usize = 128;

pub(super) fn starts_as_text(path: &Path) -> io::Result<bool> {
    let mut head = Vec::new();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        options.custom_flags(flags.bits() as i32);
    }
    let read = options
        .open(path)?
        .take(HEAD_BYTES)
        .read_to_end(&mut head)?;
    Ok(reads_as_text(&head, (read as u64) < HEAD_BYTES))
}

pub(crate) fn decode_text(bytes: Vec<u8>) -> Option<String> {
    if let Some(units) = utf16_units(&bytes) {
        let text = char::decode_utf16(units).collect::<Result<_, _>>().ok();
        return text.filter(|_| bytes.len().is_multiple_of(2));
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    })
}

fn utf16_units(bytes: &[u8]) -> Option<impl Iterator<Item = u16>> {
    let (low_first, rest) = match bytes {
        [0xff, 0xfe, rest @ ..] => (true, rest),
        [0xfe, 0xff, rest @ ..] => (false, rest),
        _ => return None,
    };
    let (pairs, _) = rest.as_chunks::<2>();
    Some(pairs.iter().map(move |pair| {
        if low_first {
            u16::from_le_bytes(*pair)
        } else {
            u16::from_be_bytes(*pair)
        }
    }))
}

fn reads_as_text(head: &[u8], whole: bool) -> bool {
    if let Some(units) = utf16_units(head) {
        if whole && !head.len().is_multiple_of(2) {
            return false;
        }
        let mut decoded = char::decode_utf16(units).collect::<Vec<_>>();
        if !whole && decoded.last().is_some_and(Result::is_err) {
            decoded.pop();
        }
        return decoded
            .into_iter()
            .collect::<Result<String, _>>()
            .is_ok_and(|text| is_clean(&text));
    }
    match std::str::from_utf8(head) {
        Ok(text) => is_clean(text),
        Err(error) if error.error_len().is_none() && !whole => {
            std::str::from_utf8(&head[..error.valid_up_to()]).is_ok_and(is_clean)
        }
        Err(_) => false,
    }
}

fn is_clean(text: &str) -> bool {
    let mut printable = 0;
    let mut control = 0;
    for character in text.chars() {
        match character {
            '\0' => return false,
            '\t' | '\n' | '\r' | '\x08' | '\x0c' | '\x1b' => printable += 1,
            '\x01'..' ' | '\x7f' => control += 1,
            _ => printable += 1,
        }
    }
    control * PRINTABLE_PER_CONTROL <= printable
}

#[cfg(test)]
mod tests {
    use super::{decode_text, reads_as_text};

    fn utf16(text: &str, little: bool) -> Vec<u8> {
        let mark = std::iter::once(0xfeff);
        mark.chain(text.encode_utf16())
            .flat_map(|unit| {
                if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn text_is_told_from_binary_by_its_first_bytes() {
        for text in [
            "",
            "main = print 1\n",
            "\u{feff}with a mark\n",
            "\tλx. x\r\n\x0cnext page\n",
            "\x1b[31mred\x1b[0m a coloured log\n",
        ] {
            assert!(reads_as_text(text.as_bytes(), true), "{text:?}");
        }
        for bytes in [
            &b"\x00binary\n"[..],
            b"text with one \0 in it",
            b"\x89PNG\r\n\x1a\n",
            b"caf\xe9\n",
            b"\x01\x02\x03 abc",
        ] {
            assert!(!reads_as_text(bytes, true), "{bytes:?}");
        }
    }

    #[test]
    fn a_letter_cut_by_the_end_of_the_first_read_is_still_text() {
        let cut = &"naïve λ".as_bytes()[.."naïve λ".len() - 1];
        assert!(reads_as_text(cut, false));
        assert!(!reads_as_text(cut, true));
        let smile = utf16("ab😀", true);
        assert!(reads_as_text(&smile[..smile.len() - 2], false));
        assert!(!reads_as_text(&smile[..smile.len() - 2], true));
    }

    #[test]
    fn two_byte_text_with_a_mark_is_read_and_without_one_is_not() {
        for little in [true, false] {
            let bytes = utf16("f x = x + λ\n", little);
            assert!(reads_as_text(&bytes, true));
            assert_eq!(decode_text(bytes).as_deref(), Some("f x = x + λ\n"));
        }
        let unmarked = utf16("f x = x\n", true).split_off(2);
        assert!(!reads_as_text(&unmarked, true));
        assert_eq!(decode_text(vec![0xff, 0xfe, 0x41]), None);
        assert!(!reads_as_text(&[0xff, 0xfe, 0x41, 0x00, 0x42], true));
        assert!(reads_as_text(&[0xff, 0xfe, 0x41, 0x00, 0x42], false));
        assert_eq!(decode_text(b"caf\xe9".to_vec()), None);
    }
}
