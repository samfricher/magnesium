const ITEM_BYTES: usize = 200;
const SLUG_BYTES: usize = 40;

pub(crate) fn new_id(prefix: &str) -> Result<String, String> {
    crate::workspace::os_random_hex(16)
        .map(|hex| format!("{prefix}-{hex}"))
        .map_err(|error| error.to_string())
}

pub(crate) fn item_id(text: &str) -> Result<String, String> {
    let id = text.trim();
    if id.is_empty() || id.len() > ITEM_BYTES || id.chars().any(char::is_control) {
        return Err(format!(
            "an item id is a short name on one line, such as lec08.6; found {text:?}"
        ));
    }
    Ok(id.to_owned())
}

pub(crate) fn target_slug(text: &str) -> Result<String, String> {
    let slug = text.trim().to_lowercase();
    if slug.is_empty()
        || slug.len() > SLUG_BYTES
        || slug.starts_with(['-', '_'])
        || !slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(format!(
            "target {slug:?} is not a short slug: use lowercase letters, digits and hyphens, such as test-2"
        ));
    }
    Ok(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_from_the_tutor_is_trimmed_and_can_name_no_other_file_or_line() {
        assert_eq!(item_id(" sign of b ").unwrap(), "sign of b");
        for bad in ["", "  ", "a\nb", "a\tb", &"x".repeat(201)] {
            assert!(item_id(bad).is_err(), "{bad:?}");
        }
        assert_eq!(target_slug(" Midterm-1 ").unwrap(), "midterm-1");
        for bad in ["", "-x", "_x", "a b", "a/b", "../x", ".x", &"x".repeat(41)] {
            assert!(target_slug(bad).is_err(), "{bad:?}");
        }
    }
}
